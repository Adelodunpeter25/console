package com.console.mobile.data.repo

import com.console.mobile.data.api.ConsoleApi
import com.console.mobile.data.api.ConsoleApiClient
import com.console.mobile.data.api.ServerConnection
import com.console.mobile.data.api.ServerConnections
import com.console.mobile.data.store.EnvironmentsStateHolder
import com.console.mobile.data.store.ProjectStateHolder
import console.v1.SessionHeader

/**
 * The server a chat lives on: the active server when its list has the chat,
 * otherwise the first other server whose list does. Null when no list has it
 * yet (a new chat that was never sent). A server that announced the chat (a
 * notification) is the answer when its list has not loaded yet.
 */
fun owningServerId(
    sessionId: String,
    activeId: String?,
    activeSessions: List<SessionHeader>,
    sessionsByEnv: Map<String, List<SessionHeader>>,
    hint: String? = null,
): String? {
    if (activeId != null && activeSessions.any { it.id == sessionId }) return activeId
    return sessionsByEnv.entries.firstOrNull { (_, list) -> list.any { it.id == sessionId } }?.key ?: hint
}

/**
 * A chat's header from the active list or, failing that, the list of the
 * server it lives on. Screens use this instead of reading the active list, so
 * a chat on another server has its title, status and launch state too.
 */
fun findSessionHeader(
    sessionId: String,
    activeSessions: List<SessionHeader>,
    sessionsByEnv: Map<String, List<SessionHeader>>,
): SessionHeader? =
    activeSessions.firstOrNull { it.id == sessionId }
        ?: sessionsByEnv.values.firstNotNullOfOrNull { list -> list.firstOrNull { it.id == sessionId } }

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

    fun serverIdFor(sessionId: String): String? {
        val projects = projectState.state.value
        return owningServerId(
            sessionId,
            environmentsState.state.value.activeId,
            projects.sessions,
            projects.sessionsByEnv,
            hint = announcedBy[sessionId],
        )
    }

    private fun connectionFor(sessionId: String): ServerConnection? {
        val id = serverIdFor(sessionId) ?: return null
        val env = environmentsState.state.value.environments.firstOrNull { it.id == id } ?: return null
        return connections.upsert(env)
    }

    fun apiFor(sessionId: String): ConsoleApi = connectionFor(sessionId)?.api ?: fallbackApi
    fun baseUrl(sessionId: String): String = connectionFor(sessionId)?.baseUrl() ?: fallbackClient.baseUrl
    fun authToken(sessionId: String): String? =
        connectionFor(sessionId)?.let { it.authToken() } ?: fallbackClient.authToken
    fun fallback(): ConsoleApi = fallbackApi
}
