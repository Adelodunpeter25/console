package com.console.mobile.feature.changes

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.console.mobile.ui.components.common.new.BaseSheet
import com.console.mobile.ui.theme.ConsoleMonoFamily
import com.console.mobile.ui.theme.NewTheme
import io.github.lyxnx.compose.ui.tablericons.TablerIcons
import io.github.lyxnx.compose.ui.tablericons.outline.Check
import io.github.lyxnx.compose.ui.tablericons.outline.GitBranch
import io.github.lyxnx.compose.ui.tablericons.outline.GitCommit
import console.v1.GitCommit

/**
 * The commit picker: "Working tree" first, then one row per commit.
 *
 * A bottom sheet rather than a dropdown menu on purpose — each commit needs a
 * full subject plus its author and age, which a menu row cannot show at phone
 * width without truncating all three.
 *
 * [onPick] receives null for the working tree.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun CommitPickerSheet(
    commits: List<GitCommit>,
    selectedSha: String?,
    loading: Boolean,
    onPick: (String?) -> Unit,
    onDismiss: () -> Unit,
) {
    BaseSheet(onDismiss = onDismiss, title = "Compare with", scrollable = false) {
        Text(
            if (loading) "Loading history…" else if (commits.isEmpty()) "No commits yet" else "${commits.size} recent commits",
            color = NewTheme.TextMuted,
            fontSize = 12.sp,
            modifier = Modifier.padding(start = 4.dp, bottom = 8.dp),
        )
        LazyColumn(modifier = Modifier.fillMaxWidth().weight(1f, fill = false)) {
            item {
                CommitRow(
                    sha = null,
                    title = "Working tree",
                    subtitle = "Uncommitted changes",
                    selected = selectedSha == null,
                    onClick = { onPick(null) },
                )
            }
            if (commits.isNotEmpty()) {
                item { HorizontalDivider(color = NewTheme.Divider, modifier = Modifier.padding(horizontal = 4.dp, vertical = 6.dp)) }
            }
            items(commits, key = { it.sha }) { commit ->
                CommitRow(
                    sha = commit.short_sha,
                    title = commit.subject,
                    subtitle = listOfNotNull(
                        commit.author.takeIf { it.isNotBlank() },
                        formatCommitDate(commit.date),
                    ).joinToString(" · "),
                    selected = commit.sha == selectedSha || commit.short_sha == selectedSha,
                    onClick = { onPick(commit.sha) },
                )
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
        modifier = Modifier
            .fillMaxWidth()
            .clip(androidx.compose.foundation.shape.RoundedCornerShape(NewTheme.ChipRadius))
            .background(if (selected) NewTheme.Accent.copy(alpha = 0.13f) else NewTheme.Background)
            .clickable(onClick = onClick)
            .padding(horizontal = 10.dp, vertical = 11.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(11.dp),
    ) {
        Box(
            modifier = Modifier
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
        Column(modifier = Modifier.weight(1f)) {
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
                    modifier = Modifier.weight(1f, fill = false),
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
 * "2 hours ago" from git's ISO 8601 date. Kept local to the picker: the value
 * is only ever shown here, and a full date would not fit beside the author.
 */
fun formatCommitDate(iso: String): String {
    val instant = runCatching { java.time.Instant.parse(iso) }.getOrNull() ?: return iso
    val minutes = java.time.Duration.between(instant, java.time.Instant.now()).toMinutes()
    return when {
        minutes < 1 -> "just now"
        minutes < 60 -> "$minutes min ago"
        minutes < 60 * 24 -> "${minutes / 60} hr ago"
        minutes < 60 * 24 * 7 -> "${minutes / (60 * 24)} d ago"
        else -> "${minutes / (60 * 24 * 7)} wk ago"
    }
}
