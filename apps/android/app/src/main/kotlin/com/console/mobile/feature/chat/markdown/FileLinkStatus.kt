package com.console.mobile.feature.chat.markdown

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.setValue
import com.console.mobile.AppContainer
import com.console.mobile.core.chat.projectForSession
import com.console.mobile.core.util.fileLinkTarget
import com.console.mobile.core.util.filePathOrNull
import com.console.mobile.core.util.resolveFilePath
import com.console.mobile.core.util.stripLineSuffix
import console.v1.ProjectInfo
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.launch
import java.util.concurrent.ConcurrentHashMap

private data class LinkScope(
    val serverId: String?,
    val root: String?,
)

private sealed interface LinkState {
    data class Found(val path: String) : LinkState
    data object Missing : LinkState
}

/**
 * Existence for transcript file references, checked once against the chat's
 * own server and cwd. Reading [version] in composition re-runs the renderer
 * when a check finishes; a reference that cannot be found is rendered as muted
 * plain code with no icon or click target.
 */
object FileLinkStatus {
    private val states = ConcurrentHashMap<String, LinkState>()
    private val requested = ConcurrentHashMap.newKeySet<String>()
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)

    var version by mutableIntStateOf(0)
        private set

    private fun currentScope(): LinkScope {
        val appState = AppContainer.appStateHolder.state.value
        val sessionId = appState.selectedSessionId
        val sessionView = sessionId?.let { AppContainer.sessionStateHolder.views.value[it] }
        val serverId = AppContainer.chatServerRouter.serverOrDefault(sessionId.orEmpty())
        val projects = AppContainer.projectStateHolder.state.value.projectsForChat(sessionId, serverId)
        val project: ProjectInfo? =
            projectForSession(projects, sessionView?.projectId, sessionView?.sessionCwd)
                ?: projects.firstOrNull { it.id == appState.selectedProjectId }
                ?: projects.firstOrNull()
        return LinkScope(
            serverId = serverId,
            root = sessionView?.sessionCwd?.takeIf { it.isNotBlank() } ?: project?.path,
        )
    }

    private fun key(link: String): String {
        val scope = currentScope()
        val target = stripLineSuffix(fileLinkTarget(link) ?: link.trim())
        return listOf(scope.serverId.orEmpty(), scope.root.orEmpty(), target).joinToString("\u0000")
    }

    fun isFound(link: String): Boolean = states[key(link)] is LinkState.Found

    /** Extract bare paths, backticked names and markdown link destinations from [text]. */
    fun requestAll(text: String) {
        val candidates = buildList {
            addAll(BARE_PATH_PATTERN.findAll(text).map { it.value })
            addAll(CODE_SPAN_PATTERN.findAll(text).map { it.groupValues[1] })
            addAll(LINK_DESTINATION_PATTERN.findAll(text).map { it.groupValues[1] })
        }
        candidates.distinct().forEach(::request)
    }

    private fun request(link: String) {
        if (fileLinkTarget(link) == null && filePathOrNull(link) == null) return
        val key = key(link)
        if (!requested.add(key)) return
        val scope = currentScope()
        val serverId = scope.serverId ?: return
        val api = AppContainer.settingsServers.api(serverId) ?: return
        val resolved = resolveFilePath(fileLinkTarget(link) ?: link.trim(), scope.root)
        val parent = resolved.substringBeforeLast('/').ifBlank { "/" }
        val name = resolved.substringAfterLast('/')
        this.scope.launch {
            val state = try {
                val entries = api.getFsEntries(parent, 1, true)
                val found = entries.any { entry ->
                    !entry.is_dir && (entry.name == name || entry.path == resolved)
                }
                if (found) LinkState.Found(resolved) else LinkState.Missing
            } catch (_: Exception) {
                LinkState.Missing
            }
            states[key] = state
            version++
        }
    }

    private val BARE_PATH_PATTERN =
        Regex("""(?:(?:~/|/|\.\./|\./)(?:[\w\-.]+/)*|(?:\b[\w\-.]+/)+)[\w\-.]*\w\.[A-Za-z0-9]{1,10}(?::\d+(?::\d+)?)?""")
    private val CODE_SPAN_PATTERN = Regex("""`([^`\n]+)`""")
    private val LINK_DESTINATION_PATTERN = Regex("""\]\(([^)\s]+)\)""")
}
