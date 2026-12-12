package com.console.mobile.data.repo

import com.console.mobile.data.api.ConsoleApi
import com.console.mobile.data.api.ServerConnections
import com.console.mobile.data.store.Environment
import com.console.mobile.data.store.EnvironmentsStateHolder

/**
 * Resolves a server id to its own api for the settings-like repositories
 * (providers, usage, auth, MCP, integrations, setup). They are given a server
 * id on every call; none of them reads "the active server".
 */
class SettingsServers(
    private val connections: ServerConnections,
    private val environmentsState: EnvironmentsStateHolder,
) {
    fun environment(serverId: String): Environment? =
        environmentsState.state.value.environments
            .firstOrNull { it.id == serverId }

    /** A saved server's connection (api, base url, token), or null when no such server is saved. */
    fun connection(serverId: String): com.console.mobile.data.api.ServerConnection? = environment(serverId)?.let { connections.upsert(it) }

    fun requireConnection(serverId: String): com.console.mobile.data.api.ServerConnection =
        connection(serverId) ?: throw com.console.mobile.data.api
            .ApiException("That server is no longer saved.")

    /** The api for a saved server, or null when no such server is saved. */
    fun api(serverId: String): ConsoleApi? = environment(serverId)?.let { connections.upsert(it).api }

    fun requireApi(serverId: String): ConsoleApi =
        api(serverId) ?: throw com.console.mobile.data.api
            .ApiException("That server is no longer saved.")

    /** Every saved server's id, in saved order. */
    fun ids(): List<String> =
        environmentsState.state.value.environments
            .map { it.id }

    /**
     * The server a settings page opens on when it has not been told one: the
     * first saved server. A page keeps its own selection after that.
     */
    fun defaultId(): String? = ids().firstOrNull()
}

/** The server to start on, given the one the user last picked and the saved servers. */
fun pickSettingsServer(
    selected: String?,
    saved: List<String>,
): String? = selected?.takeIf { it in saved } ?: saved.firstOrNull()
