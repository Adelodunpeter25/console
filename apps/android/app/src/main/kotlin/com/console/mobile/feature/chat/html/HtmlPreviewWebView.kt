package com.console.mobile.feature.chat.html

import android.annotation.SuppressLint
import android.graphics.Color
import android.view.MotionEvent
import android.view.View
import android.view.ViewGroup
import android.webkit.JavascriptInterface
import android.webkit.WebResourceError
import android.webkit.WebResourceRequest
import android.webkit.WebSettings
import android.webkit.WebView
import android.webkit.WebViewClient
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.size
import androidx.compose.material3.ExperimentalMaterial3ExpressiveApi
import androidx.compose.material3.LoadingIndicator
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import com.console.mobile.AppContainer
import com.console.mobile.ui.components.common.new.InlineEmptyState
import com.console.mobile.ui.theme.NewTheme
import io.github.lyxnx.compose.ui.tablericons.TablerIcons
import io.github.lyxnx.compose.ui.tablericons.outline.AlertTriangle
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.atomic.AtomicReference

private const val HTML_PAGE_PATH = "/api/fs/file/html"

/**
 * Process-lifetime cache of measured page heights. WebViews are deliberately
 * not cached: the same path can be shown inline, in the full-screen preview,
 * and in the Files tab at once, and a single WebView cannot belong to several
 * Compose owners. Reusing one left the other owner with a detached view, which
 * looked like a blank card that only worked after reopening full screen.
 */
internal object InlineWebViewCache {
    private val heights = ConcurrentHashMap<String, Int>()

    fun cachedHeight(path: String): Int? = heights[path]

    fun recordHeight(
        path: String,
        height: Int,
    ) {
        heights[path] = height
    }
}

/**
 * Sandboxed WebView for rendering workspace HTML pages served by
 * `/api/fs/file/html`. File/content access and DOM storage are disabled;
 * external links are handed off to [onExternalUrl] instead of navigating
 * inside the preview.
 *
 * [modifier] must give the preview a height (fillMaxSize, a fixed height, a
 * weight): everything inside fills the parent, so nothing here gives it one,
 * and a modifier with only a width lays the WebView out 0 px tall.
 */
