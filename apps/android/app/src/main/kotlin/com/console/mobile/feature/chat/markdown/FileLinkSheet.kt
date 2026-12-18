package com.console.mobile.feature.chat.markdown

import android.view.ViewConfiguration
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.input.pointer.changedToUp
import androidx.compose.runtime.Composable
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.composed
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.LinkAnnotation
import androidx.compose.ui.text.TextLayoutResult
import com.console.mobile.core.util.filePathFromLink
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

/** Null means long-press menus are disabled, as in tool calls and other markdown views. */
val LocalFileLinkLongPress = compositionLocalOf<FileLinkActions?> { null }

/** State a text block shares with its long-press menu wrapper. */
class FileLinkMenuState {
    internal var layout: TextLayoutResult? = null
}

@Composable
fun rememberFileLinkMenuState(): FileLinkMenuState = remember { FileLinkMenuState() }

/**
 * Intercepts a long press on a `console-file:` link before the transcript's
 * SelectionContainer can start a selection. On the initial down we hit-test the
 * link; only once we know the press is on a link do we consume the down event
 * (in the Initial pass, before selection's detector) and wait for the long press.
 * All other presses are left alone so text selection still works.
 */
fun Modifier.fileLinkLongPress(
    state: FileLinkMenuState,
    text: AnnotatedString,
    onLongPress: (path: String) -> Unit,
): Modifier = composed {
    val context = LocalContext.current
    val density = LocalDensity.current
    val touchSlopPx = ViewConfiguration.get(context).scaledTouchSlop.toFloat()
    pointerInput(text) {
        awaitEachGesture {
            val down = awaitFirstDown(requireUnconsumed = false)
            val result = state.layout ?: return@awaitEachGesture
            val char = result.getOffsetForPosition(down.position)
            val url = text.getLinkAnnotations(char, char).firstOrNull()?.item
                ?.let { it as? LinkAnnotation.Url }?.url
            val path = url?.let(::filePathFromLink)
            if (path == null) return@awaitEachGesture
            // Claim the gesture so the parent SelectionContainer cannot start
            // selecting text from this same down event.
            // Null means the timeout elapsed (the press was held); non-null
            // means the finger was released early, which is just a tap.
            // Consume the down in the Initial pass, before the parent
            // SelectionContainer's tap/selection detector sees it in Main.
            awaitPointerEvent(PointerEventPass.Initial).changes.forEach { it.consume() }
            val releasedEarly = withTimeoutOrNull(ViewConfiguration.getLongPressTimeout().toLong()) {
                while (true) {
                    val event = awaitPointerEvent(PointerEventPass.Initial)
                    if (event.changes.any { it.changedToUp() }) break
                    val moved = event.changes.any { change ->
                        (change.position - change.previousPosition).getDistance() > touchSlopPx
                    }
                    if (moved) break
                    event.changes.forEach { it.consume() }
                }
                true
            }
            if (releasedEarly == null) onLongPress(path)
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
