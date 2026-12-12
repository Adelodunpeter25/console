package com.console.mobile.ui.components

import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.rememberTransformableState
import androidx.compose.foundation.gestures.transformable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import coil3.compose.AsyncImage
import coil3.request.ImageRequest
import coil3.svg.SvgDecoder
import io.github.lyxnx.compose.ui.tablericons.TablerIcons
import io.github.lyxnx.compose.ui.tablericons.outline.X

/**
 * Fullscreen image preview with pinch-to-zoom and drag-to-pan.
 * Shared by composer attachments and sent message images.
 */
@Composable
fun ImagePreviewDialog(
    image: Any,
    onDismiss: () -> Unit,
) {
    var scale by remember(image) { mutableFloatStateOf(1f) }
    var offset by remember(image) { mutableStateOf(Offset.Zero) }
    var box by remember { mutableStateOf(IntSize.Zero) }
    val transformState =
        rememberTransformableState { zoomChange, panChange, _ ->
            scale = (scale * zoomChange).coerceIn(1f, 5f)
            // The picture can only be dragged as far as its zoomed edge, so it never
            // slides out of reach.
            val maxX = box.width * (scale - 1f) / 2f
            val maxY = box.height * (scale - 1f) / 2f
            offset =
                if (scale > 1f) {
                    Offset(
                        (offset.x + panChange.x).coerceIn(-maxX, maxX),
                        (offset.y + panChange.y).coerceIn(-maxY, maxY),
                    )
                } else {
                    Offset.Zero
                }
        }
    Dialog(
        onDismissRequest = onDismiss,
        properties = DialogProperties(usePlatformDefaultWidth = false),
    ) {
        Box(
            modifier =
                Modifier
                    .fillMaxSize()
                    .background(Color.Black.copy(alpha = 0.94f))
                    .onSizeChanged { box = it },
        ) {
            AsyncImage(
                model =
                    ImageRequest
                        .Builder(LocalContext.current)
                        .data(image)
                        .decoderFactory(SvgDecoder.Factory())
                        .build(),
                contentDescription = "Image preview",
                modifier =
                    Modifier
                        .fillMaxSize()
                        // The lambda form reads zoom and pan in the draw phase, so a
                        // gesture only redraws the layer instead of recomposing the
                        // whole dialog (and re-running the image request) per frame.
                        .graphicsLayer {
                            scaleX = scale
                            scaleY = scale
                            translationX = offset.x
                            translationY = offset.y
                        }.transformable(transformState),
                contentScale = ContentScale.Fit,
            )
            IconButton(
                onClick = onDismiss,
                modifier =
                    Modifier
                        .align(Alignment.TopEnd)
                        .padding(12.dp)
                        .size(36.dp)
                        .clip(CircleShape)
                        .background(Color.White.copy(alpha = 0.12f)),
            ) {
                Icon(TablerIcons.Outline.X, contentDescription = "Close preview", tint = Color.White, modifier = Modifier.size(18.dp))
            }
        }
    }
}
