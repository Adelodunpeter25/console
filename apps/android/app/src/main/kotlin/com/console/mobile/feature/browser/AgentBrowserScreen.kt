package com.console.mobile.feature.browser

import android.annotation.SuppressLint
import android.content.Context
import android.content.ContextWrapper
import android.util.Log
import android.view.MotionEvent
import android.webkit.ConsoleMessage
import android.webkit.JavascriptInterface
import android.webkit.WebChromeClient
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebSettings
import android.webkit.WebView
import android.webkit.WebViewClient
import androidx.activity.ComponentActivity
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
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
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleStartEffect
import com.console.mobile.AppContainer
import com.console.mobile.data.model.AgentBrowserTab
import com.console.mobile.ui.components.common.new.ActionButton
import com.console.mobile.ui.components.common.new.ActionButtonKind
import com.console.mobile.ui.components.common.new.PageHeader
import com.console.mobile.ui.theme.NewTheme
import io.github.lyxnx.compose.ui.tablericons.TablerIcons
import io.github.lyxnx.compose.ui.tablericons.outline.ArrowLeft
import io.github.lyxnx.compose.ui.tablericons.outline.ArrowRight
import io.github.lyxnx.compose.ui.tablericons.outline.Refresh
import io.github.lyxnx.compose.ui.tablericons.outline.World
import kotlinx.coroutines.isActive
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put

private const val BROWSER_PLAYER_URL = "https://appassets.androidplatform.net/browser/player.html"
private const val BROWSER_PLAYER_ASSET = "browser/player.html"

/** Who is driving the page, as the server reports it to this viewer. */
enum class BrowserControl { Agent, You, Other }

/** What the player page says about taking control, and a way to ask for it. */
class BrowserControlState {
    var control by mutableStateOf(BrowserControl.Agent)
        internal set
    var error by mutableStateOf<String?>(null)
        internal set

    /** A take or hand back is sent and the server has not answered yet. */
    var pending by mutableStateOf(false)
        internal set
    internal var webView: WebView? = null

    fun take() {
        pending = true
        run("take()")
    }

    fun handBack() {
        pending = true
        run("handBack()")
    }

    fun back() = run("back()")

    fun forward() = run("forward()")

    fun reload() = run("reload()")

    fun go(address: String) = run("go(" + Json.encodeToString(kotlinx.serialization.serializer<String>(), address) + ")")

    fun keyboard(show: Boolean) = run("keyboard($show)")

    private fun run(call: String) {
        webView?.evaluateJavascript("window.__consoleBrowser && window.__consoleBrowser.$call", null)
    }
}

private class BrowserBridge(
    private val onStatus: (String) -> Unit,
    private val onControl: (BrowserControl) -> Unit,
    private val onError: (String) -> Unit,
) {
    @JavascriptInterface
    fun postMessage(json: String) {
        try {
            val root = Json.parseToJsonElement(json) as? JsonObject ?: return
            val text = { name: String -> root[name]?.toString()?.trim('"') ?: "" }
            when (text("type")) {
                "status" -> onStatus(text("status"))
                "control" ->
                    onControl(
                        when (text("state")) {
                            "you" -> BrowserControl.You
                            "other" -> BrowserControl.Other
                            else -> BrowserControl.Agent
                        },
                    )
                "error" -> onError(text("message"))
            }
        } catch (_: Exception) {
        }
    }
}

private tailrec fun Context.activityLifecycle(): Lifecycle? =
    when (this) {
        is ComponentActivity -> lifecycle
        is ContextWrapper -> baseContext.activityLifecycle()
        else -> null
    }

/** The server's active tab, which follows the agent. */
fun shownBrowserTab(tabs: List<AgentBrowserTab>): AgentBrowserTab? = tabs.firstOrNull { it.active } ?: tabs.firstOrNull()

/**
 * One tab's live picture, view-only. It streams only while composed and the
 * app is on screen: the socket lives in the WebView, which would otherwise
 * keep receiving frames in the background. [pictureWidth] asks for a smaller
 * picture than the full one.
 */
