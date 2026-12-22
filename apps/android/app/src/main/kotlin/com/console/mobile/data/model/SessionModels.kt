package com.console.mobile.data.model

import kotlinx.serialization.Serializable

@Serializable
enum class SessionStatus(
    val value: String,
) {
    @kotlinx.serialization.SerialName("idle")
    Idle("idle"),

    @kotlinx.serialization.SerialName("working")
    Working("working"),

    @kotlinx.serialization.SerialName("done")
    Done("done"),

    @kotlinx.serialization.SerialName("needs_attention")
    NeedsAttention("needs_attention"),
    ;

    companion object {
        fun fromValue(v: String?): SessionStatus = entries.firstOrNull { it.value == v } ?: Idle
    }
}

// SessionHeader moved to the shared protobuf schema (console.v1 from
// proto/console/v1): timestamps arrive as protojson strings. SessionStatus
// stays hand-written: UI vocabulary with an Idle fallback, mapped with
// fromValue at the repository boundary.

/** Server-computed sidebar state; an absent or unknown row_status reads as Quiet. */
enum class SessionRowStatus(
    val value: String,
) {
    Running("running"),
    NeedsAttention("needs_attention"),
    Unread("unread"),
    Done("done"),
    Snoozed("snoozed"),
    Quiet("quiet"),
    ;

    companion object {
        fun fromValue(v: String?): SessionRowStatus = entries.firstOrNull { it.value == v } ?: Quiet
    }
}

/** The read toggle the server allows on a row; null when it offers none. */
enum class SessionReadAction(
    val value: String,
) {
    MarkRead("mark_read"),
    MarkUnread("mark_unread"),
    ;

    companion object {
        fun fromValue(v: String?): SessionReadAction? = entries.firstOrNull { it.value == v }
    }
}

// SessionFileChange moved to the shared protobuf schema (console.v1
// from proto/console/v1): counts narrow to uint32 and stay JSON
// numbers, updated_at arrives as a protojson string.
