package com.console.mobile.feature.chat

import androidx.compose.foundation.lazy.LazyListState
import com.console.mobile.core.chat.ActivityEvent
import com.console.mobile.core.chat.RunStatus
import com.console.mobile.core.chat.TranscriptTurn

/**
 * Scroll position to restore after older messages are prepended: the row that
 * was at the top of the viewport, by key, and how far it was scrolled.
 */
internal data class ListAnchor(
    val key: String,
    val offset: Int,
)

/** Row keys shared by the transcript list and by scroll restore, which has to find a row by key. */
internal object TranscriptKeys {
    fun user(
        turnId: String,
        sessionId: String,
    ) = "user-$turnId-$sessionId"

    fun wake(
        turnId: String,
        sessionId: String,
    ) = "wake-$turnId-$sessionId"

    fun runHeader(
        runId: String,
        sessionId: String,
    ) = "run-header-$runId-$sessionId"

    fun runGroup(
        runId: String,
        groupId: String,
        sessionId: String,
    ) = "run-$runId-$groupId-$sessionId"

    fun runCards(
        runId: String,
        callId: String,
        sessionId: String,
    ) = runGroup(runId, "cards-$callId", sessionId)

    fun response(
        turnId: String,
        index: Int,
        sessionId: String,
    ) = "resp-$turnId-$index-$sessionId"
}

/** Row keys of the collapsed transcript, in list order — what a freshly opened chat renders. */
internal fun collapsedTranscriptKeys(
    turns: List<TranscriptTurn>,
    sessionId: String,
    running: Boolean,
): List<String> {
    val keys = mutableListOf<String>()
    turns.forEachIndexed { index, turn ->
        if (turn.userMessage != null) {
            keys += TranscriptKeys.user(turn.id, sessionId)
        } else if (turn.wakeLabel != null) {
            keys += TranscriptKeys.wake(turn.id, sessionId)
        }
        val run = turn.run
        if (run != null && run.events.any { it is ActivityEvent.ToolCallEvent }) {
            val isWorking = index == turns.lastIndex && running && run.status == RunStatus.Working
            if (!isWorking) keys += TranscriptKeys.runHeader(run.runId, sessionId)
            groupEvents(run.events).forEach { group ->
                if (group is RenderGroup.ResultCards) {
                    keys += TranscriptKeys.runCards(run.runId, group.callId, sessionId)
                }
            }
        }
        turn.responses.indices.forEach { keys += TranscriptKeys.response(turn.id, it, sessionId) }
    }
    return keys
}

/**
 * Index of the saved anchor row among [keys], or null when it is not in the
 * loaded page. A row inside an expanded run falls back to that run's header.
 */
internal fun anchorItemIndex(
    keys: List<String>,
    sessionId: String,
    anchorKey: String,
): Int? {
    keys.indexOf(anchorKey).takeIf { it >= 0 }?.let { return it }
    return keys
        .indexOfFirst {
            it.startsWith("run-header-") &&
                anchorKey.startsWith("run-" + it.removePrefix("run-header-").removeSuffix("-" + sessionId) + "-")
        }.takeIf { it >= 0 }
}

/**
 * Scrolls to the true end of the list. Jumping to the last item only aligns
 * its top with the viewport, which leaves a tall or growing last row's bottom
 * off screen, so ask for an oversized offset that the list clamps at the end.
 */
internal suspend fun LazyListState.scrollToBottom() {
    val last = layoutInfo.totalItemsCount - 1
    if (last < 0) return
    scrollToItem(last, Int.MAX_VALUE)
}
