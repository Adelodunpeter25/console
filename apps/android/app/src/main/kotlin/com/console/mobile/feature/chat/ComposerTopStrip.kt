package com.console.mobile.feature.chat

import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.console.mobile.AppContainer
import com.console.mobile.core.chat.projectForSession
import com.console.mobile.data.model.UpdateSessionDto
import com.console.mobile.data.model.toList
import com.console.mobile.ui.components.common.new.BoxIconVector
import com.console.mobile.ui.components.common.new.ServerIconVector
import com.console.mobile.ui.components.confirmAlert
import com.console.mobile.ui.components.picker.AddProjectSheet
import com.console.mobile.ui.components.picker.BranchPickerSheet
import com.console.mobile.ui.components.picker.PickerChip
import com.console.mobile.ui.components.picker.ProjectPickerSheet
import com.console.mobile.ui.components.picker.ServerPickerSheet
import console.v1.GitBranchInfo
import io.github.lyxnx.compose.ui.tablericons.TablerIcons
import io.github.lyxnx.compose.ui.tablericons.outline.Folder
import io.github.lyxnx.compose.ui.tablericons.outline.GitBranch
import io.github.lyxnx.compose.ui.tablericons.outline.Lock
import kotlinx.coroutines.flow.drop
import kotlinx.coroutines.launch

/**
 * Project → branch bubbles above the input. Branch is scoped to the project, so
 * it reloads when the project changes and disappears for a folder with no git
 * repo rather than showing a control that can't do anything.
 */
