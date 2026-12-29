package com.console.mobile.data.api

import com.console.mobile.SharedNative
import com.console.mobile.core.util.irohNodeId
import com.console.mobile.core.util.resolveReachableUrl
import com.console.mobile.data.store.Environment
import okhttp3.OkHttpClient
import java.io.IOException
import java.util.concurrent.ConcurrentHashMap

/** Failures in a row after which an iroh tunnel is rebuilt rather than redialled. */
private const val TUNNEL_REBUILD_FAILURES = 5

/** What the app last learned about a server. */
enum class ServerStatus { Unknown, Online, Offline, Unauthorized }

/**
 * One server's client, built once and never repointed. The address and token
 * are fixed to this server, so a request started for it cannot land on another
 * after the user changes which server is active.
 */
class ServerConnection internal constructor(
    val id: String,
    val url: String,
    private val resolve: (String, (String) -> Unit) -> String,
    private val tokenFor: (String) -> String?,
    callClient: OkHttpClient,
    transferClient: OkHttpClient,
) {
    /** The URL requests go to: an iroh address resolves to its tunnel's loopback port. */
    fun baseUrl(): String = resolve(url) { nodeId -> SharedNative.resetIrohTunnel(nodeId) }

    /** This server's own device credential, never another server's. */
    fun authToken(): String? = tokenFor(url)

    val api: ConsoleApi =
        OkHttpConsoleApi(
            HttpTransport(callClient = callClient, transferClient = transferClient, baseUrl = ::baseUrl, authToken = ::authToken),
        )
}

/**
 * One connection per server id, so callers ask for a server by id instead of
 * going through whichever server is active.
 */
class ServerConnections(
    private val callClient: OkHttpClient,
    private val transferClient: OkHttpClient = callClient,
    private val tokenFor: (String) -> String?,
    private val resolve: (String, (String) -> Unit) -> String =
        { url, onFailure -> resolveReachableUrl(url, onFailure) },
) {
    private val connections = ConcurrentHashMap<String, ServerConnection>()
    private val statuses = ConcurrentHashMap<String, ServerStatus>()
    private val networkFailures = ConcurrentHashMap<String, Int>()

    /**
     * Make the registry match the saved servers. A server whose address is
     * unchanged keeps its connection; a changed address gets a new one and
     * leaves the old one alone; servers no longer saved are dropped.
     */
    fun sync(environments: List<Environment>) {
        val ids = environments.mapTo(HashSet()) { it.id }
        for (env in environments) upsert(env)
        for (id in connections.keys.toList()) {
            if (id !in ids) remove(id)
        }
    }

    fun upsert(env: Environment): ServerConnection {
        val url = env.url.trim().trimEnd('/')
        connections[env.id]?.takeIf { it.url == url }?.let { return it }
        val next = ServerConnection(env.id, url, resolve, tokenFor, callClient, transferClient)
        connections[env.id] = next
        statuses.remove(env.id)
        return next
    }

    fun get(id: String): ServerConnection? = connections[id]

    fun remove(id: String) {
        connections.remove(id)
        statuses.remove(id)
        networkFailures.remove(id)
    }

    /** The network under this server's connections may be gone; open new ones. */
    fun renew(id: String) {
        // Closing a TLS socket writes to it, which Android forbids on the main thread.
        callClient.dispatcher.executorService.execute { callClient.connectionPool.evictAll() }
        connections[id]?.url?.let(::irohNodeId)?.let(SharedNative::reconnectIrohTunnel)
    }

    fun status(id: String): ServerStatus = statuses[id] ?: ServerStatus.Unknown

    /** Record how a request to this server ended: null means it succeeded. */
    fun report(
        id: String,
        failure: Throwable?,
    ) {
        if (!connections.containsKey(id)) return
        statuses[id] = classify(failure)
        if (failure !is IOException) {
            networkFailures.remove(id)
            return
        }
        // The tunnel redials by itself and keeps the route it knows, so a new
        // one, which has to find the server from scratch, is the last resort.
        val failures = (networkFailures[id] ?: 0) + 1
        networkFailures[id] = failures % TUNNEL_REBUILD_FAILURES
        if (failures == TUNNEL_REBUILD_FAILURES) {
            connections[id]?.url?.let(::irohNodeId)?.let(SharedNative::resetIrohTunnel)
        }
    }

    companion object {
        /**
         * A failure sorted by what it says about the server: a 401 means it is
         * there but this device is not paired, a network error means it could
         * not be reached, and any other answer means it is up.
         */
        fun classify(failure: Throwable?): ServerStatus =
            when {
                failure == null -> ServerStatus.Online
                failure is ApiException && failure.code == "401" -> ServerStatus.Unauthorized
                failure is ApiException -> ServerStatus.Online
                failure is IOException -> ServerStatus.Offline
                else -> ServerStatus.Offline
            }
    }
}
