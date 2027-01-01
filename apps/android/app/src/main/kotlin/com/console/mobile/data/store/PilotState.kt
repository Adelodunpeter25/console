package com.console.mobile.data.store

import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update

/** Which servers have the Pilot experiment on. The Pilot tab shows while any does. */
object PilotAvailability {
    private val byServer = MutableStateFlow<Map<String, Boolean>>(emptyMap())
    val servers: StateFlow<Map<String, Boolean>> = byServer.asStateFlow()

    fun set(serverId: String, enabled: Boolean) {
        byServer.update { it + (serverId to enabled) }
    }
}

const val PILOT_FEATURE_ID = "pilot"
