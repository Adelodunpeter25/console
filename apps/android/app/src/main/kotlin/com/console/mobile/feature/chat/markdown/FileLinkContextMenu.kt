package com.console.mobile.feature.chat.markdown

import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.composed
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.LinkAnnotation
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.unit.DpOffset
import androidx.compose.ui.unit.dp
import androidx.compose.ui.platform.LocalContext
import coil3.compose.AsyncImage
import coil3.request.ImageRequest
import coil3.svg.SvgDecoder
import com.console.mobile.core.util.filePathFromLink
import com.console.mobile.ui.components.common.new.OverflowMenu
import com.console.mobile.ui.components.common.new.OverflowMenuItem
import io.github.lyxnx.compose.ui.tablericons.TablerIcons
import io.github.lyxnx.compose.ui.tablericons.outline.Code
import io.github.lyxnx.compose.ui.tablericons.outline.Download

/** What a host registers for a long-pressed file link. */
data class FileLinkActions(
    val open: (String) -> Unit,
    val download: (String) -> Unit,
    val reveal: (String) -> Unit = {},
)

/** Null means long-press menus are disabled, as in tool calls and other markdown views. */
val LocalFileLinkLongPress = compositionLocalOf<FileLinkActions?> { null }

/** State a text block shares with its long-press menu wrapper. */
class FileLinkMenuState {
    internal var layout: TextLayoutResult? = null
}

@Composable
fun rememberFileLinkMenuState(): FileLinkMenuState = remember { FileLinkMenuState() }

fun Modifier.fileLinkLongPress(
    state: FileLinkMenuState,
    text: AnnotatedString,
    onLongPress: (path: String, offset: DpOffset) -> Unit,
): Modifier = composed {
    val density = LocalDensity.current
    pointerInput(text) {
        detectTapGestures(
            onLongPress = { pos ->
                val result = state.layout ?: return@detectTapGestures
                val char = result.getOffsetForPosition(pos)
                val url = text.getLinkAnnotations(char, char).firstOrNull()?.item
                    ?.let { it as? LinkAnnotation.Url }?.url
                val path = url?.let(::filePathFromLink)
                if (path != null) {
                    onLongPress(path, with(density) { DpOffset(pos.x.toDp(), pos.y.toDp()) })
                }
            },
        )
    }
}

fun FileLinkMenuState.record(result: TextLayoutResult) {
    layout = result
}


/** Renders a bundled SVG asset at menu-icon size, tinted via Coil color filter. */
@Composable
private fun AssetSvgIcon(asset: String) {
    val context = LocalContext.current
    val request = remember(context, asset) {
        ImageRequest.Builder(context)
            .data("file:///android_asset/icons/$asset.svg")
            .decoderFactory(SvgDecoder.Factory())
            .build()
    }
    AsyncImage(model = request, contentDescription = null, modifier = Modifier.size(20.dp))
}

@Composable
fun FileLinkMenu(
    link: String?,
    offset: DpOffset,
    onDismiss: () -> Unit,
    onOpen: (String) -> Unit,
    onDownload: (String) -> Unit,
    onReveal: (String) -> Unit,
) {
    val path = link ?: return
    OverflowMenu(expanded = true, offset = offset, onDismissRequest = onDismiss) {
        OverflowMenuItem(label = "Open", iconContent = { AssetSvgIcon("open-file") }, onClick = { onDismiss(); onOpen(path) })
        OverflowMenuItem(label = "Reveal in file tree", iconContent = { AssetSvgIcon("reveal-in-file-tree") }, onClick = { onDismiss(); onReveal(path) })
        OverflowMenuItem(label = "Download", icon = TablerIcons.Outline.Download, onClick = { onDismiss(); onDownload(path) })
    }
}
