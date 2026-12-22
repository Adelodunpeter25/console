package com.console.mobile.data.repo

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
 * Forwarded dev ports (`/api/ports`). Each port's `url` is its public relay
 * address, so it opens from any network.
 */
class PortsRepository(
    private val servers: SettingsServers,
) {
    private val portsByServer = MutableStateFlow<Map<String, List<ForwardedPort>>>(emptyMap())

    /** The forwarded ports of one server. */
    fun portsOf(serverId: String): Flow<List<ForwardedPort>> = portsByServer.map { it[serverId].orEmpty() }.distinctUntilChanged()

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

    /** Refresh the list. */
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
                _isLoading.value = false
                Result.success(ports)
            } catch (e: Exception) {
                _error.value = e.message ?: "Failed to load ports"
                _isLoading.value = false
                Result.failure(e)
            }
        }

    /**
     * The server says its ports or their URLs changed. Re-read them quietly, and
     * only for a server whose ports were already loaded: the screen is not
     * open otherwise, and it loads them itself when it is.
     */
    suspend fun onPortsChanged(serverId: String) {
        if (serverId !in portsByServer.value) return
        withContext(Dispatchers.IO) {
            runCatching { servers.requireConnection(serverId).api.getPorts(null) }
                .onSuccess { setPorts(serverId, it) }
        }
    }

    /** Ask the server to forward [port]. */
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
                Result.success(forwarded)
            } catch (e: Exception) {
                _error.value = e.message ?: "Failed to forward port"
                Result.failure(e)
            }
        }

    /** Stop forwarding [port]. */
    suspend fun unforward(
        serverId: String,
        port: Int,
        projectId: String? = null,
    ): Result<Unit> =
        withContext(Dispatchers.IO) {
            try {
                servers.requireConnection(serverId).api.unforwardPort(port, projectId)
                setPorts(serverId, portsByServer.value[serverId].orEmpty().filterNot { it.port == port })
                Result.success(Unit)
            } catch (e: Exception) {
                _error.value = e.message ?: "Failed to unforward port"
                Result.failure(e)
            }
        }

    /**
     * The relay URL to open for [port], refreshed first because the relay may
     * have connected since the list was loaded. Null when the port is unknown
     * or the relay has not connected yet.
     */
    suspend fun openUrl(
        serverId: String,
        port: Int,
    ): String? {
        fun known() =
            portsByServer.value[serverId]
                .orEmpty()
                .firstOrNull { it.port == port }
                ?.url
                ?.takeIf { it.isNotBlank() }
        return known() ?: run {
            refresh(serverId)
            known()
        }
    }

    /** Forget one server's ports (the server was removed or re-addressed). */
    fun stop(serverId: String) {
        portsByServer.update { it - serverId }
    }
}
