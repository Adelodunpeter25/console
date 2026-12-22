package com.console.mobile.feature.chat

import androidx.compose.foundation.interaction.DragInteraction
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.runtime.withFrameNanos
import com.console.mobile.AppContainer
import com.console.mobile.core.chat.TranscriptTurn
import com.console.mobile.core.util.ScrollMemory
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.flow.drop
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch

/**
 * When the list should re-anchor to the newest row. Kept separate from the
 * scroll plumbing so the rule itself is testable.
 */
internal object TranscriptFollow {
    fun shouldScroll(
        hasNewItems: Boolean,
        viewportShrank: Boolean,
        activeRun: Boolean,
    ): Boolean = hasNewItems || viewportShrank || activeRun
}

/**
 * Scroll state for one chat transcript: where the list is, whether new
 * messages should keep following it, and the viewport anchor used when older
 * messages are prepended.
 */
@Stable
internal class ChatTranscriptScroll(
    val listState: LazyListState,
    following: Boolean,
    settled: Boolean,
) {
    var following by mutableStateOf(following)
        private set
    var settledInitialPage by mutableStateOf(settled)
        private set

    internal var anchor by mutableStateOf<ListAnchor?>(null)
    internal var autoLoadBlocked by mutableStateOf(false)
        private set

    val showScrollToBottom: Boolean
        get() = !following && listState.canScrollForward

    /** Jump to the newest message and resume following the run. */
    fun scrollToBottom(scope: CoroutineScope) {
        following = true
        scope.launch {
            try {
                listState.scrollToBottom()
            } catch (_: Exception) {
            }
        }
    }

    internal fun stopFollowing() {
        following = false
    }

    internal fun followBottomIfAtEnd() {
        following = !listState.canScrollForward
    }

    internal fun settleAtBottom() {
        settledInitialPage = true
        following = true
    }

    internal fun captureAnchor() {
        val index = listState.firstVisibleItemIndex
        val key =
            listState.layoutInfo.visibleItemsInfo
                .firstOrNull { it.index == index }
                ?.key as? String
        anchor = key?.let { ListAnchor(key = it, offset = listState.firstVisibleItemScrollOffset) }
    }

    internal fun clearAnchor() {
        anchor = null
    }

    internal fun resetAutoLoad() {
        autoLoadBlocked = false
    }

    internal fun blockAutoLoad() {
        autoLoadBlocked = true
        // Whoever blocks auto-loading (a prompt jump, a failed load) places the
        // list itself; a leftover anchor would pull it back on the next page.
        anchor = null
    }
}

/**
 * Restores this session's remembered position, then keeps it up to date and
 * handles follow-the-latest, the initial jump to the bottom, and pagination
 * anchoring. The screen only has to render the list and ask to scroll down.
 */
