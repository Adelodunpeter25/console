package com.console.mobile.feature.chat.html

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
import androidx.compose.material3.IconButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.console.mobile.core.util.openInBrowser
import com.console.mobile.data.model.HtmlArtifact
import com.console.mobile.ui.components.common.new.OverflowMenu
import com.console.mobile.ui.components.common.new.OverflowMenuItem
import com.console.mobile.ui.theme.NewTheme
import io.github.lyxnx.compose.ui.tablericons.TablerIcons
import io.github.lyxnx.compose.ui.tablericons.outline.Code
import io.github.lyxnx.compose.ui.tablericons.outline.DotsVertical
import io.github.lyxnx.compose.ui.tablericons.outline.Maximize
import io.github.lyxnx.compose.ui.tablericons.outline.World

/** Tallest inline frame: pages measured taller than this are capped here and
 *  opened full screen from the card menu instead of building one huge layer. */
private const val INLINE_MAX_HEIGHT_DP = 1600

/**
 * The inline WebView draws through a software layer (see [HtmlPreviewWebView]),
 * and Android draws nothing at all for a software layer bigger than about one
 * screen ("too large to fit into a software layer"). So the inline frame is
 * never taller than the screen; taller pages are cut off and open full screen.
 */
@Composable
internal fun inlineWebViewMaxHeightDp(cap: Int): Int = minOf(cap, LocalConfiguration.current.screenHeightDp.takeIf { it > 0 } ?: cap)

/**
 * Transcript card for a `render` tool result. Renders the page live in a
 * sandboxed WebView; the menu opens it full screen or in the code editor.
 */
@Composable
fun HtmlResultCard(
    artifact: HtmlArtifact,
    sessionId: String = "",
    live: Boolean = false,
    expandedHtml: MutableMap<String, Boolean> = remember { mutableStateMapOf() },
    onOpenPreview: (HtmlArtifact) -> Unit,
    onOpenEditor: (String) -> Unit,
    modifier: Modifier = Modifier,
) {
    val displayTitle = artifact.title.ifBlank { artifact.path.substringAfterLast('/') }
    var menuOpen by remember { mutableStateOf(false) }
    // Held by the open chat, so it survives the card scrolling away and the run
    // ending, and resets when the chat is closed and reopened.
    LaunchedEffect(live) {
        if (live && artifact.path !in expandedHtml) expandedHtml[artifact.path] = true
    }
    val expanded = expandedHtml[artifact.path] ?: false
    val maxHeight = inlineWebViewMaxHeightDp(INLINE_MAX_HEIGHT_DP)
    val context = LocalContext.current
    // Sized to the page so it never scrolls inside the card; the hint is only
    // used until the page reports its real height.
    var frameHeight by remember(artifact.path) {
        val cached = InlineWebViewCache.cachedHeight(artifact.path)
        val initial =
            when {
                cached != null -> cached.coerceIn(80, INLINE_MAX_HEIGHT_DP)
                artifact.height > 0 -> artifact.height.coerceIn(120, 4000)
                else -> 320
            }
        mutableStateOf(initial)
    }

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
                            .clickable { expandedHtml[artifact.path] = !expanded }
                            .padding(horizontal = 12.dp, vertical = 10.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(10.dp),
                ) {
                    Icon(
                        TablerIcons.Outline.World,
                        contentDescription = null,
                        tint = NewTheme.Accent,
                        modifier = Modifier.size(18.dp),
                    )
                    Text(
                        displayTitle,
                        color = NewTheme.TextPrimary,
                        fontSize = 14.sp,
                        fontWeight = FontWeight.SemiBold,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.weight(1f),
                    )
                    Box {
                        IconButton(onClick = { menuOpen = true }, modifier = Modifier.size(32.dp)) {
                            Icon(
                                TablerIcons.Outline.DotsVertical,
                                contentDescription = "Page options",
                                tint = NewTheme.TextSecondary,
                                modifier = Modifier.size(18.dp),
                            )
                        }
                        OverflowMenu(expanded = menuOpen, onDismissRequest = { menuOpen = false }) {
                            OverflowMenuItem(
                                label = "Open in editor",
                                icon = TablerIcons.Outline.Code,
                                onClick = {
                                    menuOpen = false
                                    onOpenEditor(artifact.path)
                                },
                            )
                            OverflowMenuItem(
                                label = "Open full screen",
                                icon = TablerIcons.Outline.Maximize,
                                onClick = {
                                    menuOpen = false
                                    onOpenPreview(artifact)
                                },
                            )
                        }
                    }
                }
                if (expanded) {
                    Box(
                        modifier =
                            Modifier
                                .fillMaxWidth()
                                .height(frameHeight.coerceAtMost(maxHeight).dp)
                                .background(NewTheme.Card),
                    ) {
                        HtmlPreviewWebView(
                            path = artifact.path,
                            sessionId = sessionId.takeIf { it.isNotBlank() },
                            nestedInList = true,
                            onExternalUrl = { openInBrowser(context, it) },
                            onContentHeight = { frameHeight = it.coerceIn(80, INLINE_MAX_HEIGHT_DP) },
                            // The frame above has the height; the WebView must fill it.
                            // With only fillMaxWidth its Box took a height of 0, since
                            // every child inside it uses matchParentSize, so the page
                            // loaded into a WebView 0 px tall and the card stayed blank.
                            modifier = Modifier.fillMaxSize(),
                        )
                    }
                }
            }
        }
    }
}