@SuppressLint("SetJavaScriptEnabled", "ClickableViewAccessibility")
@Composable
fun AgentBrowserPlayer(
    sessionId: String,
    tabId: String,
    onStatus: (String) -> Unit,
    modifier: Modifier = Modifier,
    paused: Boolean = false,
    pictureWidth: Int? = null,
    controller: BrowserControlState? = null,
) {
    val serverId =
        com.console.mobile.ui.components.common.new
            .rememberChatServer()
            .serverId
    val reportStatus by rememberUpdatedState(onStatus)
    // A stream that ends or reconnects forgets who was driving.
    val onControl by rememberUpdatedState { c: BrowserControl ->
        controller?.let {
            it.control = c
            it.error = null
            it.pending = false
        }
    }
    val onError by rememberUpdatedState { message: String ->
        controller?.let {
            it.error = message
            it.pending = false
        }
    }
    // The server may never answer; do not leave the button waiting.
    LaunchedEffect(controller?.pending) {
        if (controller?.pending == true) {
            kotlinx.coroutines.delay(5000)
            controller.pending = false
        }
    }
    val driving by rememberUpdatedState(controller?.control == BrowserControl.You)
    val latestTabId by rememberUpdatedState(tabId)
    val context = LocalContext.current
    val activityLifecycle = remember(context) { context.activityLifecycle() }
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
            // Control outlives a change of tab, and for a while a trip to another
            // app, which may be where the sign-in code is. Closing gives it back.
            val keep =
                when {
                    activityLifecycle?.currentState?.isAtLeast(Lifecycle.State.STARTED) == false -> "hold"
                    latestTabId != tabId -> "switch"
                    else -> ""
                }
            if (webViewRef === wv) wv?.evaluateJavascript("window.__consoleBrowser && window.__consoleBrowser.pause('$keep')", null)
            controller?.control = BrowserControl.Agent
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
                addJavascriptInterface(
                    BrowserBridge(
                        onStatus = { s -> reportStatus(s) },
                        onControl = { c -> onControl(c) },
                        onError = { m -> onError(m) },
                    ),
                    "AndroidBridge",
                )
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
                // A sheet around the page would take a downward drag for itself.
                setOnTouchListener { view, event ->
                    if (driving && event.actionMasked == MotionEvent.ACTION_DOWN) {
                        view.parent?.requestDisallowInterceptTouchEvent(true)
                    }
                    false
                }
                webViewRef = this
            }
        },
        update = { wv -> controller?.webView = wv },
        onRelease = { wv ->
            if (controller?.webView === wv) controller.webView = null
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
    // Kept across tabs: control belongs to the chat's browser, and so does the player.
    val controller = remember(sessionId) { BrowserControlState() }

    Column(modifier = modifier.fillMaxSize().background(NewTheme.Background)) {
        if (tabId != null) {
            ControlBar(controller, streaming = streamStatus == "streaming", address = shownBrowserTab(tabs)?.url.orEmpty())
        }
        Box(modifier = Modifier.weight(1f).fillMaxWidth(), contentAlignment = Alignment.Center) {
            AgentBrowserPicture(sessionId, tabId, controller, streamStatus, hasPicture, onStatus = {
                streamStatus = it
                if (it == "streaming") hasPicture = true
            })
        }
    }
}

@Composable
private fun ControlBar(
    controller: BrowserControlState,
    streaming: Boolean,
    address: String,
) {
    val control = controller.control
    val line =
        when (control) {
            BrowserControl.You -> "You are in control. The agent waits until you are done."
            BrowserControl.Other -> "Another device is in control."
            BrowserControl.Agent -> "Sign in or solve a check yourself."
        }
    if (control == BrowserControl.You) {
        DrivingBar(controller, address)
        return
    }
    Row(
        modifier = Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Column(modifier = Modifier.weight(1f)) {
            Text(line, color = if (control == BrowserControl.You) NewTheme.TextPrimary else NewTheme.TextSecondary, fontSize = 13.sp)
            controller.error?.let { Text(it, color = NewTheme.Danger, fontSize = 12.sp) }
        }
        ActionButton(
            "Take control",
            { controller.take() },
            kind = ActionButtonKind.Primary,
            compact = true,
            enabled = control == BrowserControl.Agent && streaming && !controller.pending,
            loading = controller.pending,
        )
    }
}

/** What the user has while driving: back, forward, reload, an address, and Hand back. */
@Composable
private fun DrivingBar(
    controller: BrowserControlState,
    address: String,
) {
    // The field follows the page until the user starts typing in it.
    var typed by remember(address) { mutableStateOf(address) }
    Column(modifier = Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(2.dp)) {
            NavIcon(TablerIcons.Outline.ArrowLeft, "Back") { controller.back() }
            NavIcon(TablerIcons.Outline.ArrowRight, "Forward") { controller.forward() }
            NavIcon(TablerIcons.Outline.Refresh, "Reload") { controller.reload() }
            BasicTextField(
                value = typed,
                onValueChange = { typed = it },
                singleLine = true,
                textStyle = TextStyle(color = NewTheme.TextPrimary, fontSize = 14.sp),
                cursorBrush = SolidColor(NewTheme.Accent),
                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Uri, imeAction = ImeAction.Go),
                keyboardActions = KeyboardActions(onGo = { controller.go(typed) }),
                modifier =
                    Modifier
                        .weight(1f)
                        .background(NewTheme.Raised, RoundedCornerShape(NewTheme.InputRadius))
                        .padding(horizontal = 12.dp, vertical = 9.dp),
            )
        }
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            Column(modifier = Modifier.weight(1f)) {
                Text("You are in control. The agent waits until you hand back.", color = NewTheme.TextPrimary, fontSize = 13.sp)
                controller.error?.let { Text(it, color = NewTheme.Danger, fontSize = 12.sp) }
            }
            ActionButton("Keyboard", { controller.keyboard(true) }, compact = true)
            ActionButton(
                "Hand back",
                { controller.handBack() },
                kind = ActionButtonKind.Primary,
                compact = true,
                enabled = !controller.pending,
                loading = controller.pending,
            )
        }
    }
}

@Composable
private fun NavIcon(
    icon: androidx.compose.ui.graphics.vector.ImageVector,
    description: String,
    onClick: () -> Unit,
) {
    IconButton(onClick = onClick, modifier = Modifier.size(36.dp)) {
        Icon(icon, contentDescription = description, tint = NewTheme.TextSecondary, modifier = Modifier.size(20.dp))
    }
}

@Composable
private fun AgentBrowserPicture(
    sessionId: String,
    tabId: String?,
    controller: BrowserControlState,
    streamStatus: String,
    hasPicture: Boolean,
    onStatus: (String) -> Unit,
) {
    Box(modifier = Modifier.fillMaxSize().background(NewTheme.Background), contentAlignment = Alignment.Center) {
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
            onStatus = onStatus,
            modifier = Modifier.fillMaxSize(),
            controller = controller,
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