@Composable
internal fun rememberChatTranscriptScroll(
    sessionId: String,
    turns: List<TranscriptTurn>,
    messagesLoaded: Boolean,
    displaySize: Int,
    hasMoreMessages: Boolean,
    loadingOlder: Boolean,
    loadOlder: () -> Boolean,
    running: Boolean,
    isStreaming: Boolean,
    onDragStarted: () -> Unit,
): ChatTranscriptScroll {
    val restored =
        remember(sessionId) {
            ScrollMemory.get(sessionId)
                ?: AppContainer.preferencesStore.loadTranscriptScroll(sessionId)?.also {
                    ScrollMemory.save(sessionId, it.index, it.offset, it.atEnd, it.anchorKey)
                }
        }
    // The list state is only created once there is something to show, so a
    // remembered row can be placed on the very first frame instead of being
    // scrolled to after the list has already drawn somewhere else.
    val ready = displaySize > 0
    val anchorIndex =
        remember(sessionId, ready) {
            val key = restored?.anchorKey
            if (!ready || restored == null || restored.atEnd || key == null) {
                null
            } else {
                anchorItemIndex(collapsedTranscriptKeys(turns, sessionId, running), sessionId, key)
            }
        }
    val listState =
        key(sessionId, ready) {
            rememberLazyListState(
                initialFirstVisibleItemIndex = anchorIndex ?: 0,
                initialFirstVisibleItemScrollOffset = if (anchorIndex != null) restored?.offset ?: 0 else 0,
            )
        }
    val scroll =
        remember(sessionId, listState) {
            ChatTranscriptScroll(
                listState = listState,
                following = anchorIndex == null,
                settled = anchorIndex != null,
            )
        }

    // Record the position as it moves, but only after the initial position has
    // settled so an unmeasured (0, 0) frame never clobbers the saved position.
    LaunchedEffect(sessionId, scroll) {
        snapshotFlow {
            val state = scroll.listState
            val index = state.firstVisibleItemIndex
            val key =
                state.layoutInfo.visibleItemsInfo
                    .firstOrNull { it.index == index }
                    ?.key as? String
            ScrollMemory.Position(index, state.firstVisibleItemScrollOffset, !state.canScrollForward, key)
        }.collect { position ->
            if (scroll.settledInitialPage) {
                ScrollMemory.save(sessionId, position.index, position.offset, position.atEnd, position.anchorKey)
                AppContainer.preferencesStore.saveTranscriptScroll(sessionId, position)
            }
        }
    }

    val dragStarted = rememberUpdatedState(onDragStarted)
    LaunchedEffect(scroll) {
        launch {
            scroll.listState.interactionSource.interactions.collect {
                if (it is DragInteraction.Start) {
                    scroll.stopFollowing()
                    dragStarted.value()
                }
            }
        }
        // The initial `false` is not a scroll ending — dropping it keeps a
        // restored mid-transcript position from being treated as "at bottom"
        // before the list has even been measured.
        snapshotFlow { scroll.listState.isScrollInProgress }.drop(1).collect { scrolling ->
            if (!scrolling) scroll.followBottomIfAtEnd()
        }
    }

    // Only auto-scroll to the bottom when new items are added, or when the last item
    // grows while an agent run/stream is actively in progress. This prevents double-tap
    // text selection or popup appearance on idle messages from slamming the transcript.
    val isActiveRun by rememberUpdatedState(running || isStreaming)
    var previousTotalCount by remember(sessionId) { mutableStateOf(0) }
    var previousViewportHeight by remember(sessionId) { mutableStateOf(0) }
    LaunchedEffect(scroll) {
        snapshotFlow {
            val info = scroll.listState.layoutInfo
            val last = info.visibleItemsInfo.lastOrNull()
            listOf(info.totalItemsCount, last?.index ?: -1, last?.size ?: 0, info.viewportSize.height)
        }.collect { (totalCount, _, _, viewportHeight) ->
            val hasNewItems = totalCount > previousTotalCount
            previousTotalCount = totalCount
            // The keyboard opening shrinks the viewport without adding or resizing
            // any item, and a LazyColumn keeps its first visible index pinned — so
            // the newest row slides out below the composer instead of the list
            // travelling with the shrinking edge. The keyboard animates over many
            // frames, so each shrink has to be chased, or the list ends up one
            // frame's worth of growth behind every time.
            val viewportShrank = previousViewportHeight > 0 && viewportHeight < previousViewportHeight
            previousViewportHeight = viewportHeight
            val shouldFollow = TranscriptFollow.shouldScroll(hasNewItems, viewportShrank, isActiveRun)
            if (scroll.following && !scroll.listState.isScrollInProgress && shouldFollow) {
                try {
                    scroll.listState.scrollToBottom()
                } catch (_: Exception) {
                }
            }
        }
    }
    // Opening at the newest message: the true end is only known once the rows
    // are measured, so jump there and give the chrome one frame to settle before
    // the screen reveals the list.
    LaunchedEffect(scroll, ready) {
        if (scroll.settledInitialPage || !ready) return@LaunchedEffect
        try {
            snapshotFlow { scroll.listState.layoutInfo.totalItemsCount }.first { it > 0 }
            scroll.listState.scrollToBottom()
            withFrameNanos { }
        } catch (_: Exception) {
        }
        scroll.settleAtBottom()
    }

    // Older-message pagination. Gate on messagesLoaded rather than displaySize > 0
    // so a tail page filled entirely with hidden tool-call/result rows still
    // pages older history until a visible message arrives.
    val atTop = scroll.listState.firstVisibleItemIndex <= 0
    val loadOlderNow = rememberUpdatedState(loadOlder)
    LaunchedEffect(scroll, atTop, messagesLoaded, hasMoreMessages, loadingOlder, displaySize) {
        if (!atTop) {
            scroll.resetAutoLoad()
            return@LaunchedEffect
        }
        if (scroll.autoLoadBlocked || !messagesLoaded || !hasMoreMessages || loadingOlder) return@LaunchedEffect
        if (displaySize > 0) scroll.captureAnchor()
        if (scroll.listState.canScrollForward) scroll.stopFollowing()
        if (!loadOlderNow.value()) scroll.blockAutoLoad()
    }

    // Keep the row the reader was on in place once the older page lands. A turn
    // spans several rows (prompt, run header, visuals, replies), so the anchor
    // is found again by its key; shifting the old index by the number of turns
    // added would land partway into the new page. Keyed on the first turn so
    // only a prepend moves the list, not a turn appended at the bottom.
    val firstTurnId = turns.firstOrNull()?.id
    val currentTurns = rememberUpdatedState(turns)
    val currentRunning = rememberUpdatedState(running)
    LaunchedEffect(scroll, firstTurnId) {
        val anchor = scroll.anchor ?: return@LaunchedEffect
        val keys = collapsedTranscriptKeys(currentTurns.value, sessionId, currentRunning.value)
        val target = anchorItemIndex(keys, sessionId, anchor.key)
        if (target != null) {
            try {
                scroll.listState.scrollToItem(target, anchor.offset)
            } catch (_: Exception) {
            }
        }
        scroll.clearAnchor()
    }

    return scroll
}
