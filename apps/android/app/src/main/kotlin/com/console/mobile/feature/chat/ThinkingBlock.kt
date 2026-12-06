package com.console.mobile.feature.chat

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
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
import com.console.mobile.ui.theme.NewTheme
import io.github.lyxnx.compose.ui.tablericons.TablerIcons
import io.github.lyxnx.compose.ui.tablericons.outline.ChevronRight
import io.github.lyxnx.compose.ui.tablericons.outline.ChevronUp
import io.github.lyxnx.compose.ui.tablericons.outline.Sparkles

/** Collapsible thinking block shown above an assistant reply. */
@Composable
fun ThinkingBlock(text: String, isStreaming: Boolean) {
    var expanded by remember { mutableStateOf(false) }
    val preview = remember(text) { text.trim().replace('\n', ' ') }
    Column(modifier = Modifier.fillMaxWidth().padding(bottom = 6.dp)) {
        Row(
            modifier = Modifier.fillMaxWidth().clickable { expanded = !expanded }.padding(vertical = 4.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Icon(TablerIcons.Outline.Sparkles, contentDescription = null, tint = NewTheme.Accent, modifier = Modifier.size(13.dp))
            Spacer(Modifier.width(6.dp))
            Text(
                if (isStreaming) "Thinking" else "Thought",
                color = NewTheme.TextSecondary,
                fontSize = 12.sp,
                fontWeight = FontWeight.Medium,
            )
            if (!expanded && preview.isNotEmpty()) {
                Text(
                    preview,
                    color = NewTheme.TextMuted,
                    fontSize = 12.sp,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f).padding(start = 6.dp, end = 6.dp),
                )
            } else {
                Spacer(Modifier.weight(1f))
            }
            Icon(
                if (expanded) TablerIcons.Outline.ChevronUp else TablerIcons.Outline.ChevronRight,
                contentDescription = null,
                tint = NewTheme.TextMuted,
                modifier = Modifier.size(13.dp),
            )
        }
        if (expanded && text.isNotEmpty()) {
            Text(
                text,
                color = NewTheme.TextSecondary,
                fontSize = 12.5.sp,
                lineHeight = 19.sp,
                modifier = Modifier.padding(start = 19.dp, top = 2.dp, bottom = 4.dp),
            )
        }
    }
}
