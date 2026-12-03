package com.console.mobile.feature.changes

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import io.github.lyxnx.compose.ui.tablericons.TablerIcons
import io.github.lyxnx.compose.ui.tablericons.outline.AlertTriangle
import io.github.lyxnx.compose.ui.tablericons.outline.GitBranch
import io.github.lyxnx.compose.ui.tablericons.outline.Refresh
import com.console.mobile.AppContainer
import com.console.mobile.core.chat.projectForSession
import com.console.mobile.core.util.ChangesRow
import com.console.mobile.core.util.buildRows
import com.console.mobile.core.util.changeSummary
import com.console.mobile.core.util.gitChangeRows
import com.console.mobile.data.local.DiffSource
import com.console.mobile.ui.components.common.new.EmptyView
import com.console.mobile.ui.components.common.new.HeaderIconButton
import com.console.mobile.ui.components.common.new.PageHeader
import com.console.mobile.ui.components.common.new.PageHeaderHeight
import com.console.mobile.ui.components.common.new.ProvideHazeState
import com.console.mobile.ui.components.common.new.SectionSkeleton
import com.console.mobile.ui.theme.NewTheme
import console.v1.GitCommit
import dev.chrisbanes.haze.hazeSource
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/**
 * The Changes screen: every file the current source has changed, where tapping
 * a file opens its full unified diff right under the row.
 *
 * Two sources, chosen in the header:
 *  - Git — the working tree, or one commit picked from history. This is the
 *    default: with code-mode active the agent writes through the JavaScript
 *    REPL, so the session diff recorded by the run service goes stale.
 *  - Session — the legacy recorded per-turn diff, still right for older chats.
 *
 * The commit picker is a sheet, and history arrives over SSE, so neither
 * source ever needs a manual refresh.
 */
