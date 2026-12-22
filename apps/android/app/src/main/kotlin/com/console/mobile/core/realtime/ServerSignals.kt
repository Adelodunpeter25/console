package com.console.mobile.core.realtime

import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.withTimeoutOrNull

/**
 * How often each server-side thing changed, as the event bus reports it, so
 * code waiting on one can refetch when it moves instead of asking on a timer.
 *
 * Read [count] before the fetch and pass it to [awaitChange] after it: a
 * change that lands in between is then never missed.
 */
object ServerSignals {
    private val counts = MutableStateFlow<Map<String, Int>>(emptyMap())

    fun job(id: String) = "job:$id"

    fun session(id: String) = "session:$id"

    fun mcpServer(
        serverId: String,
        id: String,
    ) = "mcp:$serverId:$id"

    fun changed(key: String) {
        counts.update { it + (key to (it[key] ?: 0) + 1) }
    }

    fun count(key: String): Int = counts.value[key] ?: 0

    /** Returns once [key] changes again. The timeout covers a dropped event stream and older servers. */
    suspend fun awaitChange(
        key: String,
        seen: Int,
        timeoutMs: Long,
    ) {
        withTimeoutOrNull(timeoutMs) { counts.first { (it[key] ?: 0) != seen } }
    }
}
