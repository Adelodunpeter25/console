package com.console.mobile.feature.devices

import android.annotation.SuppressLint
import android.util.Log
import android.webkit.ConsoleMessage
import android.webkit.JavascriptInterface
import android.webkit.WebChromeClient
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebSettings
import android.webkit.WebView
import android.webkit.WebViewClient
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.LoadingIndicator
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.console.mobile.AppContainer
import com.console.mobile.data.model.displayName
import com.console.mobile.data.model.isBooted
import com.console.mobile.data.model.isBooting
import com.console.mobile.ui.components.common.new.EmptyView
import com.console.mobile.ui.components.common.new.HeaderIconButton
import com.console.mobile.ui.components.common.new.PageHeader
import com.console.mobile.ui.components.common.new.TintPill
import com.console.mobile.ui.components.common.new.TonalIconButton
import com.console.mobile.ui.theme.NewTheme
import console.v1.DeviceDescriptor
import io.github.lyxnx.compose.ui.tablericons.TablerIcons
import io.github.lyxnx.compose.ui.tablericons.outline.ChevronDown
import io.github.lyxnx.compose.ui.tablericons.outline.DeviceMobile
import io.github.lyxnx.compose.ui.tablericons.outline.Home
import io.github.lyxnx.compose.ui.tablericons.outline.PlayerPlay
import io.github.lyxnx.compose.ui.tablericons.outline.PlayerStop
import io.github.lyxnx.compose.ui.tablericons.outline.Refresh
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put

private class AndroidBridge(
    private val onStatus: (String) -> Unit,
) {
    @JavascriptInterface
    fun postMessage(json: String) {
        try {
            val root =
                kotlinx.serialization.json.Json
                    .parseToJsonElement(json) as? kotlinx.serialization.json.JsonObject ?: return
            val type = root["type"]?.toString()?.trim('"')
            if (type == "status") {
                val status = root["status"]?.toString()?.trim('"') ?: ""
                onStatus(status)
            }
        } catch (_: Exception) {
        }
    }
}

