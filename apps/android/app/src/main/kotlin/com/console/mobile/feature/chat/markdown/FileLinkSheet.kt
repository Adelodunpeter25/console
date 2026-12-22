package com.console.mobile.feature.chat.markdown

import android.view.ViewConfiguration
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.runtime.Composable
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.Modifier
import androidx.compose.ui.composed
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.changedToUp
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.LinkAnnotation
import androidx.compose.ui.text.TextLayoutResult
import com.console.mobile.ui.components.common.new.ActionRow
import com.console.mobile.ui.components.common.new.BaseSheet
import com.console.mobile.ui.components.common.new.SectionCard
import com.console.mobile.ui.components.common.new.SectionDivider
import io.github.lyxnx.compose.ui.tablericons.TablerIcons
import io.github.lyxnx.compose.ui.tablericons.outline.Download
import io.github.lyxnx.compose.ui.tablericons.outline.Folder
import io.github.lyxnx.compose.ui.tablericons.outline.FolderOpen
import kotlinx.coroutines.withTimeoutOrNull

/** What a host registers for a long-pressed file link. */
data class FileLinkActions(
    val open: (String) -> Unit,
    val download: (String) -> Unit,
    val reveal: (String) -> Unit = {},
)

/** Null means file links get no long-press menu, as in tool calls and other markdown views. */
val LocalFileLinkLongPress = compositionLocalOf<FileLinkActions?> { null }

/** State a text block shares with its long-press menu wrapper. */
class FileLinkMenuState {
    internal var layout: TextLayoutResult? = null
}

@Composable
fun rememberFileLinkMenuState(): FileLinkMenuState = remember { FileLinkMenuState() }

/**
 * Opens a menu on a long press of a link that [accepts] takes, before the
 * transcript's SelectionContainer can start a selection on it.
 *
 * The down is never consumed, so a quick tap still reaches the link's own click
 * handler and presses elsewhere in the text still select. The menu fires a
 * little before the system long-press timeout, then this handler consumes the
 * rest of the gesture in the Initial pass. That cancels selection's own
 * long-press wait (which runs to the full timeout and gives up on a consumed
 * event) and stops the link's click from firing when the finger lifts.
 */
fun Modifier.linkLongPress(
    state: FileLinkMenuState,
    text: AnnotatedString,
    accepts: (String) -> Boolean,
    onLongPress: (url: String) -> Unit,
): Modifier =
    composed {
        val context = LocalContext.current
        val haptics = LocalHapticFeedback.current
        val touchSlopPx = ViewConfiguration.get(context).scaledTouchSlop.toFloat()
        val holdMillis = ViewConfiguration.getLongPressTimeout() * 3L / 4
        val currentAccepts by rememberUpdatedState(accepts)
        val currentOnLongPress by rememberUpdatedState(onLongPress)
        pointerInput(text) {
            awaitEachGesture {
                val down = awaitFirstDown(requireUnconsumed = false)
                val result = state.layout ?: return@awaitEachGesture
                val char = result.getOffsetForPosition(down.position)
                val url =
                    text
                        .getLinkAnnotations(char, char)
                        .firstOrNull()
                        ?.item
                        ?.let { it as? LinkAnnotation.Url }
                        ?.url
                if (url == null || !currentAccepts(url)) return@awaitEachGesture
                val held =
                    withTimeoutOrNull(holdMillis) {
                        while (true) {
                            val event = awaitPointerEvent(PointerEventPass.Initial)
                            if (event.changes.any { it.changedToUp() }) return@withTimeoutOrNull false
                            val moved =
                                event.changes.any { change ->
                                    (change.position - change.previousPosition).getDistance() > touchSlopPx
                                }
                            if (moved) return@withTimeoutOrNull false
                        }
                    }
                // Timeout (null) means the finger stayed down: this is a long press.
                if (held != null) return@awaitEachGesture
                haptics.performHapticFeedback(HapticFeedbackType.LongPress)
                currentOnLongPress(url)
                do {
                    val event = awaitPointerEvent(PointerEventPass.Initial)
                    event.changes.forEach { it.consume() }
                } while (event.changes.any { it.pressed })
            }
        }
    }

fun FileLinkMenuState.record(result: TextLayoutResult) {
    layout = result
}

/** Bottom sheet with Open / Reveal in file tree / Download for a file link. */
@Composable
fun FileLinkSheet(
    path: String?,
    onDismiss: () -> Unit,
    onOpen: (String) -> Unit,
    onDownload: (String) -> Unit,
    onReveal: (String) -> Unit,
) {
    val target = path ?: return
    BaseSheet(onDismiss = onDismiss, title = target.substringAfterLast('/')) {
        SectionCard {
            ActionRow(icon = TablerIcons.Outline.Folder, title = "Open") {
                onDismiss()
                onOpen(target)
            }
            SectionDivider()
            ActionRow(icon = TablerIcons.Outline.FolderOpen, title = "Reveal in file tree") {
                onDismiss()
                onReveal(target)
            }
            SectionDivider()
            ActionRow(icon = TablerIcons.Outline.Download, title = "Download") {
                onDismiss()
                onDownload(target)
            }
        }
    }
}
