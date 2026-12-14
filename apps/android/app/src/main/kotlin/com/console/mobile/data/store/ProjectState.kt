package com.console.mobile.data.store

import console.v1.ProjectInfo
import console.v1.SessionListItem
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update

/** What this client currently knows about one server. */
enum class ServerHealth {
    Unknown,
    Online,

    /** The stream dropped and is retrying; not yet a confirmed outage. */
    Reconnecting,
    Offline,
    Unauthorized,
}

/**
 * Every server's chats and projects, side by side and keyed by server id.
 * Nothing here is "the active server's": a screen that wants one chat's
 * projects asks for that chat's server, and the home list merges them all.
 */
data class ProjectState(
    val sessionsByServer: Map<String, List<SessionListItem>> = emptyMap(),
    val projectsByServer: Map<String, List<ProjectInfo>> = emptyMap(),
    /** Servers whose chat list is being loaded right now. */
    val loadingServers: Set<String> = emptySet(),
    /** The last list-load failure per server, so a down server reads as down and not as empty. */
    val errorsByServer: Map<String, String> = emptyMap(),
    /** Reachability per server; only confirmed offline servers are counted. */
    val serverHealth: Map<String, ServerHealth> = emptyMap(),
    val deletedSessions: List<SessionListItem> = emptyList(),
    val deletedLoading: Boolean = false,
    val envFilter: String? = null,
    val projectFilter: String? = null,
) {
    /** Every server's chats, in the order the servers were loaded. */
    val allSessions: List<SessionListItem> get() = sessionsByServer.values.flatten()

    /** Every server's projects. Ids are unique, so a repeat is dropped. */
    val allProjects: List<ProjectInfo> get() = projectsByServer.values.flatten().distinctBy { it.id }

    fun sessionsOf(serverId: String?): List<SessionListItem> = sessionsByServer[serverId].orEmpty()

    fun projectsOf(serverId: String?): List<ProjectInfo> = projectsByServer[serverId].orEmpty()

    /**
     * Servers that could not be reached for the whole grace window. A
     * reconnecting server is not counted.
     */
    val offlineServers: Set<String>
        get() = serverHealth.filterValues { it == ServerHealth.Offline }.keys

    val reconnectingServers: Set<String>
        get() = serverHealth.filterValues { it == ServerHealth.Reconnecting }.keys

    val sessionsLoading: Boolean get() = loadingServers.isNotEmpty()

    /** The first failure message, for a screen that has one line to say it. */
    val error: String? get() = errorsByServer.values.firstOrNull()

    /**
     * The projects a chat can see: those of the server that lists it. A chat
     * no server lists yet (a new chat) gets [fallbackServerId]'s.
     */
    fun projectsForChat(
        sessionId: String?,
        fallbackServerId: String?,
    ): List<ProjectInfo> {
        val owner = sessionId?.let { id -> sessionsByServer.entries.firstOrNull { (_, list) -> list.any { it.id == id } }?.key }
        return projectsByServer[owner ?: fallbackServerId].orEmpty()
    }
}

