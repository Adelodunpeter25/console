package com.console.mobile.data.repo

import com.console.mobile.core.chat.isNewChatId
import com.console.mobile.data.api.ApiException
import com.console.mobile.data.api.ConsoleApi
import com.console.mobile.data.api.ServerConnection
import com.console.mobile.data.api.ServerConnections
import com.console.mobile.data.store.EnvironmentsStateHolder
import com.console.mobile.data.store.NO_PROJECT_FILTER_ID
import com.console.mobile.data.store.ProjectStateHolder
import console.v1.SessionListItem

/**
 * The server a chat lives on: the first server, in saved order, whose list has
 * the chat. When no list has it yet, the server whose notification announced
 * it is the answer. Null for a chat nobody lists (a new chat never sent).
 */
fun owningServerId(
    sessionId: String,
    serverOrder: List<String>,
    sessionsByServer: Map<String, List<SessionListItem>>,
    hint: String? = null,
): String? {
    // Only saved servers decide, in saved order: an entry whose server has since
    // been removed is not an owner, and map order is not an answer two devices
    // must agree on.
    val ordered = serverOrder.firstOrNull { id -> sessionsByServer[id]?.any { it.id == sessionId } == true }
    // A hint naming a server that is no longer saved is no answer at all: handing
    // it back sends the caller to a connection that cannot exist.
    return ordered ?: hint?.takeIf { it in serverOrder }
}

/** A chat's header from whichever server's list has it. */
fun findSessionHeader(
    sessionId: String,
    sessionsByServer: Map<String, List<SessionListItem>>,
): SessionListItem? = sessionsByServer.values.firstNotNullOfOrNull { list -> list.firstOrNull { it.id == sessionId } }

/**
 * Last resort for a chat id nobody lists and no draft names: the first saved
 * server. A new chat never gets here; it carries the server picked in the
 * composer (see [startingServerFor]).
 */
fun newChatServerId(state: com.console.mobile.data.store.EnvironmentsState): String? = state.environments.firstOrNull()?.id

/**
 * The server a new chat's dropdown starts on: the server of Home's filter if one
 * is set, else the server of the chat opened last, else the first saved server.
 * It is shown as the dropdown's value, so it is a starting choice, not a hidden
 * default. A candidate that is no longer saved is skipped.
 */
fun startingServerFor(
    filterServer: String?,
    lastChatServer: String?,
    saved: List<String>,
): String? = listOf(filterServer, lastChatServer).firstOrNull { it != null && it in saved } ?: saved.firstOrNull()

/**
 * A new chat after its server was changed in the dropdown. The old server's
 * project does not exist on the new one, so the new server's first project is
 * picked like Home does. The branch choice (pending worktree, base, branch)
 * and the model survive the switch: the branch is re-checked against the
 * project's branches at commit time, and the model against the provider
 * catalog once that loads.
 */
fun com.console.mobile.data.store.SessionViewState.onServer(
    serverId: String,
    firstProject: console.v1.ProjectInfo?,
): com.console.mobile.data.store.SessionViewState =
    if (serverId == this.serverId) {
        this
    } else {
        copy(
            serverId = serverId,
            sessionCwd = firstProject?.path,
            projectId = firstProject?.id,
            projectCleared = false,
        )
    }

/** The home list: every server's chats and projects, merged. */
data class MergedLists(
    val sessions: List<SessionListItem>,
    val projects: List<console.v1.ProjectInfo>,
    /** The server each chat came from, for its row's host label and its tap. */
    val serverOf: Map<String, com.console.mobile.data.store.Environment>,
)

/**
 * Merge every server's lists in saved order. A chat or project id a server
 * repeats is kept once, from the first server. [envFilter] limits the merge to
 * one server and [projectFilter] to the given projects' chats (empty means
 * all); [NO_PROJECT_FILTER_ID] stands for chats with no project.
 *
 * The same repository on two servers is one project: projects sharing a
 * non-empty `project_key` collapse into the first one seen, and the chats of
 * the others are listed under it. A key only joins projects when it is unique
 * within its own server, and a server that sends no key joins nothing. Only the
 * copies returned here change; a chat's own header, and so the server its calls
 * go to, stays as the server sent it.
 */
fun mergeServerLists(
    servers: List<com.console.mobile.data.store.Environment>,
    sessionsByServer: Map<String, List<SessionListItem>>,
    projectsByServer: Map<String, List<console.v1.ProjectInfo>>,
    envFilter: String?,
    projectFilter: Set<String>,
): MergedLists {
    val visible = servers.filter { envFilter == null || it.id == envFilter }
    val joinedTo = joinedProjectIds(visible, projectsByServer)
    val sessions = mutableListOf<SessionListItem>()
    val projects = mutableListOf<console.v1.ProjectInfo>()
    val seenSessions = HashSet<String>()
    val seenProjects = HashSet<String>()
    val serverOf = HashMap<String, com.console.mobile.data.store.Environment>()
    for (server in visible) {
        val own = projectsByServer[server.id].orEmpty()
        for (s in sessionsByServer[server.id].orEmpty()) {
            val project = own.firstOrNull { it.id == s.project_id || (s.cwd.isNotEmpty() && it.path == s.cwd) }
            val joined = project?.let { joinedTo[server.id to it.id] }
            val shown = if (joined != null && joined != s.project_id) s.copy(project_id = joined) else s
            if (projectFilter.isNotEmpty() && (shown.project_id ?: NO_PROJECT_FILTER_ID) !in projectFilter) continue
            if (seenSessions.add(s.id)) {
                sessions.add(shown)
                serverOf[s.id] = server
            }
        }
        for (p in own) {
            val joinedElsewhere = joinedTo[server.id to p.id]?.let { it != p.id } == true
            if (!joinedElsewhere && seenProjects.add(p.id)) projects.add(p)
        }
    }
    return MergedLists(sessions, projects, serverOf)
}

