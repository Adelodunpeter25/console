package com.console.mobile.feature.chat

import android.view.View
import android.view.ViewTreeObserver
import android.view.inputmethod.InputMethodManager
import androidx.compose.animation.core.FastOutSlowInEasing
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.exclude
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.platform.SoftwareKeyboardController
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.dp
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.console.mobile.AppContainer
import kotlinx.coroutines.Job
import kotlinx.coroutines.android.awaitFrame
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.launch
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.withTimeoutOrNull
import kotlin.math.roundToInt

/**
 * Keeps the composer expanded while something it launched is open.
 *
 * The composer collapses to a one-line pill when it loses focus. Opening a
 * model/branch/approval sheet or the image picker moves window focus (and hides
 * the keyboard), which would otherwise read as "the user left" and collapse the
 * composer from under the thing they are in the middle of using.
 */
@Stable
class ComposerHold {
    private var count by mutableIntStateOf(0)
    val held: Boolean get() = count > 0

    fun acquire() {
        count++
    }

    fun release() {
        if (count > 0) count--
    }
}

val LocalComposerHold = staticCompositionLocalOf<ComposerHold?> { null }

/** Holds the composer open for as long as [active] is true. */
@Composable
fun HoldComposerOpen(active: Boolean) {
    val hold = LocalComposerHold.current
    DisposableEffect(active, hold) {
        if (active) hold?.acquire()
        onDispose { if (active) hold?.release() }
    }
}

/**
 * Lays [content] out at [progress] (0..1) of its natural height, clipped and
 * faded. Unlike AnimatedVisibility it never leaves composition, so state living
 * inside — a sheet that is open, a loaded branch list — survives the composer
 * collapsing and re-expanding. [anchorBottom] keeps the bottom edge fixed while
 * it shrinks (for a strip sitting above the input), otherwise the top edge.
 */
@Composable
fun Collapsible(
    progress: Float,
    modifier: Modifier = Modifier,
    anchorBottom: Boolean = false,
    content: @Composable () -> Unit,
) {
    val p = progress.coerceIn(0f, 1f)
    Layout(content = content, modifier = modifier.clipToBounds().alpha(p)) { measurables, constraints ->
        val loose = constraints.copy(minHeight = 0, maxHeight = Constraints.Infinity)
        val placeables = measurables.map { it.measure(loose) }
        val width = placeables.maxOfOrNull { it.width } ?: 0
        val full = placeables.sumOf { it.height }
        val height = (full * p).roundToInt()
        layout(width, height) {
            var y = if (anchorBottom) height - full else 0
            placeables.forEach {
                it.placeRelative(0, y)
                y += it.height
            }
        }
    }
}

/** Keyboard height assumed before one has been seen, so the first-ever open still tracks smoothly. */
const val DEFAULT_IME_HEIGHT_DP = 280

/**
 * How far open the composer is for a given keyboard height, 0..1. Driven by the
 * keyboard's own animated inset so the composer moves in lockstep with it —
 * a separate timer made the two run one after the other.
 */
fun imeExpansion(
    imeBottomPx: Int,
    referencePx: Int,
): Float {
    if (imeBottomPx <= 0 || referencePx <= 0) return 0f
    return (imeBottomPx.toFloat() / referencePx).coerceIn(0f, 1f)
}

/** Expansion state returned to the composer body. */
class ComposerExpansionState(
    val hold: ComposerHold,
    val expansion: Float,
    val focusRequester: FocusRequester,
    val onFieldFocusChange: (Boolean) -> Unit,
    val focusField: () -> Unit,
    val pickImages: () -> Unit,
    val sendAndCollapse: () -> Unit,
    val steerAndCollapse: () -> Unit,
)

/**
 * Owns the composer open/collapse logic: keyboard height, focus intent,
 * hold-open while sheets/pickers are showing, and focus restoration.
 * Extracted verbatim from the composer body.
 */
