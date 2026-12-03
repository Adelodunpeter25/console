package com.console.mobile.feature.changes

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import io.github.lyxnx.compose.ui.tablericons.TablerIcons
import io.github.lyxnx.compose.ui.tablericons.outline.AlertTriangle
import io.github.lyxnx.compose.ui.tablericons.outline.ChevronDown
import io.github.lyxnx.compose.ui.tablericons.outline.ChevronRight
import io.github.lyxnx.compose.ui.tablericons.outline.GitBranch
import io.github.lyxnx.compose.ui.tablericons.outline.GitCommit
import io.github.lyxnx.compose.ui.tablericons.outline.Refresh
import com.console.mobile.AppContainer
import com.console.mobile.SharedNative
import com.console.mobile.core.chat.projectForSession
import com.console.mobile.core.util.ChangesRow
import com.console.mobile.core.util.buildRows
import com.console.mobile.core.util.changeSummary
import com.console.mobile.core.util.gitBadgeColor
import com.console.mobile.core.util.parentLabel
import com.console.mobile.core.util.statusLetter
import com.console.mobile.data.local.DiffSource
import com.console.mobile.feature.chat.DIFF_PREVIEW_LINES
import com.console.mobile.feature.chat.DiffSummaryBadge
import com.console.mobile.feature.chat.DiffView
import com.console.mobile.ui.components.FileIcon
import com.console.mobile.ui.components.common.new.Banner
import com.console.mobile.ui.components.common.new.EmptyView
import com.console.mobile.ui.components.common.new.HeaderIconButton
import com.console.mobile.ui.components.common.new.Note
import com.console.mobile.ui.components.common.new.PageHeader
import com.console.mobile.ui.components.common.new.PageHeaderHeight
import com.console.mobile.ui.components.common.new.SectionSkeleton
import com.console.mobile.ui.components.common.new.ProvideHazeState
import com.console.mobile.ui.theme.ConsoleMonoFamily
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

    // Commit rows carry git's absolute paths; the shared row model wants them
    // repo-relative for the folder hint.
    var commitRows by remember(selectedSha) { mutableStateOf<List<ChangesRow>>(emptyList()) }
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
                val rows = withContext(Dispatchers.IO) {
                    if (selectedSha == null) {
                        AppContainer.gitRepository.getStatus(repo)?.files.orEmpty()
                            .map { GitRow(it.path, it.status, it.additions ?: 0, it.deletions ?: 0) }
                    } else {
                        AppContainer.gitRepository.getCommitFiles(repo, selectedSha!!)?.files.orEmpty()
                            .map { GitRow(it.path, it.status, it.additions ?: 0, it.deletions ?: 0) }
                    }
                }
                commitRows = rows.map {
                    val rel = stripRepo(repo, it.path)
                    ChangesRow("file:${it.path}", it.path, baseNameOf(rel), rel, it.status, it.additions, it.deletions)
                }
                gitRows = commitRows
            } catch (e: Exception) {
                error = e.message ?: "Failed to load changes."
            } finally {
                loading = false
            }
        }
    }

    LaunchedEffect(sessionId) {
        if (sessionId != null && source == DiffSource.SESSION) refresh() else if (sessionId == null) loading = false
    }
    LaunchedEffect(sessionId, source, selectedSha, repoPath) {
        if (source == DiffSource.GIT && sessionId != null) reloadGit()
    }
    LaunchedEffect(sessionId, source) {
        if (source == DiffSource.SESSION && sessionId != null) refresh()
    }

    val commits: List<GitCommit> = if (source == DiffSource.GIT && repoPath != null) {
        remember(repoPath) { AppContainer.gitRepository.commits(repoPath) }
            .collectAsStateWithLifecycle(initialValue = null).value?.commits.orEmpty()
    } else {
        emptyList()
    }

    val files = if (source == DiffSource.SESSION) sessionFiles else emptyList()
    val rows = if (source == DiffSource.SESSION) buildRows(files, repoPath) else gitRows
    val totals = changeSummary(files)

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
                title = if (source == DiffSource.GIT && selectedSha != null) "Nothing changed in this commit" else "No file changes yet",
                description = if (source == DiffSource.GIT && selectedSha != null) "Pick another commit, or switch to the working tree." else "Files this session touches will show up here.",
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
                    GitSummaryRow(rows)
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
                                val inline = files.firstOrNull { it.path == row.path && it.turn_index == row.turnIndex }?.diff_text
                                FileDiffBody(sessionId = sessionId, row = row, inlineDiff = inline, cache = diffCache)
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

/** A git file entry, before it is mapped to the shared row model. */
private data class GitRow(val path: String, val status: String, val additions: Int, val deletions: Int)

private fun stripRepo(repoPath: String?, path: String): String =
    if (repoPath != null && path.startsWith("$repoPath/")) path.substring(repoPath.length + 1) else path

private fun baseNameOf(path: String): String = path.substringAfterLast('/')

