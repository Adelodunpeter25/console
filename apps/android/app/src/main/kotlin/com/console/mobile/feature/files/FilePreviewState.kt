package com.console.mobile.feature.files

import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.console.mobile.AppContainer
import com.console.mobile.core.chat.projectForSession
import com.console.mobile.core.util.resolveFilePath
import com.console.mobile.data.api.ConsoleApi
import com.console.mobile.data.model.FilePreviewKind
import com.console.mobile.data.model.filePreviewKind
import console.v1.ProjectInfo
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.io.File

private const val NO_SERVER = "No server is saved"

/** Everything a single file preview needs from the selected chat and its server. */
data class FilePreviewContext(
    val sessionId: String?,
    val pendingFilePath: String?,
    val pendingFileLine: Int?,
    val pendingFileForceEditor: Boolean,
    val serverId: String?,
    val api: ConsoleApi?,
    val project: ProjectInfo?,
    /** The chat's cwd for a worktree, otherwise the project folder. */
    val projectRoot: String?,
    val sessionCwd: String?,
) {
    /** Agent-written relative paths start at the chat's cwd, not the project folder. */
    fun resolve(path: String): String = resolveFilePath(path, sessionCwd ?: projectRoot)

    fun relativePath(path: String): String {
        val root = projectRoot?.trimEnd('/') ?: return path
        return if (path.startsWith("$root/")) path.removePrefix("$root/") else path
    }
}

@Composable
fun rememberFilePreviewContext(): FilePreviewContext {
    val appState by AppContainer.appStateHolder.state.collectAsStateWithLifecycle()
    val projectState by AppContainer.projectStateHolder.state.collectAsStateWithLifecycle()
    val sessionViews by AppContainer.sessionStateHolder.views.collectAsStateWithLifecycle()
    val sessionId = appState.selectedSessionId
    val sessionView = sessionId?.let { sessionViews[it] }
    // The chat being viewed decides the project: selectedProjectId only changes when a
    // project tab is opened from a chat, so it goes stale once the chat moves projects.
    val serverId = AppContainer.chatServerRouter.serverOrDefault(sessionId.orEmpty())
    val serverProjects = projectState.projectsForChat(sessionId, serverId)
    val matched = projectForSession(serverProjects, sessionView?.projectId, sessionView?.sessionCwd)
    // A chat with a folder that belongs to no project (scratch) has no project; the
    // fallbacks are only for chats that haven't picked a folder yet.
    val isScratch = matched == null && (sessionView?.projectCleared == true || !sessionView?.sessionCwd.isNullOrBlank())
    val project =
        if (isScratch) {
            null
        } else {
            matched
                ?: serverProjects.firstOrNull { it.id == appState.selectedProjectId }
                ?: serverProjects.firstOrNull()
        }
    // A worktree chat runs in its own checkout: resolve from that, not the project folder.
    val cwd = sessionView?.sessionCwd?.takeIf { it.isNotBlank() }
    val api = remember(serverId) { serverId?.let { AppContainer.settingsServers.api(it) } }
    return FilePreviewContext(
        sessionId = sessionId,
        pendingFilePath = appState.pendingFilePath,
        pendingFileLine = appState.pendingFileLine,
        pendingFileForceEditor = appState.pendingFileForceEditor,
        serverId = serverId,
        api = api,
        project = project,
        projectRoot = cwd ?: project?.path,
        sessionCwd = cwd,
    )
}

data class FilePreviewSelection(
    val path: String,
    val size: Long? = null,
    val previewKind: String? = null,
    val line: Int? = null,
    val openedFromLink: Boolean = false,
)

data class FilePreviewState(
    val content: String? = null,
    val bytes: ByteArray? = null,
    /** A PDF, kept on disk because it can be far larger than an image. Deleted with the preview. */
    val file: File? = null,
    val mediaUrl: String? = null,
    val loading: Boolean = false,
    val error: String? = null,
    val htmlAsEditor: Boolean = false,
    val zoomImage: ByteArray? = null,
)

@Composable
fun rememberFilePreviewState(): FilePreviewStateHolder {
    val scope = rememberCoroutineScope()
    val holder = remember(scope) { FilePreviewStateHolder(scope) }
    DisposableEffect(holder) {
        onDispose { holder.dispose() }
    }
    return holder
}

