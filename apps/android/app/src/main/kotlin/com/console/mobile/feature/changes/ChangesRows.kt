package com.console.mobile.feature.changes

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import io.github.lyxnx.compose.ui.tablericons.TablerIcons
import io.github.lyxnx.compose.ui.tablericons.outline.ChevronDown
import io.github.lyxnx.compose.ui.tablericons.outline.ChevronRight
import com.console.mobile.AppContainer
import com.console.mobile.SharedNative
import com.console.mobile.core.util.ChangesRow
import com.console.mobile.core.util.gitBadgeColor
import com.console.mobile.core.util.parentLabel
import com.console.mobile.core.util.statusLetter
import com.console.mobile.feature.chat.DIFF_PREVIEW_LINES
import com.console.mobile.feature.chat.DiffSummaryBadge
import com.console.mobile.feature.chat.DiffView
import com.console.mobile.ui.components.FileIcon
import com.console.mobile.ui.components.common.new.Banner
import com.console.mobile.ui.components.common.new.Note
import com.console.mobile.ui.components.common.new.SkeletonBlock
import com.console.mobile.ui.theme.NewTheme
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/**
 * The rows of the Changes list and the diff each expands into.
 *
 * Source-agnostic on purpose: a git commit, the git working tree, and the
 * recorded session diff all arrive here as [ChangesRow], so the row layout and
 * the diff viewer are shared rather than duplicated per source.
 */

/**
 * Placeholders shaped like the rows that replace them.
 *
 * The generic SectionSkeleton is a card of avatar-plus-two-lines, which looks
 * nothing like this list — a status letter, a file icon, one line of text and a
 * count. Waiting on a card and then getting a dense flat list is the jump this
 * avoids: same row height, same left-to-right rhythm, no card.
 */
@Composable
internal fun ChangesRowsSkeleton(rows: Int = 6) {
    Column(
        modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        // The summary line, at the width "6 files +218 -16" actually takes.
        Row(
            modifier = Modifier.fillMaxWidth().padding(start = 10.dp, end = 11.dp, top = 2.dp, bottom = 4.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            SkeletonBlock(width = 58.dp, height = 14.dp, radius = 4.dp)
            SkeletonBlock(width = 36.dp, height = 12.dp, radius = 4.dp, modifier = Modifier.padding(start = 10.dp))
        }
        repeat(rows) {
            Row(
                modifier = Modifier.fillMaxWidth().heightIn(min = 40.dp).padding(start = 10.dp, end = 11.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                SkeletonBlock(width = 10.dp, height = 11.dp, radius = 3.dp)
                SkeletonBlock(width = 18.dp, height = 18.dp, radius = 4.dp, modifier = Modifier.padding(start = 10.dp))
                SkeletonBlock(
                    modifier = Modifier.weight(1f).padding(start = 10.dp),
                    width = null,
                    height = 13.dp,
                    radius = 4.dp,
                )
                SkeletonBlock(width = 30.dp, height = 11.dp, radius = 4.dp)
            }
        }
    }
}

/** "5 files  +64 -11", the first line of the list, so it scrolls away rather than living in the header. */
@Composable
internal fun ChangesSummary(files: Int, additions: Int, deletions: Int) {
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
internal fun FileChangeRow(row: ChangesRow, open: Boolean, onToggle: () -> Unit) {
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
internal fun GitDiffBody(
    repoPath: String?,
    row: ChangesRow,
    sha: String?,
    cache: MutableMap<String, String>,
) {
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

    DiffBodyShell(loading = loading, error = error, body = text, path = row.path)
}

/**
 * The loading/error/empty/patch frame both diff bodies share. The two sources
 * differ only in where the text comes from, so they must not drift apart in how
 * they render it.
 */
@Composable
private fun DiffBodyShell(loading: Boolean, error: String?, body: String?, path: String) {
    Column(modifier = Modifier.fillMaxWidth().background(NewTheme.Black)) {
        when {
            loading -> Text("Loading diff…", color = NewTheme.TextMuted, fontSize = 13.sp, modifier = Modifier.padding(16.dp))
            error != null -> Banner(error)
            body.isNullOrEmpty() -> Note("No diff available for this file.")
            else -> {
                val diff = remember(body) { SharedNative.parseDiff(body) }
                DiffView(
                    diff = diff,
                    filePath = path,
                    maxCollapsedLines = DIFF_PREVIEW_LINES,
                    showFileHeader = false,
                )
            }
        }
    }
}
