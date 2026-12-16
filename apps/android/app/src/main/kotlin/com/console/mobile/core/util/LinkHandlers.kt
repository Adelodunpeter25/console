package com.console.mobile.core.util

import android.app.Activity
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.util.Log
import androidx.browser.customtabs.CustomTabsIntent
import androidx.compose.ui.platform.UriHandler

private const val LOG_TAG = "ConsoleLinks"

/** Routes transcript links through Chrome, the way MCP sign-in links do. */
class ConsoleUriHandler(
    private val context: Context,
    private val openFile: (String) -> Unit = {},
) : UriHandler {
    override fun openUri(uri: String) {
        val file = filePathFromLink(uri)
        if (file != null) {
            openFile(file)
        } else {
            openInBrowser(context, asBrowserUrl(uri))
        }
    }
}

/** Browsers cannot navigate WebSocket URLs; open the matching HTTP page instead. */
private fun asBrowserUrl(url: String): String =
    when {
        url.startsWith("ws://", ignoreCase = true) -> "http://" + url.removePrefix("ws://")
        url.startsWith("wss://", ignoreCase = true) -> "https://" + url.removePrefix("wss://")
        else -> url
    }

/** Opens a link in the same Custom Tab flow the MCP and provider sign-ins use. */
fun openInBrowser(
    context: Context,
    url: String,
) {
    val tab =
        CustomTabsIntent
            .Builder()
            .setShowTitle(true)
            .build()
    if (context !is Activity) {
        tab.intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
    }
    runCatching { tab.launchUrl(context, Uri.parse(url)) }
        .onFailure { Log.w(LOG_TAG, "no app handles $url") }
}
