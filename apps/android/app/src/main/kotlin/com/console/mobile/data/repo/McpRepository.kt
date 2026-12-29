package com.console.mobile.data.repo

import com.console.mobile.core.realtime.ServerSignals
import com.console.mobile.data.model.McpOAuthCallbackPayload
import com.console.mobile.data.model.McpSavePayload
import com.console.mobile.data.store.McpStateHolder
import console.v1.McpTool
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import console.v1.McpServerStatus as McpServerEntry

/**
 * MCP servers: list / save / delete / connect / disconnect plus the OAuth
 * callback forward. Mirrors the desktop settings flow — connect starts the
 * server-side flow, the UI opens `authUrl` on `needs_auth`, forwards the
 * captured result, then polls to a terminal state.
 */
class McpRepository(
    private val servers: SettingsServers,
    private val mcpState: McpStateHolder,
    private val scope: CoroutineScope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate),
) {
    companion object {
        /** The event bus reports each step at once; this covers older servers and a dropped stream. */
        const val RECHECK_MS = 2_000L

        /** Upper bound waiting for discovery + registration before auth. */
        const val SETTLE_TIMEOUT_MS = 60_000L
    }

    fun loadServers(serverId: String) {
        val api = servers.api(serverId) ?: return
        scope.launch {
            mcpState.patch(serverId) { it.copy(loading = true, error = null) }
            try {
                val list = withContext(Dispatchers.IO) { api.listMcpServers() }
                mcpState.patch(serverId) { it.copy(servers = list, loading = false, loaded = true, error = null) }
            } catch (e: Exception) {
                if (e is kotlinx.coroutines.CancellationException) throw e
                mcpState.patch(serverId) { it.copy(loading = false, loaded = true, error = e.message ?: "Failed to load MCP servers") }
            }
        }
    }

    /** One server's tools, or null when they could not be loaded. */
    suspend fun loadTools(
        serverId: String,
        id: String,
    ): List<McpTool>? {
        val api = servers.api(serverId) ?: return null
        return try {
            withContext(Dispatchers.IO) { api.getMcpServerTools(id) }
        } catch (e: Exception) {
            if (e is kotlinx.coroutines.CancellationException) throw e
            mcpState.patch(serverId) { it.copy(error = e.message ?: "Failed to load MCP tools") }
            null
        }
    }

    suspend fun saveServer(
        serverId: String,
        payload: McpSavePayload,
        id: String? = null,
    ): Boolean {
        val api = servers.api(serverId) ?: return false
        mcpState.patch(serverId) { it.copy(error = null) }
        setBusy(serverId, id, true)
        try {
            withContext(Dispatchers.IO) {
                if (id != null) api.updateMcpServer(id, payload) else api.saveMcpServer(payload)
            }
            refresh(serverId)
            return true
        } catch (e: Exception) {
            if (e is kotlinx.coroutines.CancellationException) throw e
            mcpState.patch(serverId) { it.copy(error = e.message ?: "Failed to save MCP server") }
            return false
        } finally {
            setBusy(serverId, id, false)
        }
    }

    fun deleteServer(
        serverId: String,
        id: String,
    ) {
        val api = servers.api(serverId) ?: return
        scope.launch {
            setBusy(serverId, id, true)
            try {
                withContext(Dispatchers.IO) { api.deleteMcpServer(id) }
                refresh(serverId)
            } catch (e: Exception) {
                if (e is kotlinx.coroutines.CancellationException) throw e
                mcpState.patch(serverId) { it.copy(error = e.message ?: "Failed to delete MCP server") }
            } finally {
                setBusy(serverId, id, false)
            }
        }
    }

    fun disconnectServer(
        serverId: String,
        id: String,
    ) {
        val api = servers.api(serverId) ?: return
        scope.launch {
            setBusy(serverId, id, true)
            try {
                withContext(Dispatchers.IO) { api.disconnectMcpServer(id) }
                refresh(serverId)
            } catch (e: Exception) {
                if (e is kotlinx.coroutines.CancellationException) throw e
                mcpState.patch(serverId) { it.copy(error = e.message ?: "Failed to disconnect MCP server") }
            } finally {
                setBusy(serverId, id, false)
            }
        }
    }

    /**
     * Starts the server-side connect with an optional client loopback
     * redirect, then polls until the row leaves `connecting`. Returns the
     * settled entry (or null when the row vanished / the call failed). The
     * caller opens `authUrl` on `needs_auth` and forwards the captured
     * result via [forwardOAuthCallback], then calls [awaitTerminal].
     */
    suspend fun startConnect(
        serverId: String,
        id: String,
        redirectUri: String?,
    ): McpServerEntry? {
        val api = servers.api(serverId) ?: return null
        return try {
            withContext(Dispatchers.IO) { api.connectMcpServer(id, redirectUri) }
            pollUntil(serverId, id, SETTLE_TIMEOUT_MS) { it.status != "connecting" }
        } catch (e: Exception) {
            if (e is kotlinx.coroutines.CancellationException) throw e
            mcpState.patch(serverId) { it.copy(error = e.message ?: "Failed to connect MCP server") }
            null
        }
    }

    /** Polls until the row reaches a terminal state (connected / error / disconnected). */
    suspend fun awaitTerminal(
        serverId: String,
        id: String,
        timeoutMs: Long = 600_000L,
    ): McpServerEntry? = pollUntil(serverId, id, timeoutMs) { it.status != "connecting" && it.status != "needs_auth" }

    suspend fun forwardOAuthCallback(
        serverId: String,
        id: String,
        state: String,
        code: String?,
        error: String?,
        iss: String? = null,
    ): Boolean {
        val api = servers.api(serverId) ?: return false
        return try {
            withContext(Dispatchers.IO) {
                api.forwardMcpOAuthCallback(id, McpOAuthCallbackPayload(state = state, code = code, error = error, iss = iss))
            }
            true
        } catch (e: Exception) {
            if (e is kotlinx.coroutines.CancellationException) throw e
            mcpState.patch(serverId) { it.copy(error = e.message ?: "Failed to complete browser sign-in") }
            false
        }
    }

    private suspend fun refresh(serverId: String) {
        val api = servers.api(serverId) ?: return
        try {
            val list = withContext(Dispatchers.IO) { api.listMcpServers() }
            mcpState.patch(serverId) { it.copy(servers = list, error = null) }
        } catch (e: Exception) {
            if (e is kotlinx.coroutines.CancellationException) throw e
            mcpState.patch(serverId) { it.copy(error = e.message ?: "Failed to load MCP servers") }
        }
    }

    private suspend fun pollUntil(
        serverId: String,
        id: String,
        timeoutMs: Long,
        done: (McpServerEntry) -> Boolean,
    ): McpServerEntry? {
        val api = servers.api(serverId) ?: return null
        val deadline = System.currentTimeMillis() + timeoutMs
        var last: McpServerEntry? = null
        while (System.currentTimeMillis() < deadline) {
            val key = ServerSignals.mcpServer(serverId, id)
            val seen = ServerSignals.count(key)
            try {
                val list = withContext(Dispatchers.IO) { api.listMcpServers() }
                mcpState.patch(serverId) { it.copy(servers = list, error = null) }
                last = list.firstOrNull { it.id == id }
                if (last != null && done(last)) return last
            } catch (e: Exception) {
                if (e is kotlinx.coroutines.CancellationException) throw e
                mcpState.patch(serverId) { it.copy(error = e.message ?: "Failed to load MCP servers") }
                return last
            }
            ServerSignals.awaitChange(key, seen, RECHECK_MS)
        }
        return last
    }

    private fun setBusy(
        serverId: String,
        id: String?,
        busy: Boolean,
    ) {
        if (id == null) return
        mcpState.patch(serverId) {
            it.copy(busyServerIds = if (busy) it.busyServerIds + id else it.busyServerIds - id)
        }
    }
}
