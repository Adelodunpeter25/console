package com.console.mobile.feature.chat.visual

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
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
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.console.mobile.core.util.chatImagePath
import com.console.mobile.data.repo.ChatImageLoader
import com.console.mobile.ui.components.ImagePreviewDialog
import com.console.mobile.ui.theme.NewTheme

/** The chat an image is shown in, so its file is read from that chat's own server. */
val LocalChatSessionId = androidx.compose.runtime.compositionLocalOf<String?> { null }

/**
 * A workspace image for chat. When the card carries a session-store ref the
 * bytes are fetched by ref, so they survive the workspace file being moved or
 * deleted; otherwise the path is resolved against the session cwd and fetched
 * through the authenticated fs raw endpoint, then decoded by Coil.
 */
@Composable
fun WorkspaceImage(
    path: String,
    alt: String?,
    modifier: Modifier = Modifier,
    ref: String? = null,
) {
    val trimmed = path.trim()
    val isData = trimmed.startsWith("data:", ignoreCase = true)
    val isDirectModel =
        trimmed.startsWith("http://", ignoreCase = true) ||
            trimmed.startsWith("https://", ignoreCase = true) ||
            isData
    val absPath = if (isDirectModel) trimmed else (chatImagePath(trimmed) ?: trimmed)
    val chatId = LocalChatSessionId.current
    val byRef = ref != null && chatId != null
    val key =
        when {
            byRef -> ChatImageLoader.sessionRefKey(ref!!)
            !isDirectModel -> ChatImageLoader.workspaceKey(chatId, absPath)
            isData -> ChatImageLoader.dataUriKey(trimmed)
            else -> trimmed
        }
    var attempt by remember(absPath, chatId, ref) { mutableIntStateOf(0) }
    val load by produceState<ImageLoad>(ImageLoad.Loading, absPath, chatId, isDirectModel, isData, ref, attempt) {
        value =
            when {
                ref != null && chatId != null -> {
                    val stored = ChatImageLoader.loadSessionRef(chatId, ref, forceRefresh = attempt > 0)
                    // The path is the fallback when the ref cannot be served.
                    val bytes =
                        stored ?: when {
                            isData -> ChatImageLoader.loadDataUri(trimmed)
                            isDirectModel -> null
                            else -> ChatImageLoader.loadWorkspace(chatId, absPath, forceRefresh = attempt > 0)
                        }
                    bytes?.let { ImageLoad.Ready(it) } ?: ImageLoad.Failed
                }

                // Coil has no data: fetcher, so decode the bytes ourselves.
                isData -> {
                    ChatImageLoader.loadDataUri(trimmed)?.let { ImageLoad.Ready(it) } ?: ImageLoad.Failed
                }

                isDirectModel -> {
                    ImageLoad.Ready(trimmed)
                }

                else -> {
                    ChatImageLoader.loadWorkspace(chatId, absPath, forceRefresh = attempt > 0)?.let { ImageLoad.Ready(it) }
                        ?: ImageLoad.Failed
                }
            }
    }
    val caption = alt?.takeIf { it.isNotBlank() }.orEmpty()
    var preview by remember { mutableStateOf<Any?>(null) }
    val fileName = if (isData) "Image" else absPath.substringAfterLast('/').takeIf { it.isNotBlank() } ?: "Image"
    val failedLabel = "$fileName couldn't load — tap to retry"

    Column(modifier = modifier.fillMaxWidth().padding(vertical = 8.dp), horizontalAlignment = Alignment.CenterHorizontally) {
        ChatImageSlot(
            load,
            key,
            caption,
            onClick = { preview = it },
            failedLabel = failedLabel,
            onRetry = { attempt++ },
        )
        if (caption.isNotBlank()) {
            Text(
                caption,
                color = NewTheme.TextMuted,
                fontSize = 12.sp,
                textAlign = TextAlign.Center,
                modifier = Modifier.fillMaxWidth().padding(top = 4.dp),
            )
        }
    }
    preview?.let { ImagePreviewDialog(image = it, onDismiss = { preview = null }) }
}