@Composable
fun rememberComposerExpansion(
    sessionId: String,
    mentions: MentionState,
    onSend: () -> Unit,
    onSteer: () -> Unit,
): ComposerExpansionState {
    // Collapsed to a one-line pill until the field is focused. Things the composer
    // launches (sheets, the image picker) steal window focus; [hold] keeps it open
    // for as long as they are showing so it doesn't fold up underneath them.
    val hold = remember { ComposerHold() }
    val pickImages =
        rememberAttachmentPicker(sessionId, hold) { path ->
            // Uploaded mentions count as confirmed chips: atomic backspace.
            mentions.confirmPath(path)
        }
    val focusRequester = remember { FocusRequester() }
    val focusManager = LocalFocusManager.current
    val keyboard = LocalSoftwareKeyboardController.current
    val focusRequest by remember(sessionId) {
        AppContainer.chatStateHolder.sessions
            .map { it[sessionId]?.focusRequest ?: 0 }
            .distinctUntilChanged()
    }.collectAsStateWithLifecycle(initialValue = 0)
    // The user's intent, not raw focus. A sheet or the picker steals window focus,
    // which would otherwise look like "the user left"; focus changes seen while
    // something is held are ignored, so intent survives and is restored after.
    var wantsOpen by remember(sessionId) { mutableStateOf(false) }
    // The composer's openness follows the keyboard's own animated height, so the
    // two move together instead of one after the other. The reference is the
    // tallest keyboard seen (a plain holder, not state: it is only read here).
    val density = androidx.compose.ui.platform.LocalDensity.current
    val imeBottomPx =
        androidx.compose.foundation.layout.WindowInsets.ime
            .getBottom(density)
    val imeRef = remember { intArrayOf(with(density) { DEFAULT_IME_HEIGHT_DP.dp.roundToPx() }) }
    if (imeBottomPx > imeRef[0]) imeRef[0] = imeBottomPx
    val imeOpen = imeBottomPx > 0
    val imeOpenNow = androidx.compose.runtime.rememberUpdatedState(imeOpen)

    val view = LocalView.current
    val scope = rememberCoroutineScope()
    // Whether the field itself has focus right now (not the user's intent, which
    // [wantsOpen] tracks). The keyboard can only be shown once this is true.
    var fieldFocused by remember { mutableStateOf(false) }
    val keyboardJob = remember { arrayOfNulls<Job>(1) }

    fun focusField(afterFrame: Boolean = false) {
        keyboardJob[0]?.cancel()
        keyboardJob[0] =
            scope.launch {
                if (afterFrame) awaitFrame()
                try {
                    focusRequester.requestFocus()
                } catch (_: Exception) {
                    // Not attached yet; the next tap will do it.
                    return@launch
                }
                openKeyboard(
                    view = view,
                    keyboard = keyboard,
                    fieldFocused = { fieldFocused },
                    imeVisible = { imeOpenNow.value || isImeVisible(view) },
                )
            }
    }

    LaunchedEffect(focusRequest) {
        if (focusRequest > 0) {
            // Consume the one-shot request so reopening a draft never refocuses.
            AppContainer.chatRepository.consumeFocusRequest(sessionId)
            mentions.fieldValue = mentions.fieldValue.copy(selection = TextRange(mentions.fieldValue.text.length))
            wantsOpen = true
            // The chip row is removed in the same state update that bumps this
            // counter; request focus after that composition settles. Consuming
            // the request flips this effect's key back to 0, which cancels this
            // coroutine on the next recomposition, so the focus work runs in the
            // composer's own scope rather than here.
            focusField(afterFrame = true)
        }
    }
    // Open for reasons other than the keyboard: a sheet/picker is showing, focus
    // is coming back to the field after one closed (the keyboard has not started
    // yet), or the field is focused with no on-screen keyboard (hardware keyboard).
    var restoring by remember { mutableStateOf(false) }
    var focusedWithoutIme by remember(sessionId) { mutableStateOf(false) }
    LaunchedEffect(wantsOpen) {
        if (wantsOpen) {
            kotlinx.coroutines.delay(400)
            focusedWithoutIme = !imeOpenNow.value
        } else {
            focusedWithoutIme = false
        }
    }
    val pinnedOpen = hold.held || restoring || focusedWithoutIme
    // Short and only for the cases the keyboard is not driving.
    val pinned by animateFloatAsState(
        targetValue = if (pinnedOpen) 1f else 0f,
        animationSpec = tween(durationMillis = 50, easing = FastOutSlowInEasing),
        label = "composerPinned",
    )
    // One value drives every part of the morph (corner, heights, strips), so they
    // can never drift out of step with each other.
    val expansion = maxOf(pinned, imeExpansion(imeBottomPx, imeRef[0]))

    // Back (or any keyboard dismissal) hides the IME without taking focus from the
    // field, so focus alone would leave the field "wanting" the composer open.
    // Reset intent on the visible -> hidden transition only: right after a tap the
    // keyboard is still on its way up and also reads as hidden, which must not
    // count as a close. A held composer (sheet/picker) hides it on purpose.
    var imeWasVisible by remember { mutableStateOf(false) }
    LaunchedEffect(imeOpen) {
        if (imeWasVisible && !imeOpen && !hold.held) {
            wantsOpen = false
            focusManager.clearFocus()
        }
        imeWasVisible = imeOpen
    }
    val onFieldFocusChange: (Boolean) -> Unit = { hasFocus ->
        fieldFocused = hasFocus
        if (!hold.held) wantsOpen = hasFocus
    }
    // Whatever was holding the composer open has closed; if the user was typing,
    // hand focus back so they are typing again rather than facing a stale pill.
    LaunchedEffect(hold.held) {
        if (!hold.held && wantsOpen) {
            restoring = true
            try {
                focusField()
                // Bridges the gap until the keyboard's own animation takes over.
                kotlinx.coroutines.delay(500)
            } finally {
                restoring = false
            }
        }
    }
    // Sending is the end of composing: fold back to the pill so the reply has room.
    val sendAndCollapse = {
        wantsOpen = false
        focusManager.clearFocus()
        onSend()
    }
    val steerAndCollapse = {
        wantsOpen = false
        focusManager.clearFocus()
        onSteer()
    }
    return ComposerExpansionState(hold, expansion, focusRequester, onFieldFocusChange, { focusField() }, { pickImages() }, sendAndCollapse, steerAndCollapse)
}

