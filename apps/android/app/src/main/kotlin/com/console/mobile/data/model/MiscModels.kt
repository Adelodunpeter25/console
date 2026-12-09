package com.console.mobile.data.model

import kotlinx.serialization.Serializable

/** Partial PATCH body for /api/prompts. Empty projectId means global. */
@Serializable
data class PromptUpdate(
    val name: String? = null,
    val content: String? = null,
    val enabled: Boolean? = null,
    val projectId: String? = null,
    val clearProjectId: Boolean = false,
)

// NotificationEvent moved to the shared protobuf schema
// (console.v1.NotificationEvent from proto/console/v1): the SSE stream has
// no envelope, so the frame decodes straight off the wire.

// Usage quota types moved to the shared protobuf schema (console.v1 from
// proto/console/v1): trimmed to what the UI renders, with unit/status as
// plain strings. The old client-side resolveUsedFraction is gone — the
// server derives status/used_percent/reset_label (ToProtoReport), so the
// clients only render those.
