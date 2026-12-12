package com.console.mobile.core.realtime

import com.console.mobile.SharedNative
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update

/**
 * Per-server resume cursors for `GET /api/events?since=`.
 *
 * The session-list fetch reports the server sequence it read before building
 * the list; opening the stream from that value replays anything written in
 * between. A server with no cursor yet (it was down at launch) still opens a
 * stream, starting from now, and fetches its list on connect; that list's seq
 * then seeds the cursor.
 */
class EventBusCursors {
    private val _state = MutableStateFlow<Map<String, Long>>(emptyMap())
    val state: StateFlow<Map<String, Long>> = _state.asStateFlow()

    fun get(serverId: String): Long? = _state.value[serverId]

    /** Advance a cursor, never backwards. */
    fun note(
        serverId: String,
        seq: Long?,
    ) {
        _state.update { current ->
            val advanced = SharedNative.cursorAdvance(current[serverId], seq)
            if (advanced == null || advanced == current[serverId]) current else current + (serverId to advanced)
        }
    }

    /** A reset says the old cursor is meaningless; replace it outright. */
    fun reset(
        serverId: String,
        seq: Long,
    ) {
        _state.update { it + (serverId to SharedNative.cursorReset(seq)) }
    }

    fun clear(serverId: String) {
        _state.update { it - serverId }
    }
}
