package com.console.mobile.core.chat

import com.console.mobile.data.model.AgentSessionEvent
import com.console.mobile.data.model.AssistantMessage
import com.console.mobile.data.model.BackgroundWork
import com.console.mobile.data.model.TextPart
import com.console.mobile.data.model.ThinkingPart
import com.console.mobile.data.model.ToolCallPart
import com.console.mobile.data.model.ToolResult
import com.console.mobile.data.model.UserMessage
import com.console.mobile.data.model.toUi
import com.console.mobile.data.model.toUiUserMessage
import com.squareup.moshi.Moshi
import com.squareup.wire.WireJsonAdapterFactory
import console.v1.ContextSnapshot
import console.v1.ModelStreamPart
import console.v1.SubagentActivityItem
import console.v1.SubagentInfo
import okio.ByteString.Companion.encodeUtf8
import java.util.UUID
import console.v1.AgentAssistantMessage as WireAssistantMessage
import console.v1.AgentUserMessage as WireUserMessage
import console.v1.ToolCall as WireToolCall
import console.v1.ToolResult as WireToolResult

private val partJson =
    Moshi
        .Builder()
        .add(WireJsonAdapterFactory())
        .build()
        .adapter(ModelStreamPart::class.java)
private val wireMoshi = Moshi.Builder().add(WireJsonAdapterFactory()).build()
private val toolCallJson = wireMoshi.adapter(WireToolCall::class.java)
private val toolResultJson = wireMoshi.adapter(WireToolResult::class.java)
private val contextJson = wireMoshi.adapter(ContextSnapshot::class.java)
private val turnJson = wireMoshi.adapter(WireAssistantMessage::class.java)
private val userMessageJson = wireMoshi.adapter(WireUserMessage::class.java)
private val queuedPromptJson = wireMoshi.adapter(console.v1.QueuedPrompt::class.java)

/** The server sends only a preview of a live tool result larger than this. */
private const val LIVE_RESULT_PREVIEW_BYTES = 4096L

private fun decodeToolCall(raw: kotlinx.serialization.json.JsonElement): com.console.mobile.data.model.ToolCall? = runCatching { toolCallJson.fromJson(raw.toString()) }.getOrNull()?.toUi()

private fun decodeToolResult(raw: kotlinx.serialization.json.JsonElement): com.console.mobile.data.model.ToolResult? = runCatching { toolResultJson.fromJson(raw.toString()) }.getOrNull()?.toUi()

fun newMessageId(): String =
    try {
        UUID.randomUUID().toString()
    } catch (_: Exception) {
        "msg-${System.currentTimeMillis()}-${(Math.random() * 1e6).toInt()}"
    }

private fun updateTailTurn(
    session: ChatSessionState,
    update: (TranscriptTurn) -> TranscriptTurn,
): ChatSessionState {
    val turns = session.turns.toMutableList()
    if (turns.isEmpty()) {
        turns.add(update(TranscriptTurn(id = newMessageId(), createdAt = System.currentTimeMillis())))
    } else {
        turns[turns.lastIndex] = update(turns.last())
    }
    return session.copy(turns = turns)
}

private fun updateLatestRun(
    session: ChatSessionState,
    update: (RunActivityState) -> RunActivityState,
): ChatSessionState {
    val last = session.turns.lastOrNull() ?: return session
    val run = last.run ?: return session
    val turns = session.turns.toMutableList()
    turns[turns.lastIndex] = last.copy(run = update(run))
    return session.copy(turns = turns)
}

private fun ensureTailRun(
    session: ChatSessionState,
    now: Long = System.currentTimeMillis(),
): ChatSessionState =
    updateTailTurn(session) { turn ->
        if (turn.run != null) {
            turn
        } else {
            turn.copy(
                run =
                    RunActivityState(
                        runId = turn.id.ifEmpty { newMessageId() },
                        startedAt = turn.createdAt ?: now,
                        status = RunStatus.Working,
                        dividerLabel = turn.wakeLabel,
                    ),
            )
        }
    }

private fun setToolCallResult(
    events: List<ActivityEvent>,
    result: ToolResult,
): List<ActivityEvent> =
    events.map { e ->
        if (e is ActivityEvent.ToolCallEvent && e.call.id == result.toolCallId) e.copy(result = result) else e
    }

private fun finalizePendingToolCalls(events: List<ActivityEvent>): List<ActivityEvent> =
    events.map { e ->
        if (e is ActivityEvent.ToolCallEvent && e.result == null) {
            e.copy(result = ToolResult(toolCallId = e.call.id, toolName = e.call.name, content = null, isError = true))
        } else {
            e
        }
    }

