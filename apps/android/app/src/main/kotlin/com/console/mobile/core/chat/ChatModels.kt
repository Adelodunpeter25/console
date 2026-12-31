package com.console.mobile.core.chat

import com.console.mobile.data.model.AskQuestionRequest
import com.console.mobile.data.model.AssistantMessage
import com.console.mobile.data.model.BackgroundWork
import com.console.mobile.data.model.ImageAttachment
import com.console.mobile.data.model.StagedFile
import com.console.mobile.data.model.ToolCall
import com.console.mobile.data.model.ToolResult
import com.console.mobile.data.model.UserMessage
import console.v1.ContextSnapshot
import console.v1.SubagentInfo
import kotlinx.serialization.Serializable

data class PendingQuestion(
    val request: AskQuestionRequest,
)

/** A title-only chip. Saved prompts show their name; generated suggestions show their text. */
data class PromptChip(
    val label: String,
    val prompt: String,
)

enum class RunStatus { Working, Completed, Aborted, Failed }

@Serializable
sealed interface ActivityEvent {
    val id: String

    @Serializable
    data class Text(
        override val id: String,
        val text: String,
    ) : ActivityEvent

    @Serializable
    data class Thinking(
        override val id: String,
        val text: String,
    ) : ActivityEvent

    @Serializable
    data class ToolCallEvent(
        override val id: String,
        val call: ToolCall,
        val result: ToolResult? = null,
    ) : ActivityEvent
}

@Serializable
data class RunActivityState(
    val runId: String,
    val startedAt: Long? = null,
    val elapsedMs: Long = 0,
    val events: List<ActivityEvent> = emptyList(),
    val status: RunStatus = RunStatus.Completed,
    val dividerLabel: String? = null,
)

/** A session that ended, listed under the wake it caused. */
@Serializable
data class WakeReportRow(
    val sessionId: String,
    val title: String,
    /** finished, failed, stopped or interrupted. */
    val state: String,
)

@Serializable
data class TranscriptTurn(
    val id: String,
    val createdAt: Long? = null,
    val userMessage: UserMessage? = null,
    val wakeLabel: String? = null,
    val wakeReports: List<WakeReportRow> = emptyList(),
    val run: RunActivityState? = null,
    val responses: List<AssistantMessage> = emptyList(),
)

data class ChatSessionState(
    val turns: List<TranscriptTurn> = emptyList(),
    val input: String = "",
    val running: Boolean = false,
    /** Id of the user message still on its way to the server; its bubble says so. */
    val sendingMessageId: String? = null,
    /** The run goes on, but its stream dropped and is being reopened. */
    val reconnecting: Boolean = false,
    val compacting: Boolean = false,
    val compactError: String? = null,
    val streamingText: String = "",
    val streamingThinking: String = "",
    val pendingQuestions: List<PendingQuestion> = emptyList(),
    val activeToolCalls: List<ToolCall> = emptyList(),
    val subagents: List<SubagentInfo> = emptyList(),
    val backgroundWork: List<BackgroundWork> = emptyList(),
    val queuedPrompts: List<console.v1.QueuedPrompt> = emptyList(),
    val suggestions: List<String> = emptyList(),
    val context: ContextSnapshot? = null,
    val attachments: List<ImageAttachment> = emptyList(),
    val pendingFiles: List<StagedFile> = emptyList(),
    // / Placeholder mention names whose uploads are in flight; they paint as
    // / spinner chips and must not ride the prompt until they resolve.
    val uploadingMentions: Set<String> = emptySet(),
    // / Placeholder mentions whose uploads failed; they paint red until removed.
    val failedMentions: Set<String> = emptySet(),
    // / Live upload percent per in-flight placeholder mention.
    val uploadPercent: Map<String, Int> = emptyMap(),
    val draftUpdatedAt: Long? = null,
    val focusRequest: Int = 0,
    val hasMoreMessages: Boolean = false,
    val nextCursor: Long? = null,
    val loadingOlder: Boolean = false,
)

data class ChatSnapshot(
    val turns: List<TranscriptTurn> = emptyList(),
    val streamingText: String = "",
    val streamingThinking: String = "",
    val activeToolCalls: List<ToolCall> = emptyList(),
    val liveToolResults: List<ToolResult> = emptyList(),
    val pendingQuestion: PendingQuestion? = null,
    val pendingQuestions: List<PendingQuestion> = emptyList(),
    val subagents: List<SubagentInfo> = emptyList(),
    val backgroundWork: List<BackgroundWork> = emptyList(),
    val running: Boolean = false,
    val queuedPrompts: List<console.v1.QueuedPrompt> = emptyList(),
)

fun createChatSessionState(): ChatSessionState = ChatSessionState()

/** Only detached shells that are still running: what the chat chip and sheet show. */
fun runningBackgroundShells(works: List<BackgroundWork>): List<BackgroundWork> = works.filter { it.kind == "shell" && it.status == "running" }
