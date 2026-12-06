package com.console.mobile.feature.files

import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.gestures.BringIntoViewSpec
import androidx.compose.foundation.gestures.LocalBringIntoViewSpec
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import com.console.mobile.AppContainer
import com.console.mobile.core.util.closestMatch
import com.console.mobile.core.util.isBareFileName
import com.console.mobile.core.util.stripLineSuffix
import com.console.mobile.data.model.FilePreviewKind
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import com.console.mobile.data.model.filePreviewKind
import com.console.mobile.data.store.SheetFile
import com.console.mobile.ui.components.common.new.BaseSheet

/**
 * Selection and focus in a preview must not pull the sheet around mid-drag.
 */
@OptIn(ExperimentalFoundationApi::class)
private val NoBringIntoView = object : BringIntoViewSpec {
    override fun calculateScrollDistance(offset: Float, size: Float, containerSize: Float): Float = 0f
}

/** Preview a single file in a bottom sheet without leaving the current screen. */
@OptIn(ExperimentalFoundationApi::class)
@Composable
fun FilePreviewSheet(
    file: SheetFile,
    onDismiss: () -> Unit,
    onOpenFiles: (path: String, forceEditor: Boolean) -> Unit,
    onOpenHtmlPreview: (path: String) -> Unit,
) {
    val context = rememberFilePreviewContext()
    val preview = rememberFilePreviewState()
    val scope = rememberCoroutineScope()
    var resolvedPath by remember(file.path, context.sessionCwd, context.projectRoot) {
        mutableStateOf(context.resolve(file.path))
    }
    LaunchedEffect(file.path, context.projectRoot, context.sessionCwd, context.serverId, context.sessionId, file.line) {
        val trimmed = file.path.trim()
        val isAbsolute = trimmed.startsWith("/") || trimmed.startsWith("~") || trimmed.startsWith("file://", ignoreCase = true)
        val root = context.projectRoot
        if (!isAbsolute && root == null) return@LaunchedEffect
        var target = context.resolve(file.path)
        val serverId = context.serverId
        if (isBareFileName(file.path) && !trimmed.startsWith("~") && root != null && serverId != null) {
            val name = stripLineSuffix(trimmed)
            val found = withContext(Dispatchers.IO) {
                runCatching { AppContainer.fsRepository.searchFiles(serverId, root, name, 20, false) }
                    .getOrDefault(emptyList())
            }
                .filter { !it.is_dir && it.absolute_path.substringAfterLast('/').equals(name, ignoreCase = true) }
                .map { it.absolute_path }
            if (target !in found) closestMatch(context.sessionCwd ?: root, found)?.let { target = it }
        }
        resolvedPath = target
        preview.select(path = target, context = context, line = file.line)
    }

    val fileName = resolvedPath.substringAfterLast('/')
    val kind = filePreviewKind(fileName)
    BaseSheet(onDismiss = onDismiss, title = fileName, scrollable = false, skipPartiallyExpanded = true, sheetGesturesEnabled = false) {
        CompositionLocalProvider(LocalBringIntoViewSpec provides NoBringIntoView) {
        if (kind == FilePreviewKind.HTML) {
            // A WebView cannot live in this sheet: use the full-screen page or
            // go straight to its source.
            HtmlPreviewCard(
                onFullPreview = { onOpenHtmlPreview(resolvedPath) },
                onEditor = { onOpenFiles(resolvedPath, true) },
            )
        } else {
            // BaseSheet does not scroll here; the preview body owns it. Fill the
            // sheet so it opens full height, like the change-chip diff sheet.
            Box(modifier = Modifier.fillMaxWidth().fillMaxHeight().heightIn(min = 420.dp)) {
                FilePreviewBody(
                    fileName = fileName,
                    path = resolvedPath,
                    kind = kind,
                    state = preview.state,
                    scope = scope,
                    serverId = context.serverId,
                    api = context.api,
                    line = file.line,
                    onZoomImage = { preview.setZoomImage(it) },
                )
            }
        }
        }
    }
}
