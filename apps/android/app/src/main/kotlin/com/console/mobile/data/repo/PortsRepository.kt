package com.console.mobile.data.repo

import com.console.mobile.core.forward.LocalForward
import com.console.mobile.core.forward.LocalForwardManager
import console.v1.ForwardedPort
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.withContext

/**
 * Forwarded dev ports (`/api/ports`) plus the loopback tunnels that make them
 * openable from this device's built-in browser.
 *
 * The `url` the server reports per port is a LAN proxy address (built from the
 * caller's Host header), so it only works while the phone is on the same
 * network as the backend. [openUrl] prefers a `127.0.0.1` tunnel and keeps the
 * server URL as the fallback.
 */
class PortsRepository(
    private val servers: SettingsServers,
    private val httpClient: okhttp3.OkHttpClient,
) {
    /** One tunnel manager per server: a tunnel is bound to the server it was opened against. */
    private val managers = java.util.concurrent.ConcurrentHashMap<String, LocalForwardManager>()

    private fun managerFor(serverId: String): LocalForwardManager =
        managers.getOrPut(serverId) {
            val connection = servers.requireConnection(serverId)
            LocalForwardManager(
                client = httpClient,
                baseUrl = { connection.baseUrl() },
                authToken = { connection.authToken() },
            )
        }

    private val portsByServer = MutableStateFlow<Map<String, List<ForwardedPort>>>(emptyMap())

    /** The forwarded ports of one server. */
    fun portsOf(serverId: String): Flow<List<ForwardedPort>> = portsByServer.map { it[serverId].orEmpty() }.distinctUntilChanged()

    /** Loopback URLs for one server's ports, once their listeners are up. */
    fun localsOf(serverId: String): Flow<List<LocalForward>> = managerFor(serverId).forwards

    private val _isLoading = MutableStateFlow(false)
    val isLoading: StateFlow<Boolean> = _isLoading.asStateFlow()

    private val _error = MutableStateFlow<String?>(null)
    val error: StateFlow<String?> = _error.asStateFlow()

    private fun setPorts(
        serverId: String,
        list: List<ForwardedPort>,
    ) {
        portsByServer.update { it + (serverId to list) }
    }

    /** Refresh the list and reconcile loopback listeners with it. */
    suspend fun refresh(
        serverId: String,
        projectId: String? = null,
    ): Result<List<ForwardedPort>> =
        withContext(Dispatchers.IO) {
            _isLoading.value = true
            _error.value = null
            try {
                val ports = servers.requireConnection(serverId).api.getPorts(projectId)
                setPorts(serverId, ports)
                managerFor(serverId).reconcile(ports.map { it.port })
                _isLoading.value = false
                Result.success(ports)
            } catch (e: Exception) {
                _error.value = e.message ?: "Failed to load ports"
                _isLoading.value = false
                Result.failure(e)
            }
        }

    /** Ask the server to forward [port] and open a loopback listener for it. */
    suspend fun forward(
        serverId: String,
        port: Int,
        projectId: String? = null,
    ): Result<ForwardedPort> =
        withContext(Dispatchers.IO) {
            try {
                val forwarded = servers.requireConnection(serverId).api.forwardPort(port, projectId)
                setPorts(
                    serverId,
                    (portsByServer.value[serverId].orEmpty().filterNot { it.port == forwarded.port } + forwarded).sortedBy { it.port },
                )
                managerFor(serverId).ensure(forwarded.port)
                Result.success(forwarded)
            } catch (e: Exception) {
                _error.value = e.message ?: "Failed to forward port"
                Result.failure(e)
            }
        }

    /** Stop forwarding [port]: server entry plus loopback listener. */
    suspend fun unforward(
        serverId: String,
        port: Int,
        projectId: String? = null,
    ): Result<Unit> =
        withContext(Dispatchers.IO) {
            try {
                servers.requireConnection(serverId).api.unforwardPort(port, projectId)
                managerFor(serverId).remove(port)
                setPorts(serverId, portsByServer.value[serverId].orEmpty().filterNot { it.port == port })
                Result.success(Unit)
            } catch (e: Exception) {
                _error.value = e.message ?: "Failed to unforward port"
                Result.failure(e)
            }
        }

    /**
     * URL to open for [port]: the loopback tunnel when one can be established,
     * otherwise the server's own proxy URL. Null when the port is unknown.
     */
    suspend fun openUrl(
        serverId: String,
        port: Int,
    ): String? =
        withContext(Dispatchers.IO) {
            managerFor(serverId).ensure(port)?.localUrl
                ?: portsByServer.value[serverId]
                    .orEmpty()
                    .firstOrNull { it.port == port }
                    ?.url
                    ?.takeIf { it.isNotBlank() }
        }

    /** Drop one server's loopback listeners (the server was removed or re-addressed). */
    suspend fun stop(serverId: String) {
        managers.remove(serverId)?.clear()
        portsByServer.update { it - serverId }
    }
}
