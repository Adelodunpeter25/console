package com.console.mobile.data.store

import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.console.mobile.data.repo.pickSettingsServer
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow

/**
 * Which server the Settings pages are showing. It is only what the picker on
 * those pages last chose: it is not where chats go and it gates nothing. It is
 * remembered across launches through [persist], and when it names a server that
 * is no longer saved the first saved server is used.
 */
class SettingsSelectionHolder(
    initial: String? = null,
    private val persist: (String?) -> Unit = {},
) {
    private val _selected = MutableStateFlow(initial)
    val selected: StateFlow<String?> = _selected.asStateFlow()

    fun select(serverId: String?) {
        _selected.value = serverId
        persist(serverId)
    }
}

/** The server the Settings pages show right now, or null when no server is saved. */
@Composable
fun settingsServerId(
    selection: SettingsSelectionHolder,
    environments: EnvironmentsState,
): String? {
    val selected by selection.selected.collectAsStateWithLifecycle()
    return pickSettingsServer(selected, environments.environments.map { it.id })
}
