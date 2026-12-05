package com.console.mobile.feature.chat.html

import android.annotation.SuppressLint
import android.graphics.Color
import android.view.MotionEvent
import android.view.View
import android.view.ViewGroup
import android.webkit.JavascriptInterface
import android.webkit.WebResourceRequest
import android.webkit.WebSettings
import android.webkit.WebView
import android.webkit.WebViewClient
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.viewinterop.AndroidView
import com.console.mobile.AppContainer
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.atomic.AtomicReference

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

    fun recordHeight(path: String, height: Int) {
        heights[path] = height
    }
}

/**
 * Sandboxed WebView for rendering workspace HTML pages served by
 * `/api/fs/file/html`. File/content access and DOM storage are disabled;
 * external links are handed off to [onExternalUrl] instead of navigating
 * inside the preview.
 */
@SuppressLint("SetJavaScriptEnabled")
@Composable
fun HtmlPreviewWebView(
    path: String,
    modifier: Modifier = Modifier,
    onExternalUrl: ((String) -> Unit)? = null,
    nestedInList: Boolean = false,
    onContentHeight: ((Int) -> Unit)? = null,
) {
    // The page is served by the server the chat lives on. Inside a chat that is the
    // chat the card is drawn in; from the Files tab or the preview route it is the
    // chat currently selected.
    val chatId = com.console.mobile.feature.chat.visual.LocalChatSessionId.current
        ?: AppContainer.appStateHolder.state.value.selectedSessionId
    val pageUrl = remember(path, chatId) {
        val serverId = AppContainer.chatServerRouter.serverOrDefault(chatId)
        val api = serverId?.let { AppContainer.settingsServers.api(it) }
            ?: error("No server is saved")
        api.fsHtmlUrl(path, theme = "dark")
    }
    val basePage = remember(pageUrl) { pageUrl.substringBefore('#') }

    val heightCallback = remember { AtomicReference(onContentHeight) }
    val externalCallback = remember { AtomicReference(onExternalUrl) }
    AndroidView(
        modifier = modifier,
        factory = { context ->
            WebView(context.applicationContext).apply {
                layoutParams = ViewGroup.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT,
                    ViewGroup.LayoutParams.MATCH_PARENT,
                )
                setBackgroundColor(Color.TRANSPARENT)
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
                                val height = runCatching {
                                    org.json.JSONObject(message).getJSONObject("params").getInt("height")
                                }.getOrNull() ?: return
                                InlineWebViewCache.recordHeight(path, height)
                                post { heightCallback.get()?.invoke(height) }
                            }
                        },
                        "ConsoleHost",
                    )
                }
                configurePreviewSettings(settings)
                webViewClient = object : WebViewClient() {
                    override fun shouldOverrideUrlLoading(
                        view: WebView,
                        request: WebResourceRequest,
                    ): Boolean {
                        val target = request.url.toString()
                        if (target.substringBefore('#') == basePage) return false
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
                view.loadUrl(pageUrl)
            }
        },
        onRelease = { view ->
            (view.parent as? ViewGroup)?.removeView(view)
            view.destroy()
        },
    )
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