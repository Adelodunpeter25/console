package com.console.mobile.feature.chat

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.console.mobile.AppContainer
import com.console.mobile.core.util.getFileName
import com.console.mobile.SharedNative
import com.console.mobile.ui.components.FileIcon
import com.console.mobile.ui.components.common.new.BaseSheet
import com.console.mobile.ui.components.common.new.InlineEmptyState
import io.github.lyxnx.compose.ui.tablericons.TablerIcons
import io.github.lyxnx.compose.ui.tablericons.outline.FileDiff
import com.console.mobile.ui.components.common.new.LoadingState
import com.console.mobile.ui.components.common.new.SectionCard
import com.console.mobile.ui.theme.NewTheme
import console.v1.SessionFileChange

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
    var loading by remember(change) { mutableStateOf(change.diff_text.isNullOrEmpty()) }
    var error by remember(change) { mutableStateOf<String?>(null) }

    LaunchedEffect(change, sessionId) {
        if (!change.diff_text.isNullOrEmpty()) {
            diffText = change.diff_text
            loading = false
            error = null
            return@LaunchedEffect
        }
        loading = true
        diffText = null
        error = null
        try {
            val d = AppContainer.sessionRepository.loadChangeDiff(sessionId, change.path, change.turn_index)
            diffText = d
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
            !diffText.isNullOrEmpty() -> {
                DiffView(
                    diff = SharedNative.parseDiff(diffText ?: ""),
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
