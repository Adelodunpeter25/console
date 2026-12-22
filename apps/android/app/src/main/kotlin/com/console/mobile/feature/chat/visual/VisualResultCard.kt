package com.console.mobile.feature.chat.visual

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Icon
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.console.mobile.core.util.chatImagePath
import com.console.mobile.data.model.FilePreviewKind
import com.console.mobile.data.model.VisualArtifact
import com.console.mobile.data.model.VisualBlock
import com.console.mobile.data.model.VisualParse
import com.console.mobile.data.model.filePreviewKind
import com.console.mobile.data.model.parseVisual
import com.console.mobile.feature.files.FilePreviewBody
import com.console.mobile.feature.files.MediaPreview
import com.console.mobile.feature.files.rememberFilePreviewContext
import com.console.mobile.feature.files.rememberFilePreviewState
import com.console.mobile.ui.theme.NewTheme
import io.github.lyxnx.compose.ui.tablericons.TablerIcons
import io.github.lyxnx.compose.ui.tablericons.outline.PlayerPlay
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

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
                            is VisualBlock.Media -> InlineMediaPreview(kind = block.kind, path = block.path)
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

/**
 * Media blocks inline in the transcript. Video and audio show a play button
 * and build their player only when tapped, so opening a chat streams nothing;
 * PDFs render their pages inline.
 */
@Composable
private fun InlineMediaPreview(
    kind: String,
    path: String,
) {
    val localPath = chatImagePath(path) ?: return
    val fileName = mediaName(path)
    val previewKind = filePreviewKind(fileName, kind.trim().lowercase())
    val mediaHeight =
        when (previewKind) {
            FilePreviewKind.AUDIO -> 96.dp
            FilePreviewKind.VIDEO -> 220.dp
            FilePreviewKind.PDF -> 420.dp
            else -> return
        }
    Box(
        modifier =
            Modifier
                .fillMaxWidth()
                .height(mediaHeight)
                .clip(RoundedCornerShape(10.dp)),
    ) {
        if (previewKind == FilePreviewKind.PDF) {
            InlinePdfPreview(fileName = fileName, path = localPath)
        } else {
            TapToPlayMedia(path = localPath, isVideo = previewKind == FilePreviewKind.VIDEO)
        }
    }
}

@Composable
private fun InlinePdfPreview(
    fileName: String,
    path: String,
) {
    val linkContext = rememberFilePreviewContext()
    val scope = rememberCoroutineScope()
    val preview = rememberFilePreviewState()
    LaunchedEffect(path, linkContext.serverId, linkContext.projectRoot, linkContext.sessionCwd) {
        preview.select(path, linkContext)
    }
    DisposableEffect(preview) {
        onDispose { preview.clearSelection() }
    }
    FilePreviewBody(
        fileName = fileName,
        path = path,
        kind = FilePreviewKind.PDF,
        state = preview.state,
        scope = scope,
        serverId = linkContext.serverId,
        api = linkContext.api,
    )
}

/** A play button until tapped; then the player loads and starts. */
@Composable
private fun TapToPlayMedia(
    path: String,
    isVideo: Boolean,
) {
    val api = rememberFilePreviewContext().api
    var playing by remember(path) { mutableStateOf(false) }
    var url by remember(path) { mutableStateOf<String?>(null) }
    LaunchedEffect(playing, api, path) {
        if (playing && url == null && api != null) {
            url = runCatching { withContext(Dispatchers.IO) { api.fsMediaUrl(path) } }.getOrNull()
        }
    }
    val ready = url
    if (playing && ready != null) {
        MediaPreview(url = ready, isVideo = isVideo, modifier = Modifier.fillMaxSize(), autoPlay = true)
        return
    }
    Box(
        modifier =
            Modifier
                .fillMaxSize()
                .background(if (isVideo) Color.Black else NewTheme.Card)
                .clickable(enabled = api != null, onClickLabel = "Play ${mediaName(path)}") { playing = true },
        contentAlignment = Alignment.Center,
    ) {
        Box(
            modifier =
                Modifier
                    .size(52.dp)
                    .clip(CircleShape)
                    .background(Color.White.copy(alpha = 0.92f)),
            contentAlignment = Alignment.Center,
        ) {
            Icon(
                TablerIcons.Outline.PlayerPlay,
                contentDescription = "Play",
                tint = Color.Black,
                modifier = Modifier.size(24.dp),
            )
        }
    }
}

private fun mediaName(path: String): String {
    val trimmed =
        path
            .trim()
            .substringBefore('?')
            .substringBefore('#')
            .trimEnd('/', '\\')
    return trimmed.substringAfterLast('/').substringAfterLast('\\').ifBlank { "Media file" }
}
