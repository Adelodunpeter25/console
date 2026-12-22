package com.console.mobile.feature.chat.markdown

import android.net.Uri
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalClipboardManager
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.console.mobile.ui.components.common.new.ActionRow
import com.console.mobile.ui.components.common.new.BaseSheet
import com.console.mobile.ui.components.common.new.SectionCard
import com.console.mobile.ui.components.common.new.SectionDivider
import com.console.mobile.ui.theme.NewTheme
import io.github.lyxnx.compose.ui.tablericons.TablerIcons
import io.github.lyxnx.compose.ui.tablericons.outline.Copy
import io.github.lyxnx.compose.ui.tablericons.outline.World

/** http, https, ws and wss links: the ones desktop gives Copy URL / Open in browser. */
fun isWebLink(url: String): Boolean {
    val link = url.trimStart()
    return listOf("http://", "https://", "ws://", "wss://").any { link.startsWith(it, ignoreCase = true) }
}

/**
 * Bottom sheet with Copy URL / Open in browser for a long-pressed web link.
 * Open goes through the app's link handler, the same path as a tap, so a
 * ws/wss link opens its http/https page.
 */
@Composable
fun WebLinkSheet(
    url: String?,
    onDismiss: () -> Unit,
) {
    val target = url ?: return

    @Suppress("DEPRECATION")
    val clipboard = LocalClipboardManager.current
    val uriHandler = LocalUriHandler.current
    val host = runCatching { Uri.parse(target).host }.getOrNull()?.ifBlank { null }
    BaseSheet(onDismiss = onDismiss, title = host ?: "Link") {
        Text(
            target,
            color = NewTheme.TextMuted,
            fontSize = 13.sp,
            maxLines = 3,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.padding(start = 4.dp, bottom = 12.dp),
        )
        SectionCard {
            ActionRow(icon = TablerIcons.Outline.Copy, title = "Copy URL") {
                onDismiss()
                clipboard.setText(AnnotatedString(target))
            }
            SectionDivider()
            ActionRow(icon = TablerIcons.Outline.World, title = "Open in browser") {
                onDismiss()
                uriHandler.openUri(target)
            }
        }
    }
}
