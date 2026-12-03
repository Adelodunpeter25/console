package com.console.mobile.feature.changes

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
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
import com.console.mobile.data.local.DiffSource
import com.console.mobile.ui.theme.ConsoleMonoFamily
import com.console.mobile.ui.theme.NewTheme
import console.v1.GitCommit

/**
 * The header controls of the Changes screen: which source is being read, and
 * the chip naming what that source is showing.
 *
 * Split out from the screen because they are pure presentation — they hold no
 * state and own no fetching, so the screen keeps only the wiring.
 */

/** Git / Session segmented control, drawn into the page header's action row. */
@Composable
internal fun SourceToggle(source: DiffSource, onPick: (DiffSource) -> Unit) {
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

/**
 * The chip above the list: what is being compared, and the live dot that says
 * the list updates itself.
 */
@Composable
internal fun SourceBar(selectedSha: String?, commit: GitCommit?, onOpenPicker: () -> Unit) {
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
                Text(commit?.short_sha ?: selectedSha!!.take(7), color = NewTheme.Accent, fontSize = 12.sp, fontFamily = ConsoleMonoFamily)
                Text(commit?.subject ?: "Commit", color = NewTheme.TextMuted, fontSize = 12.5.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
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
