package com.console.mobile.feature.browser

import android.net.Uri
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.spring
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectDragGestures
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.requiredSize
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.input.pointer.util.VelocityTracker
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.console.mobile.data.model.AgentBrowserTab
import com.console.mobile.ui.theme.NewTheme
import io.github.lyxnx.compose.ui.tablericons.TablerIcons
import io.github.lyxnx.compose.ui.tablericons.outline.ChevronLeft
import io.github.lyxnx.compose.ui.tablericons.outline.ChevronRight
import io.github.lyxnx.compose.ui.tablericons.outline.X
import kotlinx.coroutines.launch
import kotlin.math.roundToInt

enum class BrowserCardMode { Open, Tucked, Closed }

/**
 * Each chat's floating card, outliving the chat screen: a card the user closed
 * stays closed when they come back. A chat with no entry has not shown one yet.
 */
object BrowserCards {
    val modes = mutableStateMapOf<String, BrowserCardMode>()
    var onRight by mutableStateOf(true)

    /** Where the card sits in the free height: 0 at the top, 1 at the bottom. */
    var heightFraction by mutableFloatStateOf(0f)
}

private val CardWidth = 208.dp
private val CardHeight = 132.dp

// The page area of the server's 1280x800 browser window. The picture is wider
// than the card, so the taller card trims its sides instead of adding bars.
private val PictureWidth = CardHeight * (1280f / 657f)

/** Pixels to ask the server for: half its full picture, plenty at this size. */
private const val CardPictureWidth = 640
private val EdgeGap = 10.dp

/**
 * The agent's browser, floating over the chat between [topInset] and
 * [bottomInset]. Drag it to either side, or into the edge to tuck it away
 * behind a small handle. While [hidden], tucked or closed it waits off screen
 * without streaming, keeping its web view so it returns with its picture.
 */
@Composable
fun AgentBrowserCard(
    sessionId: String,
    tab: AgentBrowserTab,
    working: Boolean,
    topInset: Dp,
    bottomInset: Dp,
    hidden: Boolean,
    onOpen: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val mode = BrowserCards.modes[sessionId]
    BoxWithConstraints(modifier = modifier.fillMaxSize().padding(top = topInset, bottom = bottomInset)) {
        // An open keyboard can leave less room than the card needs.
        val fits = maxHeight >= CardHeight
        FloatingCard(sessionId, tab, working, maxWidth, maxHeight, hidden = hidden || !fits || mode != BrowserCardMode.Open, onOpen)
        if (!hidden && fits && mode == BrowserCardMode.Tucked) {
            TuckedHandle(
                onRight = BrowserCards.onRight,
                freeHeight = maxHeight - HandleHeight,
                onClick = { BrowserCards.modes[sessionId] = BrowserCardMode.Open },
            )
        }
    }
}

private val HandleHeight = 72.dp

@Composable
private fun TuckedHandle(
    onRight: Boolean,
    freeHeight: Dp,
    onClick: () -> Unit,
) {
    val shape = if (onRight) RoundedCornerShape(topStart = 8.dp, bottomStart = 8.dp) else RoundedCornerShape(topEnd = 8.dp, bottomEnd = 8.dp)
    Box(modifier = Modifier.fillMaxSize()) {
        // Wider than it looks, so it is easy to hit at the screen edge.
        Box(
            modifier =
                Modifier
                    .align(if (onRight) Alignment.TopEnd else Alignment.TopStart)
                    .offset(y = freeHeight * BrowserCards.heightFraction)
                    .size(width = 44.dp, height = HandleHeight)
                    .clickable(interactionSource = remember { MutableInteractionSource() }, indication = null, onClickLabel = "Show the agent's browser", onClick = onClick),
            contentAlignment = if (onRight) Alignment.CenterEnd else Alignment.CenterStart,
        ) {
            Box(
                modifier =
                    Modifier
                        .size(width = 24.dp, height = HandleHeight)
                        .clip(shape)
                        .background(NewTheme.Raised)
                        .border(1.dp, NewTheme.TextMuted.copy(alpha = 0.3f), shape),
                contentAlignment = Alignment.Center,
            ) {
                Icon(
                    if (onRight) TablerIcons.Outline.ChevronLeft else TablerIcons.Outline.ChevronRight,
                    contentDescription = "Show the agent's browser",
                    tint = NewTheme.TextPrimary,
                    modifier = Modifier.size(18.dp),
                )
            }
        }
    }
}

