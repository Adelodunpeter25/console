package com.console.mobile.data.model

import com.console.mobile.data.api.ConsoleJson
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.builtins.ListSerializer
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.JsonTransformingSerializer

@Serializable
data class AskQuestionRequest(
    val requestId: String,
    val question: String,
    val options: List<String> = emptyList(),
    val isMultiSelect: Boolean = false,
    val skippable: Boolean = false,
    val batchId: String? = null,
)

// Subagent rows moved to the shared protobuf schema (console.v1 from
// proto/console/v1): counts narrow to int32 and stay JSON numbers,
// activity args cross as raw JSON bytes. Start/activity/end EVENT
// frames are schema'd too (console.v1.SubagentStartEvent etc.) and
// stay flattened under the frame's type tag; Android reads subagent
// rows from GET /subagents, so the flat frames are covered by the
// golden fixtures instead of a decode path here.

@Serializable
data class BackgroundWork(
    val id: String,
    val sessionId: String,
    val parentRunId: String? = null,
    val parentCallId: String? = null,
    val kind: String,
    val status: String,
    val createdAt: String,
    val startedAt: String? = null,
    val finishedAt: String? = null,
    val summary: String? = null,
    val error: String? = null,
    val metadata: Map<String, String> = emptyMap(),
)

/** Binary bootstrap rows are protobuf now; the JSON path decodes the same shape. */
fun console.v1.BackgroundWork.toUi(): BackgroundWork =
    BackgroundWork(
        id = id,
        sessionId = session_id,
        parentRunId = parent_run_id,
        parentCallId = parent_call_id,
        kind = kind,
        status = status,
        createdAt = created_at,
        startedAt = started_at,
        finishedAt = finished_at,
        summary = summary,
        error = error,
        metadata = metadata,
    )

/** One read of a detached shell's buffered output (see the background-work output route). */
@Serializable
data class BackgroundWorkOutput(
    val stdout: String = "",
    val stderr: String = "",
    val nextCursor: Int = 0,
    val truncated: Boolean = false,
    val status: String = "",
    val exitCode: Int? = null,
    val timedOut: Boolean = false,
)

/**
 * One pushed frame of a shell's live output. [stdout] is only what is new since
 * the previous frame; [stderr] is present only when it changed.
 */
@Serializable
data class BackgroundWorkOutputFrame(
    val stdout: String = "",
    val stderr: String? = null,
    val nextCursor: Int = 0,
    val truncated: Boolean = false,
    val status: String = "",
    val exitCode: Int? = null,
    val timedOut: Boolean = false,
)

/** Fold one pushed frame into the output accumulated so far. */
fun BackgroundWorkOutput?.applyFrame(frame: BackgroundWorkOutputFrame): BackgroundWorkOutput {
    val base = this ?: BackgroundWorkOutput()
    return base.copy(
        stdout = base.stdout + frame.stdout,
        stderr = frame.stderr ?: base.stderr,
        nextCursor = frame.nextCursor,
        truncated = base.truncated || frame.truncated,
        status = frame.status,
        exitCode = frame.exitCode,
        timedOut = frame.timedOut,
    )
}