class ProjectStateHolder(
    initial: ProjectState = ProjectState(),
    private val persistEnvFilter: (String?) -> Unit = {},
    private val persistProjectFilter: (String?) -> Unit = {},
) {
    private val _state = MutableStateFlow(initial)
    val state: StateFlow<ProjectState> = _state.asStateFlow()

    fun patchDeletedLoading(loading: Boolean) {
        _state.update { it.copy(deletedLoading = loading) }
    }

    fun setServerSessions(
        serverId: String,
        sessions: List<SessionListItem>,
    ) {
        _state.update { it.copy(sessionsByServer = it.sessionsByServer + (serverId to sessions)) }
    }

    fun setServerProjects(
        serverId: String,
        projects: List<ProjectInfo>,
    ) {
        _state.update { it.copy(projectsByServer = it.projectsByServer + (serverId to projects)) }
    }

    fun setServerLoading(
        serverId: String,
        loading: Boolean,
    ) {
        _state.update { it.copy(loadingServers = if (loading) it.loadingServers + serverId else it.loadingServers - serverId) }
    }

    /** Record a server's load failure, or clear it with null. */
    fun setServerError(
        serverId: String,
        message: String?,
    ) {
        _state.update {
            it.copy(errorsByServer = if (message != null) it.errorsByServer + (serverId to message) else it.errorsByServer - serverId)
        }
    }

    fun setServerHealth(
        serverId: String,
        health: ServerHealth,
    ) {
        _state.update { it.copy(serverHealth = it.serverHealth + (serverId to health)) }
    }

    fun addProject(
        serverId: String,
        p: ProjectInfo,
    ) {
        _state.update { it.copy(projectsByServer = it.projectsByServer + (serverId to (it.projectsOf(serverId) + p))) }
    }

    fun removeProject(id: String) {
        _state.update { s -> s.copy(projectsByServer = s.projectsByServer.mapValues { (_, list) -> list.filter { p -> p.id != id } }) }
    }

    /** A new chat goes to the top of its own server's list. */
    fun prependSession(
        serverId: String,
        s: SessionListItem,
    ) {
        _state.update { it.copy(sessionsByServer = it.sessionsByServer + (serverId to (listOf(s) + it.sessionsOf(serverId)))) }
    }

    /** Search results join their server's list without repeating a chat it already has. */
    fun mergeSessions(
        serverId: String,
        incoming: List<SessionListItem>,
    ) {
        if (incoming.isEmpty()) return
        _state.update { current ->
            val existing = current.sessionsOf(serverId)
            val known = existing.mapTo(HashSet()) { it.id }
            val fresh = incoming.filterNot { it.id in known }
            if (fresh.isEmpty()) current else current.copy(sessionsByServer = current.sessionsByServer + (serverId to (existing + fresh)))
        }
    }

    fun patchSession(
        id: String,
        patch: SessionListItem,
    ) = editSession(id) { patch }

    fun unsettleSession(id: String) = editSession(id) { if (it.settled_at != null) it.copy(settled_at = null) else it }

    fun updateSessionTitle(
        id: String,
        title: String,
    ) = editSession(id) { it.copy(title = title, title_pending = false) }

    fun removeSession(id: String) {
        _state.update { s ->
            s.copy(
                sessionsByServer =
                    s.sessionsByServer.mapValues { (_, list) ->
                        if (list.any { it.id == id }) {
                            list.filter { c ->
                                c.id !=
                                    id
                            }
                        } else {
                            list
                        }
                    },
            )
        }
    }

    /** Apply an edit to a chat wherever it is listed; a list without that chat is left as it was. */
    private fun editSession(
        id: String,
        edit: (SessionListItem) -> SessionListItem,
    ) {
        _state.update { s ->
            s.copy(
                sessionsByServer =
                    s.sessionsByServer.mapValues { (_, list) ->
                        if (list.none { it.id == id }) list else list.map { c -> if (c.id == id) edit(c) else c }
                    },
            )
        }
    }

    fun setDeleted(v: List<SessionListItem>) {
        _state.update { it.copy(deletedSessions = v, deletedLoading = false) }
    }

    fun removeDeleted(id: String) {
        _state.update { it.copy(deletedSessions = it.deletedSessions.filter { s -> s.id != id }) }
    }

    fun removeServer(serverId: String) {
        _state.update {
            it.copy(
                sessionsByServer = it.sessionsByServer - serverId,
                projectsByServer = it.projectsByServer - serverId,
                loadingServers = it.loadingServers - serverId,
                errorsByServer = it.errorsByServer - serverId,
                serverHealth = it.serverHealth - serverId,
                envFilter = if (it.envFilter == serverId) null else it.envFilter,
                projectFilter = if (it.projectFilter in it.projectsByServer[serverId].orEmpty().map { p -> p.id }) null else it.projectFilter,
            )
        }
        persistEnvFilter(_state.value.envFilter)
        persistProjectFilter(_state.value.projectFilter)
    }

    fun setEnvFilter(envId: String?) {
        _state.update { it.copy(envFilter = envId) }
        persistEnvFilter(envId)
    }

    fun setProjectFilter(projectId: String?) {
        _state.update { it.copy(projectFilter = projectId) }
        persistProjectFilter(projectId)
    }

    fun clear() {
        _state.update { ProjectState() }
        persistEnvFilter(null)
        persistProjectFilter(null)
    }
}
