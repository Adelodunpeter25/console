package com.console.mobile.feature.changes

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.console.mobile.ui.components.common.new.BaseSheet
import com.console.mobile.ui.components.common.new.InlineEmptyState
import com.console.mobile.ui.components.common.new.LoadingState
import com.console.mobile.ui.components.common.new.SearchInput
import com.console.mobile.ui.theme.ConsoleMonoFamily
import com.console.mobile.ui.theme.NewTheme
import console.v1.GitCommit
import io.github.lyxnx.compose.ui.tablericons.TablerIcons
import io.github.lyxnx.compose.ui.tablericons.outline.Check
import io.github.lyxnx.compose.ui.tablericons.outline.GitBranch
import io.github.lyxnx.compose.ui.tablericons.outline.GitCommit
import io.github.lyxnx.compose.ui.tablericons.outline.Search

/**
 * The commit picker: "Working tree" first, then one row per commit, one page at
 * a time.
 *
 * A bottom sheet rather than a dropdown menu on purpose — each commit needs a
 * full subject plus its author and age, which a menu row cannot show at phone
 * width without truncating all three.
 *
 * [onLoadMore] is called when the list nears its end; [hasMore] says whether
 * there is anything left to ask for. [onPick] receives null for the working tree.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun CommitPickerSheet(
    commits: List<GitCommit>,
    selectedSha: String?,
    loading: Boolean,
    hasMore: Boolean,
    loadingMore: Boolean,
    query: String,
    onQueryChange: (String) -> Unit,
    onLoadMore: () -> Unit,
    onPick: (String?) -> Unit,
    onDismiss: () -> Unit,
) {
    val listState = rememberLazyListState()

    // Trigger a page a few rows before the end, so scrolling stays continuous
    // instead of stalling at the last item.
    val nearEnd by remember {
        derivedStateOf {
            val last =
                listState.layoutInfo.visibleItemsInfo
                    .lastOrNull()
                    ?.index ?: 0
            last >= listState.layoutInfo.totalItemsCount - 4
        }
    }
    LaunchedEffect(nearEnd, hasMore, loadingMore, query, commits.size) {
        if (nearEnd && hasMore && !loadingMore) onLoadMore()
    }
    // A new query is a different list: start it from the top.
    LaunchedEffect(query) { listState.scrollToItem(0) }

    BaseSheet(onDismiss = onDismiss, title = "Compare with", scrollable = false) {
        SearchInput(
            value = query,
            onValueChange = onQueryChange,
            placeholder = "Search commits",
            modifier = Modifier.fillMaxWidth().padding(bottom = 10.dp),
        )
        // A first load or a running search owns the sheet, so it centres rather
        // than leaving a half-list under the field. Paging a list that is
        // already on screen must not: it keeps its rows and appends below.
        if (loading) {
            // A fixed tall block, not the leftover space: LoadingState centres
            // its spinner inside whatever box it is given, so a box that hugs
            // the search field would pin the spinner right under it.
            LoadingState(
                caption = if (query.isBlank()) "Loading commits…" else "Searching…",
                modifier = Modifier.fillMaxWidth().heightIn(min = 240.dp),
            )
            return@BaseSheet
        }
        // A search with no hits leaves nothing to list, so it owns the sheet
        // body the way a load does and centres in it, rather than leaving the
        // search field stranded above a list that never comes.
        if (commits.isEmpty() && query.isNotBlank()) {
            InlineEmptyState(
                title = "No commits match \"$query\"",
                icon = TablerIcons.Outline.Search,
                modifier = Modifier.heightIn(min = 240.dp),
            )
            return@BaseSheet
        }
        LazyColumn(
            state = listState,
            modifier = Modifier.fillMaxWidth().weight(1f, fill = false),
        ) {
            // The working tree is a source, not a commit, so it stays out of
            // search results — filtering it away would be confusing.
            if (query.isBlank()) {
                item(key = "worktree") {
                    CommitRow(
                        sha = null,
                        title = "Working tree",
                        subtitle = "Uncommitted changes",
                        selected = selectedSha == null,
                        onClick = { onPick(null) },
                    )
                }
                item(key = "divider") {
                    HorizontalDivider(color = NewTheme.Divider, modifier = Modifier.padding(horizontal = 4.dp, vertical = 6.dp))
                }
            }
            // A repo whose HEAD has no commits still has a working tree to
            // compare against, so this is a note under the row, not a reason to
            // replace the list.
            if (commits.isEmpty()) {
                item(key = "no-commits") {
                    InlineEmptyState(title = "No commits yet", icon = TablerIcons.Outline.GitCommit)
                }
            }
            items(commits, key = { it.sha }) { commit ->
                CommitRow(
                    sha = commit.short_sha,
                    title = commit.subject,
                    subtitle =
                        listOfNotNull(
                            commit.author.takeIf { it.isNotBlank() },
                            formatCommitDate(commit.date),
                        ).joinToString(" · "),
                    selected = commit.sha == selectedSha || commit.short_sha == selectedSha,
                    onClick = { onPick(commit.sha) },
                )
            }
            if (loadingMore) {
                item(key = "more") {
                    Text(
                        "Loading more…",
                        color = NewTheme.TextMuted,
                        fontSize = 12.sp,
                        modifier = Modifier.fillMaxWidth().padding(vertical = 14.dp),
                    )
                }
            }
        }
    }
}

@Composable
private fun CommitRow(
    sha: String?,
    title: String,
    subtitle: String,
    selected: Boolean,
    onClick: () -> Unit,
) {
    Row(
        modifier =
            Modifier
                .fillMaxWidth()
                .clip(RoundedCornerShape(NewTheme.ChipRadius))
                .background(if (selected) NewTheme.Accent.copy(alpha = 0.13f) else NewTheme.Background)
                .clickable(onClick = onClick)
                .padding(horizontal = 10.dp, vertical = 11.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(11.dp),
    ) {
        Box(
            modifier =
                Modifier
                    .size(26.dp)
                    .clip(CircleShape)
                    .background(if (selected) NewTheme.Accent else NewTheme.Raised)
                    .border(1.dp, if (selected) NewTheme.Accent else NewTheme.CardBorder, CircleShape),
            contentAlignment = Alignment.Center,
        ) {
            Icon(
                if (sha == null) TablerIcons.Outline.GitBranch else TablerIcons.Outline.GitCommit,
                contentDescription = null,
                tint = if (selected) NewTheme.OnPrimary else NewTheme.TextSecondary,
                modifier = Modifier.size(14.dp),
            )
        }
        Column(modifier = Modifier.weight(1f).fillMaxWidth()) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(7.dp)) {
                if (sha != null) {
                    Text(
                        sha,
                        color = if (selected) NewTheme.Accent else NewTheme.TextSecondary,
                        fontFamily = ConsoleMonoFamily,
                        fontSize = 11.5.sp,
                    )
                }
                Text(
                    title,
                    color = NewTheme.TextPrimary,
                    fontSize = if (sha == null) 14.sp else 13.5.sp,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    // weight, not weight(fill = false): the title must give up
                    // width to the row so it ellipsises inside the card instead
                    // of pushing the row wider than the sheet.
                    modifier = Modifier.weight(1f),
                )
            }
            if (subtitle.isNotBlank()) {
                Text(
                    subtitle,
                    color = NewTheme.TextMuted,
                    fontSize = 11.5.sp,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
        if (selected) {
            Icon(TablerIcons.Outline.Check, contentDescription = "Selected", tint = NewTheme.Accent, modifier = Modifier.size(16.dp))
        }
    }
}

/**
 * "2 hours ago" from git's ISO 8601 date (`--date=iso-strict`).
 *
 * Parsed with [OffsetDateTime], not [Instant.parse]. git emits whatever offset
 * the committer's clock had — this repository's history is roughly two-thirds
 * `+01:00` — and `Instant.parse` relies on `ISO_INSTANT`, which on Android
 * accepts only a trailing `Z`. An offset form throws there, which is how the raw
 * ISO string ended up on screen. [OffsetDateTime] takes both and is what the
 * format actually is.
 *
 * Anything unparseable falls back to the date part rather than to the whole
 * string: "2026-12-04" reads as a date, "2026-12-04T23:04:30+01:00" does not.
 */
private val DATE_PREFIX = Regex("""^\d{4}-\d{2}-\d{2}""")

fun formatCommitDate(iso: String): String {
    val parsed =
        runCatching { java.time.OffsetDateTime.parse(iso) }.getOrNull()
            ?: return DATE_PREFIX.find(iso)?.value ?: iso
    val minutes =
        java.time.Duration
            .between(parsed.toInstant(), java.time.Instant.now())
            .toMinutes()
    return when {
        minutes < 1 -> {
            "just now"
        }

        minutes < 60 -> {
            "$minutes min ago"
        }

        minutes < 60 * 24 -> {
            "${minutes / 60} hr ago"
        }

        minutes < 60 * 24 * 7 -> {
            "${minutes / (60 * 24)} d ago"
        }

        minutes < 60 * 24 * 30 -> {
            "${minutes / (60 * 24 * 7)} wk ago"
        }

        // Past a month a count of weeks stops being readable, so it becomes a
        // date: the same cut-off the desktop uses.
        else -> {
            parsed.format(
                java.time.format.DateTimeFormatter
                    .ofPattern("d MMM"),
            )
        }
    }
}
