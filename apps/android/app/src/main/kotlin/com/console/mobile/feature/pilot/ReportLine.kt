package com.console.mobile.feature.pilot

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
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
import com.console.mobile.core.chat.WakeReportRow
import com.console.mobile.ui.theme.NewTheme
import io.github.lyxnx.compose.ui.tablericons.TablerIcons
import io.github.lyxnx.compose.ui.tablericons.outline.Check
import io.github.lyxnx.compose.ui.tablericons.outline.ChevronRight
import io.github.lyxnx.compose.ui.tablericons.outline.X

/** One session that ended, under the wake it caused in a pilot's chat. Tap to open it. */
@Composable
internal fun ReportLine(
    report: WakeReportRow,
    onClick: () -> Unit,
) {
    val failed = report.state != "finished"
    Row(
        modifier =
            Modifier
                .fillMaxWidth()
                .clip(RoundedCornerShape(8.dp))
                .clickable(onClick = onClick)
                .padding(horizontal = 4.dp, vertical = 5.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Box(modifier = Modifier.padding(end = 8.dp).size(16.dp), contentAlignment = Alignment.Center) {
            if (failed) {
                Icon(TablerIcons.Outline.X, report.state, tint = NewTheme.Danger, modifier = Modifier.size(15.dp))
            } else {
                Icon(TablerIcons.Outline.Check, "Finished", tint = NewTheme.TextMuted, modifier = Modifier.size(15.dp))
            }
        }
        Row(modifier = Modifier.weight(1f), verticalAlignment = Alignment.CenterVertically) {
            Text(
                report.title.ifBlank { "Untitled session" },
                color = NewTheme.TextPrimary,
                fontSize = 13.sp,
                fontWeight = FontWeight.Medium,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.weight(1f, fill = false),
            )
            Text(
                " " + stateWord(report.state),
                color = if (failed) NewTheme.Danger else NewTheme.TextMuted,
                fontSize = 13.sp,
                maxLines = 1,
                softWrap = false,
            )
        }
        Box(modifier = Modifier.padding(start = 6.dp)) {
            Icon(TablerIcons.Outline.ChevronRight, null, tint = NewTheme.TextMuted, modifier = Modifier.size(14.dp))
        }
    }
}

private fun stateWord(state: String): String =
    when (state) {
        "finished" -> "finished"
        "failed" -> "failed"
        "stopped" -> "was stopped"
        "interrupted" -> "was cut off"
        else -> state
    }
