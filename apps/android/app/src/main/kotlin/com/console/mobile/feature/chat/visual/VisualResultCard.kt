package com.console.mobile.feature.chat.visual

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.console.mobile.core.util.chatImagePath
import com.console.mobile.data.model.VisualArtifact
import com.console.mobile.data.model.VisualBlock
import com.console.mobile.data.model.VisualParse
import com.console.mobile.data.model.parseVisual
import com.console.mobile.feature.chat.markdown.rememberChatFileLinkActions
import com.console.mobile.feature.files.rememberFilePreviewContext
import com.console.mobile.ui.theme.NewTheme

/**
 * Renders workspace image visuals (from read_file). Legacy chart/metric/table
 * specs show a compact fallback.
 */
@Composable
fun VisualResultCard(
    artifact: VisualArtifact,
    modifier: Modifier = Modifier,
) {
    val parsed = artifact.parsed ?: parseVisual(artifact)
    when (parsed) {
        is VisualParse.Ok -> {
            Surface(
                modifier = modifier.fillMaxWidth().padding(vertical = 6.dp),
                color = NewTheme.Background,
                shape = RoundedCornerShape(12.dp),
            ) {
                Column(
                    modifier = Modifier.fillMaxWidth().padding(horizontal = 4.dp, vertical = 8.dp),
                    verticalArrangement = Arrangement.spacedBy(8.dp),
                    horizontalAlignment = Alignment.CenterHorizontally,
                ) {
                    parsed.spec.title?.takeIf { it.isNotBlank() }?.let { title ->
                        Text(
                            title,
                            color = NewTheme.TextPrimary,
                            fontSize = 14.sp,
                            fontWeight = FontWeight.Medium,
                            textAlign = TextAlign.Center,
                            modifier = Modifier.fillMaxWidth(),
                        )
                    }
                    parsed.spec.subtitle?.takeIf { it.isNotBlank() }?.let { subtitle ->
                        Text(
                            subtitle,
                            color = NewTheme.TextMuted,
                            fontSize = 12.sp,
                            textAlign = TextAlign.Center,
                            modifier = Modifier.fillMaxWidth(),
                        )
                    }
                    parsed.spec.blocks.forEach { block ->
                        when (block) {
                            is VisualBlock.Image -> WorkspaceImage(path = block.path, alt = block.alt, ref = block.ref)
                            is VisualBlock.Media -> MediaCard(kind = block.kind, label = block.label, path = block.path)
                        }
                    }
                }
            }
        }
        VisualParse.Unsupported, VisualParse.Invalid -> {
            Surface(
                modifier = modifier.fillMaxWidth().padding(vertical = 6.dp),
                color = NewTheme.Background,
                shape = RoundedCornerShape(12.dp),
            ) {
                Text(
                    "Visual unavailable",
                    color = NewTheme.TextMuted,
                    fontSize = 13.sp,
                    modifier = Modifier.padding(horizontal = 4.dp, vertical = 8.dp),
                )
            }
        }
    }
}

@Composable
private fun MediaCard(
    kind: String,
    label: String?,
    path: String,
) {
    val linkContext = rememberFilePreviewContext()
    val actions = rememberChatFileLinkActions(linkContext.serverId)
    val localPath = chatImagePath(path)
    Surface(
        modifier = Modifier.fillMaxWidth(),
        color = NewTheme.Card,
        shape = RoundedCornerShape(10.dp),
        border = BorderStroke(1.dp, NewTheme.CardBorder),
    ) {
        Column(
            modifier = Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 10.dp),
            verticalArrangement = Arrangement.spacedBy(4.dp),
        ) {
            Text(
                kind.trim().uppercase().ifBlank { "MEDIA" },
                color = NewTheme.Accent,
                fontSize = 11.sp,
                fontWeight = FontWeight.Medium,
            )
            Text(
                label?.takeIf { it.isNotBlank() } ?: mediaName(path),
                color = NewTheme.TextPrimary,
                fontSize = 13.sp,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            if (localPath != null) {
                Row(horizontalArrangement = Arrangement.spacedBy(14.dp)) {
                    Text(
                        "Open",
                        color = NewTheme.Accent,
                        fontSize = 12.sp,
                        modifier = Modifier.clickable { actions.open(localPath) },
                    )
                    Text(
                        "Download",
                        color = NewTheme.Accent,
                        fontSize = 12.sp,
                        modifier = Modifier.clickable { actions.download(localPath) },
                    )
                }
            }
        }
    }
}

private fun mediaName(path: String): String {
    val trimmed = path.trim().substringBefore('?').substringBefore('#').trimEnd('/', '\\')
    return trimmed.substringAfterLast('/').substringAfterLast('\\').ifBlank { "Media file" }
}
