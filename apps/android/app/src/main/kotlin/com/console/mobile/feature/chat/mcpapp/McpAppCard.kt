package com.console.mobile.feature.chat.mcpapp

import android.annotation.SuppressLint
import android.view.MotionEvent
import android.view.View
import android.view.ViewGroup
import android.webkit.JavascriptInterface
import android.webkit.WebResourceRequest
import android.webkit.WebSettings
import android.webkit.WebView
import android.webkit.WebViewClient
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.DisableSelection
import androidx.compose.material3.Icon
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import com.console.mobile.AppContainer
import com.console.mobile.core.util.openInBrowser
import com.console.mobile.data.api.ConsoleApi
import com.console.mobile.data.model.McpAppArtifact
import com.console.mobile.feature.chat.html.inlineWebViewMaxHeightDp
import com.console.mobile.ui.theme.NewTheme
import io.github.lyxnx.compose.ui.tablericons.TablerIcons
import io.github.lyxnx.compose.ui.tablericons.outline.Package
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import org.json.JSONObject
import java.security.SecureRandom

private const val MAX_HEIGHT_DP = 640
private const val DEFAULT_HEIGHT_DP = 360

/** Origin the host page is loaded under. It is never fetched; it only keeps
 *  the page off the server's own origin. */
private const val HOST_BASE_URL = "https://mcp-app.console.invalid/"

private fun newNonce(): String {
    val bytes = ByteArray(16)
    SecureRandom().nextBytes(bytes)
    return bytes.joinToString("") { "%02x".format(it) }
}

/**
 * Transcript card for a tool result an MCP App renders. The server builds a
 * host page that frames the app's `ui://` view in a sandboxed iframe under
 * the view's own CSP; it is fetched here with the normal auth headers and
 * loaded as an HTML string, so the third-party view never sees a token.
 */