/** How long to wait for the field, or the window, to take focus before giving up. */
private const val FOCUS_WAIT_MS = 1_000L

/** How long to give the keyboard to start showing before asking again. */
private const val IME_RETRY_MS = 150L

private fun isImeVisible(view: View): Boolean = ViewCompat.getRootWindowInsets(view)?.isVisible(WindowInsetsCompat.Type.ime()) == true

/**
 * Opens the soft keyboard for a field that has just been asked to take focus.
 *
 * Calling show() straight after requestFocus() is not enough: the keyboard
 * controller only acts once the field's input session exists, which starts when
 * the field reports focus, and Android ignores the request while the window
 * itself is without focus (a popup such as the text selection menu is still
 * closing, or a sheet is being dismissed). So wait for both, then ask, and if the
 * keyboard still has not started to appear, ask the system directly.
 */
private suspend fun openKeyboard(
    view: View,
    keyboard: SoftwareKeyboardController?,
    fieldFocused: () -> Boolean,
    imeVisible: () -> Boolean,
) {
    withTimeoutOrNull(FOCUS_WAIT_MS) { snapshotFlow { fieldFocused() }.first { it } } ?: return
    if (!view.hasWindowFocus()) withTimeoutOrNull(FOCUS_WAIT_MS) { awaitWindowFocus(view) }
    // Let the input session the focus change started reach the view.
    awaitFrame()
    if (imeVisible()) return
    keyboard?.show()
    repeat(2) {
        delay(IME_RETRY_MS)
        if (imeVisible() || !fieldFocused()) return
        view.context.getSystemService(InputMethodManager::class.java)?.showSoftInput(view, 0)
    }
}

private suspend fun awaitWindowFocus(view: View) {
    if (view.hasWindowFocus()) return
    suspendCancellableCoroutine<Unit> { cont ->
        val listener =
            object : ViewTreeObserver.OnWindowFocusChangeListener {
                override fun onWindowFocusChanged(hasFocus: Boolean) {
                    if (!hasFocus) return
                    view.viewTreeObserver.removeOnWindowFocusChangeListener(this)
                    if (cont.isActive) cont.resumeWith(Result.success(Unit))
                }
            }
        view.viewTreeObserver.addOnWindowFocusChangeListener(listener)
        cont.invokeOnCancellation {
            view.post { view.viewTreeObserver.removeOnWindowFocusChangeListener(listener) }
        }
    }
}
