package com.console.mobile.feature.chat

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalClipboardManager
import androidx.compose.ui.platform.LocalTextToolbar
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.console.mobile.core.chat.ActivityEvent
import com.console.mobile.core.chat.RunActivityState
import com.console.mobile.core.chat.RunStatus
import com.console.mobile.core.chat.TranscriptTurn
import com.console.mobile.feature.chat.markdown.SelectionActionToolbar
import com.console.mobile.ui.components.common.new.PageHeaderHeight
import com.console.mobile.ui.components.common.new.ProvideStillScroll
import com.console.mobile.ui.theme.NewTheme
import console.v1.SessionFileChange

/**
 * The scrolling chat transcript: server-assembled turns (prompt or wake
 * divider, run activity, and final assistant replies), plus the in-flight
 * assistant footer.
 */
@Composable
internal fun ChatTranscript(
    sessionId: String,
    turns: List<TranscriptTurn>,
    listState: LazyListState,
    turnChanges: Map<Int, List<SessionFileChange>>,
    sessionChanges: List<SessionFileChange> = emptyList(),
    running: Boolean,
    awaitingAnswer: Boolean = false,
    /** User message that has not reached the server yet. */
    sendingMessageId: String? = null,
    reconnecting: Boolean = false,
    isStreaming: Boolean,
    streamingText: String,
    streamingThinking: String,
    cwd: String?,
    onOpenChange: (SessionFileChange) -> Unit,
    onOpenSession: (String) -> Unit = {},
    onFork: (String) -> Unit,
    onReply: ((String) -> Unit)? = null,
    onOpenHtmlPreview: (com.console.mobile.data.model.HtmlArtifact) -> Unit = {},
    onExpandToolCall: (messageId: String, callId: String) -> Unit = { _, _ -> },
    // Space the composer and its pills occupy over the bottom of the list.
    bottomClearance: Dp = 120.dp,
    // LazyColumn row index of each user prompt, in turn order; a turn spans several rows.
    onUserRows: (List<Int>) -> Unit = {},
) {
    val expandedRuns = remember(sessionId) { mutableStateMapOf<String, Boolean>() }
    LaunchedEffect(running) {
        if (running) expandedRuns.clear()
    }
    val expandedHtml = remember(sessionId) { mutableStateMapOf<String, Boolean>() }
    var sheetRunId by remember(sessionId) { mutableStateOf<String?>(null) }
    val view = LocalView.current

    @Suppress("DEPRECATION")
    val clipboardManager = LocalClipboardManager.current
    val toolbar =
        remember(view, onReply) {
            SelectionActionToolbar(view, onReply) { clipboardManager.getText()?.text.orEmpty() }
        }
    DisposableEffect(toolbar) { onDispose { toolbar.hide() } }
    val groupsByRun =
        remember(turns) {
            turns.mapNotNull { it.run }.associate { it.runId to groupEvents(it.events) }
        }
    SideEffect {
        var row = 0
        val userRows = mutableListOf<Int>()
        turns.forEachIndexed { index, turn ->
            if (turn.userMessage != null) userRows += row
            if (turn.userMessage != null || turn.wakeLabel != null) row++
            val run = turn.run
            if (run != null && run.events.any { it is ActivityEvent.ToolCallEvent }) {
                val isLastTurn = index == turns.lastIndex
                val isWorking = isLastTurn && running && run.status == RunStatus.Working
                if (!isWorking) row++
                val groups = groupsByRun[run.runId] ?: groupEvents(run.events)
                if (isRunExpanded(run, isLastTurn, running, awaitingAnswer, expandedRuns)) {
                    row += groups.size
                } else {
                    row += groups.count { it is RenderGroup.ResultCards }
                }
            }
            row += turn.responses.size
        }
        onUserRows(userRows)
    }
    ProvideStillScroll {
        CompositionLocalProvider(LocalTextToolbar provides toolbar) {
            // One transcript-wide selection container: text selection crosses message
            // boundaries instead of stopping at each bubble. Items inside the lazy
            // list still lose their selection once they leave composition — a Compose
            // limitation — but everything on screen selects as one document.
            SelectionContainer {
                LazyColumn(
                    state = listState,
                    contentPadding = PaddingValues(top = PageHeaderHeight + 8.dp, bottom = bottomClearance),
                    modifier = Modifier.fillMaxSize().padding(horizontal = 16.dp),
                ) {
                    turns.forEachIndexed { index, turn ->
                        val isLastTurn = index == turns.lastIndex
                        if (turn.userMessage != null) {
                            item(key = TranscriptKeys.user(turn.id, sessionId), contentType = "user") {
                                MessageBubbleItem(
                                    sessionId = sessionId,
                                    item = turn.userMessage,
                                    sending = sendingMessageId != null && turn.userMessage.id == sendingMessageId,
                                    fileChanges = emptyList(),
                                    onOpenChange = onOpenChange,
                                    onFork = onFork,
                                    onReply = onReply,
                                )
                            }
                        } else if (turn.wakeLabel != null) {
                            item(key = TranscriptKeys.wake(turn.id, sessionId), contentType = "wake") {
                                Column {
                                    Text(
                                        text = turn.wakeLabel,
                                        color = NewTheme.TextSecondary,
                                        fontSize = 12.sp,
                                        modifier = Modifier.padding(start = 4.dp, top = 8.dp, bottom = 2.dp),
                                    )
                                    turn.wakeReports.forEach { report ->
                                        com.console.mobile.feature.pilot.ReportLine(report, onClick = { onOpenSession(report.sessionId) })
                                    }
                                }
                            }
                        }

                        val run = turn.run
                        val hasToolCalls = run?.events?.any { it is ActivityEvent.ToolCallEvent } == true
                        if (run != null && hasToolCalls) {
                            val isWorking = isLastTurn && running && run.status == RunStatus.Working
                            // The server measures a paused run from its last stored row, which is
                            // the tool call itself, so it reports ~0s while a question is open.
                            val shownRun =
                                if (isLastTurn && awaitingAnswer && run.elapsedMs <= 0 && run.startedAt != null) {
                                    run.copy(elapsedMs = System.currentTimeMillis() - run.startedAt)
                                } else {
                                    run
                                }
                            val expanded = isRunExpanded(run, isLastTurn, running, awaitingAnswer, expandedRuns)
                            if (!isWorking) {
                                item(key = TranscriptKeys.runHeader(run.runId, sessionId), contentType = "runHeader") {
                                    RunActivityHeader(
                                        activity = shownRun,
                                        expanded = expanded,
                                        onToggle = {
                                            if (isLastTurn && running) {
                                                expandedRuns[run.runId] = !expanded
                                            } else {
                                                sheetRunId = run.runId
                                            }
                                        },
                                    )
                                }
                            }
                            val groups = groupsByRun[run.runId] ?: groupEvents(run.events)
                            val cardGroups = groups.filterIsInstance<RenderGroup.ResultCards>()
                            if (expanded) {
                                items(
                                    groups,
                                    key = { g -> TranscriptKeys.runGroup(run.runId, g.id, sessionId) },
                                    contentType = { g -> if (g is RenderGroup.ResultCards) "runResultCards" else "runGroup" },
                                ) { g ->
                                    if (g is RenderGroup.ResultCards) {
                                        RunResultCards(
                                            callId = g.callId,
                                            result = g.result,
                                            sessionId = sessionId,
                                            live = isLastTurn && running,
                                            expandedHtml = expandedHtml,
                                            onOpenHtmlPreview = onOpenHtmlPreview,
                                        )
                                    } else {
                                        RunActivityGroupItem(
                                            group = g,
                                            sessionId = sessionId,
                                            fileChanges = sessionChanges,
                                            cwd = cwd,
                                            onExpandToolCall = onExpandToolCall,
                                        )
                                    }
                                }
                            } else {
                                items(
                                    cardGroups,
                                    key = { g -> TranscriptKeys.runGroup(run.runId, g.id, sessionId) },
                                    contentType = { "runResultCards" },
                                ) { g ->
                                    RunResultCards(
                                        callId = g.callId,
                                        result = g.result,
                                        sessionId = sessionId,
                                        live = isLastTurn && running,
                                        expandedHtml = expandedHtml,
                                        onOpenHtmlPreview = onOpenHtmlPreview,
                                    )
                                }
                            }
                        }

                        val changesForTurn = turnChanges[index].orEmpty()
                        turn.responses.forEachIndexed { respIdx, resp ->
                            val isLastResp = respIdx == turn.responses.lastIndex
                            item(key = TranscriptKeys.response(turn.id, respIdx, sessionId), contentType = "response") {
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
                    val tailTurn = turns.lastOrNull()
                    val tailRun = tailTurn?.run
                    // The bubble's own "Sending…" says enough until the run exists.
                    val sending = sendingMessageId != null && tailTurn?.userMessage?.id == sendingMessageId
                    if (running && !sending && (tailRun == null || tailRun.status == RunStatus.Working)) {
                        val startedAt = tailRun?.startedAt ?: tailTurn?.createdAt
                        val toolCount = tailRun?.events?.count { it is ActivityEvent.ToolCallEvent } ?: 0
                        item(key = "working-footer") {
                            WorkingFooterRow(startedAt = startedAt, toolCount = toolCount, reconnecting = reconnecting)
                        }
                    }
                }
            }
        }
    }
    val sheetRun = sheetRunId?.let { id -> turns.firstNotNullOfOrNull { it.run?.takeIf { r -> r.runId == id } } }
    if (sheetRun != null) {
        RunActivitySheet(
            activity = sheetRun,
            sessionId = sessionId,
            groups = groupsByRun[sheetRun.runId] ?: groupEvents(sheetRun.events),
            fileChanges = sessionChanges,
            cwd = cwd,
            onExpandToolCall = onExpandToolCall,
            onDismiss = { sheetRunId = null },
        )
    }
}

private fun isRunExpanded(
    run: RunActivityState,
    isLastTurn: Boolean,
    running: Boolean,
    awaitingAnswer: Boolean,
    expandedRuns: Map<String, Boolean>,
): Boolean {
    val live = isLastTurn && running
    if (!live && !(isLastTurn && awaitingAnswer)) return false
    val isWorking = live && run.status == RunStatus.Working
    return if (isWorking) {
        expandedRuns[run.runId] ?: true
    } else {
        expandedRuns[run.runId] ?: awaitingAnswer
    }
}