@Composable
fun McpAppCard(
    artifact: McpAppArtifact,
    cardKey: String,
    sessionId: String = "",
    live: Boolean = false,
    expandedCards: MutableMap<String, Boolean> = remember { mutableStateMapOf() },
    modifier: Modifier = Modifier,
    callId: String = "",
    resultMessageId: String? = null,
) {
    LaunchedEffect(live) {
        if (live && cardKey !in expandedCards) expandedCards[cardKey] = true
    }
    val expanded = expandedCards[cardKey] ?: false

    DisableSelection {
        Surface(
            modifier =
                modifier
                    .fillMaxWidth()
                    .padding(vertical = 6.dp),
            color = NewTheme.Card,
            shape = RoundedCornerShape(NewTheme.CardRadius),
            border = BorderStroke(1.dp, NewTheme.Divider),
        ) {
            Column {
                Row(
                    modifier =
                        Modifier
                            .fillMaxWidth()
                            .clickable { expandedCards[cardKey] = !expanded }
                            .padding(horizontal = 12.dp, vertical = 10.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(10.dp),
                ) {
                    Icon(
                        TablerIcons.Outline.Package,
                        contentDescription = null,
                        tint = NewTheme.Accent,
                        modifier = Modifier.size(18.dp),
                    )
                    Text(
                        "${artifact.tool} app",
                        color = NewTheme.TextPrimary,
                        fontSize = 14.sp,
                        fontWeight = FontWeight.SemiBold,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.weight(1f),
                    )
                    Text(
                        artifact.serverId,
                        color = NewTheme.TextSecondary,
                        fontSize = 12.sp,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
                if (expanded) {
                    McpAppView(
                        artifact = artifact,
                        sessionId = sessionId,
                        callId = callId,
                        resultMessageId = resultMessageId,
                    )
                }
            }
        }
    }
}

@Composable
private fun McpAppView(
    artifact: McpAppArtifact,
    sessionId: String,
    callId: String,
    resultMessageId: String?,
) {
    val localChatId = com.console.mobile.feature.chat.visual.LocalChatSessionId.current
    val chatId =
        sessionId.takeIf { it.isNotBlank() }
            ?: localChatId
            ?: AppContainer.appStateHolder.state.value.selectedSessionId
    val api: ConsoleApi? =
        remember(chatId) {
            runCatching {
                AppContainer.chatServerRouter
                    .serverOrDefault(chatId)
                    ?.let { AppContainer.settingsServers.api(it) }
            }.getOrNull()
        }
    val nonce = remember(artifact) { newNonce() }
    var page by remember(artifact) { mutableStateOf<String?>(null) }
    var error by remember(artifact) {
        mutableStateOf<String?>(if (api == null) "No saved server can serve this app right now." else null)
    }
    val maxHeight = inlineWebViewMaxHeightDp(MAX_HEIGHT_DP)
    var frameHeight by remember(artifact) { mutableStateOf(DEFAULT_HEIGHT_DP.coerceAtMost(maxHeight)) }
    val scope = rememberCoroutineScope()

    LaunchedEffect(artifact, api) {
        if (api == null || page != null) return@LaunchedEffect
        val request =
            buildJsonObject {
                put("serverId", artifact.serverId)
                put("tool", artifact.tool)
                put("resourceUri", artifact.resourceUri)
                put("theme", "dark")
                put("platform", "mobile")
                put("maxHeight", maxHeight)
                put("nonce", nonce)
                put("toolInput", artifact.toolInput ?: JsonNull)
                put("toolResult", artifact.toolResult ?: JsonNull)
                // History pages leave large payloads out; the server reads them by id.
                put("sessionId", chatId)
                put("messageId", resultMessageId)
                put("callId", callId)
            }
        runCatching { api.mcpAppView(request.toString()) }
            .onSuccess { page = it }
            .onFailure { error = it.message ?: "The app view did not load." }
    }

    Box(
        modifier =
            Modifier
                .fillMaxWidth()
                .height(frameHeight.dp)
                .background(NewTheme.Card),
        contentAlignment = Alignment.Center,
    ) {
        val loaded = page
        when {
            error != null -> {
                Text(
                    "The app view could not load: $error",
                    color = NewTheme.TextSecondary,
                    fontSize = 12.5.sp,
                    modifier = Modifier.padding(12.dp),
                )
            }

            loaded == null -> {
                Text("Loading app…", color = NewTheme.TextSecondary, fontSize = 12.5.sp)
            }

            api != null -> {
                McpAppWebView(
                    page = loaded,
                    nonce = nonce,
                    serverId = artifact.serverId,
                    api = api,
                    scope = scope,
                    onHeight = { frameHeight = it.coerceIn(40, maxHeight) },
                )
            }
        }
    }
}

/**
 * The bridge object is injected into every frame, the sandboxed view
 * included, so each message must carry the per-load nonce the view cannot read.
 */
private class McpAppBridge(
    private val nonce: String,
    private val onMessage: (JSONObject) -> Unit,
) {
    @JavascriptInterface
    fun post(message: String) {
        val msg = runCatching { JSONObject(message) }.getOrNull() ?: return
        if (msg.optString("nonce") != nonce) return
        onMessage(msg)
    }
}

@SuppressLint("SetJavaScriptEnabled")
@Composable
private fun McpAppWebView(
    page: String,
    nonce: String,
    serverId: String,
    api: ConsoleApi,
    scope: CoroutineScope,
    onHeight: (Int) -> Unit,
) {
    AndroidView(
        // Fill the frame McpAppView sizes, rather than leave the height to the
        // WebView's layout params.
        modifier = Modifier.fillMaxSize(),
        factory = { context ->
            WebView(context).apply {
                layoutParams =
                    ViewGroup.LayoutParams(
                        ViewGroup.LayoutParams.MATCH_PARENT,
                        ViewGroup.LayoutParams.MATCH_PARENT,
                    )
                // Drawn normally, not through a software layer. The app runs in a
                // sandboxed iframe inside the host page, and on Android the inline
                // card stayed blank with the software layer while the same page
                // renders on desktop. The libhwui crash the HTML card guards
                // against most likely came from its WebView being laid out 0 px
                // tall; this frame always has a height. An opaque background matching
                // the card keeps the WebView off the transparent draw path.
                setBackgroundColor(NewTheme.Card.toArgb())
                isVerticalScrollBarEnabled = false
                isHorizontalScrollBarEnabled = false
                overScrollMode = View.OVER_SCROLL_NEVER
                setOnTouchListener { _, event -> event.actionMasked == MotionEvent.ACTION_MOVE }
                settings.apply {
                    javaScriptEnabled = true
                    domStorageEnabled = false
                    allowFileAccess = false
                    allowContentAccess = false
                    mixedContentMode = WebSettings.MIXED_CONTENT_NEVER_ALLOW
                    setSupportMultipleWindows(false)
                    setSupportZoom(false)
                }
                webViewClient =
                    object : WebViewClient() {
                        // The host page itself never navigates. Frames are left to
                        // the view's CSP, which already limits where they may load.
                        override fun shouldOverrideUrlLoading(
                            view: WebView,
                            request: WebResourceRequest,
                        ): Boolean = request.isForMainFrame
                    }
                val webView = this
                addJavascriptInterface(
                    McpAppBridge(nonce) { msg ->
                        webView.post { handleHostMessage(webView, msg, serverId, api, scope, onHeight) }
                    },
                    "ConsoleMcpHost",
                )
                loadDataWithBaseURL(HOST_BASE_URL, page, "text/html", "utf-8", null)
            }
        },
        onRelease = { view ->
            runCatching {
                view.webViewClient = WebViewClient()
                view.stopLoading()
                view.removeJavascriptInterface("ConsoleMcpHost")
                view.destroy()
            }
        },
    )
}

private fun handleHostMessage(
    view: WebView,
    msg: JSONObject,
    serverId: String,
    api: ConsoleApi,
    scope: CoroutineScope,
    onHeight: (Int) -> Unit,
) {
    when (msg.optString("kind")) {
        "size" -> {
            onHeight(msg.optInt("height", DEFAULT_HEIGHT_DP))
        }

        "open-link" -> {
            val url = msg.optString("url")
            if (url.startsWith("https://") || url.startsWith("http://")) openInBrowser(view.context, url)
        }

        "rpc" -> {
            val id = msg.optLong("id", -1L).takeIf { it >= 0 } ?: return
            val request =
                JSONObject()
                    .put("serverId", serverId)
                    .put("method", msg.optString("method"))
                    .put("params", msg.optJSONObject("params") ?: JSONObject())
            scope.launch {
                val (ok, payload) =
                    runCatching { api.mcpAppRpc(request.toString()) }.fold(
                        onSuccess = { true to (it ?: JsonNull).toString() },
                        onFailure = { false to JsonPrimitive(it.message ?: "Request failed").toString() },
                    )
                // The card may have closed while the request ran.
                runCatching {
                    view.evaluateJavascript(
                        "window.__consoleMcpHost&&window.__consoleMcpHost.respond($id,$ok,$payload);",
                        null,
                    )
                }
            }
        }
    }
}