@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@SuppressLint("SetJavaScriptEnabled")
@Composable
fun HtmlPreviewWebView(
    path: String,
    modifier: Modifier = Modifier,
    sessionId: String? = null,
    onExternalUrl: ((String) -> Unit)? = null,
    nestedInList: Boolean = false,
    onContentHeight: ((Int) -> Unit)? = null,
) {
    // The page is served by the server the chat lives on. Callers in a chat pass
    // their own session explicitly; the Files tab and the preview route have no
    // chat of their own, so they fall back to the chat currently selected.
    val localChatId = com.console.mobile.feature.chat.visual.LocalChatSessionId.current
    val chatId =
        sessionId?.takeIf { it.isNotBlank() }
            ?: localChatId
            ?: AppContainer.appStateHolder.state.value.selectedSessionId
    // Null when no saved server can serve this chat, or its address cannot be
    // turned into a URL (an iroh server whose tunnel is not up yet). Composing
    // with no URL shows a placeholder below instead of throwing: this composable
    // first runs when a collapsed card is expanded, so a throw here is a crash
    // on tap, with the card itself looking perfectly fine until then.
    val pageUrl =
        remember(path, chatId) {
            runCatching {
                val serverId = AppContainer.chatServerRouter.serverOrDefault(chatId)
                val api = serverId?.let { AppContainer.settingsServers.api(it) } ?: return@runCatching null
                api.fsHtmlUrl(path, theme = "dark")
            }.getOrNull()
        }
    val basePage = remember(pageUrl) { pageUrl?.substringBefore('#') }
    var loading by remember(path, chatId) { mutableStateOf(true) }
    var loadFailed by remember(path, chatId) { mutableStateOf(pageUrl == null) }

    val heightCallback = remember { AtomicReference(onContentHeight) }
    val externalCallback = remember { AtomicReference(onExternalUrl) }
    Box(modifier = modifier) {
        if (pageUrl == null) {
            InlineEmptyState(
                title = "Page unavailable",
                description = "No saved server can serve this page right now.",
                icon = TablerIcons.Outline.AlertTriangle,
                iconTint = NewTheme.Danger,
                modifier = Modifier.fillMaxSize(),
            )
            return@Box
        }
        AndroidView(
            modifier = Modifier.matchParentSize(),
            factory = { context ->
                // The Activity context, like every other WebView in the app: an
                // application-context WebView cannot show popups or dialogs the
                // page asks for and is the wrong owner for a view this screen creates.
                WebView(context).apply {
                    layoutParams =
                        ViewGroup.LayoutParams(
                            ViewGroup.LayoutParams.MATCH_PARENT,
                            ViewGroup.LayoutParams.MATCH_PARENT,
                        )
                    setBackgroundColor(Color.TRANSPARENT)
                    // The page backgrounds itself; a transparent WebView in a list
                    // draws through a hardware functor layer, and the first draw of a
                    // freshly expanded card crashes libhwui on this device
                    // (SkSurface::getCanvas null deref). Software layer keeps the
                    // same appearance and takes that path out.
                    setLayerType(View.LAYER_TYPE_SOFTWARE, null)
                    if (nestedInList) {
                        // The card is sized to the page, so the page itself never scrolls
                        // and every drag belongs to the chat list.
                        isVerticalScrollBarEnabled = false
                        isHorizontalScrollBarEnabled = false
                        overScrollMode = View.OVER_SCROLL_NEVER
                        setOnTouchListener { _, event -> event.actionMasked == MotionEvent.ACTION_MOVE }
                        addJavascriptInterface(
                            object {
                                @JavascriptInterface
                                fun postMessage(message: String) {
                                    val height =
                                        runCatching {
                                            org.json
                                                .JSONObject(message)
                                                .getJSONObject("params")
                                                .getInt("height")
                                        }.getOrNull() ?: return
                                    InlineWebViewCache.recordHeight(path, height)
                                    post { heightCallback.get()?.invoke(height) }
                                }
                            },
                            "ConsoleHost",
                        )
                    }
                    configurePreviewSettings(settings)
                    webViewClient =
                        object : WebViewClient() {
                            override fun onPageStarted(
                                view: WebView,
                                url: String?,
                                favicon: android.graphics.Bitmap?,
                            ) {
                                loading = true
                                loadFailed = false
                            }

                            override fun onPageFinished(
                                view: WebView,
                                url: String?,
                            ) {
                                loading = false
                            }

                            override fun onReceivedError(
                                view: WebView,
                                request: WebResourceRequest,
                                error: WebResourceError,
                            ) {
                                if (request.isForMainFrame) {
                                    loading = false
                                    loadFailed = true
                                }
                            }

                            override fun onReceivedHttpError(
                                view: WebView,
                                request: WebResourceRequest,
                                errorResponse: android.webkit.WebResourceResponse,
                            ) {
                                if (request.isForMainFrame) {
                                    loading = false
                                    loadFailed = true
                                }
                            }

                            override fun shouldOverrideUrlLoading(
                                view: WebView,
                                request: WebResourceRequest,
                            ): Boolean {
                                val target = request.url.toString()
                                if (target.substringBefore('#') == basePage) return false
                                // The server redirects the token URL to a single-use ticket
                                // URL; cancelling that leaves the preview blank.
                                if (request.isRedirect &&
                                    request.url.path == HTML_PAGE_PATH &&
                                    request.url.authority ==
                                    android.net.Uri
                                        .parse(pageUrl)
                                        .authority
                                ) {
                                    return false
                                }
                                // An inline card renders without being asked, so only a
                                // tap may take the user out of the chat.
                                if (nestedInList && !request.hasGesture()) return true
                                externalCallback.get()?.invoke(target)
                                return true
                            }
                        }
                    tag = pageUrl
                    loadUrl(pageUrl)
                }
            },
            update = { view ->
                heightCallback.set(onContentHeight)
                externalCallback.set(onExternalUrl)
                if (view.tag != pageUrl) {
                    view.tag = pageUrl
                    loading = true
                    loadFailed = false
                    view.loadUrl(pageUrl)
                }
            },
            onRelease = { view ->
                // Detach callbacks and stop any in-flight load before destroy:
                // a page still loading when its card collapses or scrolls away
                // must not keep posting height/link events into a dead owner.
                // No loadUrl here: navigating a view that is leaving the window
                // races its first draw on the RenderThread and crashes it inside
                // libhwui drawing the stale functor (SkSurface::getCanvas).
                runCatching {
                    view.webViewClient = WebViewClient()
                    view.stopLoading()
                    view.clearHistory()
                    view.removeJavascriptInterface("ConsoleHost")
                    view.destroy()
                }
            },
        )
        if (loadFailed) {
            InlineEmptyState(
                title = "Page failed to load",
                description = "Check the connection and try again.",
                icon = TablerIcons.Outline.AlertTriangle,
                iconTint = NewTheme.Danger,
                modifier = Modifier.fillMaxSize(),
            )
        } else if (loading) {
            Box(modifier = Modifier.matchParentSize(), contentAlignment = Alignment.Center) {
                LoadingIndicator(color = NewTheme.TextMuted, modifier = Modifier.size(24.dp))
            }
        }
    }
}

@SuppressLint("SetJavaScriptEnabled")
private fun configurePreviewSettings(settings: WebSettings) {
    settings.apply {
        javaScriptEnabled = true
        domStorageEnabled = false
        allowFileAccess = false
        allowContentAccess = false
        mixedContentMode = WebSettings.MIXED_CONTENT_NEVER_ALLOW
        cacheMode = WebSettings.LOAD_DEFAULT
        setSupportMultipleWindows(false)
        setSupportZoom(true)
        builtInZoomControls = true
        displayZoomControls = false
        loadsImagesAutomatically = true
    }
}