private fun upsertBackgroundWork(
    current: List<BackgroundWork>,
    work: BackgroundWork,
): List<BackgroundWork> {
    val index = current.indexOfFirst { it.id == work.id }
    return if (index >= 0) current.toMutableList().also { it[index] = newestRecord(current, work) } else current + work
}

/** Finished work never starts again, so a "running" record that arrives after the finished one is only late. */
internal fun newestRecord(
    known: List<BackgroundWork>,
    work: BackgroundWork,
): BackgroundWork =
    if (work.status != "running") work else known.firstOrNull { it.id == work.id && it.status != "running" } ?: work

fun commitStreamingBuffer(session: ChatSessionState): ChatSessionState {
    if (session.streamingText.isEmpty() && session.streamingThinking.isEmpty()) {
        return session.copy(streamingText = "", streamingThinking = "")
    }
    val parts =
        buildList {
            if (session.streamingThinking.isNotEmpty()) add(ThinkingPart(session.streamingThinking))
            if (session.streamingText.isNotEmpty()) add(TextPart(session.streamingText))
        }
    val msg =
        AssistantMessage(
            id = newMessageId(),
            createdAt = System.currentTimeMillis(),
            content = parts,
        )
    return updateTailTurn(session) { turn ->
        turn.copy(responses = turn.responses + msg)
    }.copy(streamingText = "", streamingThinking = "")
}