@SuppressLint("SetJavaScriptEnabled")
@Composable
fun DevicesScreen(
    modifier: Modifier = Modifier,
    onBack: (() -> Unit)? = null,
) {
    val repo = AppContainer.deviceRepository
    val server =
        com.console.mobile.ui.components.common.new
            .rememberChatServer()
    val serverId = server.serverId
    val devices by repo.devices.collectAsStateWithLifecycle()
    val isLoading by repo.isLoading.collectAsStateWithLifecycle()
    val scope = rememberCoroutineScope()

    var selectedDevice by remember { mutableStateOf<DeviceDescriptor?>(null) }
    var streamStatus by remember { mutableStateOf("idle") }
    var isBooting by remember { mutableStateOf(false) }
    var isStopping by remember { mutableStateOf(false) }
    var webViewRef by remember { mutableStateOf<WebView?>(null) }
    // The player page defines window.__consoleDevice only once it has loaded;
    // calling start() before then is a silent no-op, so wait for this.
    var pageReady by remember { mutableStateOf(false) }
    var dropdownExpanded by remember { mutableStateOf(false) }

    LaunchedEffect(serverId) {
        selectedDevice = null
        serverId?.let { repo.refreshDevices(it) }
    }

    LaunchedEffect(devices) {
        selectedDevice?.let { cur ->
            val updated = devices.find { it.id == cur.id || it.name == cur.name }
            if (updated != null) {
                selectedDevice = updated
                if (updated.isBooted && isBooting) {
                    isBooting = false
                }
            }
        }
    }

    LaunchedEffect(isBooting) {
        if (isBooting) {
            while (isActive && isBooting) {
                delay(3000)
                serverId?.let { repo.refreshDevices(it) }
            }
        }
    }

    LaunchedEffect(selectedDevice?.id, selectedDevice?.state, webViewRef, pageReady) {
        val wv = webViewRef ?: return@LaunchedEffect
        if (!pageReady) return@LaunchedEffect
        val dev = selectedDevice
        if (dev != null && dev.isBooted) {
            val streamUrl =
                try {
                    repo.getStreamUrl(serverId ?: return@LaunchedEffect, dev.id, dev.platform)
                } catch (e: com.console.mobile.data.api.ApiException) {
                    android.util.Log.w("DevicesScreen", "Device stream not started", e)
                    streamStatus = "Stream unavailable. ${e.message}"
                    return@LaunchedEffect
                }
            val config =
                buildJsonObject {
                    put("streamUrl", streamUrl)
                }.toString()
            val escaped = config.replace("\\", "\\\\").replace("'", "\\'")
            wv.evaluateJavascript("window.__consoleDevice && window.__consoleDevice.start('$escaped')", null)
        } else {
            wv.evaluateJavascript("window.__consoleDevice && window.__consoleDevice.stop()", null)
            streamStatus = "idle"
        }
    }

    Column(
        modifier =
            modifier
                .fillMaxSize()
                .background(NewTheme.Background),
    ) {
        PageHeader(
            title = "Devices",
            subtitle = server.name,
            onBack = onBack,
            actions = {
                // The one device control worth having: on a booted device, send
                // it to its home screen. Everything else lives on the device.
                val booted = selectedDevice?.isBooted == true
                HeaderIconButton(
                    icon = TablerIcons.Outline.Home,
                    contentDescription = "Home",
                    enabled = booted,
                    onClick = {
                        webViewRef?.evaluateJavascript("window.__consoleDevice && window.__consoleDevice.button('home')", null)
                    },
                )
            },
        )
        Row(
            modifier =
                Modifier
                    .fillMaxWidth()
                    .padding(horizontal = 16.dp)
                    .clip(RoundedCornerShape(NewTheme.FieldRadius))
                    .background(NewTheme.Card)
                    .padding(horizontal = 10.dp, vertical = 8.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            Box(modifier = Modifier.weight(1f)) {
                Row(
                    modifier =
                        Modifier
                            .fillMaxWidth()
                            .height(40.dp)
                            .clip(RoundedCornerShape(NewTheme.ChipRadius))
                            .background(NewTheme.Raised)
                            .clickable { dropdownExpanded = true }
                            .padding(horizontal = 12.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Icon(
                        imageVector = TablerIcons.Outline.DeviceMobile,
                        contentDescription = null,
                        tint = NewTheme.TextMuted,
                        modifier = Modifier.size(15.dp),
                    )
                    Spacer(Modifier.width(8.dp))
                    Text(
                        text = selectedDevice?.let { "${it.displayName} · ${it.platform}" } ?: "Select device",
                        color = NewTheme.TextPrimary,
                        fontSize = 12.sp,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.weight(1f),
                    )
                    selectedDevice?.let { dev ->
                        // Same status colours as the chat list: working = accent, ready = green.
                        val badgeColor =
                            when {
                                isBooting -> NewTheme.Accent
                                dev.isBooted -> NewTheme.Success
                                else -> NewTheme.TextMuted
                            }
                        TintPill(
                            if (isBooting) {
                                "Booting"
                            } else if (dev.isBooted) {
                                "Ready"
                            } else {
                                dev.state
                            },
                            badgeColor,
                        )
                        Spacer(Modifier.width(8.dp))
                    }
                    Icon(
                        imageVector = TablerIcons.Outline.ChevronDown,
                        contentDescription = null,
                        tint = NewTheme.TextMuted,
                        modifier = Modifier.size(13.dp),
                    )
                }

                DropdownMenu(
                    expanded = dropdownExpanded,
                    onDismissRequest = { dropdownExpanded = false },
                    modifier = Modifier.background(NewTheme.Raised),
                ) {
                    if (devices.isEmpty()) {
                        DropdownMenuItem(
                            text = { Text("No devices found", color = NewTheme.TextMuted, fontSize = 12.sp) },
                            onClick = { dropdownExpanded = false },
                        )
                    } else {
                        devices.forEach { dev ->
                            DropdownMenuItem(
                                text = {
                                    Row(
                                        modifier = Modifier.fillMaxWidth(),
                                        horizontalArrangement = Arrangement.SpaceBetween,
                                        verticalAlignment = Alignment.CenterVertically,
                                    ) {
                                        Text(
                                            text = "${dev.displayName} · ${dev.platform}",
                                            color = NewTheme.TextPrimary,
                                            fontSize = 12.sp,
                                            fontWeight = if (selectedDevice?.id == dev.id) FontWeight.Bold else FontWeight.Normal,
                                        )
                                        Text(
                                            text = dev.state,
                                            color = if (dev.isBooted) NewTheme.Success else NewTheme.TextMuted,
                                            fontSize = 10.sp,
                                        )
                                    }
                                },
                                onClick = {
                                    selectedDevice = dev
                                    dropdownExpanded = false
                                },
                            )
                        }
                    }
                }
            }

            TonalIconButton(
                onClick = { scope.launch { serverId?.let { repo.refreshDevices(it) } } },
                modifier = Modifier.size(40.dp),
            ) {
                if (isLoading) {
                    LoadingIndicator(modifier = Modifier.size(14.dp), color = NewTheme.TextPrimary)
                } else {
                    Icon(
                        TablerIcons.Outline.Refresh,
                        contentDescription = "Refresh",
                        tint = NewTheme.TextSecondary,
                        modifier = Modifier.size(18.dp),
                    )
                }
            }

            val canBoot = selectedDevice != null && !selectedDevice!!.isBooted && !isBooting && !isStopping
            TonalIconButton(
                onClick = {
                    selectedDevice?.let { dev ->
                        isBooting = true
                        scope.launch {
                            repo.bootDevice(serverId ?: return@launch, dev.id, dev.platform)
                        }
                    }
                },
                enabled = canBoot,
                modifier = Modifier.size(40.dp),
            ) {
                Icon(
                    TablerIcons.Outline.PlayerPlay,
                    contentDescription = "Boot device",
                    tint = if (canBoot) NewTheme.TextPrimary else NewTheme.TextMuted.copy(alpha = 0.4f),
                    modifier = Modifier.size(15.dp),
                )
            }

            val canStop = selectedDevice != null && selectedDevice!!.isBooted && !isStopping
            TonalIconButton(
                onClick = {
                    selectedDevice?.let { dev ->
                        isStopping = true
                        webViewRef?.evaluateJavascript("window.__consoleDevice && window.__consoleDevice.stop()", null)
                        scope.launch {
                            repo.shutdownDevice(serverId ?: return@launch, dev.id, dev.platform)
                            isStopping = false
                        }
                    }
                },
                enabled = canStop,
                modifier = Modifier.size(40.dp),
            ) {
                Icon(
                    TablerIcons.Outline.PlayerStop,
                    contentDescription = "Shut down simulator",
                    tint = if (canStop) NewTheme.Danger else NewTheme.TextMuted.copy(alpha = 0.4f),
                    modifier = Modifier.size(15.dp),
                )
            }
        }

        val dev = selectedDevice
        if (dev == null) {
            EmptyView(
                title = "No device selected",
                description = "Pick an iOS simulator or Android emulator from the dropdown above.",
                icon = TablerIcons.Outline.DeviceMobile,
                modifier = Modifier.fillMaxSize(),
            )
        } else {
            Box(
                modifier = Modifier.fillMaxSize(),
                contentAlignment = Alignment.Center,
            ) {
                AndroidView(
                    factory = { ctx ->
                        WebView(ctx).apply {
                            settings.javaScriptEnabled = true
                            settings.domStorageEnabled = true
                            settings.mediaPlaybackRequiresUserGesture = false
                            settings.cacheMode = WebSettings.LOAD_NO_CACHE
                            // The page is https (secure context, needed for WebCodecs)
                            // but the stream socket is usually plain ws:// on a LAN.
                            settings.mixedContentMode = WebSettings.MIXED_CONTENT_ALWAYS_ALLOW
                            setBackgroundColor(
                                com.console.mobile.ui.theme.NewTheme.Background.value
                                    .toInt(),
                            )
                            addJavascriptInterface(
                                AndroidBridge { s ->
                                    streamStatus = s
                                },
                                "AndroidBridge",
                            )
                            webChromeClient =
                                object : WebChromeClient() {
                                    override fun onConsoleMessage(consoleMessage: ConsoleMessage): Boolean {
                                        Log.d(
                                            "DevicesPlayer",
                                            "${consoleMessage.message()} -- From line ${consoleMessage.lineNumber()} of ${consoleMessage.sourceId()}",
                                        )
                                        return true
                                    }
                                }
                            webViewClient =
                                object : WebViewClient() {
                                    override fun shouldInterceptRequest(
                                        view: WebView,
                                        request: WebResourceRequest,
                                    ): WebResourceResponse? {
                                        if (request.url.toString() != DEVICES_PLAYER_URL) return null
                                        return WebResourceResponse("text/html", "utf-8", view.context.assets.open(DEVICES_PLAYER_ASSET))
                                    }

                                    override fun onPageFinished(
                                        view: WebView,
                                        url: String?,
                                    ) {
                                        if (url == DEVICES_PLAYER_URL) pageReady = true
                                    }
                                }
                            loadUrl(DEVICES_PLAYER_URL)
                            webViewRef = this
                        }
                    },
                    onRelease = { wv ->
                        wv.destroy()
                        if (webViewRef === wv) webViewRef = null
                        pageReady = false
                        streamStatus = "idle"
                    },
                    modifier = Modifier.fillMaxSize(),
                )
                StreamStatusOverlay(device = dev, status = streamStatus, isBooting = isBooting)
            }
        }
    }

    DisposableEffect(Unit) {
        onDispose {
            webViewRef?.evaluateJavascript("window.__consoleDevice && window.__consoleDevice.stop()", null)
        }
    }
}

/** Human-readable stream state, so a dead stream isn't just a blank panel. */
@Composable
private fun StreamStatusOverlay(
    device: DeviceDescriptor,
    status: String,
    isBooting: Boolean,
) {
    val message =
        when {
            isBooting -> "Booting ${device.displayName}…"
            !device.isBooted -> "${device.displayName} is not running. Tap play to boot it."
            status == "streaming" -> null
            status == "idle" || status == "ready" || status == "connecting" -> "Connecting…"
            status == "waiting for video" -> "Waiting for video…"
            status == "disconnected" -> "Stream disconnected. Retrying…"
            else -> status
        } ?: return
    val isError = status == "disconnected" || status.contains("unavailable") || status.contains("error")
    Box(modifier = Modifier.fillMaxSize().padding(24.dp), contentAlignment = Alignment.Center) {
        Text(
            text = message,
            color = if (isError) NewTheme.Danger else NewTheme.TextSecondary,
            fontSize = 13.sp,
        )
    }
}
