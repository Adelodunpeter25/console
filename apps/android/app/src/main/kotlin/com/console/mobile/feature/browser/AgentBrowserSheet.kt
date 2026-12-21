package com.console.mobile.feature.browser

import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import com.console.mobile.data.model.AgentBrowserTab
import com.console.mobile.ui.components.common.new.BaseSheet

/**
 * The Watch Browser pill's surface: the live player inside the shared
 * bottom sheet, opened fully expanded (skipPartiallyExpanded) so watching
 * is immediate; dragging down dismisses it and stops the stream.
 */
@Composable
fun AgentBrowserSheet(
    sessionId: String,
    tabs: List<AgentBrowserTab>,
    pickedTabId: String?,
    onPickTab: (String) -> Unit,
    onDismiss: () -> Unit,
) {
    BaseSheet(
        onDismiss = onDismiss,
        title = "Agent browser",
        scrollable = false,
        skipPartiallyExpanded = true,
    ) {
        AgentBrowserContent(
            sessionId = sessionId,
            tabs = tabs,
            pickedTabId = pickedTabId,
            onPickTab = onPickTab,
            modifier = Modifier.fillMaxSize(),
        )
    }
}
