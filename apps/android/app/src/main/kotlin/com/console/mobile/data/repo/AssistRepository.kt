package com.console.mobile.data.repo

import com.console.mobile.core.chat.isNewChatId
import console.v1.FileSearchResult
import console.v1.SessionListItem
import console.v1.SlashCommandInfo
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/**
 * Composer autocomplete data sources — slash commands and `@`-mention file
 * search. A chat's own server answers; a brand-new chat asks the server it is
 * going to ([newChatServerId]), passed in by the composer.
 */
class AssistRepository(
    private val servers: SettingsServers,
    private val router: ChatServerRouter,
) {
    private fun apiFor(
        sessionId: String,
        newChatServerId: String?,
    ) = if (isNewChatId(sessionId)) newChatServerId?.let { servers.api(it) } else router.apiFor(sessionId)

    suspend fun listSlashCommands(
        sessionId: String,
        newChatServerId: String? = null,
        root: String? = null,
    ): List<SlashCommandInfo> =
        withContext(Dispatchers.IO) {
            try {
                apiFor(sessionId, newChatServerId)?.listSlashCommands(sessionId.takeUnless { isNewChatId(it) }, root) ?: emptyList()
            } catch (_: Exception) {
                emptyList()
            }
        }

    suspend fun searchMentionFiles(
        sessionId: String,
        query: String,
        root: String?,
        newChatServerId: String? = null,
    ): List<FileSearchResult> =
        withContext(Dispatchers.IO) {
            try {
                // Server order is the ranking: it interleaves directories and files
                // by score. Re-sorting here used to bury every file behind the
                // directory block and drop the relevance order entirely.
                apiFor(sessionId, newChatServerId)?.assistSearchFiles(sessionId.takeUnless { isNewChatId(it) }, query, root)?.items
                    ?: emptyList()
            } catch (_: Exception) {
                emptyList()
            }
        }

    /**
     * Same-project chats for `$` chat-ref suggestions, excluding the current
     * chat. The scope is the chat's project, falling back to its cwd, matching
     * the server's ResolveReference scope. The composer passes both in; the
     * chat's header is only fetched when it knows neither.
     */
    suspend fun listChatRefs(
        sessionId: String,
        projectId: String? = null,
        cwd: String? = null,
        newChatServerId: String? = null,
    ): List<SessionListItem> =
        withContext(Dispatchers.IO) {
            try {
                val api = apiFor(sessionId, newChatServerId) ?: return@withContext emptyList()
                val known = !projectId.isNullOrBlank() || !cwd.isNullOrBlank()
                val header =
                    if (!known && !isNewChatId(sessionId)) {
                        try {
                            api.getSessionHeader(sessionId)
                        } catch (_: Exception) {
                            null
                        }
                    } else {
                        null
                    }
                val scopeProject =
                    header?.project_id?.takeIf { it.isNotBlank() }
                        ?: projectId?.takeIf { it.isNotBlank() }
                val scopeCwd =
                    header?.cwd?.takeIf { it.isNotBlank() }
                        ?: cwd?.takeIf { it.isNotBlank() }
                val siblings =
                    when {
                        scopeProject != null -> api.getSessions(projectId = scopeProject)
                        scopeCwd != null -> api.getSessions(cwd = scopeCwd)
                        else -> api.getSessions()
                    }
                siblings.filter { it.id != sessionId }
            } catch (_: Exception) {
                emptyList()
            }
        }
}
