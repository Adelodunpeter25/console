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
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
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
// The page area of the server's 1280x800 browser window.
private val CardHeight = CardWidth * (657f / 1280f)
private val EdgeGap = 10.dp

/**
 * The agent's browser, floating over the chat between [topInset] and
 * [bottomInset]. Drag it to either side, or into the edge to tuck it away
 * behind a small handle; a tucked card does not stream.
 */
@Composable
fun AgentBrowserCard(
    sessionId: String,
    tab: AgentBrowserTab,
    working: Boolean,
    topInset: Dp,
    bottomInset: Dp,
    onOpen: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val tucked = BrowserCards.modes[sessionId] == BrowserCardMode.Tucked
    BoxWithConstraints(modifier = modifier.fillMaxSize().padding(top = topInset, bottom = bottomInset)) {
        // An open keyboard can leave less room than the card needs.
        if (maxHeight < CardHeight) return@BoxWithConstraints
        if (tucked) {
            TuckedHandle(
                onRight = BrowserCards.onRight,
                freeHeight = maxHeight - HandleHeight,
                onClick = { BrowserCards.modes[sessionId] = BrowserCardMode.Open },
            )
        } else {
            FloatingCard(sessionId, tab, working, maxWidth, maxHeight, onOpen)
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
    val shape = if (onRight) RoundedCornerShape(topStart = 14.dp, bottomStart = 14.dp) else RoundedCornerShape(topEnd = 14.dp, bottomEnd = 14.dp)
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
                modifier = Modifier.size(width = 24.dp, height = HandleHeight).clip(shape).background(NewTheme.Raised).border(1.dp, NewTheme.TextMuted.copy(alpha = 0.3f), shape),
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
    onOpen: () -> Unit,
) {
    val density = LocalDensity.current
    val scope = rememberCoroutineScope()
    var status by remember { mutableStateOf("idle") }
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
    LaunchedEffect(areaW, freeH) {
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

    val shape = RoundedCornerShape(16.dp)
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
        AgentBrowserPlayer(sessionId, tab.id, onStatus = { status = it }, modifier = Modifier.fillMaxSize())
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
                            tracker.addPosition(change.uptimeMillis, androidx.compose.ui.geometry.Offset(x.value + change.position.x, y.value + change.position.y))
                        }
                    }
                    .clickable(interactionSource = remember { MutableInteractionSource() }, indication = null, onClickLabel = "Open the browser full size", onClick = onOpen),
        )
        Row(
            modifier =
                Modifier
                    .align(Alignment.BottomStart)
                    .padding(6.dp)
                    .clip(RoundedCornerShape(10.dp))
                    .background(NewTheme.Background.copy(alpha = 0.82f))
                    .padding(horizontal = 8.dp, vertical = 4.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Column {
                Text(site, color = NewTheme.TextPrimary, fontSize = 11.sp, fontWeight = FontWeight.SemiBold, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.widthIn(max = 150.dp))
                Text(
                    when {
                        status != "streaming" -> "Connecting…"
                        working -> "Working"
                        else -> "Live"
                    },
                    color = NewTheme.TextSecondary,
                    fontSize = 10.sp,
                )
            }
        }
        Box(
            modifier =
                Modifier
                    .align(Alignment.TopStart)
                    .size(44.dp)
                    .clickable(interactionSource = remember { MutableInteractionSource() }, indication = null, onClickLabel = "Close") {
                        BrowserCards.modes[sessionId] = BrowserCardMode.Closed
                    },
            contentAlignment = Alignment.Center,
        ) {
            Box(modifier = Modifier.size(26.dp).clip(CircleShape).background(NewTheme.Background.copy(alpha = 0.82f)), contentAlignment = Alignment.Center) {
                Icon(TablerIcons.Outline.X, contentDescription = "Close the browser preview", tint = NewTheme.TextPrimary, modifier = Modifier.size(15.dp))
            }
        }
    }
}

private fun siteLabel(tab: AgentBrowserTab): String =
    runCatching { Uri.parse(tab.url).host }.getOrNull()?.removePrefix("www.")?.takeIf { it.isNotBlank() }
        ?: tab.title.ifBlank { "New tab" }
