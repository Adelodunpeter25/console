package com.console.mobile.ui.components.common.new

import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.console.mobile.AppContainer
import com.console.mobile.data.store.settingsServerId
import com.console.mobile.ui.components.picker.ServerPickerSheet

/** The server a screen that acts on one server is showing, and the control to change it. */
class ServerChoice(val serverId: String?, val name: String?, val canChange: Boolean, val open: () -> Unit)

/**
 * For the screens reached from the nav bar (Computer, Devices): they act on one
 * server, so they have a selector. It shares the Settings pages' remembered
 * choice, which is only a starting point and gates nothing.
 */
@Composable
fun rememberServerChoice(sheetHost: @Composable (open: Boolean, close: () -> Unit) -> Unit = { _, _ -> }): ServerChoice {
    val envState by AppContainer.environmentsStateHolder.state.collectAsStateWithLifecycle()
    val serverId = settingsServerId(AppContainer.settingsSelection, envState)
    var open by remember { mutableStateOf(false) }
    if (open) {
        ServerPickerSheet(
            servers = envState.environments,
            selectedId = serverId,
            onDismiss = { open = false },
            onSelect = { env ->
                AppContainer.settingsSelection.select(env.id)
                open = false
            },
        )
    }
    return ServerChoice(
        serverId = serverId,
        name = envState.environments.firstOrNull { it.id == serverId }?.name,
        canChange = envState.environments.size > 1,
        open = { open = true },
    )
}
