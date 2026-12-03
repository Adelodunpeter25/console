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
import com.console.mobile.ui.theme.ConsoleMonoFamily
import com.console.mobile.ui.theme.NewTheme
import console.v1.GitCommit

/**
 * The header control of the Changes screen: the chip naming what is being
 * compared, which opens the commit picker.
 *
 * Split out from the screen because it is pure presentation — it holds no state
 * and owns no fetching, so the screen keeps only the wiring.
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
    }
}