/** (server id, project id) to the id of the project it joins, for projects sharing a usable key. */
private fun joinedProjectIds(
    servers: List<com.console.mobile.data.store.Environment>,
    projectsByServer: Map<String, List<console.v1.ProjectInfo>>,
): Map<Pair<String, String>, String> {
    val usesInServer = HashMap<Pair<String, String>, Int>()
    for (server in servers) {
        for (p in projectsByServer[server.id].orEmpty()) {
            if (p.project_key.isNotEmpty()) usesInServer.merge(server.id to p.project_key, 1, Int::plus)
        }
    }
    val firstForKey = HashMap<String, String>()
    val joined = HashMap<Pair<String, String>, String>()
    for (server in servers) {
        for (p in projectsByServer[server.id].orEmpty()) {
            if (p.project_key.isEmpty() || usesInServer[server.id to p.project_key] != 1) continue
            joined[server.id to p.id] = firstForKey.getOrPut(p.project_key) { p.id }
        }
    }
    return joined
}

/**
 * Sends a chat's calls to the server that owns it. A new chat uses the server
 * picked in its composer; a chat nobody lists and no draft names falls back to
 * the first saved server.
 */
class ChatServerRouter(
    private val connections: ServerConnections,
    private val environmentsState: EnvironmentsStateHolder,
    private val projectState: ProjectStateHolder,
    /** The server a new chat was given in the composer's dropdown. */
    private val draftServer: (String) -> String? = { null },
) {
    private val announcedBy = java.util.concurrent.ConcurrentHashMap<String, String>()

    /** A server's own notification named this chat, so the chat lives there. */
    fun noteOwner(
        sessionId: String,
        serverId: String,
    ) {
        if (sessionId.isNotBlank()) announcedBy[sessionId] = serverId
    }

    fun serverIdFor(sessionId: String): String? =
        owningServerId(
            sessionId,
            environmentsState.state.value.environments
                .map { it.id },
            projectState.state.value.sessionsByServer,
            hint = announcedBy[sessionId] ?: draftServer(sessionId),
        )

    /** Saved server ids, in saved order; a restored draft's server must be one of them. */
    fun savedServerIds(): List<String> =
        environmentsState.state.value.environments
            .map { it.id }

    /** The chat's server, else the one a new chat falls back to when it has none yet. */
    fun serverOrDefault(sessionId: String?): String? = sessionId?.let { serverIdFor(it) } ?: serverForNewChat()

    private fun connectionFor(sessionId: String): ServerConnection? {
        // A draft's own id is the one case that may still be unassigned; every
        // other chat must name its server. Falling back to the new-chat server
        // for a real chat sends the request to a server that does not hold it,
        // and the user sees an empty transcript instead of the chat.
        val id = serverIdFor(sessionId) ?: if (isNewChatId(sessionId)) serverForNewChat() else null
        val env =
            environmentsState.state.value.environments
                .firstOrNull { it.id == id } ?: return null
        return connections.upsert(env)
    }

    /** The fallback server for a chat that has no owner and no draft (see [newChatServerId]). */
    fun serverForNewChat(): String? = newChatServerId(environmentsState.state.value)

    fun apiForServer(serverId: String): ConsoleApi? {
        val env =
            environmentsState.state.value.environments
                .firstOrNull { it.id == serverId } ?: return null
        return connections.upsert(env).api
    }

    /** Every saved server's api, for a shared draft that may live on any of them. */
    fun allApis(): List<ConsoleApi> =
        environmentsState.state.value.environments
            .mapNotNull { apiForServer(it.id) }

    /**
     * The chat's server, waiting while no server lists it yet. A restored chat
     * is opened before its server's list has arrived, and a request sent now
     * would either fail or — worse — go to whichever server happens to be
     * first. Waiting a moment is what makes a reopened chat load on its own.
     */
    suspend fun awaitServerId(
        sessionId: String,
        timeoutMs: Long = 8_000,
    ): String? {
        serverIdFor(sessionId)?.let { return it }
        val deadline = System.currentTimeMillis() + timeoutMs
        while (System.currentTimeMillis() < deadline) {
            kotlinx.coroutines.delay(150)
            serverIdFor(sessionId)?.let { return it }
        }
        return null
    }

    fun apiFor(sessionId: String): ConsoleApi = (connectionFor(sessionId) ?: throw ApiException("No server is saved.")).api

    /** The chat's api, waiting while no server lists it yet (see awaitServerId). */
    suspend fun awaitApiFor(sessionId: String): ConsoleApi? {
        awaitServerId(sessionId)?.let { return apiForServer(it) }
        return connectionFor(sessionId)?.api
    }

    fun baseUrl(sessionId: String): String = (connectionFor(sessionId) ?: throw ApiException("No server is saved.")).baseUrl()

    fun authToken(sessionId: String): String? = connectionFor(sessionId)?.authToken()
}