@Composable
private fun FloatingCard(
    sessionId: String,
    tab: AgentBrowserTab,
    working: Boolean,
    areaWidth: Dp,
    areaHeight: Dp,
    hidden: Boolean,
    onOpen: () -> Unit,
) {
    val density = LocalDensity.current
    val scope = rememberCoroutineScope()
    var status by remember(tab.id) { mutableStateOf("idle") }
    var hasPicture by remember(tab.id) { mutableStateOf(false) }
    val cardW = with(density) { CardWidth.toPx() }
    val areaW = with(density) { areaWidth.toPx() }
    val gap = with(density) { EdgeGap.toPx() }
    val freeH = with(density) { (areaHeight - CardHeight).toPx() }
    val fling = with(density) { 900.dp.toPx() }

    fun restX(right: Boolean) = if (right) areaW - cardW - gap else gap

    // Starts off the edge so it slides in rather than popping over the text.
    val x = remember { Animatable(if (BrowserCards.onRight) areaW else -cardW) }
    val y = remember { Animatable(freeH * BrowserCards.heightFraction) }
    var dragging by remember { mutableStateOf(false) }
    LaunchedEffect(areaW, freeH, hidden) {
        if (hidden) {
            x.snapTo(if (BrowserCards.onRight) areaW + gap else -cardW - gap)
            return@LaunchedEffect
        }
        if (dragging) return@LaunchedEffect
        launch { y.animateTo(freeH * BrowserCards.heightFraction, spring(stiffness = 500f)) }
        x.animateTo(restX(BrowserCards.onRight), spring(stiffness = 400f))
    }

    val settle by rememberUpdatedState { velocityX: Float ->
        dragging = false
        BrowserCards.heightFraction = if (freeH > 0f) (y.value / freeH).coerceIn(0f, 1f) else 0f
        val overRight = x.value + cardW - areaW
        val overLeft = -x.value
        val goesRight = overRight > cardW / 4 || (overRight > -gap && velocityX > fling)
        val goesLeft = overLeft > cardW / 4 || (overLeft > -gap && velocityX < -fling)
        val toRight = if (goesRight || goesLeft) goesRight else x.value + cardW / 2 + velocityX * 0.1f > areaW / 2
        BrowserCards.onRight = toRight
        scope.launch {
            if (goesRight || goesLeft) {
                x.animateTo(if (toRight) areaW else -cardW, spring(stiffness = 700f))
                BrowserCards.modes[sessionId] = BrowserCardMode.Tucked
            } else {
                x.animateTo(restX(toRight), spring(stiffness = 500f))
            }
        }
        Unit
    }

    val shape = RoundedCornerShape(10.dp)
    val site = remember(tab.url, tab.title) { siteLabel(tab) }
    Box(
        modifier =
            Modifier
                .offset { IntOffset(x.value.roundToInt(), y.value.roundToInt()) }
                .size(CardWidth, CardHeight)
                .shadow(12.dp, shape)
                .clip(shape)
                .background(NewTheme.SurfaceContainerLow)
                .border(1.dp, NewTheme.TextMuted.copy(alpha = 0.3f), shape),
    ) {
        AgentBrowserPlayer(
            sessionId,
            tab.id,
            onStatus = {
                status = it
                if (it == "streaming") hasPicture = true
            },
            modifier = Modifier.align(Alignment.Center).requiredSize(PictureWidth, CardHeight),
            paused = hidden,
            pictureWidth = CardPictureWidth,
        )
        // Hides the web page's own loading spinner, which shows as a stray white arc at this size.
        if (!hasPicture) {
            Box(modifier = Modifier.fillMaxSize().background(NewTheme.SurfaceContainerLow), contentAlignment = Alignment.Center) {
                Text("Connecting…", color = NewTheme.TextSecondary, fontSize = 11.sp)
            }
        }
        // Over the WebView, which would otherwise take the touches.
        Box(
            modifier =
                Modifier
                    .fillMaxSize()
                    .pointerInput(freeH, areaW) {
                        val tracker = VelocityTracker()
                        detectDragGestures(
                            onDragStart = {
                                dragging = true
                                tracker.resetTracking()
                            },
                            onDragCancel = { settle(0f) },
                            onDragEnd = { settle(tracker.calculateVelocity().x) },
                        ) { change, amount ->
                            change.consume()
                            scope.launch {
                                x.snapTo(x.value + amount.x)
                                y.snapTo((y.value + amount.y).coerceIn(0f, freeH.coerceAtLeast(0f)))
                            }
                            // The card moves under the finger, so its own coordinates barely change.
                            tracker.addPosition(
                                change.uptimeMillis,
                                androidx.compose.ui.geometry
                                    .Offset(x.value + change.position.x, y.value + change.position.y),
                            )
                        }
                    }.clickable(interactionSource = remember { MutableInteractionSource() }, indication = null, onClickLabel = "Open the browser full size", onClick = onOpen),
        )
        if (hasPicture) {
            Column(
                modifier =
                    Modifier
                        .align(Alignment.BottomStart)
                        .padding(4.dp)
                        .clip(RoundedCornerShape(6.dp))
                        .background(NewTheme.Background.copy(alpha = 0.82f))
                        .padding(horizontal = 6.dp, vertical = 2.dp),
            ) {
                Text(site, color = NewTheme.TextPrimary, fontSize = 10.sp, lineHeight = 12.sp, fontWeight = FontWeight.SemiBold, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.widthIn(max = 130.dp))
                val state =
                    when {
                        status == "disconnected" || status == "error" -> "Reconnecting…"
                        working -> "Working"
                        else -> null
                    }
                if (state != null) {
                    Text(state, color = NewTheme.TextSecondary, fontSize = 9.sp, lineHeight = 11.sp)
                }
            }
        }
        Box(
            modifier =
                Modifier
                    .align(Alignment.TopStart)
                    .size(36.dp)
                    .clickable(interactionSource = remember { MutableInteractionSource() }, indication = null, onClickLabel = "Close") {
                        BrowserCards.modes[sessionId] = BrowserCardMode.Closed
                    },
            contentAlignment = Alignment.Center,
        ) {
            Box(modifier = Modifier.size(20.dp).clip(CircleShape).background(NewTheme.Background.copy(alpha = 0.82f)), contentAlignment = Alignment.Center) {
                Icon(TablerIcons.Outline.X, contentDescription = "Close the browser preview", tint = NewTheme.TextPrimary, modifier = Modifier.size(12.dp))
            }
        }
    }
}

private fun siteLabel(tab: AgentBrowserTab): String =
    runCatching { Uri.parse(tab.url).host }.getOrNull()?.removePrefix("www.")?.takeIf { it.isNotBlank() }
        ?: tab.title.ifBlank { "New tab" }
