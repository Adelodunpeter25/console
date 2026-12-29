package com.console.mobile.data.stream

import com.console.mobile.data.model.AgentSessionEvent
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive

/**
 * A step's closing frame repeats all the text that was streamed before it. This
 * client asks the server to leave that copy out ([HEADER]) and rebuilds the
 * frame here. An older server ignores the header and sends the text again.
 *
 * Holds what one connection has streamed for the current step.
 */
class StepText {
    private val text = StringBuilder()
    private val thinking = StringBuilder()

    /** Follow the stream, filling in a closing frame whose text was left out. */
    fun restore(event: AgentSessionEvent): AgentSessionEvent {
        when (event.type) {
            "modelStreamStart" -> {
                reset()
            }

            "modelStreamPart" -> {
                val part = event.part as? JsonObject ?: return event
                (part["text"] as? JsonPrimitive)?.let { text.append(it.content) }
                (part["thinking"] as? JsonPrimitive)?.let { thinking.append(it.content) }
            }

            "modelStreamEnd" -> {
                val turn = event.turn as? JsonObject
                val filled = if (event.textStreamed && turn != null) event.copy(turn = fill(turn)) else event
                reset()
                return filled
            }
        }
        return event
    }

    private fun reset() {
        text.setLength(0)
        thinking.setLength(0)
    }

    private fun fill(turn: JsonObject): JsonObject {
        val content =
            (turn["content"] as? JsonArray).orEmpty().map { part ->
                val fields = part as? JsonObject
                when {
                    fields == null -> part
                    "text" in fields -> withText(fields, "text", text)
                    "thinking" in fields -> withText(fields, "thinking", thinking)
                    else -> part
                }
            }
        return JsonObject(turn + ("content" to JsonArray(content)))
    }

    private fun withText(
        part: JsonObject,
        kind: String,
        streamed: StringBuilder,
    ): JsonObject {
        val body = (part[kind] as? JsonObject).orEmpty()
        return JsonObject(part + (kind to JsonObject(body + ("text" to JsonPrimitive(streamed.toString())))))
    }

    companion object {
        const val HEADER = "X-Text-Once"
    }
}
