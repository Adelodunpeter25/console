package com.console.mobile.data.repo

import com.console.mobile.core.util.resolveReachableUrl
import com.console.mobile.data.account.AccountApi
import com.console.mobile.data.account.AccountException
import com.console.mobile.data.account.AccountDevice
import com.console.mobile.data.account.AccountProfile
import com.console.mobile.data.account.AccountServer
import com.console.mobile.data.account.AccountSession
import com.console.mobile.data.account.ServerAddress
import com.console.mobile.data.account.EnrollCode
import com.console.mobile.data.account.PendingEnrollment
import com.console.mobile.data.local.AccountStore
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import okhttp3.OkHttpClient
import okhttp3.Request
import java.util.concurrent.ConcurrentHashMap

private class CachedToken(val token: String, val expiresAt: Long)

/** How long the first session load waits for the account server list. */
val STARTUP_WAIT_MS = 15_000L

/**
 * The Console account on this device: sign-in, the server list, and the
 * short-lived tokens servers accept. Everything here talks to the control plane
 * directly, so none of it needs a server to be reachable first.
 */
class AccountRepository(
    private val api: AccountApi,
    private val store: AccountStore,
    private val probeClient: OkHttpClient,
    private val tokenStore: com.console.mobile.data.local.TokenStore? = null,
) {
    private val _session = MutableStateFlow(store.session())
    val session: StateFlow<AccountSession?> = _session

    private val _servers = MutableStateFlow<List<AccountServer>>(emptyList())
    val servers: StateFlow<List<AccountServer>> = _servers

    // Startup-only view: just ids and addresses, fetched by the minimal
    // endpoint so the first loads can mint tokens without the full list.
    private val _startupServers = MutableStateFlow<List<ServerAddress>>(emptyList())
    val startupServers: StateFlow<List<ServerAddress>> = _startupServers

    private val tokens = ConcurrentHashMap<String, CachedToken>()

    // Completed once the account's servers are known, so the first session
    // load can wait for them instead of racing ahead with no token. A fetch
    // that fails also completes it (with the still-empty list), so nothing
    // waits forever; the Account page can retry later.
    private val serversReady = CompletableDeferred<Unit>()

    val profile: AccountProfile? get() = _session.value?.profile

    suspend fun signUp(email: String, password: String, displayName: String): AccountProfile =
        withContext(Dispatchers.IO) {
            api.signUp(email, password, displayName)
            signInBlocking(email, password).profile
        }

    suspend fun signIn(email: String, password: String): AccountProfile =
        withContext(Dispatchers.IO) { signInBlocking(email, password).profile }

    private fun signInBlocking(email: String, password: String): AccountSession {
        val s = api.signIn(email, password, deviceName(), "android")
        store.save(s)
        _session.value = s
        return s
    }

    suspend fun signOut() =
        withContext(Dispatchers.IO) {
            val token = _session.value?.token
            if (token != null) runCatching { api.signOut(token) }
            clearLocal()
        }

    private fun clearLocal() {
        tokenStore?.clearAllServers()
        store.clear()
        tokens.clear()
        _session.value = null
        _servers.value = emptyList()
        _startupServers.value = emptyList()
        if (!serversReady.isCompleted) serversReady.complete(Unit)
    }

    /** Runs [block] with the session token; a rejected session signs the device out. */
    private fun <T> withToken(block: (String) -> T): T {
        val token = _session.value?.token ?: throw AccountException("Sign in to continue.", "unauthorized", 401)
        try {
            return block(token)
        } catch (e: AccountException) {
            if (e.isUnauthorized) clearLocal()
            throw e
        }
    }

    suspend fun refreshServers(): List<AccountServer> =
        withContext(Dispatchers.IO) { withToken { api.servers(it) }.also { _servers.value = it } }

    /**
     * The minimal startup fetch: id and addresses only. Completes the
     * first-load gate on success, failure, or sign-out, so nothing waits
     * forever; the Account page still loads the full list later.
     */
    suspend fun primeStartupServers() {
        if (_session.value == null) {
            if (!serversReady.isCompleted) serversReady.complete(Unit)
            return
        }
        try {
            _startupServers.value = withContext(Dispatchers.IO) { withToken { api.serverAddresses(it) } }
        } catch (e: Exception) {
            if (e is kotlinx.coroutines.CancellationException) throw e
        } finally {
            if (!serversReady.isCompleted) serversReady.complete(Unit)
        }
    }

// The account server list has been fetched at least once (or the fetch
    // failed and left it empty). The first-load session fetch waits on this.
    suspend fun awaitServersReady(timeoutMs: Long = 15_000L) {
        withTimeoutOrNull(timeoutMs) { serversReady.await() }
    }

    /** The same gate as a [kotlinx.coroutines.Deferred], for callers that
     *  collect rather than suspend (the event bus at startup). */
    fun serversReadyDeferred(): CompletableDeferred<Unit> = serversReady

    /**
     * True when a persisted, unexpired token already covers [url], so the
     * first session load needs no control-plane round trip and must not wait
     * on the startup gate. Mirrors the check in [tokenForUrl].
     */
    fun hasPersistedToken(url: String): Boolean =
        tokenStore?.validTokenFor(url, System.currentTimeMillis() + 60_000) != null

    suspend fun devices(): List<AccountDevice> = withContext(Dispatchers.IO) { withToken { api.devices(it) } }

    suspend fun revokeDevice(id: String) =
        withContext(Dispatchers.IO) { withToken { api.revokeDevice(it, id) } }

    suspend fun revokeOtherDevices() =
        withContext(Dispatchers.IO) { withToken { api.revokeOtherDevices(it) } }

    /** The name this install signs in as, e.g. "Pixel 8". */
    private fun deviceName(): String {
        val manufacturer = android.os.Build.MANUFACTURER.replaceFirstChar { it.uppercase() }
        val model = android.os.Build.MODEL.trim()
        return when {
            model.isBlank() -> "Android phone"
            manufacturer.isNotBlank() && model.startsWith(manufacturer, ignoreCase = true) -> model
            manufacturer.isNotBlank() -> "$manufacturer $model"
            else -> model
        }
    }

    suspend fun pendingEnrollments(): List<PendingEnrollment> = withContext(Dispatchers.IO) { withToken { api.pendingEnrollments(it) } }

    suspend fun resolveEnrollment(
        id: String,
        approve: Boolean,
        name: String = "",
    ) = withContext(Dispatchers.IO) { withToken { api.resolveEnrollment(it, id, approve, name) } }

    suspend fun createEnrollCode(): EnrollCode = withContext(Dispatchers.IO) { withToken { api.createEnrollCode(it) } }

    suspend fun renameServer(
        id: String,
        name: String,
    ) = withContext(Dispatchers.IO) { withToken { api.renameServer(it, id, name) } }

    suspend fun revokeServer(id: String) =
        withContext(Dispatchers.IO) {
            withToken { api.revokeServer(it, id) }
            tokens.remove(id)
            Unit
        }

    /** The account server whose address is [url], if any. */
    fun serverForUrl(url: String): AccountServer? {
        val key = url.trim().trimEnd('/').lowercase()
        return _servers.value.firstOrNull { s -> s.addresses.any { it.trimEnd('/').lowercase() == key } }
    }

    /** The startup view of the server at [url], once its addresses are known. */
    fun startupServerForUrl(url: String): ServerAddress? {
        val key = url.trim().trimEnd('/').lowercase()
        return _startupServers.value.firstOrNull { s -> s.addresses.any { it.trimEnd('/').lowercase() == key } }
    }

    /**
     * Loads the server list from the control plane. Called at startup (see
     * AppContainer), so a warm start can mint tokens without waiting for the
     * Account page. Nothing is shown by this; failures leave the empty list,
     * and the next Account page visit retries.
     */
    suspend fun primeServers() {
        if (_session.value == null) {
            if (!serversReady.isCompleted) serversReady.complete(Unit)
            return
        }
        if (_startupServers.value.isNotEmpty()) {
            if (!serversReady.isCompleted) serversReady.complete(Unit)
            return
        }
        primeStartupServers()
    }

    /**
     * A token for the account server at [url], or null when [url] is not one of
     * them. Blocking: it is called from a request thread. A token is reused
     * until a minute before it expires.
     */
    fun tokenForUrl(url: String): String? {
        val now = System.currentTimeMillis()
        // A persisted token from a recent run lets a warm start skip the
        // control plane entirely; it is only trusted while unexpired.
        tokenStore?.validTokenFor(url, now + 60_000)?.let { return it }
        // The startup view is enough here: minting needs only the id. The
        // full list stays for the Account page.
        val id = serverForUrl(url)?.id ?: startupServerForUrl(url)?.id ?: return null
        tokens[id]?.takeIf { it.expiresAt - now > 60_000 }?.let { return it.token }
        val minted = runCatching {
            withToken { api.serverToken(it, id) }.also { (t, exp) -> tokens[id] = CachedToken(t, exp) }
        }.getOrNull() ?: return null
        tokenStore?.saveAccountToken(url, minted.first, minted.second)
        return minted.first
    }

    /**
     * The address to use for [server]: iroh when it answers, otherwise the relay.
     * Null when neither answers, so the caller can say the server is offline.
     */
    suspend fun reachableAddress(server: AccountServer): String? = reachableAddress(server.addresses)

    /** The first of [addresses], in order, that answers. */
    suspend fun reachableAddress(addresses: List<String>): String? =
        withContext(Dispatchers.IO) { addresses.firstOrNull { healthy(it) } }

    /** True when any of [server]'s addresses answers right now. */
    suspend fun isOnline(server: AccountServer): Boolean = reachableAddress(server) != null

    private fun healthy(address: String): Boolean =
        runCatching {
            val base = resolveReachableUrl(address, onFailure = null).trimEnd('/')
            val call = probeClient.newBuilder().callTimeout(4, java.util.concurrent.TimeUnit.SECONDS).build()
            call.newCall(Request.Builder().url("$base/health").build()).execute().use { it.isSuccessful }
        }.getOrDefault(false)
}