fun applyChatEvent(
    session: ChatSessionState,
    event: AgentSessionEvent,
): ChatSessionState {
    return when (event.type) {
        "modelStreamPart" -> {
            val part = event.part?.let { runCatching { partJson.fromJson(it.toString()) }.getOrNull() }?.part
            val text = (part as? ModelStreamPart.Part.Text)?.value.orEmpty()
            val thinking = (part as? ModelStreamPart.Part.Thinking)?.value.orEmpty()
            if (text.isEmpty() && thinking.isEmpty()) {
                session
            } else {
                session.copy(
                    streamingText = session.streamingText + text,
                    streamingThinking = session.streamingThinking + thinking,
                )
            }
        }

        "modelStreamEnd" -> {
            val turnMsg =
                event.turn?.let { runCatching { turnJson.fromJson(it.toString()) }.getOrNull()?.toUi() } ?: run {
                    if (session.streamingText.isEmpty() && session.streamingThinking.isEmpty()) return session
                    return commitStreamingBuffer(session)
                }
            val normalized =
                turnMsg.copy(
                    id = turnMsg.id ?: newMessageId(),
                    createdAt = turnMsg.createdAt ?: System.currentTimeMillis(),
                )
            if (session.turns.any { t -> t.responses.any { it.id != null && it.id == normalized.id } }) {
                return session.copy(streamingText = "", streamingThinking = "")
            }
            val toolCalls = turnMsg.content.filterIsInstance<ToolCallPart>()
            if (toolCalls.isEmpty()) {
                return updateTailTurn(session) { t ->
                    t.copy(responses = t.responses + normalized)
                }.copy(streamingText = "", streamingThinking = "")
            }
            val withRun = ensureTailRun(session.copy(streamingText = "", streamingThinking = ""))
            val existingCallIds =
                withRun.turns
                    .lastOrNull()
                    ?.run
                    ?.events
                    ?.filterIsInstance<ActivityEvent.ToolCallEvent>()
                    ?.mapTo(HashSet()) { it.call.id }
                    .orEmpty()
            if (toolCalls.all { it.call.id in existingCallIds }) {
                return withRun
            }
            val newEvents = mutableListOf<ActivityEvent>()
            for (part in turnMsg.content) {
                when (part) {
                    is ThinkingPart -> {
                        if (part.text.isNotBlank()) {
                            newEvents.add(ActivityEvent.Thinking("thinking-${part.text.take(16)}-${System.currentTimeMillis()}", part.text))
                        }
                    }

                    is TextPart -> {
                        if (part.text.isNotBlank()) {
                            newEvents.add(ActivityEvent.Text("text-${part.text.take(16)}-${System.currentTimeMillis()}", part.text))
                        }
                    }

                    is ToolCallPart -> {
                        if (part.call.id !in existingCallIds) {
                            newEvents.add(ActivityEvent.ToolCallEvent(part.call.id, part.call))
                        }
                    }

                    else -> {}
                }
            }
            updateLatestRun(withRun.copy(activeToolCalls = toolCalls.map { it.call })) { run ->
                run.copy(events = run.events + newEvents)
            }
        }

        "toolExecutionStart" -> {
            session.copy(activeToolCalls = event.calls?.mapNotNull(::decodeToolCall) ?: emptyList())
        }

        "toolExecutionResult" -> {
            val decoded = event.result?.let(::decodeToolResult) ?: return session
            val size = event.resultSize ?: 0L
            val messageId = event.resultMessageId?.takeIf { it.isNotEmpty() }
            // Left out like in a history page: the row fetches the body when opened.
            val r =
                if (messageId != null && size > LIVE_RESULT_PREVIEW_BYTES) {
                    decoded.copy(omittedSize = size.coerceAtMost(Int.MAX_VALUE.toLong()).toInt(), resultMessageId = messageId)
                } else {
                    decoded
                }
            updateLatestRun(session) { run -> run.copy(events = setToolCallResult(run.events, r)) }
        }

        "toolExecutionEnd" -> {
            val results = event.results?.mapNotNull(::decodeToolResult) ?: emptyList()
            var s = session
            for (r in results) {
                s = updateLatestRun(s) { run -> run.copy(events = setToolCallResult(run.events, r)) }
            }
            s.copy(activeToolCalls = emptyList())
        }

        "sessionStart" -> {
            val now = System.currentTimeMillis()
            val serverStartedAt =
                event.elapsedMs?.let { now - it.coerceAtLeast(0) }
                    ?: event.startedAt?.let { value ->
                        runCatching {
                            java.time.Instant
                                .parse(value)
                                .toEpochMilli()
                        }.getOrNull()
                    }
                    ?: return session
            val withRun = if (session.turns.lastOrNull()?.run != null) session else ensureTailRun(session)
            updateLatestRun(withRun) { run ->
                if (run.status == RunStatus.Working) run.copy(startedAt = serverStartedAt) else run
            }.copy(running = true)
        }

        "turnStart" -> {
            // The server ships the full user message so turns this device did
            // not send locally (drained queue, steer, replay) paint with their
            // attachments; the plain prompt text stays the fallback.
            val wireUser =
                event.userMessage?.let {
                    runCatching { userMessageJson.fromJson(it.toString()) }.getOrNull()
                }
            val prompt = wireUser?.content ?: event.prompt
            val lastUser = session.turns.lastOrNull { it.userMessage != null }?.userMessage
            val serverUserId = event.userMessageId?.takeIf { it.isNotEmpty() }
            val alreadyShown = !prompt.isNullOrBlank() && lastUser?.content == prompt && lastUser.source == event.source
            if (alreadyShown && serverUserId != null && lastUser.id != serverUserId) {
                // Our optimistic bubble is already on screen; give it the
                // server's id so this turn's file changes attach to it.
                val stamped =
                    session.copy(
                        turns =
                            session.turns.map { turn ->
                                if (turn.userMessage?.id == lastUser.id) {
                                    turn.copy(userMessage = turn.userMessage?.copy(id = serverUserId))
                                } else {
                                    turn
                                }
                            },
                    )
                return ensureTailRun(stamped.copy(running = true))
            }
            if (!prompt.isNullOrBlank() && (lastUser?.content != prompt || lastUser.source != event.source)) {
                val now = System.currentTimeMillis()
                val settled = commitStreamingBuffer(session)
                val closed =
                    updateLatestRun(settled) { run ->
                        if (run.status != RunStatus.Working) {
                            run
                        } else {
                            run.copy(
                                status = RunStatus.Completed,
                                events = finalizePendingToolCalls(run.events),
                                elapsedMs = if (run.startedAt != null) now - run.startedAt else run.elapsedMs,
                            )
                        }
                    }
                val newTurn =
                    TranscriptTurn(
                        id = newMessageId(),
                        createdAt = now,
                        userMessage =
                            wireUser?.toUiUserMessage(serverUserId ?: newMessageId(), now)
                                ?: UserMessage(id = serverUserId ?: newMessageId(), createdAt = now, content = prompt, source = event.source, sourceProvider = event.sourceProvider),
                        run = RunActivityState(runId = newMessageId(), startedAt = now, status = RunStatus.Working),
                    )
                return closed.copy(
                    turns = closed.turns + newTurn,
                    running = true,
                    activeToolCalls = emptyList(),
                )
            }
            ensureTailRun(session.copy(running = true))
        }

        "turnEnd" -> {
            commitStreamingBuffer(session)
        }

        "sessionEnd" -> {
            val now = System.currentTimeMillis()
            val finalized =
                session.copy(
                    turns =
                        session.turns.map { turn ->
                            val run = turn.run
                            if (run == null || run.status != RunStatus.Working) {
                                turn
                            } else {
                                turn.copy(
                                    run =
                                        run.copy(
                                            status = RunStatus.Completed,
                                            events = finalizePendingToolCalls(run.events),
                                            elapsedMs = if (run.startedAt != null) now - run.startedAt else run.elapsedMs,
                                        ),
                                )
                            }
                        },
                )
            commitStreamingBuffer(finalized.copy(running = false, activeToolCalls = emptyList()))
        }

        "askQuestion" -> {
            session
        }

        "contextUpdate" -> {
            val snap = event.context?.let { runCatching { contextJson.fromJson(it.toString()) }.getOrNull() }
            if (snap == null) session else session.copy(context = snap)
        }

        "queueUpdated" -> {
            val queued =
                (event.queuedPrompts?.mapNotNull { runCatching { queuedPromptJson.fromJson(it.toString()) }.getOrNull() }
                    ?: event.queuedPrompt?.let { listOfNotNull(runCatching { queuedPromptJson.fromJson(it.toString()) }.getOrNull()) })
                    ?: emptyList()
            // A queued, edited, deleted or cleared queue is the server's list.
            if (!event.drained) return session.copy(queuedPrompts = queued)
            // Drained: the front prompt just started running as the next turn on
            // this same stream (a steer, or a queued prompt the settle drained).
            // That card is gone, but the rest of the queue is still staged behind
            // it. The chat keeps working until that turn's turnStart paints its
            // bubble, so running must stay true — the stream still has events
            // to deliver.
            session.copy(queuedPrompts = queued, running = true)
        }

        "subagentStart" -> {
            val sid = event.subagentId ?: return session
            val existing = session.subagents.firstOrNull { it.subagent_id == sid }
            val updatedList =
                if (existing != null) {
                    session.subagents.map { s ->
                        if (s.subagent_id == sid) {
                            s.copy(
                                name = event.name ?: s.name,
                                role = event.role ?: s.role,
                                prompt = event.prompt ?: s.prompt,
                                status = "running",
                            )
                        } else {
                            s
                        }
                    }
                } else {
                    session.subagents +
                        SubagentInfo(
                            subagent_id = sid,
                            parent_tool_call_id = event.parentToolCallId ?: "",
                            name = event.name ?: "",
                            role = event.role ?: "",
                            prompt = event.prompt ?: "",
                            current_turn = 1,
                            status = "running",
                            activities = emptyList(),
                            created_at = System.currentTimeMillis(),
                            updated_at = System.currentTimeMillis(),
                        )
                }
            session.copy(subagents = updatedList)
        }

        "subagentActivity" -> {
            val sid = event.subagentId ?: return session
            val turn = event.turnIndex ?: 1
            val callId = event.toolCallId ?: ""
            val toolName = event.toolName ?: ""
            val status = event.status ?: "running"
            val rawArgs = event.args?.toString() ?: ""
            val argsBytes = rawArgs.encodeUtf8()

            val updatedList =
                session.subagents.map { s ->
                    if (s.subagent_id == sid) {
                        val acts = s.activities.toMutableList()
                        val existingIdx = acts.indexOfFirst { it.tool_call_id == callId }
                        if (existingIdx >= 0) {
                            val currentAct = acts[existingIdx]
                            acts[existingIdx] =
                                currentAct.copy(
                                    status = status,
                                    error = event.error?.message ?: currentAct.error,
                                )
                        } else {
                            acts.add(
                                SubagentActivityItem(
                                    turn_index = turn,
                                    tool_call_id = callId,
                                    tool_name = toolName,
                                    status = status,
                                    args = argsBytes,
                                    error = event.error?.message,
                                ),
                            )
                        }
                        s.copy(
                            current_turn = maxOf(s.current_turn, turn),
                            activities = acts,
                            updated_at = System.currentTimeMillis(),
                        )
                    } else {
                        s
                    }
                }
            session.copy(subagents = updatedList)
        }

        "subagentEnd" -> {
            val sid = event.subagentId ?: return session
            val status = event.status ?: "completed"
            // A stopped one is done too: the user stopped it.
            if (status == "completed" || status == "aborted") {
                return session.copy(subagents = session.subagents.filterNot { it.subagent_id == sid })
            }
            val total = event.totalTurns
            val summary = event.summary
            val updatedList =
                session.subagents.map { s ->
                    if (s.subagent_id == sid) {
                        s.copy(
                            status = status,
                            summary = summary ?: s.summary,
                            error = event.error?.message ?: s.error,
                            current_turn = total ?: s.current_turn,
                            updated_at = System.currentTimeMillis(),
                        )
                    } else {
                        s
                    }
                }
            session.copy(subagents = updatedList)
        }

        "compaction" -> {
            val now = System.currentTimeMillis()
            val settled =
                updateLatestRun(commitStreamingBuffer(session)) { run ->
                    if (run.status != RunStatus.Working) {
                        run
                    } else {
                        run.copy(
                            status = RunStatus.Completed,
                            events = finalizePendingToolCalls(run.events),
                            elapsedMs = if (run.startedAt != null) now - run.startedAt else run.elapsedMs,
                        )
                    }
                }
            val label = event.summary?.takeIf { it.isNotBlank() } ?: "Context compacted"
            val compactionTurn =
                TranscriptTurn(
                    id = newMessageId(),
                    createdAt = now,
                    wakeLabel = label,
                    run =
                        RunActivityState(
                            runId = newMessageId(),
                            startedAt = now,
                            status = RunStatus.Working,
                            dividerLabel = label,
                        ),
                )
            settled.copy(turns = settled.turns + compactionTurn)
        }

        "backgroundWorkContinue" -> {
            val items = event.works
            var updated = session.backgroundWork
            for (w in items) {
                updated = upsertBackgroundWork(updated, w)
            }
            val now = System.currentTimeMillis()
            val settled =
                updateLatestRun(commitStreamingBuffer(session)) { run ->
                    if (run.status != RunStatus.Working) {
                        run
                    } else {
                        run.copy(
                            status = RunStatus.Completed,
                            events = finalizePendingToolCalls(run.events),
                            elapsedMs = if (run.startedAt != null) now - run.startedAt else run.elapsedMs,
                        )
                    }
                }
            val label = event.message ?: "Background work completed, continuing agent"
            val wakeTurn =
                TranscriptTurn(
                    id = newMessageId(),
                    createdAt = now,
                    wakeLabel = label,
                    wakeReports = event.reports.orEmpty(),
                    run =
                        RunActivityState(
                            runId = newMessageId(),
                            startedAt = now,
                            status = RunStatus.Working,
                            dividerLabel = label,
                        ),
                )
            settled.copy(
                backgroundWork = updated,
                turns = settled.turns + wakeTurn,
            )
        }

        "backgroundWorkStarted", "backgroundWorkProgress", "backgroundWorkCompleted", "backgroundWorkFailed", "backgroundWorkCancelled" -> {
            val items = event.works
            if (items.isEmpty()) return session
            var updated = session.backgroundWork
            for (w in items) {
                updated = upsertBackgroundWork(updated, w)
            }
            session.copy(backgroundWork = updated)
        }

        "streamReset" -> {
            session.copy(streamingText = "", streamingThinking = "", activeToolCalls = emptyList())
        }

        "error" -> {
            val msg = event.error?.message ?: "Unknown agent error"
            if (msg.lowercase().contains("abort")) {
                val aborted =
                    updateLatestRun(session) { run ->
                        run.copy(
                            status =
                                if (run.status ==
                                    RunStatus.Working
                                ) {
                                    RunStatus.Aborted
                                } else {
                                    run.status
                                },
                            events = finalizePendingToolCalls(run.events),
                        )
                    }
                commitStreamingBuffer(aborted.copy(running = false, activeToolCalls = emptyList()))
            } else {
                val withRun =
                    updateLatestRun(session) { run ->
                        run.copy(
                            status =
                                if (run.status ==
                                    RunStatus.Working
                                ) {
                                    RunStatus.Failed
                                } else {
                                    run.status
                                },
                            events = finalizePendingToolCalls(run.events),
                        )
                    }
                val committed = commitStreamingBuffer(withRun)
                updateTailTurn(committed) { turn ->
                    turn.copy(
                        responses =
                            turn.responses +
                                AssistantMessage(id = newMessageId(), content = listOf(TextPart("Error: $msg")), stopReason = "error"),
                    )
                }
            }
        }

        else -> {
            session
        }
    }
}

fun toChatSnapshot(session: ChatSessionState): ChatSnapshot {
    val lastRun = session.turns.lastOrNull()?.run
    val live = lastRun?.events?.filterIsInstance<ActivityEvent.ToolCallEvent>()?.mapNotNull { it.result } ?: emptyList()
    return ChatSnapshot(
        turns = session.turns,
        streamingText = session.streamingText,
        streamingThinking = session.streamingThinking,
        activeToolCalls = session.activeToolCalls,
        liveToolResults = live,
        pendingQuestion = session.pendingQuestions.lastOrNull(),
        pendingQuestions = session.pendingQuestions,
        subagents = session.subagents,
        backgroundWork = session.backgroundWork,
        running = session.running,
        queuedPrompts = session.queuedPrompts,
    )
}
