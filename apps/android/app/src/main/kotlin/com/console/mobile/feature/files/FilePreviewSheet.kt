package com.console.mobile.feature.files

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import com.console.mobile.data.model.FilePreviewKind
import com.console.mobile.data.model.filePreviewKind
import com.console.mobile.data.store.SheetFile
import com.console.mobile.ui.components.common.new.BaseSheet

/** Preview a single file in a bottom sheet without leaving the current screen. */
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
    val resolvedPath = context.resolve(file.path)
    LaunchedEffect(resolvedPath, context.serverId, context.sessionId, file.line) {
        preview.select(path = resolvedPath, context = context, line = file.line)
    }

    val fileName = resolvedPath.substringAfterLast('/')
    val kind = filePreviewKind(fileName)
    BaseSheet(onDismiss = onDismiss, title = fileName, scrollable = false) {
        if (kind == FilePreviewKind.HTML) {
            // A WebView cannot live in this sheet: use the full-screen page or
            // go straight to its source.
            HtmlPreviewCard(
                onFullPreview = { onOpenHtmlPreview(resolvedPath) },
                onEditor = { onOpenFiles(resolvedPath, true) },
            )
        } else {
            // BaseSheet does not scroll here; the preview body owns it.
            Box(modifier = Modifier.fillMaxWidth().heightIn(min = 240.dp, max = 420.dp)) {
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
