package com.console.mobile.feature.changes

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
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
import com.console.mobile.ui.theme.NewTheme
import dev.chrisbanes.haze.hazeSource
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/**
 * Session file changes for the active chat: folder-grouped file list where
 * tapping a file opens its full unified diff right under the row. Backed by
 * GET /api/sessions/:id/changes (+ diff).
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
    val serverProjects = projectState.projectsForChat(sessionId, com.console.mobile.data.repo.newChatServerId(AppContainer.environmentsStateHolder.state.value))
    val project = projectForSession(serverProjects, sessionId?.let { sessionViews[it]?.projectId }, sessionCwd)
        ?: serverProjects.firstOrNull { it.id == appState.selectedProjectId } ?: serverProjects.firstOrNull()
    val repoPath = sessionCwd ?: project?.path

    val files = sessionId?.let { sessionChanges[it].orEmpty() }.orEmpty()
    var loading by remember(sessionId) { mutableStateOf(true) }
    var error by remember(sessionId) { mutableStateOf<String?>(null) }
    // Every file starts closed; this holds the paths the user has opened.
    var expanded by remember(sessionId) { mutableStateOf(setOf<String>()) }
    val diffCache = remember(sessionId) { mutableMapOf<String, String>() }
    val listScroll = rememberScrollState()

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

    LaunchedEffect(sessionId) {
        if (sessionId != null) refresh() else loading = false
    }

    val totals = changeSummary(files)
    val rows = buildRows(files, repoPath)

    ProvideHazeState { hazeState ->
    Box(modifier = Modifier.fillMaxSize().background(NewTheme.Background)) {
        Box(modifier = Modifier.fillMaxSize().hazeSource(state = hazeState)) {
        when {
            sessionId == null -> EmptyView(title = "No active session", description = "Open a chat to see its file changes.", icon = TablerIcons.Outline.GitBranch, modifier = Modifier.fillMaxSize().padding(top = PageHeaderHeight))
            loading -> Column(modifier = Modifier.fillMaxSize().padding(horizontal = 16.dp).padding(top = PageHeaderHeight)) { SectionSkeleton(rows = 4) }
            error != null -> EmptyView(title = "Couldn't load changes", description = error ?: "Failed to load session changes.", icon = TablerIcons.Outline.AlertTriangle, iconTint = NewTheme.Danger, modifier = Modifier.fillMaxSize().padding(top = PageHeaderHeight))
            rows.isEmpty() -> EmptyView(title = "No file changes yet", description = "Files this session touches will show up here.", icon = TablerIcons.Outline.GitBranch, modifier = Modifier.fillMaxSize().padding(top = PageHeaderHeight))
            else -> Column(
                modifier = Modifier
                    .fillMaxSize()
                    .verticalScroll(listScroll)
                    .padding(horizontal = 16.dp)
                    .padding(top = PageHeaderHeight + 12.dp, bottom = 24.dp),
                verticalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                ChangesSummary(files = totals.files, additions = totals.additions, deletions = totals.deletions)
                // Flat list: one line per file, spaced apart, no card or rounding.
                rows.forEach { row ->
                    val isOpen = expanded.contains(row.path)
                    Column(modifier = Modifier.fillMaxWidth()) {
                        FileChangeRow(
                            row = row,
                            open = isOpen,
                            onToggle = { expanded = if (isOpen) expanded - row.path else expanded + row.path },
                        )
                        if (isOpen) {
                            val inline = files.firstOrNull { it.path == row.path && it.turn_index == row.turnIndex }?.diff_text
                            FileDiffBody(sessionId = sessionId, row = row, inlineDiff = inline, cache = diffCache)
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
            actions = { HeaderIconButton(TablerIcons.Outline.Refresh, "Refresh", onClick = ::refresh) },
            modifier = Modifier.align(Alignment.TopCenter),
        )
    }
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
 * The open file's diff, laid out in line under its row: the first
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
