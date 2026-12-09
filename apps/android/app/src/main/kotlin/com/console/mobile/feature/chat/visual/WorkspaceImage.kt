package com.console.mobile.feature.chat.visual

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.produceState
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import coil3.compose.AsyncImage
import coil3.request.ImageRequest
import coil3.svg.SvgDecoder
import com.console.mobile.core.util.chatImagePath
import com.console.mobile.data.repo.ChatImageLoader
import com.console.mobile.ui.components.ImagePreviewDialog
import com.console.mobile.ui.theme.NewTheme

/** The chat an image is shown in, so its file is read from that chat's own server. */
val LocalChatSessionId = androidx.compose.runtime.compositionLocalOf<String?> { null }

/**
 * A workspace image for chat: `path` is resolved against the session cwd and
 * fetched through the authenticated fs raw endpoint, then decoded by Coil.
 * Bounded height, alt caption, and a quiet fallback when the fetch fails.
 */
@Composable
fun WorkspaceImage(path: String, alt: String?, modifier: Modifier = Modifier) {
    val context = LocalContext.current
    val trimmed = path.trim()
    val isData = trimmed.startsWith("data:", ignoreCase = true)
    val isDirectModel = trimmed.startsWith("http://", ignoreCase = true) ||
        trimmed.startsWith("https://", ignoreCase = true) || isData
    val absPath = if (isDirectModel) trimmed else (chatImagePath(trimmed) ?: trimmed)
    val chatId = LocalChatSessionId.current
    val bytes by produceState<ByteArray?>(initialValue = null, absPath, chatId, isDirectModel) {
        value = when {
            isData -> ChatImageLoader.loadDataUri(trimmed)
            isDirectModel -> null
            else -> ChatImageLoader.loadWorkspace(chatId, absPath)
        }
    }
    val caption = alt?.takeIf { it.isNotBlank() }.orEmpty()
    var preview by remember { mutableStateOf<Any?>(null) }

    Column(modifier = modifier.fillMaxWidth().padding(vertical = 8.dp), horizontalAlignment = Alignment.CenterHorizontally) {
        val data: Any? = if (isDirectModel) trimmed else bytes
        if (data != null) {
            AsyncImage(
                model = ImageRequest.Builder(context)
                    .data(data)
                    .memoryCacheKey(
                        when {
                            !isDirectModel -> ChatImageLoader.workspaceKey(chatId, absPath)
                            isData -> ChatImageLoader.dataUriKey(trimmed)
                            else -> trimmed
                        }
                    )
                    .decoderFactory(SvgDecoder.Factory())
                    .build(),
                contentDescription = caption,
                contentScale = ContentScale.Fit,
                modifier = Modifier.widthIn(max = 480.dp).heightIn(max = 360.dp).clickable { preview = data },
            )
            if (caption.isNotBlank()) {
                Text(caption, color = NewTheme.TextMuted, fontSize = 12.sp, textAlign = TextAlign.Center, modifier = Modifier.fillMaxWidth().padding(top = 4.dp))
            }
        } else if (caption.isNotBlank()) {
            Text(caption, color = NewTheme.TextMuted, fontSize = 12.sp, textAlign = TextAlign.Center, modifier = Modifier.fillMaxWidth().padding(vertical = 8.dp))
        }
    }
    preview?.let { ImagePreviewDialog(image = it, onDismiss = { preview = null }) }
}