@Composable
fun ComposerTopStrip(
    sessionId: String,
    running: Boolean,
    projectLocked: Boolean,
    onAddProject: (serverId: String?, fromScratch: Boolean) -> Unit,
    onConnectGithub: () -> Unit = {},
) {
    val projectState by AppContainer.projectStateHolder.state.collectAsStateWithLifecycle()
    val sessionViews by AppContainer.sessionStateHolder.views.collectAsStateWithLifecycle()
    val view = sessionViews[sessionId]
    val cwd = view?.sessionCwd
    val projects = projectState.projectsForChat(sessionId, AppContainer.chatServerRouter.serverOrDefault(sessionId))
    var projectSheet by remember { mutableStateOf(false) }
    var addSheet by remember { mutableStateOf(false) }
    var branchSheet by remember { mutableStateOf(false) }
    var baseSheet by remember { mutableStateOf(false) }
    var serverSheet by remember { mutableStateOf(false) }
    HoldComposerOpen(projectSheet || branchSheet || baseSheet || serverSheet)
    val environments by AppContainer.environmentsStateHolder.state.collectAsStateWithLifecycle()
    val isNewChat =
        com.console.mobile.core.chat
            .isNewChatId(sessionId)
    val chatServerId = AppContainer.chatServerRouter.serverOrDefault(sessionId)
    val chatServer = environments.environments.firstOrNull { it.id == chatServerId }

    val selectedProject = projectForSession(projects, view?.projectId, cwd)

    // null = not fetched yet, empty list with isRepo=false = not a git repo.
    var branches by remember(cwd) { mutableStateOf<List<GitBranchInfo>?>(null) }
    var isRepo by remember(cwd) { mutableStateOf<Boolean?>(null) }
    var loadingBranches by remember(cwd) { mutableStateOf(false) }
    // Reloads after a checkout too, so the chip shows the branch actually checked out.
    var reloadTick by remember(cwd) { mutableStateOf(0) }
    // The branch being switched to (sheet stays open, showing progress) and the
    // reason a switch was refused. Both live here so they survive recomposition.
    var switchingTo by remember(cwd) { mutableStateOf<String?>(null) }
    var switchError by remember(cwd) { mutableStateOf<String?>(null) }
    LaunchedEffect(cwd, reloadTick) {
        if (cwd.isNullOrEmpty()) {
            isRepo = false
            branches = null
            return@LaunchedEffect
        }
        loadingBranches = true
        try {
            val res = AppContainer.gitRepository.listBranches(cwd, sessionId, chatServerId)
            isRepo = res?.is_git_repository == true
            branches = res?.branches
        } catch (_: Exception) {
            // Leave the previous value; the chip just stays as it was.
        } finally {
            loadingBranches = false
        }
    }

    // The server sends a snapshot on subscribe, which the load above already covers.
    LaunchedEffect(cwd) {
        if (cwd.isNullOrEmpty()) return@LaunchedEffect
        AppContainer.gitRepository
            .watchStatus(cwd, sessionId, chatServerId)
            .drop(1)
            .collect { reloadTick++ }
    }

    val worktreeBranch = view?.worktreeBranch
    val currentBranch = worktreeBranch ?: branches?.firstOrNull { it.current }?.name
    val hasMessages = projectLocked
    val worktreePending = view?.worktreePending == true
    val boxPending = view?.boxPending == true

    LazyRow(modifier = Modifier.fillMaxWidth().padding(bottom = 6.dp)) {
        // The server comes first: the project list below is that server's. It is only
        // on a new chat. Once a chat is sent its server is fixed, so it is not a control.
        if (isNewChat && environments.environments.size > 1 && chatServer != null) {
            item {
                PickerChip(
                    icon = ServerIconVector,
                    label = chatServer.name,
                    modifier = Modifier.padding(end = 8.dp),
                ) { serverSheet = true }
            }
        }
        item {
            PickerChip(
                icon = if (projectLocked) TablerIcons.Outline.Lock else TablerIcons.Outline.Folder,
                label = selectedProject?.name ?: if (cwd.isNullOrEmpty() && view?.projectCleared != true) "Select Folder" else "No project",
                modifier = Modifier.padding(end = 8.dp),
            ) {
                if (!projectLocked) {
                    if (projects.isEmpty()) AppContainer.projectRepository.loadProjects()
                    projectSheet = true
                }
            }
        }
        if (isNewChat && selectedProject != null && !projectLocked) {
            item {
                PickerChip(
                    icon = BoxIconVector,
                    label = if (boxPending) "✓ Box on" else "Own box",
                    modifier = Modifier.padding(end = 8.dp),
                ) {
                    AppContainer.sessionRepository.setNewChatBox(sessionId, !boxPending)
                }
            }
        }
        if (isRepo == true && currentBranch != null && !boxPending) {
            item {
                PickerChip(icon = TablerIcons.Outline.GitBranch, label = currentBranch, modifier = Modifier.padding(end = 8.dp)) {
                    reloadTick++
                    branchSheet = true
                }
            }
            if (worktreePending) {
                item {
                    PickerChip(
                        icon = TablerIcons.Outline.GitBranch,
                        label = "From ${view?.worktreeBase ?: "default branch"}",
                    ) {
                        reloadTick++
                        baseSheet = true
                    }
                }
            }
        }
    }

    if (serverSheet) {
        ServerPickerSheet(
            servers = environments.environments,
            selectedId = chatServerId,
            onDismiss = { serverSheet = false },
            onSelect = { env ->
                serverSheet = false
                if (env.id != chatServerId) {
                    // The old server's branches and project are not this server's.
                    branches = null
                    isRepo = null
                    AppContainer.sessionRepository.setNewChatServer(sessionId, env.id)
                    AppContainer.projectRepository.loadProjects()
                }
            },
        )
    }
    if (projectSheet) {
        ProjectPickerSheet(
            serverId = AppContainer.chatServerRouter.serverOrDefault(sessionId),
            projects = projects,
            selectedId = selectedProject?.id,
            locked = projectLocked,
            onDismiss = { projectSheet = false },
            onSelect = { proj ->
                projectSheet = false
                // The branch belongs to the old project; drop it so the chip
                // can't show a stale name while the new project's loads.
                branches = null
                isRepo = null
                savePick(sessionId, UpdateSessionDto(cwd = proj.path, projectId = proj.id))
            },
            onSelectNone = {
                projectSheet = false
                branches = null
                isRepo = null
                savePick(sessionId, UpdateSessionDto(clearProject = true))
            },
            onAddProject = {
                projectSheet = false
                addSheet = true
            },
            onConnectGithub = {
                projectSheet = false
                onConnectGithub()
            },
        )
    }
    if (addSheet) {
        AddProjectSheet(
            onDismiss = { addSheet = false },
            onNewProject = {
                addSheet = false
                onAddProject(chatServerId, true)
            },
            onOpenFolder = {
                addSheet = false
                onAddProject(chatServerId, false)
            },
        )
    }
    if (baseSheet) {
        BranchPickerSheet(
            branches = branches,
            loading = loadingBranches,
            locked = false,
            lockedReason = null,
            canStartWorktree = false,
            worktreeBranch = null,
            title = "Start from",
            selectedName = view?.worktreeBase ?: "",
            onUseDefault = {
                baseSheet = false
                AppContainer.sessionRepository.setNewChatWorktreeBase(sessionId, null)
            },
            onDismiss = { baseSheet = false },
            onSelect = { name ->
                baseSheet = false
                AppContainer.sessionRepository.setNewChatWorktreeBase(sessionId, name)
            },
            onNewWorktree = {},
        )
    }
    if (branchSheet && cwd != null) {
        // A worktree chat is pinned to its own branch, and a run in flight would
        // only pick a change up on the next turn — neither can be switched here.
        // Starting a worktree is further limited to a chat with no messages yet.
        val reason =
            when {
                running -> "Locked while a run is active — a change would only apply to the next message."
                worktreeBranch != null && !worktreePending -> "This chat works in its own worktree branch."
                else -> null
            }
        BranchPickerSheet(
            branches = branches,
            loading = loadingBranches,
            locked = reason != null,
            lockedReason = reason,
            canStartWorktree = !hasMessages && !boxPending,
            worktreeBranch = if (worktreePending) null else worktreeBranch,
            selectedName = if (worktreePending) "" else null,
            switchingTo = switchingTo,
            error = switchError,
            onDismiss = {
                branchSheet = false
                switchError = null
            },
            onSelect = { name ->
                if (worktreePending) {
                    // Picking a branch leaves the "new worktree" plan: work in the project folder.
                    AppContainer.sessionRepository.clearNewChatWorktree(sessionId)
                    if (branches?.firstOrNull { it.current }?.name == name) {
                        branchSheet = false
                        return@BranchPickerSheet
                    }
                }
                if (switchingTo == null && name != currentBranch) {
                    switchError = null
                    switchingTo = name
                    AppContainer.actionScope.launch {
                        try {
                            AppContainer.gitRepository.checkoutBranch(cwd, name, sessionId, chatServerId)
                            // Reflect the switch immediately; the reload below confirms it.
                            branches = branches?.map { it.copy(current = it.name == name) }
                            reloadTick++
                            branchSheet = false
                        } catch (e: Exception) {
                            // Keep the sheet open: git refuses a switch with conflicting
                            // local changes, or to a branch checked out in another worktree,
                            // and the user needs to see why instead of a silent close.
                            switchError = e.message?.takeIf { it.isNotBlank() } ?: "Couldn't switch branch."
                        } finally {
                            switchingTo = null
                        }
                    }
                }
            },
            onNewWorktree = {
                branchSheet = false
                if (com.console.mobile.core.chat
                        .isNewChatId(sessionId)
                ) {
                    AppContainer.sessionRepository.requestNewChatWorktree(sessionId)
                } else {
                    AppContainer.actionScope.launch {
                        try {
                            val header = AppContainer.sessionRepository.attachWorktree(sessionId)
                            // The Home list reads its own copy of the header; without this it
                            // keeps showing the project's branch until the list reloads.
                            AppContainer.projectStateHolder.patchSession(sessionId, header.toList())
                        } catch (e: Exception) {
                            confirmAlert("Couldn't create the worktree", e.message ?: "Try again.")
                        }
                    }
                }
            },
        )
    }
}
