package com.console.mobile.core.chat

import com.console.mobile.SharedNative
import com.console.mobile.core.util.folderName
import console.v1.ProjectInfo
import console.v1.SessionListItem

/** Client-only id of a new chat that has no server session until its first send. */
const val NEW_CHAT_PREFIX = "new-chat:"

/** One slot, like the desktop floating composer, so its draft is restored the next time a new chat opens. */
fun newChatId(): String = NEW_CHAT_PREFIX + "draft"

fun isNewChatId(id: String?): Boolean = id != null && id.startsWith(NEW_CHAT_PREFIX)

fun isDraftSession(state: ChatSessionState): Boolean = state.input.trim().isNotEmpty() || state.attachments.isNotEmpty()

/**
 * The unsent drafts the chat list shows as rows of their own. The list is
 * rebuilt whenever this changes, so it keeps only these: a chat that is
 * streaming a reply changes its state many times a second, and none of that
 * is a draft.
 */
fun draftChatsForList(chats: Map<String, ChatSessionState>): Map<String, ChatSessionState> = chats.filter { (id, state) -> !isNewChatId(id) && state.turns.isEmpty() && isDraftSession(state) }

/** Ids of every chat with an unsent draft, for the pencil on its row. */
fun draftChatIds(chats: Map<String, ChatSessionState>): Set<String> = chats.filterValues { isDraftSession(it) }.keys

private val WHITESPACE_REGEX = Regex("\\s+")

fun draftPreview(
    state: ChatSessionState,
    maxLen: Int = 48,
): String {
    val text = state.input.trim().replace(WHITESPACE_REGEX, " ")
    if (text.isNotEmpty()) {
        return if (text.length > maxLen) "Draft: ${text.take(maxLen)}…" else "Draft: $text"
    }
    if (state.attachments.isNotEmpty()) {
        val n = state.attachments.size
        return if (n == 1) "Draft: 1 image" else "Draft: $n images"
    }
    return "Draft"
}

fun createEphemeralDraftHeader(
    id: String,
    draft: ChatSessionState,
    projectId: String? = null,
    cwd: String? = null,
): SessionListItem {
    val now = draft.draftUpdatedAt ?: System.currentTimeMillis()
    val cleanTitle = draftPreview(draft, 32).removePrefix("Draft: ").ifBlank { "Draft" }
    return SessionListItem(
        id = id,
        title = cleanTitle,
        cwd = cwd ?: "",
        project_id = projectId,
        created_at = now,
        updated_at = now,
        status = "idle",
    )
}

data class GroupedProjectSection(
    val projectId: String?,
    val projectName: String,
    val data: List<SessionListItem>,
    val latestAt: Long,
)

/** Capitalises the first letter only, like the desktop sidebar; the rest keeps what the user typed. */
fun formatProjectTitle(name: String): String = name.trim().replaceFirstChar { it.uppercaseChar() }

