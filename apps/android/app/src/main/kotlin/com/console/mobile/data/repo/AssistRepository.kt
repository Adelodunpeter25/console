package com.console.mobile.data.repo

import com.console.mobile.data.api.ConsoleApi
import com.console.mobile.core.chat.isNewChatId
import console.v1.FileSearchResult
import console.v1.SessionHeader
import console.v1.SlashCommandInfo
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/** Composer autocomplete data sources — slash commands and `@`-mention file search. */
class AssistRepository(private val api: ConsoleApi) {
    suspend fun listSlashCommands(sessionId: String): List<SlashCommandInfo> = withContext(Dispatchers.IO) {
        try { api.listSlashCommands(sessionId.takeUnless { isNewChatId(it) }) } catch (_: Exception) { emptyList() }
    }

    suspend fun searchMentionFiles(sessionId: String, query: String, root: String?): List<FileSearchResult> = withContext(Dispatchers.IO) {
        try {
            api.assistSearchFiles(sessionId.takeUnless { isNewChatId(it) }, query, root).items.sortedWith(
                compareByDescending<FileSearchResult> { it.is_dir }.thenBy { it.relative_path }
            )
        } catch (_: Exception) { emptyList() }
    }

    /**
     * Same-project chats for `$` chat-ref suggestions, excluding the current
     * chat. The scope comes from the current session's own header (project,
     * falling back to cwd), matching the server's ResolveReference scope. A
     * new chat has no server header yet, so its pending project/cwd are passed in.
     */
    suspend fun listChatRefs(
        sessionId: String,
        projectId: String? = null,
        cwd: String? = null,
    ): List<SessionHeader> = withContext(Dispatchers.IO) {
        try {
            val newChat = isNewChatId(sessionId)
            val header = if (!newChat) {
                try { api.getSession(sessionId, limit = 0).header } catch (_: Exception) { null }
            } else null
            val scopeProject = header?.project_id?.takeIf { it.isNotBlank() }
                ?: projectId?.takeIf { it.isNotBlank() }
            val scopeCwd = header?.cwd?.takeIf { it.isNotBlank() }
                ?: cwd?.takeIf { it.isNotBlank() }
            val siblings = when {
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
