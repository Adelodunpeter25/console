package com.console.mobile.feature.chat

import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.gestures.BringIntoViewSpec
import androidx.compose.foundation.gestures.LocalBringIntoViewSpec
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.console.mobile.core.chat.ActivityEvent
import com.console.mobile.core.chat.RunStatus
import com.console.mobile.core.chat.TranscriptTurn
import com.console.mobile.ui.components.common.new.PageHeaderHeight
import com.console.mobile.ui.theme.NewTheme
import console.v1.SessionFileChange

/**
 * Selecting text in a tall item must not scroll the list: the default spec would
 * re-align the selection, and it has to be provided above the LazyColumn to apply.
 */
@OptIn(ExperimentalFoundationApi::class)
private val NoBringIntoView = object : BringIntoViewSpec {
    override fun calculateScrollDistance(offset: Float, size: Float, containerSize: Float): Float = 0f
}

/**
 * The scrolling chat transcript: server-assembled turns (prompt or wake
 * divider, run activity, and final assistant replies), plus the in-flight
 * assistant footer.
 */
@OptIn(ExperimentalFoundationApi::class)
@Composable
internal fun ChatTranscript(
    sessionId: String,
    turns: List<TranscriptTurn>,
    listState: LazyListState,
    turnChanges: Map<Int, List<SessionFileChange>>,
    sessionChanges: List<SessionFileChange> = emptyList(),
    running: Boolean,
    isStreaming: Boolean,
    streamingText: String,
    streamingThinking: String,
    cwd: String?,
    onOpenChange: (SessionFileChange) -> Unit,
    onFork: (String) -> Unit,
    onReply: ((String) -> Unit)? = null,
    onOpenHtmlPreview: (com.console.mobile.data.model.HtmlArtifact) -> Unit = {},
    onOpenHtmlEditor: (String) -> Unit = {},
    onExpandToolCall: (messageId: String, callId: String) -> Unit = { _, _ -> },
    // Space the composer and its pills occupy over the bottom of the list.
    bottomClearance: Dp = 120.dp,
) {
    val expandedRuns = remember(sessionId) { mutableStateMapOf<String, Boolean>() }
    LaunchedEffect(running) {
        if (running) expandedRuns.clear()
    }
    CompositionLocalProvider(LocalBringIntoViewSpec provides NoBringIntoView) {
    LazyColumn(
        state = listState,
        contentPadding = PaddingValues(top = PageHeaderHeight + 8.dp, bottom = bottomClearance),
        modifier = Modifier.fillMaxSize().padding(horizontal = 16.dp),
    ) {
        turns.forEachIndexed { index, turn ->
            val isLastTurn = index == turns.lastIndex
            if (turn.userMessage != null) {
                item(key = "user-${turn.id}-$sessionId") {
                    MessageBubbleItem(
                        sessionId = sessionId,
                        item = turn.userMessage,
                        fileChanges = emptyList(),
                        onOpenChange = onOpenChange,
                        onFork = onFork,
                        onReply = onReply,
                    )
                }
            } else if (turn.wakeLabel != null) {
                item(key = "wake-${turn.id}-$sessionId") {
                    Text(
                        text = turn.wakeLabel,
                        color = NewTheme.TextSecondary,
                        fontSize = 12.sp,
                        modifier = Modifier.padding(start = 4.dp, top = 8.dp, bottom = 2.dp),
                    )
                }
            }

            val run = turn.run
            val hasToolCalls = run?.events?.any { it is ActivityEvent.ToolCallEvent } == true
            if (run != null && hasToolCalls) {
                val isWorking = isLastTurn && running && run.status == RunStatus.Working
                val expanded = if (isWorking) {
                    expandedRuns[run.runId] ?: true
                } else {
                    expandedRuns[run.runId] ?: false
                }
                if (!isWorking) {
                    item(key = "run-header-${run.runId}-$sessionId") {
                        RunActivityHeader(
                            activity = run,
                            expanded = expanded,
                            onToggle = { expandedRuns[run.runId] = !expanded },
                        )
                    }
                }
                if (expanded) {
                    val groups = groupEvents(run.events)
                    items(groups, key = { g -> "run-${run.runId}-${g.id}-$sessionId" }) { g ->
                        RunActivityGroupItem(
                            group = g,
                            sessionId = sessionId,
                            fileChanges = sessionChanges,
                            cwd = cwd,
                            onExpandToolCall = onExpandToolCall,
                        )
                    }
                }
                item(key = "run-visuals-${run.runId}-$sessionId") {
                    RunVisuals(
                        activity = run,
                        sessionId = sessionId,
                        onOpenHtmlPreview = onOpenHtmlPreview,
                        onOpenHtmlEditor = onOpenHtmlEditor,
                    )
                }
            }

            val changesForTurn = turnChanges[index].orEmpty()
            turn.responses.forEachIndexed { respIdx, resp ->
                val isLastResp = respIdx == turn.responses.lastIndex
                item(key = "resp-${turn.id}-$respIdx-$sessionId") {
                    MessageBubbleItem(
                        sessionId = sessionId,
                        item = resp,
                        fileChanges = if (isLastResp) changesForTurn else emptyList(),
                        onOpenChange = onOpenChange,
                        onFork = onFork,
                        onReply = onReply,
                    )
                }
            }
        }
        if (isStreaming && (streamingText.isNotEmpty() || streamingThinking.isNotEmpty())) {
            item(key = "streaming") {
                AssistantBubble(
                    textContent = streamingText.ifBlank { null },
                    thinkingContent = streamingThinking.ifBlank { null },
                    isStreaming = true,
                    createdAt = null,
                    onReply = onReply,
                )
            }
        }
        if (running) {
            val tailTurn = turns.lastOrNull()
            val tailRun = tailTurn?.run
            val startedAt = tailRun?.startedAt ?: tailTurn?.createdAt
            val toolCount = tailRun?.events?.count { it is ActivityEvent.ToolCallEvent } ?: 0
            item(key = "working-footer") {
                WorkingFooterRow(startedAt = startedAt, toolCount = toolCount)
            }
        }
    }
    }
}
