package com.console.mobile.feature.chat.html

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import com.console.mobile.ui.components.common.new.PageHeader
import com.console.mobile.ui.theme.NewTheme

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
    val headerTitle = title.ifBlank { path.substringAfterLast('/') }

    Column(modifier = Modifier.fillMaxSize().background(NewTheme.Background)) {
        PageHeader(
            title = headerTitle,
            subtitle = path.substringAfterLast('/'),
            onBack = onBack,
        )
        HtmlPreviewWebView(
            path = path,
            modifier = Modifier.weight(1f).fillMaxWidth(),
            onExternalUrl = onOpenExternalUrl,
        )
    }
}
