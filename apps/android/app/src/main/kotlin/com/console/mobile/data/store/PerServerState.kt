package com.console.mobile.data.store

import androidx.compose.runtime.Composable
import androidx.compose.runtime.State
import androidx.compose.runtime.remember
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.update

/**
 * One server's slice of some state, held under the server's id. Providers,
 * usage, MCP servers and the like belong to the server they were read from, so
 * they sit side by side instead of being cleared when another server is shown.
 * A server nobody has loaded yet has the default (empty) slice.
 */
class PerServerState<S>(
    private val empty: S,
) {
    private val _all = MutableStateFlow<Map<String, S>>(emptyMap())
    val all: StateFlow<Map<String, S>> = _all.asStateFlow()

    fun get(serverId: String?): S = _all.value[serverId] ?: empty

    fun set(
        serverId: String,
        value: S,
    ) {
        _all.update { it + (serverId to value) }
    }

    fun patch(
        serverId: String,
        fn: (S) -> S,
    ) {
        _all.update { it + (serverId to fn(it[serverId] ?: empty)) }
    }

    fun remove(serverId: String) {
        _all.update { it - serverId }
    }

    fun clear() {
        _all.value = emptyMap()
    }

    /** This server's slice as a flow that only emits when the slice changes. */
    fun flowFor(serverId: String?): Flow<S> = _all.map { it[serverId] ?: empty }.distinctUntilChanged()
}

/** Collect one server's slice in a composable. The slice is the default until that server loads. */
@Composable
fun <S> PerServerState<S>.collectFor(serverId: String?): State<S> {
    val flow = remember(this, serverId) { flowFor(serverId) }
    return flow.collectAsStateWithLifecycle(initialValue = get(serverId))
}
