package com.console.mobile.feature.pilot

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import com.console.mobile.ui.components.common.new.EmptyView
import com.console.mobile.ui.components.common.new.PageHeader
import com.console.mobile.ui.components.common.new.PageHeaderHeight
import com.console.mobile.ui.components.common.new.PilotIconVector
import com.console.mobile.ui.theme.NewTheme

/** Pilots: the chats that split work over sessions they start. */
@Composable
fun PilotScreen() {
    Box(modifier = Modifier.fillMaxSize().background(NewTheme.Background)) {
        EmptyView(
            title = "No pilots yet",
            description = "A pilot splits a request over sessions and tells you what came of them.",
            icon = PilotIconVector,
            modifier = Modifier.align(Alignment.Center).padding(top = PageHeaderHeight),
        )
        PageHeader(title = "Pilot", blurred = true, modifier = Modifier.align(Alignment.TopCenter))
    }
}
