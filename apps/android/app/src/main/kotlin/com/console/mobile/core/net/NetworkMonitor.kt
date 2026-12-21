package com.console.mobile.core.net

import android.content.Context
import android.net.ConnectivityManager
import android.net.Network
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.withTimeoutOrNull

/**
 * "Offline" only delays a retry this much: a server on the phone itself, its
 * hotspot or a tunnel answers without the phone having a default network.
 */
private const val MAX_OFFLINE_WAIT_MS = 15_000L

/** The phone's default network: whether there is one, and when it changed. */
object NetworkMonitor {
    private val _online = MutableStateFlow(true)
    val online: StateFlow<Boolean> = _online.asStateFlow()

    /** Goes up each time the phone gets a network it was not already on. */
    private val _changes = MutableStateFlow(0)
    val changes: StateFlow<Int> = _changes.asStateFlow()

    private var manager: ConnectivityManager? = null
    private var current: Network? = null

    fun start(context: Context) {
        val cm = context.getSystemService(Context.CONNECTIVITY_SERVICE) as? ConnectivityManager ?: return
        manager = cm
        current = cm.activeNetwork
        _online.value = current != null
        try {
            cm.registerDefaultNetworkCallback(
                object : ConnectivityManager.NetworkCallback() {
                    // Both run on the system's one callback thread.
                    override fun onAvailable(network: Network) {
                        val isNew = network != current
                        current = network
                        _online.value = true
                        if (isNew) _changes.value += 1
                    }

                    override fun onLost(network: Network) {
                        if (network != current) return
                        current = null
                        _online.value = false
                    }
                },
            )
        } catch (e: RuntimeException) {
            android.util.Log.w("NetworkMonitor", "Network changes will not be noticed", e)
            _online.value = true
        }
    }

    /** Whether the network in use charges for data (mobile data, a metered hotspot). */
    fun isMetered(): Boolean = runCatching { manager?.isActiveNetworkMetered }.getOrNull() ?: false

    /**
     * Wait [delayMs] before the next try, but not past the moment the phone
     * gets a network, and a little longer while there is no network at all.
     */
    suspend fun waitForRetry(delayMs: Long) {
        val seen = _changes.value
        withTimeoutOrNull(delayMs) { _changes.first { it != seen } }
        withTimeoutOrNull(MAX_OFFLINE_WAIT_MS) { _online.first { it } }
    }
}
