package com.console.mobile.feature.chat.html

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import com.console.mobile.ui.components.common.new.PageHeader
import com.console.mobile.ui.theme.NewTheme

/** Display name for an HTML artifact: the title, or the file name without its
 *  .html suffix, so the header and card never show a raw filename. */
internal fun htmlArtifactDisplayName(path: String, title: String): String {
    val name = title.ifBlank { path.substringAfterLast('/') }
    return name.removeSuffix(".html").removeSuffix(".htm").ifBlank { name }
}

/**
 * Full-screen sandboxed preview for a rendered HTML page, with the option to
 * open it in the system browser.
 */
@Composable
fun HtmlPreviewScreen(
    path: String,
    title: String,
    onBack: () -> Unit,
    onOpenExternalUrl: (String) -> Unit,
) {
    val headerTitle = htmlArtifactDisplayName(path, title)

    Column(modifier = Modifier.fillMaxSize().background(NewTheme.Background)) {
        PageHeader(
            title = headerTitle,
            onBack = onBack,
        )
        HtmlPreviewWebView(
            path = path,
            modifier = Modifier.weight(1f).fillMaxWidth(),
            onExternalUrl = onOpenExternalUrl,
        )
    }
}
