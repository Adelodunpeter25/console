package com.console.mobile.feature.chat

import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.console.mobile.AppContainer
import com.console.mobile.SharedNative
import com.console.mobile.core.util.getFileName
import com.console.mobile.ui.components.common.new.BaseSheet
import com.console.mobile.ui.components.common.new.InlineEmptyState
import com.console.mobile.ui.components.common.new.LoadingState
import com.console.mobile.ui.theme.NewTheme
import console.v1.SessionFileChange
import io.github.lyxnx.compose.ui.tablericons.TablerIcons
import io.github.lyxnx.compose.ui.tablericons.outline.FileDiff

/**
 * In-chat modal bottom sheet for inspecting a turn's file change and unified diff.
 */
@Composable
fun ChatDiffSheet(
    change: SessionFileChange?,
    sessionId: String,
    cwd: String?,
    onDismiss: () -> Unit,
) {
    if (change == null) return

    var diffText by remember(change) { mutableStateOf<String?>(change.diff_text) }
    var parsed by remember(change) { mutableStateOf(change.parsed_diff) }
    var loading by remember(change) { mutableStateOf(change.parsed_diff == null && change.diff_text.isNullOrEmpty()) }
    var error by remember(change) { mutableStateOf<String?>(null) }

    LaunchedEffect(change, sessionId) {
        if (change.parsed_diff != null || !change.diff_text.isNullOrEmpty()) {
            diffText = change.diff_text
            parsed = change.parsed_diff
            loading = false
            error = null
            return@LaunchedEffect
        }
        loading = true
        diffText = null
        error = null
        try {
            val d = AppContainer.sessionRepository.loadChangeDiff(sessionId, change.path, change.turn_index)
            diffText = d?.diff_text
            parsed = d?.parsed_diff
        } catch (e: Exception) {
            error = e.message ?: "Failed to load diff."
        } finally {
            loading = false
        }
    }

    BaseSheet(
        onDismiss = onDismiss,
        title = getFileName(change.path),
        containerColor = NewTheme.Black,
    ) {
        when {
            loading -> LoadingState("Loading diff…")
            error != null -> {
                Text(error ?: "Failed to load diff", color = NewTheme.Danger, fontSize = 13.sp, modifier = Modifier.padding(16.dp))
            }
            parsed != null || !diffText.isNullOrEmpty() -> {
                DiffView(
                    diff = parsed?.let { SharedNative.diffFromParsed(it) } ?: SharedNative.parseDiff(diffText ?: ""),
                    filePath = change.path,
                    maxCollapsedLines = DIFF_PREVIEW_LINES,
                    showFileHeader = false,
                )
            }
            else -> {
                InlineEmptyState(
                    title = "No diff for this file",
                    description = "It changed on disk but nothing was recorded to show.",
                    icon = TablerIcons.Outline.FileDiff,
                )
            }
        }
    }
}