/** One file's preview state and server fetches, independent of how it is displayed. */
class FilePreviewStateHolder internal constructor(
    private val scope: CoroutineScope,
) {
    private var _selection by mutableStateOf<FilePreviewSelection?>(null)
    val selection: FilePreviewSelection? get() = _selection

    private var _state by mutableStateOf(FilePreviewState())
    val state: FilePreviewState get() = _state

    private var loadJob: Job? = null

    fun select(
        path: String,
        context: FilePreviewContext,
        size: Long? = null,
        previewKind: String? = null,
        line: Int? = null,
        forceEditor: Boolean = false,
        openedFromLink: Boolean = false,
    ) {
        cancelLoad()
        dropFile()
        _selection = FilePreviewSelection(path, size, previewKind, line, openedFromLink)
        val kind = filePreviewKind(path.substringAfterLast('/'), previewKind)
        _state = FilePreviewState(htmlAsEditor = forceEditor)
        // Browser-mode HTML is drawn by a WebView, so there is nothing to fetch here.
        if (kind == FilePreviewKind.HTML && !forceEditor) return
        startLoad(kind, path, context)
    }

    fun loadTextContent(
        path: String,
        context: FilePreviewContext,
    ) {
        cancelLoad()
        startLoad(FilePreviewKind.TEXT, path, context)
    }

    fun setHtmlAsEditor(value: Boolean) {
        _state = _state.copy(htmlAsEditor = value)
    }

    fun setZoomImage(bytes: ByteArray?) {
        _state = _state.copy(zoomImage = bytes)
    }

    fun clearSelection() {
        cancelLoad()
        dropFile()
        _selection = null
        _state = FilePreviewState()
    }

    fun dispose() {
        cancelLoad()
        dropFile()
    }

    /** An open renderer keeps reading a deleted file, so this never cuts a preview short. */
    private fun dropFile() {
        _state.file?.delete()
    }

    fun cancelLoad() {
        loadJob?.cancel()
        loadJob = null
    }

    private fun startLoad(
        kind: FilePreviewKind,
        path: String,
        context: FilePreviewContext,
    ) {
        loadJob =
            scope.launch {
                _state = _state.copy(loading = true, error = null)
                try {
                    when (kind) {
                        FilePreviewKind.PDF -> {
                            val dir = File(AppContainer.appContext.cacheDir, "file_previews")
                            val target = File(dir, "preview-${System.nanoTime()}.pdf")
                            try {
                                withContext(Dispatchers.IO) {
                                    dir.mkdirs()
                                    AppContainer.fsRepository.downloadFile(context.serverId ?: error(NO_SERVER), path, target)
                                }
                            } catch (e: Exception) {
                                target.delete()
                                throw e
                            }
                            if (_selection?.path == path) _state = _state.copy(file = target) else target.delete()
                        }

                        FilePreviewKind.IMAGE -> {
                            val bytes =
                                withContext(Dispatchers.IO) {
                                    AppContainer.fsRepository.readFileRaw(context.serverId ?: error(NO_SERVER), path)
                                }
                            if (_selection?.path == path) _state = _state.copy(bytes = bytes)
                        }

                        FilePreviewKind.VIDEO, FilePreviewKind.AUDIO -> {
                            val url =
                                withContext(Dispatchers.IO) {
                                    (context.api ?: error(NO_SERVER)).fsMediaUrl(path)
                                }
                            if (_selection?.path == path) _state = _state.copy(mediaUrl = url)
                        }

                        else -> {
                            val file =
                                withContext(Dispatchers.IO) {
                                    AppContainer.fsRepository.readFile(context.serverId ?: error(NO_SERVER), path)
                                }
                            if (_selection?.path == path) _state = _state.copy(content = file.content)
                        }
                    }
                } catch (e: CancellationException) {
                    throw e
                } catch (e: Exception) {
                    if (_selection?.path == path) _state = _state.copy(error = e.message ?: "Failed to load file.")
                } finally {
                    if (isActive && _selection?.path == path) _state = _state.copy(loading = false)
                }
            }
    }
}
