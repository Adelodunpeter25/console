package com.console.mobile.data.repo

import com.console.mobile.data.api.ConsoleApi
import com.console.mobile.data.api.ConsoleApiClient
import com.console.mobile.data.api.ServerConnection
import com.console.mobile.data.api.ServerConnections
import com.console.mobile.data.store.EnvironmentsStateHolder
import com.console.mobile.data.store.ProjectStateHolder
import console.v1.SessionHeader

/**
 * The server a chat lives on: the first server, in saved order, whose list has
 * the chat. When no list has it yet, the server whose notification announced
 * it is the answer. Null for a chat nobody lists (a new chat never sent).
 */
fun owningServerId(
    sessionId: String,
    serverOrder: List<String>,
    sessionsByServer: Map<String, List<SessionHeader>>,
    hint: String? = null,
): String? {
    val ordered = serverOrder.firstOrNull { id -> sessionsByServer[id]?.any { it.id == sessionId } == true }
    return ordered
        ?: sessionsByServer.entries.firstOrNull { (_, list) -> list.any { it.id == sessionId } }?.key
        ?: hint
}

/** A chat's header from whichever server's list has it. */
fun findSessionHeader(
    sessionId: String,
    sessionsByServer: Map<String, List<SessionHeader>>,
): SessionHeader? =
    sessionsByServer.values.firstNotNullOfOrNull { list -> list.firstOrNull { it.id == sessionId } }

/** The server a brand-new chat goes to for now: the saved selection, else the first server. */
fun newChatServerId(state: com.console.mobile.data.store.EnvironmentsState): String? =
    state.activeId ?: state.environments.firstOrNull()?.id

/** The home list: every server's chats and projects, merged. */
data class MergedLists(
    val sessions: List<SessionHeader>,
    val projects: List<console.v1.ProjectInfo>,
    /** The server each chat came from, for its row's host label and its tap. */
    val serverOf: Map<String, com.console.mobile.data.store.Environment>,
)

/**
 * Merge every server's lists in saved order. A chat or project id a server
 * repeats is kept once, from the first server. [envFilter] limits the merge to
 * one server and [projectFilter] to one project's chats.
 */
fun mergeServerLists(
    servers: List<com.console.mobile.data.store.Environment>,
    sessionsByServer: Map<String, List<SessionHeader>>,
    projectsByServer: Map<String, List<console.v1.ProjectInfo>>,
    envFilter: String?,
    projectFilter: String?,
): MergedLists {
    val sessions = mutableListOf<SessionHeader>()
    val projects = mutableListOf<console.v1.ProjectInfo>()
    val seenSessions = HashSet<String>()
    val seenProjects = HashSet<String>()
    val serverOf = HashMap<String, com.console.mobile.data.store.Environment>()
    for (server in servers) {
        if (envFilter != null && server.id != envFilter) continue
        for (s in sessionsByServer[server.id].orEmpty()) {
            if (projectFilter != null && s.project_id != projectFilter) continue
            if (seenSessions.add(s.id)) {
                sessions.add(s)
                serverOf[s.id] = server
            }
        }
        for (p in projectsByServer[server.id].orEmpty()) {
            if (seenProjects.add(p.id)) projects.add(p)
        }
    }
    return MergedLists(sessions, projects, serverOf)
}

/**
 * Sends a chat's calls to the server that owns it, whichever server is active.
 * A chat nobody lists yet falls back to the active server, which is where new
 * chats are made.
 */
class ChatServerRouter(
    private val connections: ServerConnections,
    private val environmentsState: EnvironmentsStateHolder,
    private val projectState: ProjectStateHolder,
    private val fallbackApi: ConsoleApi,
    private val fallbackClient: ConsoleApiClient,
) {
    private val announcedBy = java.util.concurrent.ConcurrentHashMap<String, String>()

    /** A server's own notification named this chat, so the chat lives there. */
    fun noteOwner(sessionId: String, serverId: String) {
        if (sessionId.isNotBlank()) announcedBy[sessionId] = serverId
    }

    fun serverIdFor(sessionId: String): String? = owningServerId(
        sessionId,
        environmentsState.state.value.environments.map { it.id },
        projectState.state.value.sessionsByServer,
        hint = announcedBy[sessionId],
    )

    private fun connectionFor(sessionId: String): ServerConnection? {
        val id = serverIdFor(sessionId) ?: return null
        val env = environmentsState.state.value.environments.firstOrNull { it.id == id } ?: return null
        return connections.upsert(env)
    }

    /**
     * The server a brand-new chat goes to. Until the composer has its own
     * server dropdown this is the saved selection, else the first server.
     */
    fun serverForNewChat(): String? = newChatServerId(environmentsState.state.value)

    /** A server's own api, by server id. */
    fun apiForServer(serverId: String): ConsoleApi? {
        val env = environmentsState.state.value.environments.firstOrNull { it.id == serverId } ?: return null
        return connections.upsert(env).api
    }

    fun apiFor(sessionId: String): ConsoleApi = connectionFor(sessionId)?.api ?: fallbackApi
    fun baseUrl(sessionId: String): String = connectionFor(sessionId)?.baseUrl() ?: fallbackClient.baseUrl
    fun authToken(sessionId: String): String? =
        connectionFor(sessionId)?.let { it.authToken() } ?: fallbackClient.authToken
    fun fallback(): ConsoleApi = fallbackApi
}
