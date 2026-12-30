package com.console.mobile.data.repo

import com.console.mobile.core.net.NetworkMonitor
import console.v1.DeviceActionRequest
import console.v1.DeviceDescriptor
import console.v1.DeviceDiagnostics
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.withContext
import java.net.URLEncoder

class DeviceRepository(
    private val servers: SettingsServers,
) {
    private fun api(serverId: String) = servers.requireConnection(serverId).api

    private val _devices = MutableStateFlow<List<DeviceDescriptor>>(emptyList())
    val devices: StateFlow<List<DeviceDescriptor>> = _devices.asStateFlow()

    private val _isLoading = MutableStateFlow(false)
    val isLoading: StateFlow<Boolean> = _isLoading.asStateFlow()

    private val _error = MutableStateFlow<String?>(null)
    val error: StateFlow<String?> = _error.asStateFlow()

    suspend fun refreshDevices(serverId: String): Result<List<DeviceDescriptor>> =
        withContext(Dispatchers.IO) {
            _isLoading.value = true
            _error.value = null
            try {
                val list = api(serverId).getDevices()
                _devices.value = list
                _isLoading.value = false
                Result.success(list)
            } catch (e: Exception) {
                val msg = e.message ?: "Failed to load devices"
                _error.value = msg
                _isLoading.value = false
                Result.failure(e)
            }
        }

    suspend fun getDiagnostics(serverId: String): Result<DeviceDiagnostics> =
        withContext(Dispatchers.IO) {
            try {
                Result.success(api(serverId).getDeviceDiagnostics())
            } catch (e: Exception) {
                Result.failure(e)
            }
        }

    suspend fun bootDevice(
        serverId: String,
        id: String,
        platform: String,
    ): Result<Unit> =
        withContext(Dispatchers.IO) {
            try {
                api(serverId).bootDevice(id, platform)
                Result.success(Unit)
            } catch (e: Exception) {
                Result.failure(e)
            }
        }

    suspend fun shutdownDevice(
        serverId: String,
        id: String,
        platform: String,
    ): Result<Unit> =
        withContext(Dispatchers.IO) {
            try {
                api(serverId).shutdownDevice(id, platform)
                refreshDevices(serverId)
                Result.success(Unit)
            } catch (e: Exception) {
                Result.failure(e)
            }
        }

    suspend fun interact(
        serverId: String,
        id: String,
        platform: String,
        action: DeviceActionRequest,
    ): Result<Unit> =
        withContext(Dispatchers.IO) {
            try {
                api(serverId).interactDevice(id, platform, action)
                Result.success(Unit)
            } catch (e: Exception) {
                Result.failure(e)
            }
        }

    /**
     * Builds the WebSocket URL for live H.264 streaming.
     *
     * The player page opens the socket from a webview, which cannot attach an
     * Authorization header, so the device token rides in the query string —
     * the server accepts it there for this upgrade only.
     */
    suspend fun getStreamUrl(
        serverId: String,
        id: String,
        platform: String,
    ): String =
        withContext(Dispatchers.IO) {
            val connection = servers.requireConnection(serverId)
            val base = connection.baseUrl().trimEnd('/')
            val wsBase =
                if (base.startsWith("https://", ignoreCase = true)) {
                    "wss://" + base.substring(8)
                } else if (base.startsWith("http://", ignoreCase = true)) {
                    "ws://" + base.substring(7)
                } else {
                    base
                }
            val encId = URLEncoder.encode(id, "UTF-8")
            val encPlat = URLEncoder.encode(platform, "UTF-8")
            val token =
                connection
                    .authToken()
                    ?.takeIf { it.isNotBlank() }
                    ?.let { "&token=" + URLEncoder.encode(it, "UTF-8") }
                    .orEmpty()
            // Phone screens and mobile links: 720px at 3 Mbps is plenty.
            "$wsBase/api/devices/$encId/stream?platform=$encPlat&max_size=720&bitrate=3000000$token"
        }

    /** WebSocket URL for the host desktop stream; the token rides the query like [getStreamUrl]. */
    suspend fun getComputerStreamUrl(serverId: String): String =
        withContext(Dispatchers.IO) {
            val connection = servers.requireConnection(serverId)
            val base = connection.baseUrl().trimEnd('/')
            val wsBase =
                if (base.startsWith("https://", ignoreCase = true)) {
                    "wss://" + base.substring(8)
                } else if (base.startsWith("http://", ignoreCase = true)) {
                    "ws://" + base.substring(7)
                } else {
                    base
                }
            val token =
                connection
                    .authToken()
                    ?.takeIf { it.isNotBlank() }
                    ?.let { "&token=" + URLEncoder.encode(it, "UTF-8") }
                    .orEmpty()
            // A metered connection gets the smaller, slower picture; older servers ignore the flag.
            val saver = if (NetworkMonitor.isMetered()) "1" else "0"
            "$wsBase/api/computer/ws?saver=$saver$token"
        }

    private val viewerId =
        "android-" +
            java.util.UUID
                .randomUUID()
                .toString()
                .take(8)

    /** WebSocket URL for a chat's agent browser stream; the token rides the query like [getComputerStreamUrl]. */
    suspend fun getAgentBrowserStreamUrl(
        serverId: String,
        sessionId: String,
        tabId: String? = null,
        pictureWidth: Int? = null,
    ): String =
        withContext(Dispatchers.IO) {
            val connection = servers.requireConnection(serverId)
            val base = connection.baseUrl().trimEnd('/')
            val wsBase =
                if (base.startsWith("https://", ignoreCase = true)) {
                    "wss://" + base.substring(8)
                } else if (base.startsWith("http://", ignoreCase = true)) {
                    "ws://" + base.substring(7)
                } else {
                    base
                }
            val params = mutableListOf<String>()
            connection
                .authToken()
                ?.takeIf { it.isNotBlank() }
                ?.let { params.add("token=" + URLEncoder.encode(it, "UTF-8")) }
            if (!tabId.isNullOrBlank()) {
                params.add("tab=" + URLEncoder.encode(tabId, "UTF-8"))
            }
            if (pictureWidth != null) {
                params.add("width=$pictureWidth")
            }
            // Names this phone to the server, so control survives a reconnect. The
            // card is a viewer of its own: it must not keep the sheet's control.
            val viewer = if (pictureWidth != null) "$viewerId-card" else viewerId
            params.add("viewer=" + URLEncoder.encode(viewer, "UTF-8"))
            val qs = if (params.isEmpty()) "" else "?" + params.joinToString("&")
            "$wsBase/api/sessions/$sessionId/browser/ws$qs"
        }
}
