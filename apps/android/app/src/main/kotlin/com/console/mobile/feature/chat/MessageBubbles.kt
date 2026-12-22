package com.console.mobile.feature.chat

import androidx.compose.runtime.Composable
import com.console.mobile.data.model.AgentMessage
import com.console.mobile.data.model.AssistantMessage
import com.console.mobile.data.model.ImagePart
import com.console.mobile.data.model.TextPart
import com.console.mobile.data.model.ThinkingPart
import com.console.mobile.data.model.ToolCallPart
import com.console.mobile.data.model.ToolResultMessage
import com.console.mobile.data.model.UserMessage
import console.v1.SessionFileChange

/** Entry point for one transcript row: dispatch to the matching bubble. */
@Composable
fun MessageBubbleItem(
    sessionId: String,
    item: AgentMessage,
    fileChanges: List<SessionFileChange> = emptyList(),
    onOpenChange: ((SessionFileChange) -> Unit)? = null,
    onFork: ((String) -> Unit)? = null,
    onReply: ((String) -> Unit)? = null,
    sending: Boolean = false,
) {
    when (item) {
        is UserMessage -> {
            UserBubble(
                sessionId = sessionId,
                content = item.content,
                createdAt = item.createdAt,
                attachments = item.attachments,
                annotations = item.annotations,
                contextFiles = item.contextFiles,
                displayText = item.displayText,
                resolvedMentions = item.mentions,
                planMode = item.approvalMode == com.console.mobile.data.model.ApprovalMode.PlanMode.value,
                source = item.source,
                sourceProvider = item.sourceProvider,
                sending = sending,
            )
        }

        is ToolResultMessage -> {}

        is AssistantMessage -> {
            val hasToolCalls = item.content.any { it is ToolCallPart }
            if (hasToolCalls) return
            val text = item.content.filterIsInstance<TextPart>().joinToString("\n\n") { it.text }
            val thinking = item.content.filterIsInstance<ThinkingPart>().joinToString("\n\n") { it.text }
            val images = item.content.filterIsInstance<ImagePart>()
            if (text.isBlank() && thinking.isBlank() && images.isEmpty() && fileChanges.isEmpty() && item.stopReason != "error") return
            AssistantBubble(
                textContent = text.ifBlank { null },
                thinkingContent = thinking.ifBlank { null },
                images = images,
                isStreaming = false,
                createdAt = item.createdAt,
                fileChanges = fileChanges,
                onOpenChange = onOpenChange,
                messageId = item.id,
                onFork = onFork,
                tokPerSec = item.tokPerSec,
                onReply = onReply,
                isError = item.stopReason == "error",
            )
        }
    }
}
