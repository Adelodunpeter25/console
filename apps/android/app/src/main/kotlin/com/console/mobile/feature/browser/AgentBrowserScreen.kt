package com.console.mobile.feature.browser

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
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.size
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.lifecycle.compose.LifecycleStartEffect
import com.console.mobile.AppContainer
import com.console.mobile.data.model.AgentBrowserTab
import com.console.mobile.ui.components.common.new.PageHeader
import com.console.mobile.ui.theme.NewTheme
import io.github.lyxnx.compose.ui.tablericons.TablerIcons
import io.github.lyxnx.compose.ui.tablericons.outline.World
import kotlinx.coroutines.isActive
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put

private const val BROWSER_PLAYER_URL = "https://appassets.androidplatform.net/browser/player.html"
private const val BROWSER_PLAYER_ASSET = "browser/player.html"

private class BrowserBridge(
    private val onStatus: (String) -> Unit,
) {
    @JavascriptInterface
    fun postMessage(json: String) {
        try {
            val root = Json.parseToJsonElement(json) as? JsonObject ?: return
            val type = root["type"]?.toString()?.trim('"')
            if (type == "status") {
                val status = root["status"]?.toString()?.trim('"') ?: ""
                onStatus(status)
            }
        } catch (_: Exception) {
        }
    }
}

/** The server's active tab, which follows the agent. */
fun shownBrowserTab(tabs: List<AgentBrowserTab>): AgentBrowserTab? = tabs.firstOrNull { it.active } ?: tabs.firstOrNull()

/**
 * One tab's live picture, view-only. It streams only while composed and the
 * app is on screen: the socket lives in the WebView, which would otherwise
 * keep receiving frames in the background. [pictureWidth] asks for a smaller
 * picture than the full one.
 */
@SuppressLint("SetJavaScriptEnabled")
@Composable
fun AgentBrowserPlayer(
    sessionId: String,
    tabId: String,
    onStatus: (String) -> Unit,
    modifier: Modifier = Modifier,
    paused: Boolean = false,
    pictureWidth: Int? = null,
) {
    val serverId =
        com.console.mobile.ui.components.common.new
            .rememberChatServer()
            .serverId
    val reportStatus by rememberUpdatedState(onStatus)
    var webViewRef by remember { mutableStateOf<WebView?>(null) }
    var pageReady by remember { mutableStateOf(false) }
    var streamUrl by remember(serverId, sessionId, tabId) { mutableStateOf("") }
    LaunchedEffect(serverId, sessionId, tabId) {
        if (serverId == null) return@LaunchedEffect
        runCatching { AppContainer.deviceRepository.getAgentBrowserStreamUrl(serverId, sessionId, tabId, pictureWidth) }
            .onSuccess { streamUrl = it }
            .onFailure { if (isActive) reportStatus("error") }
    }

    LifecycleStartEffect(streamUrl, webViewRef, pageReady, paused) {
        val wv = webViewRef
        if (wv != null && pageReady && streamUrl.isNotBlank() && !paused) {
            val config = buildJsonObject { put("streamUrl", streamUrl) }.toString()
            val escaped = config.replace("\\", "\\\\").replace("'", "\\'")
            wv.evaluateJavascript("window.__consoleBrowser && window.__consoleBrowser.start('$escaped')", null)
        }
        onStopOrDispose {
            if (webViewRef === wv) wv?.evaluateJavascript("window.__consoleBrowser && window.__consoleBrowser.pause()", null)
        }
    }

    AndroidView(
        factory = { ctx ->
            WebView(ctx).apply {
                settings.javaScriptEnabled = true
                settings.domStorageEnabled = true
                settings.mediaPlaybackRequiresUserGesture = false
                settings.cacheMode = WebSettings.LOAD_NO_CACHE
                settings.mixedContentMode = WebSettings.MIXED_CONTENT_ALWAYS_ALLOW
                setBackgroundColor(NewTheme.Background.toArgb())
                addJavascriptInterface(BrowserBridge { s -> reportStatus(s) }, "AndroidBridge")
                webChromeClient =
                    object : WebChromeClient() {
                        override fun onConsoleMessage(consoleMessage: ConsoleMessage): Boolean {
                            Log.d("BrowserPlayer", consoleMessage.message() + " -- From line " + consoleMessage.lineNumber())
                            return true
                        }
                    }
                webViewClient =
                    object : WebViewClient() {
                        override fun shouldInterceptRequest(
                            view: WebView,
                            request: WebResourceRequest,
                        ): WebResourceResponse? {
                            if (request.url.toString() != BROWSER_PLAYER_URL) return null
                            return WebResourceResponse("text/html", "utf-8", view.context.assets.open(BROWSER_PLAYER_ASSET))
                        }

                        override fun onPageFinished(
                            view: WebView,
                            url: String?,
                        ) {
                            if (url == BROWSER_PLAYER_URL) pageReady = true
                        }
                    }
                loadUrl(BROWSER_PLAYER_URL)
                webViewRef = this
            }
        },
        onRelease = { wv ->
            webViewRef = null
            pageReady = false
            wv.destroy()
        },
        modifier = modifier,
    )
}

