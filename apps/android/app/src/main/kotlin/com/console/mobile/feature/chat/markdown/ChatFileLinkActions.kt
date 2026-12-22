package com.console.mobile.feature.chat.markdown

import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.platform.LocalContext
import com.console.mobile.AppContainer
import com.console.mobile.core.util.downloadToDevice
import com.console.mobile.core.util.stripLineSuffix
import com.console.mobile.ui.components.confirmAlert
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.io.File

/**
 * Remembers Open/Download actions for transcript file links. Open shows the
 * file in the preview sheet; Download writes it to the device Downloads via
 * the server that owns the current chat.
 */
@Composable
fun rememberChatFileLinkActions(serverId: String?): FileLinkActions {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    return remember(serverId, context) {
        FileLinkActions(
            open = { path ->
                AppContainer.appStateHolder.openFileInSheet(
                    stripLineSuffix(path),
                    com.console.mobile.core.util
                        .parseLineSuffix(path),
                )
            },
            reveal = { path ->
                AppContainer.appStateHolder.revealFile(stripLineSuffix(path))
            },
            download = { path ->
                scope.launch {
                    val server =
                        serverId ?: run {
                            confirmAlert("Couldn't download", "No server is saved.")
                            return@launch
                        }
                    try {
                        val clean = stripLineSuffix(path)
                        val name = File(clean).name.ifBlank { "download" }
                        val saved =
                            withContext(Dispatchers.IO) {
                                downloadToDevice(context, name) {
                                    AppContainer.fsRepository.downloadFile(server, clean, it)
                                }
                            }
                        confirmAlert("Downloaded ${saved.displayName}", "Saved to Downloads.")
                    } catch (e: Exception) {
                        confirmAlert("Couldn't download", e.message ?: "Try again.")
                    }
                }
            },
        )
    }
}
