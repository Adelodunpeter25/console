package com.console.mobile.feature.chat

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.layout.boundsInWindow
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntRect
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.Popup
import androidx.compose.ui.window.PopupPositionProvider
import com.console.mobile.ui.components.FileIcon
import com.console.mobile.ui.theme.ConsoleMonoFamily
import com.console.mobile.ui.theme.NewTheme
import console.v1.FileSearchResult
import console.v1.SessionListItem
import console.v1.SlashCommandInfo
import io.github.lyxnx.compose.ui.tablericons.TablerIcons
import io.github.lyxnx.compose.ui.tablericons.outline.Folder
import io.github.lyxnx.compose.ui.tablericons.outline.MessageChatbot

/** Floating suggestion list anchored above [anchor] (the composer input), with a real dp gap. */
@Composable
fun ComposerAutocompletePopup(
    anchor: LayoutCoordinates,
    gap: Dp = 10.dp,
    content: @Composable () -> Unit,
) {
    val density = LocalDensity.current
    val gapPx = with(density) { gap.roundToPx() }
    Popup(
        popupPositionProvider =
            remember(anchor, gapPx) {
                object : PopupPositionProvider {
                    override fun calculatePosition(
                        anchorBounds: IntRect,
                        windowSize: IntSize,
                        layoutDirection: LayoutDirection,
                        popupContentSize: IntSize,
                    ): IntOffset {
                        val bounds = anchor.boundsInWindow()
                        val x = bounds.left.toInt().coerceIn(0, maxOf(0, windowSize.width - popupContentSize.width))
                        val y = (bounds.top.toInt() - popupContentSize.height - gapPx).coerceAtLeast(0)
                        return IntOffset(x, y)
                    }
                }
            },
        onDismissRequest = {},
    ) {
        Column(
            modifier =
                Modifier
                    .fillMaxWidth()
                    .padding(horizontal = 10.dp)
                    .clip(RoundedCornerShape(NewTheme.FieldRadius))
                    // Raised, not Card: the popup floats over cards and bubbles and has no border to set it apart.
                    .background(NewTheme.Raised)
                    .heightIn(max = 260.dp)
                    .verticalScroll(rememberScrollState())
                    .padding(vertical = 6.dp),
        ) { content() }
    }
}

@Composable
fun SlashCommandSuggestionRow(
    command: SlashCommandInfo,
    onClick: () -> Unit,
) {
    Row(
        modifier = Modifier.fillMaxWidth().clickable(onClick = onClick).padding(horizontal = 10.dp, vertical = 6.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        if (!command.builtin) {
            Row(
                modifier =
                    Modifier
                        .clip(RoundedCornerShape(4.dp))
                        .background(MentionAccent.copy(alpha = 0.10f))
                        .border(1.dp, MentionAccent.copy(alpha = 0.28f), RoundedCornerShape(4.dp))
                        .padding(horizontal = 6.dp, vertical = 3.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                com.console.mobile.ui.components
                    .SkillIcon(sizeDp = 12)
                Text(
                    command.name,
                    color = MentionAccent,
                    fontSize = 12.sp,
                    fontFamily = ConsoleMonoFamily,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.padding(start = 4.dp),
                )
            }
        } else {
            Text(
                command.name,
                color = NewTheme.TextPrimary,
                fontSize = 13.sp,
                fontWeight = FontWeight.SemiBold,
                fontFamily = ConsoleMonoFamily,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
        if (command.description.isNotBlank()) {
            Text(
                command.description,
                color = NewTheme.TextSecondary,
                fontSize = 11.sp,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.padding(start = 8.dp).weight(1f),
            )
        }
    }
}

/** `$` chat-ref suggestion row — only the chat title shows; the `$slug` is injected but never displayed. */
@Composable
fun ChatRefSuggestionRow(
    session: SessionListItem,
    onClick: () -> Unit,
) {
    val title = session.title.takeIf { it.isNotBlank() } ?: session.id
    Row(
        modifier = Modifier.fillMaxWidth().clickable(onClick = onClick).padding(horizontal = 10.dp, vertical = 6.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        androidx.compose.material3.Icon(
            TablerIcons.Outline.MessageChatbot,
            contentDescription = null,
            tint = NewTheme.TextSecondary,
            modifier = Modifier.padding(end = 8.dp),
        )
        Text(
            title,
            color = NewTheme.TextPrimary,
            fontSize = 13.sp,
            fontWeight = FontWeight.SemiBold,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.weight(1f),
        )
    }
}

/** File-mention suggestion row — icon + filename chip (mirrors desktop's file_mention_chip), full path muted alongside. */
@Composable
fun FileMentionSuggestionRow(
    file: FileSearchResult,
    onClick: () -> Unit,
) {
    val filename = file.relative_path.substringAfterLast('/')
    Row(
        modifier = Modifier.fillMaxWidth().clickable(onClick = onClick).padding(horizontal = 10.dp, vertical = 6.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Row(
            modifier =
                Modifier
                    .clip(RoundedCornerShape(4.dp))
                    .background(MentionAccent.copy(alpha = 0.10f))
                    .border(1.dp, MentionAccent.copy(alpha = 0.28f), RoundedCornerShape(4.dp))
                    .padding(horizontal = 6.dp, vertical = 3.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            if (file.is_dir) {
                androidx.compose.material3.Icon(
                    TablerIcons.Outline.Folder,
                    contentDescription = null,
                    tint = MentionAccent,
                    modifier = Modifier.size(12.dp),
                )
            } else {
                FileIcon(filename = filename, iconKey = file.icon_key, sizeDp = 12)
            }
            Text(
                filename,
                color = MentionAccent,
                fontSize = 12.sp,
                fontFamily = ConsoleMonoFamily,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.padding(start = 4.dp),
            )
        }
        if (file.relative_path != filename) {
            Text(
                file.relative_path,
                color = NewTheme.TextMuted,
                fontSize = 11.sp,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.padding(start = 8.dp),
            )
        }
    }
}

/** `#model-id` suggestion row — provider and model label, mirroring the desktop picker. */
@Composable
fun ModelReferenceSuggestionRow(
    provider: String,
    modelId: String,
    onClick: () -> Unit,
) {
    Row(
        modifier = Modifier.fillMaxWidth().clickable(onClick = onClick).padding(horizontal = 10.dp, vertical = 6.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Row(
            modifier =
                Modifier
                    .clip(RoundedCornerShape(4.dp))
                    .background(MentionAccent.copy(alpha = 0.10f))
                    .border(1.dp, MentionAccent.copy(alpha = 0.28f), RoundedCornerShape(4.dp))
                    .padding(horizontal = 6.dp, vertical = 3.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            com.console.mobile.ui.components
                .ProviderIcon(provider = provider, sizeDp = 12)
            Text(
                modelId,
                color = MentionAccent,
                fontSize = 12.sp,
                fontFamily = ConsoleMonoFamily,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.padding(start = 4.dp),
            )
        }
        Text(
            provider,
            color = NewTheme.TextMuted,
            fontSize = 11.sp,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.padding(start = 8.dp),
        )
    }
}
