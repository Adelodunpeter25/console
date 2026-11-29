package com.console.mobile.feature.home

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.console.mobile.core.chat.GroupedProjectSection
import com.console.mobile.ui.theme.NewTheme
import io.github.lyxnx.compose.ui.tablericons.TablerIcons
import io.github.lyxnx.compose.ui.tablericons.outline.ChevronDown
import io.github.lyxnx.compose.ui.tablericons.outline.Plus

/** Stable collapse key for a section: virtual sections by name, then project
 * id, with the no-project bucket as "general". */
internal fun sectionCollapseKey(section: GroupedProjectSection): String = when {
    section.projectName == "Pinned" -> "pinned"
    section.projectName == "Settled" -> "settled"
    section.projectId != null -> section.projectId
    else -> "general"
}

/** Flat label above a group of sessions; tapping it collapses the group. */
@Composable
internal fun SessionSectionHeader(
    section: GroupedProjectSection,
    isFirst: Boolean,
    collapsed: Boolean,
    onToggle: () -> Unit,
) {
    val isSearch = section.projectId == "search"
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .padding(top = if (isFirst) 4.dp else 14.dp)
            .clip(RoundedCornerShape(8.dp))
            .clickable(enabled = !isSearch, onClick = onToggle)
            .padding(horizontal = 4.dp, vertical = 8.dp),
        verticalAlignment = Alignment.Bottom,
    ) {
        Text(
            section.projectName,
            color = if (isSearch) NewTheme.TextPrimary else NewTheme.Accent,
            fontSize = 14.sp,
            fontWeight = FontWeight.SemiBold,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.alignByBaseline().weight(1f, fill = false),
        )
        Text(
            section.data.size.toString(),
            color = NewTheme.TextMuted,
            fontSize = 12.sp,
            modifier = Modifier.alignByBaseline().padding(start = 8.dp),
        )
        Spacer(Modifier.weight(1f))
    }
}