@Composable
fun ChangesScreen(onBack: () -> Unit) {
    val scope = rememberCoroutineScope()
    val appState by AppContainer.appStateHolder.state.collectAsStateWithLifecycle()
    val projectState by AppContainer.projectStateHolder.state.collectAsStateWithLifecycle()
    val sessionViews by AppContainer.sessionStateHolder.views.collectAsStateWithLifecycle()
    val sessionChanges by AppContainer.sessionStateHolder.sessionChanges.collectAsStateWithLifecycle()

    val sessionId = appState.selectedSessionId
    val sessionCwd = sessionId?.let { sessionViews[it]?.sessionCwd }
    val project = projectForSession(projectState.projects, sessionId?.let { sessionViews[it]?.projectId }, sessionCwd)
        ?: projectState.projects.firstOrNull { it.id == appState.selectedProjectId } ?: projectState.projects.firstOrNull()
    val repoPath = sessionCwd ?: project?.path

    var source by remember { mutableStateOf(AppContainer.preferencesStore.diffSource) }
    // null means the working tree. Reset per session: a commit SHA from
    // another checkout would be meaningless here.
    var selectedSha by remember(sessionId) { mutableStateOf<String?>(null) }
    var pickerOpen by remember { mutableStateOf(false) }

    val sessionFiles = sessionId?.let { sessionChanges[it].orEmpty() }.orEmpty()
    var loading by remember(sessionId, source, selectedSha) { mutableStateOf(true) }
    var error by remember(sessionId, source, selectedSha) { mutableStateOf<String?>(null) }
    // Every file starts closed; this holds the paths the user has opened.
    var expanded by remember(sessionId, selectedSha) { mutableStateOf(setOf<String>()) }
    val diffCache = remember(sessionId, selectedSha) { mutableMapOf<String, String>() }
    val listScroll = rememberScrollState()
    var gitRows by remember(selectedSha) { mutableStateOf<List<ChangesRow>>(emptyList()) }

    fun refresh() {
        val sid = sessionId ?: return
        loading = true
        error = null
        scope.launch {
            try {
                withContext(Dispatchers.IO) { AppContainer.sessionRepository.loadSessionChanges(sid) }
            } catch (e: Exception) {
                error = e.message ?: "Failed to load changes."
            } finally {
                loading = false
            }
        }
    }

    fun reloadGit() {
        val repo = repoPath ?: run { loading = false; return }
        loading = true
        error = null
        scope.launch {
            try {
                val sha = selectedSha
                val files = withContext(Dispatchers.IO) {
                    if (sha == null) {
                        AppContainer.gitRepository.getStatus(repo)?.files.orEmpty()
                    } else {
                        AppContainer.gitRepository.getCommitFiles(repo, sha)?.files.orEmpty()
                    }
                }
                gitRows = gitChangeRows(files, repo)
            } catch (e: Exception) {
                error = e.message ?: "Failed to load changes."
            } finally {
                loading = false
            }
        }
    }

    LaunchedEffect(sessionId, source, selectedSha, repoPath) {
        when {
            sessionId == null -> loading = false
            source == DiffSource.SESSION -> refresh()
            else -> reloadGit()
        }
    }

    val commits: List<GitCommit> = if (source == DiffSource.GIT && repoPath != null) {
        remember(repoPath) { AppContainer.gitRepository.commits(repoPath) }
            .collectAsStateWithLifecycle(initialValue = null).value?.commits.orEmpty()
    } else {
        emptyList()
    }

    val rows = if (source == DiffSource.SESSION) buildRows(sessionFiles, repoPath) else gitRows
    val totals = changeSummary(sessionFiles)
    val viewingCommit = source == DiffSource.GIT && selectedSha != null

    ProvideHazeState { hazeState ->
    Box(modifier = Modifier.fillMaxSize().background(NewTheme.Background)) {
        Box(modifier = Modifier.fillMaxSize().hazeSource(state = hazeState)) {
        Column(modifier = Modifier.fillMaxSize()) {
        Spacer(modifier = Modifier.height(PageHeaderHeight))
        if (source == DiffSource.GIT && sessionId != null) {
            SourceBar(
                selectedSha = selectedSha,
                commit = commits.firstOrNull { it.sha == selectedSha || it.short_sha == selectedSha },
                onOpenPicker = { pickerOpen = true },
            )
        }
        when {
            sessionId == null -> EmptyView(title = "No active session", description = "Open a chat to see its file changes.", icon = TablerIcons.Outline.GitBranch, modifier = Modifier.fillMaxSize())
            loading -> Column(modifier = Modifier.fillMaxSize().padding(horizontal = 16.dp)) { SectionSkeleton(rows = 4) }
            error != null -> EmptyView(title = "Couldn't load changes", description = error ?: "Failed to load changes.", icon = TablerIcons.Outline.AlertTriangle, iconTint = NewTheme.Danger, modifier = Modifier.fillMaxSize())
            rows.isEmpty() -> EmptyView(
                title = if (viewingCommit) "Nothing changed in this commit" else "No file changes yet",
                description = if (viewingCommit) "Pick another commit, or switch to the working tree." else "Files this session touches will show up here.",
                icon = TablerIcons.Outline.GitBranch,
                modifier = Modifier.fillMaxSize(),
            )
            else -> Column(
                modifier = Modifier
                    .fillMaxSize()
                    .verticalScroll(listScroll)
                    .padding(horizontal = 16.dp)
                    .padding(top = 12.dp, bottom = 24.dp),
                verticalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                if (source == DiffSource.SESSION) {
                    ChangesSummary(files = totals.files, additions = totals.additions, deletions = totals.deletions)
                } else {
                    ChangesSummary(
                        files = rows.size,
                        additions = rows.sumOf { it.additions },
                        deletions = rows.sumOf { it.deletions },
                    )
                }
                rows.forEach { row ->
                    val isOpen = expanded.contains(row.path)
                    Column(modifier = Modifier.fillMaxWidth()) {
                        FileChangeRow(
                            row = row,
                            open = isOpen,
                            onToggle = { expanded = if (isOpen) expanded - row.path else expanded + row.path },
                        )
                        if (isOpen) {
                            if (source == DiffSource.SESSION) {
                                val inline = sessionFiles
                                    .firstOrNull { it.path == row.path && it.turn_index == row.turnIndex }
                                    ?.diff_text
                                SessionDiffBody(sessionId = sessionId, row = row, inlineDiff = inline, cache = diffCache)
                            } else {
                                GitDiffBody(repoPath = repoPath, row = row, sha = selectedSha, cache = diffCache)
                            }
                        }
                    }
                }
            }
        }
        }
        }
        PageHeader(
            title = "Changes",
            blurred = true,
            onBack = onBack,
            actions = {
                SourceToggle(source = source, onPick = { next ->
                    source = next
                    AppContainer.preferencesStore.diffSource = next
                    selectedSha = null
                })
                if (source == DiffSource.SESSION) {
                    HeaderIconButton(TablerIcons.Outline.Refresh, "Refresh", onClick = ::refresh)
                }
            },
            modifier = Modifier.align(Alignment.TopCenter),
        )
    }
    }

    if (pickerOpen) {
        CommitPickerSheet(
            commits = commits,
            selectedSha = selectedSha,
            loading = loading && commits.isEmpty(),
            onPick = { sha ->
                selectedSha = sha
                pickerOpen = false
            },
            onDismiss = { pickerOpen = false },
        )
    }
}