/** The live player for the active tab, shared by the full-screen route and the chat's bottom sheet. */
@Composable
fun AgentBrowserContent(
    sessionId: String,
    tabs: List<AgentBrowserTab>,
    modifier: Modifier = Modifier,
) {
    val tabId = shownBrowserTab(tabs)?.id
    var streamStatus by remember(tabId) { mutableStateOf("idle") }
    var hasPicture by remember(tabId) { mutableStateOf(false) }

    Box(modifier = modifier.fillMaxSize().background(NewTheme.Background), contentAlignment = Alignment.Center) {
        if (tabId == null) {
            Column(horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(10.dp)) {
                Icon(TablerIcons.Outline.World, contentDescription = null, tint = NewTheme.TextMuted, modifier = Modifier.size(30.dp))
                Text("No browser tab is open in this chat yet.", color = NewTheme.TextSecondary, fontSize = 13.sp)
            }
            return@Box
        }
        AgentBrowserPlayer(
            sessionId,
            tabId,
            onStatus = {
                streamStatus = it
                if (it == "streaming") hasPicture = true
            },
            modifier = Modifier.fillMaxSize(),
        )
        // Hides the web page's own loading spinner until there is a picture.
        if (!hasPicture) Box(modifier = Modifier.fillMaxSize().background(NewTheme.Background))
        if (streamStatus != "streaming") {
            val msg =
                when (streamStatus) {
                    "idle", "connecting" -> "Connecting to browser…"
                    "disconnected" -> "Browser stream disconnected. Retrying…"
                    else -> streamStatus
                }
            Text(text = msg, color = if (streamStatus == "disconnected" || streamStatus == "error") NewTheme.Danger else NewTheme.TextSecondary, fontSize = 13.sp)
        }
    }
}

@Composable
fun AgentBrowserScreen(
    sessionId: String,
    modifier: Modifier = Modifier,
    onBack: (() -> Unit)? = null,
) {
    val server =
        com.console.mobile.ui.components.common.new
            .rememberChatServer()
    var tabs by remember(sessionId) { mutableStateOf<List<AgentBrowserTab>>(emptyList()) }
    val tabsTick by AppContainer.chatStateHolder.agentBrowserTabsTick.collectAsState()
    LaunchedEffect(sessionId, tabsTick) {
        val fetched =
            runCatching {
                AppContainer.chatServerRouter.awaitApiFor(sessionId)?.getAgentBrowserTabs(sessionId)
            }.getOrNull()
        if (fetched != null) tabs = fetched
    }
    Column(modifier = modifier.fillMaxSize().background(NewTheme.Background)) {
        PageHeader(title = "Agent browser", subtitle = server.name, onBack = onBack)
        AgentBrowserContent(
            sessionId = sessionId,
            tabs = tabs,
            modifier = Modifier.weight(1f).fillMaxWidth(),
        )
    }
}
