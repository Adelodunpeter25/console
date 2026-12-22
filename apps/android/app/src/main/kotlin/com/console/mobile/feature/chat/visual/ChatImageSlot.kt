package com.console.mobile.feature.chat.visual

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import coil3.compose.AsyncImage
import coil3.request.ImageRequest
import coil3.svg.SvgDecoder
import com.console.mobile.data.repo.ChatImageLoader
import com.console.mobile.ui.components.ImagePreviewDialog
import com.console.mobile.ui.theme.NewTheme

internal sealed interface ImageLoad {
    data object Loading : ImageLoad

    data object Failed : ImageLoad

    class Ready(
        val model: Any,
    ) : ImageLoad
}

private val MAX_WIDTH_DP = 480f
private val MAX_HEIGHT_DP = 360f
private val UNKNOWN_HEIGHT_DP = 180.dp
private val FAILED_HEIGHT_DP = 72.dp

/** A quiet tile that holds the image's place while it loads, or says it could not. */
@Composable
private fun ImageNotice(
    text: String,
    height: androidx.compose.ui.unit.Dp,
    onClick: (() -> Unit)? = null,
) {
    Box(
        modifier =
            Modifier
                .fillMaxWidth()
                .widthIn(max = MAX_WIDTH_DP.dp)
                .height(height)
                .clip(RoundedCornerShape(8.dp))
                .background(NewTheme.Raised)
                .then(if (onClick != null) Modifier.clickable { onClick() } else Modifier),
        contentAlignment = Alignment.Center,
    ) {
        Text(text, color = NewTheme.TextMuted, fontSize = 12.sp, maxLines = 2, overflow = TextOverflow.Ellipsis)
    }
}

/**
 * An image carried inline as base64 (an assistant image part). Decoding runs
 * off the main thread and the tile shows loading and unavailable states.
 */
@Composable
fun InlineChatImage(
    data: String,
    contentDescription: String? = null,
) {
    val key = ChatImageLoader.inlineKey(data)
    var attempt by remember(data) { mutableIntStateOf(0) }
    val load by produceState<ImageLoad>(ImageLoad.Loading, data, attempt) {
        value = ChatImageLoader.loadInline(data)?.let { ImageLoad.Ready(it) } ?: ImageLoad.Failed
    }
    var preview by remember { mutableStateOf<Any?>(null) }
    ChatImageSlot(
        load,
        key,
        contentDescription,
        onClick = { preview = it },
        failedLabel = "Image unavailable — tap to retry",
        onRetry = { attempt++ },
    )
    preview?.let { ImagePreviewDialog(image = it, onDismiss = { preview = null }) }
}

/**
 * One inline chat image that holds its final size from the first frame.
 *
 * A list row that grows when its image arrives moves everything below it, and
 * moves the saved scroll position with it. So the slot is sized from the
 * image's remembered pixel size, and a first-time image shows a placeholder of
 * fixed height instead of collapsing to nothing and then jumping open.
 */
@Composable
internal fun ChatImageSlot(
    load: ImageLoad,
    key: String,
    contentDescription: String?,
    onClick: (Any) -> Unit,
    failedLabel: String = "Image unavailable",
    onRetry: (() -> Unit)? = null,
) {
    when (load) {
        ImageLoad.Failed -> {
            ImageNotice(failedLabel, FAILED_HEIGHT_DP, onClick = onRetry)
        }

        ImageLoad.Loading -> {
            ImageNotice("Loading image…", UNKNOWN_HEIGHT_DP)
        }

        is ImageLoad.Ready -> {
            val density = LocalDensity.current
            var size by remember(key) { mutableStateOf(ChatImageLoader.sizeOf(key)) }
            // Keyed on the model too, so a refetched image (retry) gets a fresh decode attempt.
            var failed by remember(key, load.model) { mutableStateOf(false) }
            if (failed) {
                ImageNotice(failedLabel, FAILED_HEIGHT_DP, onClick = onRetry)
                return
            }
            AsyncImage(
                model =
                    ImageRequest
                        .Builder(LocalContext.current)
                        .data(load.model)
                        .memoryCacheKey(key)
                        .decoderFactory(SvgDecoder.Factory())
                        .build(),
                contentDescription = contentDescription,
                contentScale = ContentScale.Fit,
                onError = { result ->
                    android.util.Log.w("ChatImageLoader", "decode image $key failed", result.result.throwable)
                    failed = true
                },
                onSuccess = { state ->
                    val image = state.result.image
                    ChatImageLoader.rememberSize(key, image.width, image.height)
                    if (size == null) size = image.width to image.height
                },
                modifier = Modifier.tileSize(size, density).clickable { onClick(load.model) },
            )
        }
    }
}

private fun Modifier.tileSize(
    size: Pair<Int, Int>?,
    density: Density,
): Modifier {
    if (size == null) {
        return fillMaxWidth().widthIn(max = MAX_WIDTH_DP.dp).heightIn(min = UNKNOWN_HEIGHT_DP, max = MAX_HEIGHT_DP.dp)
    }
    val (w, h) = size
    val widthDp = w / density.density
    val heightDp = h / density.density
    val scale = minOf(1f, MAX_WIDTH_DP / widthDp, MAX_HEIGHT_DP / heightDp)
    return widthIn(max = (widthDp * scale).dp).aspectRatio(w.toFloat() / h)
}