fun buildGroupedProjectSections(
    sessions: List<SessionListItem>,
    projects: List<ProjectInfo>,
    draftSessions: Map<String, ChatSessionState>,
    searchQuery: String = "",
): List<GroupedProjectSection> {
    val q = searchQuery.trim().lowercase()
    val filteredSessions = if (q.isEmpty()) sessions else sessions.filter { it.title.lowercase().contains(q) }

    // Drafts on 0-message chats group like any other session; a draft whose
    // chat has no server header yet gets an ephemeral one so the row survives.
    val draftEntries =
        draftSessions.filter { (id, s) ->
            !isNewChatId(id) && s.turns.isEmpty() && isDraftSession(s)
        }
    val draftUpdatedAt = draftEntries.mapValues { it.value.draftUpdatedAt }

    val seenIds = mutableSetOf<String>()
    val allSessions =
        filteredSessions
            .map { s ->
                draftUpdatedAt[s.id]?.let { s.copy(updated_at = it) } ?: s
            }.filter { s ->
                if (s.id in seenIds) {
                    false
                } else {
                    seenIds.add(s.id)
                    true
                }
            }.toMutableList()
    for ((id, draftState) in draftEntries) {
        if (allSessions.none { it.id == id }) {
            val fallbackProj = projects.firstOrNull()
            allSessions.add(
                createEphemeralDraftHeader(
                    id = id,
                    draft = draftState,
                    projectId = fallbackProj?.id,
                    cwd = fallbackProj?.path,
                ),
            )
        }
    }

    // While searching, a single "Search Results" section replaces all group
    // headers and surfaces matching sessions across pinned, active, and settled.
    if (q.isNotEmpty()) {
        if (allSessions.isEmpty()) return emptyList()
        val sorted = allSessions.sortedByDescending { it.updated_at }
        return listOf(
            GroupedProjectSection(
                projectId = "search",
                projectName = "Search Results",
                data = sorted,
                latestAt = sorted.firstOrNull()?.updated_at ?: 0L,
            ),
        )
    }

    // Settled chats leave every active section and gather in their own
    // Settled section at the bottom, most recently settled first.
    val (activeIndices, settledIndices) =
        SharedNative.partitionSettled(
            allSessions.map { (it.settled_at ?: 0L) > 0 },
            allSessions.map { it.settled_at ?: 0L },
        )
    val nowMs = System.currentTimeMillis()
    val snoozedSessions = activeIndices.map { allSessions[it] }.filter { (it.snoozed_until ?: 0L) > nowMs }.sortedBy { it.snoozed_until ?: Long.MAX_VALUE }
    val activeSessions = activeIndices.map { allSessions[it] }.filter { (it.snoozed_until ?: 0L) <= nowMs }
    val settledSessions = settledIndices.map { allSessions[it] }

    val pinnedSessions =
        activeSessions
            .filter { (it.pinned_at ?: 0L) > 0 }
            .sortedByDescending { it.pinned_at }
    val groupable = activeSessions.filter { (it.pinned_at ?: 0L) <= 0 }

    // Session-to-project resolution stays local: a project link wins, but a
    // known cwd can name the section even when the link points elsewhere.
    val names = mutableMapOf<String?, String>()
    val createdAtByProject = LinkedHashMap<String, Long>()
    projects.forEach { createdAtByProject.putIfAbsent(it.id, it.created_at) }
    val keys =
        groupable.map { session ->
            val project =
                if (session.project_id == null) {
                    null
                } else {
                    projects.firstOrNull { p ->
                        (session.cwd.isNotEmpty() && (p.path == session.cwd || session.cwd.startsWith("${p.path}/"))) ||
                            p.id == session.project_id
                    }
                }
            val key = (project?.id ?: session.project_id)?.takeIf { it.isNotEmpty() }
            if (key != null) createdAtByProject.putIfAbsent(key, Long.MIN_VALUE)
            val name =
                if (key == null) {
                    "General"
                } else {
                    val raw = project?.name ?: folderName(session.cwd).ifBlank { "General" }
                    formatProjectTitle(raw)
                }
            names.putIfAbsent(key, name)
            key
        }

    val grouped =
        SharedNative.groupByProject(
            keys,
            groupable.map { maxOf(it.updated_at, it.created_at) },
            createdAtByProject.keys.toList(),
            createdAtByProject.values.toList(),
        )
    val sections =
        grouped.map { (key, indices) ->
            GroupedProjectSection(
                projectId = key,
                projectName = names[key] ?: "General",
                data = indices.map { groupable[it] },
                latestAt = key?.let { createdAtByProject[it] } ?: Long.MIN_VALUE,
            )
        }

    // Pinned sits at the absolute top.
    val ordered =
        buildList {
            if (pinnedSessions.isNotEmpty()) {
                add(
                    GroupedProjectSection(
                        projectId = "pinned",
                        projectName = "Pinned",
                        data = pinnedSessions,
                        latestAt = Long.MAX_VALUE,
                    ),
                )
            }
            addAll(sections)
            if (snoozedSessions.isNotEmpty()) {
                add(GroupedProjectSection(projectId = "snoozed", projectName = "Snoozed", data = snoozedSessions, latestAt = Long.MIN_VALUE))
            }
            // Settled always last, like desktop, below every active section.
            if (settledSessions.isNotEmpty()) {
                add(
                    GroupedProjectSection(
                        projectId = "settled",
                        projectName = "Settled",
                        data = settledSessions,
                        latestAt = Long.MIN_VALUE,
                    ),
                )
            }
        }
    return ordered
}

/**
 * The project a chat belongs to. The server's project link wins; the folder
 * is only a fallback for chats without one. Folder matching alone fails for a
 * worktree chat, whose cwd sits in the worktree directory, not under the project.
 */
fun projectForSession(
    projects: List<ProjectInfo>,
    projectId: String?,
    cwd: String?,
): ProjectInfo? {
    if (!projectId.isNullOrBlank()) projects.firstOrNull { it.id == projectId }?.let { return it }
    if (cwd.isNullOrEmpty()) return null
    return projects.firstOrNull { p -> p.path.isNotEmpty() && (p.path == cwd || cwd.startsWith(p.path + "/")) }
}

/**
 * Branch shown on a Home row. A worktree chat runs on its own branch, so that
 * wins; the project's branch is the main checkout's and is only right for chats
 * working in it.
 */
fun sessionBranch(
    worktreeBranch: String?,
    projectId: String?,
    projectBranches: Map<String, String>,
): String? {
    worktreeBranch?.takeIf { it.isNotBlank() }?.let { return it }
    return projectId?.let { projectBranches[it] }?.ifBlank { null }
}

/**
 * Placeholder titles the server's autotitle treats as unset. Kept for
 * display fallbacks; pending state itself comes from the server.
 */
fun isGenericTitle(title: String): Boolean =
    title.trim() in
        setOf(
            "",
            "New Session",
            "New mobile session",
            "New Chat",
            "New chat",
            "Untitled",
        )

/**
 * The session's title is still a placeholder but the first prompt is already
 * sent, so the server is generating a real one: rows show a loading label
 * until `sessionTitleUpdated` renames them.
 */
fun isSessionTitlePending(session: SessionListItem): Boolean = session.title_pending
