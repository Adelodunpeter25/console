package com.console.mobile.core.realtime

import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update

/**
 * Per-server resume cursors for `GET /api/events?since=`.
 *
 * The session-list fetch reports the server sequence it read before building
 * the list; opening the stream from that value replays anything written in
 * between. A server with no cursor yet has no stream, so nothing can be missed
 * before the first list lands.
 */
class EventBusCursors {
    private val _state = MutableStateFlow<Map<String, Long>>(emptyMap())
    val state: StateFlow<Map<String, Long>> = _state.asStateFlow()

    fun get(serverId: String): Long? = _state.value[serverId]

    /** Advance a cursor, never backwards. */
    fun note(serverId: String, seq: Long?) {
        if (seq == null || seq <= 0) return
        _state.update { current ->
            val held = current[serverId]
            if (held != null && held >= seq) current else current + (serverId to seq)
        }
    }

    /** A reset says the old cursor is meaningless; replace it outright. */
    fun reset(serverId: String, seq: Long) {
        _state.update { it + (serverId to seq) }
    }

    fun clear(serverId: String) {
        _state.update { it - serverId }
    }
}