/** Git / Session segmented control in the header. */
@Composable
private fun SourceToggle(source: DiffSource, onPick: (DiffSource) -> Unit) {
    Row(
        modifier = Modifier
            .clip(RoundedCornerShape(11.dp))
            .background(NewTheme.Field)
            .border(1.dp, NewTheme.CardBorder, RoundedCornerShape(11.dp))
            .padding(2.dp),
        horizontalArrangement = Arrangement.spacedBy(2.dp),
    ) {
        SourceToggleButton("Git", source == DiffSource.GIT) { onPick(DiffSource.GIT) }
        SourceToggleButton("Session", source == DiffSource.SESSION) { onPick(DiffSource.SESSION) }
    }
}

@Composable
private fun SourceToggleButton(label: String, selected: Boolean, onClick: () -> Unit) {
    Text(
        label,
        color = if (selected) NewTheme.TextPrimary else NewTheme.TextMuted,
        fontSize = 12.sp,
        fontWeight = FontWeight.SemiBold,
        modifier = Modifier
            .clip(RoundedCornerShape(9.dp))
            .background(if (selected) NewTheme.Raised else NewTheme.Field)
            .clickable(onClick = onClick)
            .padding(horizontal = 10.dp, vertical = 5.dp),
    )
}

/** The chip above the list: what is currently being compared, and a live dot. */
@Composable
private fun SourceBar(selectedSha: String?, commit: GitCommit?, onOpenPicker: () -> Unit) {
    Row(
        modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Row(
            modifier = Modifier
                .weight(1f, fill = false)
                .clip(RoundedCornerShape(NewTheme.ChipRadius))
                .background(if (selectedSha == null) NewTheme.Field else NewTheme.Accent.copy(alpha = 0.10f))
                .border(
                    1.dp,
                    if (selectedSha == null) NewTheme.CardBorder else NewTheme.Accent.copy(alpha = 0.34f),
                    RoundedCornerShape(NewTheme.ChipRadius),
                )
                .clickable(onClick = onOpenPicker)
                .padding(horizontal = 11.dp, vertical = 8.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Icon(
                if (selectedSha == null) TablerIcons.Outline.GitBranch else TablerIcons.Outline.GitCommit,
                contentDescription = null,
                tint = if (selectedSha == null) NewTheme.TextSecondary else NewTheme.Accent,
                modifier = Modifier.size(15.dp),
            )
            if (selectedSha == null) {
                Text("Working tree", color = NewTheme.TextPrimary, fontSize = 13.sp, fontWeight = FontWeight.SemiBold)
            } else {
                Text(
                    commit?.short_sha ?: selectedSha!!.take(7),
                    color = NewTheme.Accent,
                    fontSize = 12.sp,
                    fontFamily = ConsoleMonoFamily,
                )
                Text(
                    commit?.subject ?: "Commit",
                    color = NewTheme.TextMuted,
                    fontSize = 12.5.sp,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
            Spacer(modifier = Modifier.width(2.dp))
            Icon(TablerIcons.Outline.ChevronDown, contentDescription = "Choose commit", tint = NewTheme.TextMuted, modifier = Modifier.size(16.dp))
        }
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(5.dp)) {
            Box(modifier = Modifier.size(6.dp).clip(RoundedCornerShape(3.dp)).background(NewTheme.Success))
            Text("LIVE", color = NewTheme.TextMuted, fontSize = 10.sp, fontWeight = FontWeight.SemiBold)
        }
    }
}

/** "5 files +64 −11" for a git list. */
@Composable
private fun GitSummaryRow(rows: List<ChangesRow>) {
    val additions = rows.sumOf { it.additions }
    val deletions = rows.sumOf { it.deletions }
    Row(
        modifier = Modifier.fillMaxWidth().padding(start = 10.dp, end = 11.dp, top = 2.dp, bottom = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(
            if (rows.size == 1) "1 file" else "${rows.size} files",
            color = NewTheme.TextSecondary,
            fontSize = 14.sp,
            fontWeight = FontWeight.Medium,
            modifier = Modifier.padding(end = 10.dp),
        )
        DiffSummaryBadge(addedCount = additions, removedCount = deletions)
    }
}

/** "6 files  +218 -16": the first line of the list, so it scrolls away instead of living in the header. */
@Composable
private fun ChangesSummary(files: Int, additions: Int, deletions: Int) {
    Row(
        modifier = Modifier.fillMaxWidth().padding(start = 10.dp, end = 11.dp, top = 2.dp, bottom = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(
            text = if (files == 1) "1 file" else "$files files",
            color = NewTheme.TextSecondary,
            fontSize = 14.sp,
            fontWeight = FontWeight.Medium,
            modifier = Modifier.padding(end = 10.dp),
        )
        DiffSummaryBadge(addedCount = additions, removedCount = deletions)
    }
}

/** One line per file: status, icon, name with a dim parent-folder hint, +/-, chevron. */
@Composable
private fun FileChangeRow(row: ChangesRow, open: Boolean, onToggle: () -> Unit) {
    val hint = parentLabel(row.rel)
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .heightIn(min = 40.dp)
            .clickable(onClick = onToggle)
            .padding(start = 10.dp, end = 11.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(statusLetter(row.status), color = gitBadgeColor(row.status), fontSize = 12.sp, fontWeight = FontWeight.Bold, modifier = Modifier.width(14.dp))
        Box(modifier = Modifier.padding(start = 6.dp)) { FileIcon(filename = row.name, sizeDp = 18) }
        // The name keeps priority; the folder hint gives way first.
        Row(modifier = Modifier.weight(1f).padding(start = 10.dp), verticalAlignment = Alignment.CenterVertically) {
            Text(row.name, color = NewTheme.TextPrimary, fontSize = 14.sp, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(2f, fill = false))
            if (hint.isNotEmpty()) {
                Text(hint, color = NewTheme.TextMuted, fontSize = 11.sp, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f, fill = false).padding(start = 7.dp))
            }
        }
        DiffSummaryBadge(addedCount = row.additions, removedCount = row.deletions)
        Icon(
            if (open) TablerIcons.Outline.ChevronDown else TablerIcons.Outline.ChevronRight,
            contentDescription = if (open) "Collapse" else "Expand",
            tint = NewTheme.TextMuted,
            modifier = Modifier.padding(start = 6.dp).size(16.dp),
        )
    }
}

/**
 * A git file's patch, in line under its row: the working tree's diff, or the
 * selected commit's. Cached per (sha, path) so reopening a file is instant and
 * switching commits cannot serve the wrong patch.
 */
@Composable
private fun GitDiffBody(repoPath: String?, row: ChangesRow, sha: String?, cache: MutableMap<String, String>) {
    val key = "${sha ?: "-"}|${row.path}"
    var text by remember(key) { mutableStateOf(cache[key]) }
    var loading by remember(key) { mutableStateOf(text == null) }
    var error by remember(key) { mutableStateOf<String?>(null) }

    LaunchedEffect(key) {
        if (text != null || repoPath == null) { loading = false; return@LaunchedEffect }
        loading = true
        error = null
        try {
            val d = AppContainer.gitRepository.getDiff(repoPath, row.path, sha)
            cache[key] = d.orEmpty()
            text = d.orEmpty()
        } catch (e: Exception) {
            error = e.message ?: "Failed to load diff."
        } finally {
            loading = false
        }
    }

    Column(modifier = Modifier.fillMaxWidth().background(NewTheme.Black)) {
        val body = text
        when {
            loading -> Text("Loading diff…", color = NewTheme.TextMuted, fontSize = 13.sp, modifier = Modifier.padding(16.dp))
            error != null -> Banner(error ?: "Failed to load diff.")
            body.isNullOrEmpty() -> Note("No diff available for this file.")
            else -> {
                val diff = remember(body) { SharedNative.parseDiff(body) }
                DiffView(
                    diff = diff,
                    filePath = row.path,
                    maxCollapsedLines = DIFF_PREVIEW_LINES,
                    showFileHeader = false,
                )
            }
        }
    }
}

/**
 * The open file's session diff, laid out in line under its row: the first
 * [DIFF_PREVIEW_LINES] lines with a "Show more" for the rest, and no inner
 * vertical scroll, so the screen's own scroll carries you through it.
 * Uses the diff the changes list already carried, else fetches it once.
 */
@Composable
private fun FileDiffBody(sessionId: String, row: ChangesRow, inlineDiff: String?, cache: MutableMap<String, String>) {
    var text by remember(row.path) { mutableStateOf(inlineDiff?.takeIf { it.isNotEmpty() } ?: cache[row.path]) }
    var loading by remember(row.path) { mutableStateOf(text == null) }
    var error by remember(row.path) { mutableStateOf<String?>(null) }

    LaunchedEffect(row.path, sessionId) {
        if (text != null) return@LaunchedEffect
        loading = true
        error = null
        try {
            val d: String? = withContext(Dispatchers.IO) { AppContainer.sessionRepository.loadChangeDiff(sessionId, row.path, row.turnIndex) }
            cache[row.path] = d.orEmpty()
            text = d.orEmpty()
        } catch (e: Exception) {
            error = e.message ?: "Failed to load diff."
        } finally {
            loading = false
        }
    }

    Column(modifier = Modifier.fillMaxWidth().background(NewTheme.Black)) {
        val body = text
        when {
            loading -> Text("Loading diff…", color = NewTheme.TextMuted, fontSize = 13.sp, modifier = Modifier.padding(16.dp))
            error != null -> Banner(error ?: "Failed to load diff.")
            body.isNullOrEmpty() -> Note("No diff available for this file.")
            else -> {
                val diff = remember(body) { SharedNative.parseDiff(body) }
                DiffView(
                    diff = diff,
                    filePath = row.path,
                    maxCollapsedLines = DIFF_PREVIEW_LINES,
                    showFileHeader = false,
                )
            }
        }
    }
}