/** Agent session SSE event. */
@Serializable
data class AgentSessionEvent(
    val type: String,
    val prompt: String? = null,
    val source: String? = null,
    val sourceProvider: String? = null,
    // sessionStart carries the server's run clock so the badge does not
    // depend on this device's clock or on when it attached to the stream.
    val startedAt: String? = null,
    val elapsedMs: Long? = null,
    val turnId: String? = null,
    // Per-token delta: raw until consumed below; the payload is
    // console.v1.ModelStreamPart, decoded with Moshi in ChatEvents
    // (the same nested-proto pattern used for live tool payloads).
    val part: JsonElement? = null,
    // Turn-close snapshot: raw until consumed below; the payload is
    // console.v1.AgentAssistantMessage, decoded with Moshi in ChatEvents.
    val turn: JsonElement? = null,
    // The turn's text was left blank because it was already streamed;
    // StepText puts it back before anything reads the event.
    val textStreamed: Boolean = false,
    // turnStart payload: raw until consumed below; the full user message
    // (console.v1.AgentUserMessage) so drained/steered turns paint their
    // attachments live instead of only after a history reload.
    val userMessage: JsonElement? = null,
    // turnStart: the id the user message is stored under, so the optimistic
    // bubble painted locally can be stamped instead of keeping its local id.
    val userMessageId: String? = null,
    // Live tool payloads: raw until consumed below; the payloads are
    // console.v1.ToolCall/ToolResult (args/content as JSON bytes),
    // decoded with Moshi in ChatEvents.
    val calls: List<JsonElement>? = null,
    val request: JsonElement? = null,
    val requestId: String? = null,
    // contextUpdate payload: raw until consumed; console.v1.ContextSnapshot,
    // decoded with Moshi in ChatEvents.
    val context: JsonElement? = null,
    val result: JsonElement? = null,
    // toolExecutionResult: where the whole body is, and its size in bytes. A
    // large body arrives as a preview only; both are absent from an older server.
    val resultMessageId: String? = null,
    val resultSize: Long? = null,
    val results: List<JsonElement>? = null,
    // backgroundWorkContinue label ("Bash tool completed, continuing agent").
    val message: String? = null,
    // backgroundWorkContinue only: the sessions a report wake is about.
    val reports: List<com.console.mobile.core.chat.WakeReportRow>? = null,
    val summary: String? = null,
    val originalMessageCount: Int? = null,
    val compactedMessageCount: Int? = null,
    val tokensBefore: Int? = null,
    val tokensAfter: Int? = null,
    val compactedMessages: List<AgentMessage>? = null,
    val title: String? = null,
    val approvalMode: String? = null,
    @Serializable(with = EventErrorSerializer::class)
    val error: EventError? = null,
    // Staged next-turn prompt: raw until the event stream migrates (Phase 4
    // schemas the frames); the payload is console.v1.QueuedPrompt, decoded
    // with Moshi where the queue screen needs it (see SessionQueueFixtureTest).
    val queuedPrompt: JsonElement? = null,
    // The whole queue, next to run first; the first entry is what the chat shows.
    val queuedPrompts: List<JsonElement>? = null,
    // queueUpdated only: the front prompt just started running rather than the
    // queue being edited, so the new turn opens on this same stream.
    val drained: Boolean = false,
    val reason: String? = null,
    // Background work lifecycle events: a single record on start/progress/completed/cancelled,
    // or a list on backgroundWorkContinue.
    @SerialName("work")
    val workElement: JsonElement? = null,
    // subagent fields (flattened)
    val subagentId: String? = null,
    val parentToolCallId: String? = null,
    val name: String? = null,
    val role: String? = null,
    val model: String? = null,
    val turnIndex: Int? = null,
    val toolCallId: String? = null,
    val toolName: String? = null,
    val args: JsonElement? = null,
    val status: String? = null,
    val totalTurns: Int? = null,
) {
    val work: BackgroundWork?
        get() =
            when (val el = workElement) {
                is JsonObject -> {
                    try {
                        ConsoleJson.decodeFromJsonElement(BackgroundWork.serializer(), el)
                    } catch (_: Exception) {
                        null
                    }
                }

                else -> {
                    null
                }
            }

    val works: List<BackgroundWork>
        get() =
            when (val el = workElement) {
                is JsonArray -> {
                    try {
                        ConsoleJson.decodeFromJsonElement(
                            ListSerializer(BackgroundWork.serializer()),
                            el,
                        )
                    } catch (_: Exception) {
                        emptyList()
                    }
                }

                is JsonObject -> {
                    listOfNotNull(work)
                }

                else -> {
                    emptyList()
                }
            }
}

@Serializable
data class EventError(
    val message: String,
    val data: JsonElement? = null,
)

/** The error frame nests its message; subagent frames carry it as plain text. */
object EventErrorSerializer : JsonTransformingSerializer<EventError>(EventError.serializer()) {
    override fun transformDeserialize(element: JsonElement): JsonElement =
        if (element is JsonPrimitive) JsonObject(mapOf("message" to element)) else element
}
