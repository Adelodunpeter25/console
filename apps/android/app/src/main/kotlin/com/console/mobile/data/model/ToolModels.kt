package com.console.mobile.data.model

import kotlinx.serialization.Serializable
import kotlinx.serialization.Transient

@Serializable
enum class ApprovalMode(
    val value: String,
) {
    @kotlinx.serialization.SerialName("plan-mode")
    PlanMode("plan-mode"),

    @kotlinx.serialization.SerialName("full-access")
    FullAccess("full-access"),
    ;

    companion object {
        /** Unknown or legacy wire values (always-ask, accept-edits) fall back to Plan, as the server does. */
        fun fromValue(v: String?): ApprovalMode = entries.firstOrNull { it.value == v } ?: PlanMode
    }
}

@Serializable
data class ApprovalModeOption(
    val value: ApprovalMode,
    val label: String,
    val description: String,
)

@Serializable
data class ToolCall(
    val id: String,
    val name: String,
    val arguments: kotlinx.serialization.json.JsonElement? = null,
    val thoughtSignature: String? = null,
    // Server-classified presentation fields (proto console.v1.ToolCall):
    // label, kind flags and icon key are derived at the wire boundary so
    // clients render instead of parsing names. Old sessions predating
    // classification show raw names and generic icons.
    val label: String? = null,
    val kindFlags: Int? = null,
    val icon: String? = null,
    val summary: String? = null,
    /** Message to load the arguments from on expand, when a history page left them out. */
    val argumentsMessageId: String? = null,
) {
    private fun flag(bit: Int) = kindFlags?.let { it and bit != 0 } ?: false

    val isEdit: Boolean get() = flag(1)
    val isWrite: Boolean get() = flag(2)
    val isRead: Boolean get() = flag(4)
    val isFileTarget: Boolean get() = flag(8)
    val isSubagent: Boolean get() = flag(16)

    /** Display label: the server-derived field, else the raw name. */
    val displayLabel: String get() = label ?: name
}

// ToolCallPreview moved to the shared protobuf schema
// (console.v1.ToolCallPreview): the stream preview carries id+name only;
// args arrive with the toolExecutionStart frame.

@Serializable
data class ToolResult(
    val toolCallId: String,
    val toolName: String? = null,
    val content: kotlinx.serialization.json.JsonElement? = null,
    val isError: Boolean = false,
    /** Client-rendered artifact (see feature/chat/visual). Never sent to a provider. */
    val visual: VisualArtifact? = null,
    /** Client-rendered HTML page artifact (see feature/chat/html). Never sent to a provider. */
    val html: HtmlArtifact? = null,
    /** MCP App view the result renders in (see feature/chat/mcpapp). Never sent to a provider. */
    val mcpApp: McpAppArtifact? = null,
    /** Length of a body the server left out of a history page; 0 when inline. */
    val omittedSize: Int = 0,
    /** Message holding the full body, used to fetch it on expand. */
    val resultMessageId: String? = null,
    /** Tool calls a code script made, as display rows in start order. */
    val calls: List<InnerCall> = emptyList(),
)

@Serializable
data class InnerCall(
    val tool: String,
    val summary: String,
    val isError: Boolean = false,
)

/** A versioned visual spec, parsed once at the wire boundary and reused while rendering. */
@Serializable
data class VisualArtifact(
    val version: Int,
    val spec: kotlinx.serialization.json.JsonElement,
    val id: String = newVisualId(),
    @Transient val parsed: VisualParse? = null,
)

private val visualSeq =
    java.util.concurrent.atomic
        .AtomicLong()

internal fun newVisualId(): String = "vis-${visualSeq.incrementAndGet()}"

/** An HTML page artifact attached to a render tool result. */
@Serializable
data class HtmlArtifact(
    val path: String,
    val title: String = "",
    val height: Int = 0,
    val snapshotBase64: String? = null,
)

/**
 * An MCP App attached to a tool result: the `ui://` view the tool's MCP server
 * declared, plus the call's input and result the view is handed.
 */
@Serializable
data class McpAppArtifact(
    val serverId: String,
    val tool: String,
    val resourceUri: String,
    val toolInput: kotlinx.serialization.json.JsonElement? = null,
    val toolResult: kotlinx.serialization.json.JsonElement? = null,
)

class ToolError(
    message: String,
) : Exception(message)
