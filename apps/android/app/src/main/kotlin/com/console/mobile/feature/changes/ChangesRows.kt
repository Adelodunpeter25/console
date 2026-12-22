package com.console.mobile.feature.changes

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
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
import com.console.mobile.ui.components.common.new.InlineEmptyState
import com.console.mobile.ui.components.common.new.SkeletonBlock
import com.console.mobile.ui.theme.NewTheme
import io.github.lyxnx.compose.ui.tablericons.TablerIcons
import io.github.lyxnx.compose.ui.tablericons.outline.ChevronDown
import io.github.lyxnx.compose.ui.tablericons.outline.ChevronRight
import io.github.lyxnx.compose.ui.tablericons.outline.FileDiff

/*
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

/** Width reserved for a row's `+N -N`, empty on untracked rows. */
private val CountColumnWidth = 56.dp

/** One line per file: status, icon, name with a dim parent-folder hint, +/-, chevron. */
@Composable
internal fun FileChangeRow(
    row: ChangesRow,
    open: Boolean,
    onToggle: () -> Unit,
) {
    val hint = parentLabel(row.rel)
    Row(
        modifier =
            Modifier
                .fillMaxWidth()
                .heightIn(min = 40.dp)
                .clickable(onClick = onToggle)
                .padding(start = 10.dp, end = 11.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(
            statusLetter(row.status),
            color = gitBadgeColor(row.status),
            fontSize = 12.sp,
            fontWeight = FontWeight.Bold,
            modifier = Modifier.width(14.dp),
        )
        Box(modifier = Modifier.padding(start = 6.dp)) { FileIcon(filename = row.name, iconKey = row.iconKey, sizeDp = 18) }
        // The name keeps priority; the folder hint gives way first.
        Row(modifier = Modifier.weight(1f).padding(start = 10.dp), verticalAlignment = Alignment.CenterVertically) {
            Text(
                row.name,
                color = NewTheme.TextPrimary,
                fontSize = 14.sp,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.weight(2f, fill = false),
            )
            if (hint.isNotEmpty()) {
                Text(
                    hint,
                    color = NewTheme.TextMuted,
                    fontSize = 11.sp,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f, fill = false).padding(start = 7.dp),
                )
            }
        }
        // A rename carries no churn, so it has no numbers to draw; the space is
        // still taken so the chevron stays in one column down the list.
        if (row.additions == 0 && row.deletions == 0) {
            Spacer(modifier = Modifier.width(CountColumnWidth))
        } else {
            // showZeroes: a pure rename reports no counts, and a bare row of no
            // numbers reads as "not loaded" rather than "unchanged".
            Box(modifier = Modifier.widthIn(min = CountColumnWidth), contentAlignment = Alignment.CenterEnd) {
                DiffSummaryBadge(addedCount = row.additions, removedCount = row.deletions, showZeroes = true)
            }
        }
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
    sessionId: String?,
    serverId: String?,
    row: ChangesRow,
    sha: String?,
    cache: MutableMap<String, console.v1.ParsedDiff?>,
    version: Int,
) {
    // The list version is part of the key so a refreshed file list re-runs the
    // fetch for a row that is still open. Without it the patch on screen was
    // the one fetched before the update, and only leaving the screen cleared it.
    val key = "${sha ?: "-"}|${row.path}|$version"
    var parsed by remember(key) { mutableStateOf(cache[key]) }
    // Still in flight, tracked apart from the patch so a fetch that comes back
    // with no patch is not mistaken for one that never finished. Presence of
    // the key, not a non-null value, marks a fetch as done: a binary or
    // renamed file legitimately has no patch to cache.
    var loading by remember(key) { mutableStateOf(key !in cache) }
    var error by remember(key) { mutableStateOf<String?>(null) }

    LaunchedEffect(key) {
        if (key in cache || repoPath == null) {
            loading = false
            return@LaunchedEffect
        }
        loading = true
        error = null
        val d = AppContainer.gitRepository.getDiff(repoPath, row.path, sha, sessionId, serverId)
        // A failed fetch (no response) stays uncached so reopening the row
        // retries instead of settling on the empty state. A successful fetch
        // caches its patch — null when git reported none — so collapsing and
        // reopening the row restores it instead of losing it.
        if (d != null) {
            cache[key] = d.parsed_diff
        }
        parsed = d?.parsed_diff
        loading = false
    }

    DiffBodyShell(loading = loading, error = error, parsed = parsed, path = row.path)
}

/** The loading/error/empty/patch frame the diff body renders through. */
@Composable
private fun DiffBodyShell(
    loading: Boolean,
    error: String?,
    path: String,
    parsed: console.v1.ParsedDiff? = null,
) {
    Column(modifier = Modifier.fillMaxWidth().background(NewTheme.Black)) {
        when {
            loading -> {
                Text("Loading diff…", color = NewTheme.TextMuted, fontSize = 13.sp, modifier = Modifier.padding(16.dp))
            }

            error != null -> {
                Banner(error)
            }

            parsed == null -> {
                InlineEmptyState(
                    title = "No diff for this file",
                    description = "Git reported no patch, which happens to binary and renamed files.",
                    icon = TablerIcons.Outline.FileDiff,
                )
            }

            else -> {
                val diff = remember(parsed) { SharedNative.diffFromParsed(parsed) }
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
