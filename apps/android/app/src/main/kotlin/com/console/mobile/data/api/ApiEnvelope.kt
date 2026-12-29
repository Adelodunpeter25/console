package com.console.mobile.data.api

import kotlinx.serialization.json.Json

val ConsoleJson =
    Json {
        ignoreUnknownKeys = true
        isLenient = true
        coerceInputValues = true
        explicitNulls = false
        encodeDefaults = true
    }

fun <T> unwrapEnvelope(
    body: Envelope<T>,
    action: String,
): T {
    if (body.success == false || body.data == null) {
        throw ApiException(body.error ?: "Failed to $action")
    }
    return body.data
}

data class Envelope<T>(
    val success: Boolean,
    val data: T?,
    val error: String?,
    val seq: Long? = null,
)

/** A list plus the server-wide event cursor read before it was built. */
data class SessionListWithCursor(
    val sessions: List<console.v1.SessionListItem>,
    val seq: Long?,
)

class ApiException(
    message: String,
    val code: String? = null,
    /** The server's own word for a refusal, like "offline"; [code] is the HTTP status. */
    val reason: String? = null,
) : Exception(message)
