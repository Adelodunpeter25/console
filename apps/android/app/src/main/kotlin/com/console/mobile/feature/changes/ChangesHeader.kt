package com.console.mobile.feature.changes

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import io.github.lyxnx.compose.ui.tablericons.TablerIcons
import io.github.lyxnx.compose.ui.tablericons.outline.ChevronDown
import io.github.lyxnx.compose.ui.tablericons.outline.GitBranch
import io.github.lyxnx.compose.ui.tablericons.outline.GitCommit
import com.console.mobile.feature.chat.DiffSummaryBadge
import com.console.mobile.ui.theme.ConsoleMonoFamily
import com.console.mobile.ui.theme.NewTheme
import console.v1.GitCommit

/**
 * The header control of the Changes screen: the chip naming what is being
 * compared (which opens the picker) and, on the same row, the file stats for
 * whatever is selected.
 *
 * The stats share the row rather than living in a line of their own because
 * they describe the same thing the chip names, and the list above them is
 * dense — a stats line of its own would have been a whole row of chrome for two
 * numbers. Because they share the space, the commit subject truncates: the
 * numbers are the part that must never slide off the edge.
 *
 * Both [fileCount] and the counts come from the server (status numstat, or
 * "git show --numstat" for a commit), so they follow the selection rather than
 * being counted on the phone.
 */
@Composable
internal fun SourceBar(
    selectedSha: String?,
    commit: GitCommit?,
    fileCount: Int,
    additions: Int,
    deletions: Int,
    onOpenPicker: () -> Unit,
) {
    Row(
        modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Row(
            modifier = Modifier
                // Takes what is left after the stats, never more: the chip is
                // what truncates when the two compete for a narrow screen.
                .weight(1f)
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
                // The subject gives way first: it is the only open-ended text
                // on the row, and one line of it is enough to recognise a commit.
                Text(
                    commit?.subject ?: "Commit",
                    color = NewTheme.TextMuted,
                    fontSize = 12.5.sp,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f, fill = false),
                )
            }
            Spacer(modifier = Modifier.width(2.dp))
            Icon(TablerIcons.Outline.ChevronDown, contentDescription = "Choose commit", tint = NewTheme.TextMuted, modifier = Modifier.size(16.dp))
        }
        Row(
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Text(
                if (fileCount == 1) "1 file" else "$fileCount files",
                color = NewTheme.TextSecondary,
                fontSize = 12.5.sp,
                fontWeight = FontWeight.Medium,
                maxLines = 1,
            )
            DiffSummaryBadge(addedCount = additions, removedCount = deletions)
        }
    }
}
