package com.console.mobile.feature.changes

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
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
import com.console.mobile.feature.chat.DiffSummaryBadge
import com.console.mobile.ui.theme.NewTheme
import console.v1.GitCommit
import io.github.lyxnx.compose.ui.tablericons.TablerIcons
import io.github.lyxnx.compose.ui.tablericons.outline.GitBranch
import io.github.lyxnx.compose.ui.tablericons.outline.GitCommit

/**
 * The header control of the Changes screen: one row holding the chip naming
 * what is being compared (which opens the picker), the file stats for that
 * selection, and — when a commit is picked — how long ago it was made.
 *
 * The chip is the only child with `weight(1f)`, so it is what absorbs the
 * leftover space and what truncates. The stats and the time wrap their content
 * and sit at the fixed ends: a number squeezed to an ellipsis tells you nothing,
 * so the subject gives up its width first.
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
            modifier =
                Modifier
                    // Takes what is left after the stats and the time, never more:
                    // the chip is what truncates when they compete for a narrow
                    // screen.
                    .weight(1f)
                    .clip(RoundedCornerShape(NewTheme.ChipRadius))
                    // One look either way. Colouring the commit state differently
                    // implied the two selections were different kinds of control;
                    // they are the same picker with a different value.
                    .background(NewTheme.Field)
                    .border(1.dp, NewTheme.CardBorder, RoundedCornerShape(NewTheme.ChipRadius))
                    .clickable(onClick = onOpenPicker)
                    .padding(horizontal = 11.dp, vertical = 8.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Icon(
                if (selectedSha == null) TablerIcons.Outline.GitBranch else TablerIcons.Outline.GitCommit,
                contentDescription = null,
                tint = NewTheme.TextSecondary,
                modifier = Modifier.size(15.dp),
            )
            if (selectedSha == null) {
                Text("Working tree", color = NewTheme.TextPrimary, fontSize = 13.sp, fontWeight = FontWeight.SemiBold)
            } else {
                // The subject alone, no short sha: the hash added a second,
                // unreadable identifier for a commit the subject already names,
                // and it cost the width the subject needed.
                Text(
                    commit?.subject ?: selectedSha.take(7),
                    color = NewTheme.TextPrimary,
                    fontSize = 13.sp,
                    fontWeight = FontWeight.SemiBold,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f, fill = false),
                )
            }
        }
        Row(
            // No width modifier: this wraps its content. The chip beside it
            // holds weight(1f) and absorbs the leftover, so a width here would
            // fight it for the same space — fillMaxWidth asked for the whole
            // parent and left the chip nowhere to go.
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
            DiffSummaryBadge(addedCount = additions, removedCount = deletions, showZeroes = true)
        }
        // When it was committed, at the far end of the header: the chip's weight
        // pushes everything after it right, so this lands against the edge with
        // no spacer. The working tree has no single commit time, so it shows
        // nothing rather than a misleading "now".
        commit?.date?.takeIf { it.isNotBlank() && selectedSha != null }?.let { date ->
            Text(
                formatCommitDate(date),
                color = NewTheme.TextMuted,
                fontSize = 11.5.sp,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
    }
}
