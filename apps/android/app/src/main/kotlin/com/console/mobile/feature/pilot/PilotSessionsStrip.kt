package com.console.mobile.feature.pilot

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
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
import com.console.mobile.data.api.SessionChild
import com.console.mobile.ui.components.common.new.BaseSheet
import com.console.mobile.ui.components.common.new.RollingDotSpinner
import com.console.mobile.ui.components.common.new.SectionCard
import com.console.mobile.ui.components.common.new.SectionDivider
import com.console.mobile.ui.theme.ConsoleMonoFamily
import com.console.mobile.ui.theme.NewTheme
import io.github.lyxnx.compose.ui.tablericons.TablerIcons
import io.github.lyxnx.compose.ui.tablericons.outline.AlertTriangle
import io.github.lyxnx.compose.ui.tablericons.outline.Check
import io.github.lyxnx.compose.ui.tablericons.outline.ChevronRight
import io.github.lyxnx.compose.ui.tablericons.outline.X

/** The strip under a pilot's header: how many sessions it has and how they stand. Tap for the list. */
@Composable
internal fun PilotSessionsStrip(
    children: List<SessionChild>,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val needs = children.any { it.state == "waiting" }
    Row(
        modifier =
            modifier
                .fillMaxWidth()
                .padding(horizontal = 16.dp)
                .clip(RoundedCornerShape(NewTheme.ChipRadius))
                .background(NewTheme.Card)
                .clickable(onClick = onClick)
                .padding(horizontal = 14.dp, vertical = 10.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Box(modifier = Modifier.padding(end = 10.dp).size(16.dp), contentAlignment = Alignment.Center) {
            when {
                needs -> Icon(TablerIcons.Outline.AlertTriangle, null, tint = NewTheme.Warning, modifier = Modifier.size(16.dp))
                children.any { it.state == "running" } -> RollingDotSpinner(color = NewTheme.Accent, modifier = Modifier.size(15.dp))
                else -> Icon(TablerIcons.Outline.Check, null, tint = NewTheme.TextMuted, modifier = Modifier.size(16.dp))
            }
        }
        Text(
            childSummary(children),
            color = if (needs) NewTheme.Warning else NewTheme.TextSecondary,
            fontSize = 13.sp,
            fontWeight = FontWeight.Medium,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.weight(1f),
        )
        Icon(TablerIcons.Outline.ChevronRight, contentDescription = "Show sessions", tint = NewTheme.TextMuted, modifier = Modifier.size(16.dp))
    }
}

/** Every session below the pilot with its state, last report line and tokens. Tapping one opens it. */
@Composable
internal fun PilotSessionsSheet(
    children: List<SessionChild>,
    pilotId: String,
    onDismiss: () -> Unit,
    onOpen: (String) -> Unit,
) {
    BaseSheet(onDismiss = onDismiss, title = "Sessions") {
        SectionCard {
            children.forEachIndexed { index, child ->
                val depth = depthOf(child, children, pilotId)
                ChildRow(child, depth, onClick = { onOpen(child.id) })
                if (index < children.lastIndex) SectionDivider()
            }
        }
    }
}

private fun depthOf(
    child: SessionChild,
    all: List<SessionChild>,
    pilotId: String,
): Int {
    var depth = 0
    var parent = child.parentId
    while (parent != null && parent != pilotId && depth < 4) {
        depth++
        parent = all.firstOrNull { it.id == parent }?.parentId
    }
    return depth
}

@Composable
private fun ChildRow(
    child: SessionChild,
    depth: Int,
    onClick: () -> Unit,
) {
    Row(
        modifier =
            Modifier
                .fillMaxWidth()
                .clickable(enabled = child.server == null, onClick = onClick)
                .padding(start = (14 + depth * 18).dp, end = 14.dp, top = 12.dp, bottom = 12.dp),
        verticalAlignment = Alignment.Top,
    ) {
        Box(modifier = Modifier.padding(end = 12.dp, top = 2.dp).size(18.dp), contentAlignment = Alignment.Center) {
            when (child.state) {
                "running" -> RollingDotSpinner(color = NewTheme.Accent, modifier = Modifier.size(16.dp))
                "waiting" -> Icon(TablerIcons.Outline.AlertTriangle, "Needs you", tint = NewTheme.Warning, modifier = Modifier.size(17.dp))
                "failed", "stopped", "interrupted" -> Icon(TablerIcons.Outline.X, child.state, tint = NewTheme.Danger, modifier = Modifier.size(17.dp))
                else -> Icon(TablerIcons.Outline.Check, "Done", tint = NewTheme.TextMuted, modifier = Modifier.size(17.dp))
            }
        }
        Column(modifier = Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(3.dp)) {
            Text(child.title, color = NewTheme.TextPrimary, fontSize = 15.sp, fontWeight = FontWeight.Medium, maxLines = 1, overflow = TextOverflow.Ellipsis)
            val line = stateLine(child)
            if (line.isNotBlank()) {
                Text(line, color = if (child.state == "waiting") NewTheme.Warning else NewTheme.TextMuted, fontSize = 12.sp, maxLines = 2, overflow = TextOverflow.Ellipsis)
            }
            val meta = listOfNotNull(child.branch, tokens(child), child.server?.let { "on $it" }).joinToString(" · ")
            if (meta.isNotBlank()) {
                Text(meta, color = NewTheme.TextGhost, fontSize = 11.sp, fontFamily = ConsoleMonoFamily, maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
        }
    }
}

private fun stateLine(child: SessionChild): String =
    when (child.state) {
        "running" -> "Working"
        "waiting" -> "Waiting for your answer"
        else -> child.lastReport.trim().lineSequence().firstOrNull { it.isNotBlank() }.orEmpty()
    }

private fun tokens(child: SessionChild): String? {
    val total = child.inputTokens + child.outputTokens
    if (total <= 0) return null
    return if (total >= 1000) "${total / 1000}k tokens" else "$total tokens"
}
