package com.console.mobile.data.model

import kotlinx.serialization.ExperimentalSerializationApi
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonClassDiscriminator

@Serializable
sealed interface MessageContent

@Serializable
@SerialName("text")
data class TextPart(
    val text: String,
    val thoughtSignature: String? = null,
) : MessageContent

@Serializable
@SerialName("thinking")
data class ThinkingPart(
    val text: String,
) : MessageContent

@Serializable
@SerialName("toolCall")
data class ToolCallPart(
    val call: ToolCall,
) : MessageContent

@Serializable
@SerialName("image")
data class ImagePart(
    val data: String,
    val mimeType: String,
) : MessageContent

@Serializable
data class BrowserAnnotation(
    val id: String,
    val selector: String = "",
    val componentName: String? = null,
    val sourceLocation: String? = null,
    val userComment: String = "",
    val screenshotBase64: String? = null,
)

@OptIn(ExperimentalSerializationApi::class)
@Serializable
@JsonClassDiscriminator("role")
sealed interface AgentMessage {
    val id: String?
    val createdAt: Long?
}

@Serializable
@SerialName("user")
data class UserMessage(
    override val id: String? = null,
    override val createdAt: Long? = null,
    val content: String,
    val attachments: List<ImagePart> = emptyList(),
    val annotations: List<BrowserAnnotation> = emptyList(),
    val contextFiles: List<String> = emptyList(),
    /** Mode the turn ran under; null for messages stored before the server recorded it. */
    val approvalMode: String? = null,
    /** Server-initiated turn source ("automation", "webhook"); null for user-typed prompts. */
    val source: String? = null,
    /** Provider of the session that sent an inter-session prompt, alongside a "Message from <title>" source. */
    val sourceProvider: String? = null,
    /** Server-resolved display text (file-comment blocks stripped); null for live messages. */
    val displayText: String? = null,
    /** Server-resolved mention chips; empty for live messages. */
    val mentions: List<ResolvedMention> = emptyList(),
) : AgentMessage

/** One server-resolved display chip in a user message. */
@Serializable
data class ResolvedMention(
    val start: Int = 0,
    val end: Int = 0,
    val path: String = "",
    val label: String = "",
    val kind: String? = null,
    val lines: String? = null,
    val comment: String? = null,
)

@Serializable
@SerialName("assistant")
data class AssistantMessage(
    override val id: String? = null,
    override val createdAt: Long? = null,
    val content: List<MessageContent> = emptyList(),
    val stopReason: String? = null,
    /** Server-computed output throughput; null when it could not measure. */
    val tokPerSec: Double? = null,
) : AgentMessage

@Serializable
@SerialName("toolResult")
data class ToolResultMessage(
    override val id: String? = null,
    override val createdAt: Long? = null,
    val results: List<ToolResult> = emptyList(),
) : AgentMessage
