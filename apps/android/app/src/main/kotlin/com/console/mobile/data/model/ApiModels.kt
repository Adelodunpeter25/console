package com.console.mobile.data.model

import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonElement

/** One open agent browser tab on the server (`GET /api/sessions/:id/browser/tabs`). */
data class AgentBrowserTab(
    val id: String,
    val url: String = "",
    val title: String = "",
    val active: Boolean = false,
)

@Serializable
data class ApiResponse<T>(
    val success: Boolean,
    val data: T? = null,
    val error: String? = null,
)

@Serializable
data class CreateSessionDto(
    /** Send an explicit `projectId: null` — the server creates a "No project" scratchpad chat instead of inferring a project from the folder. */
    @kotlinx.serialization.Transient val clearProject: Boolean = false,
    val cwd: String? = null,
    val projectId: String? = null,
    val modelId: String? = null,
    val provider: String? = null,
    val title: String? = null,
    val approvalMode: String? = null,
    val thinkingLevel: String? = null,
    val box: Boolean = false,
    val worktree: CreateWorktreeDto? = null,
)

@Serializable
data class CreateWorktreeDto(
    val branch: String? = null,
    val baseBranch: String? = null,
)

/**
 * POST /api/sessions/with-worktree — the instant launch: the server creates
 * the session immediately, then provisions the worktree and runs [prompt] in
 * the background. The response header carries `launchState`
 * ("provisioning"/"failed") until the prompt is running.
 */
@Serializable
data class LaunchWorktreeDto(
    val cwd: String? = null,
    val projectId: String? = null,
    val title: String? = null,
    val modelId: String? = null,
    val provider: String? = null,
    val approvalMode: String? = null,
    val thinkingLevel: String? = null,
    val worktree: CreateWorktreeDto,
    val prompt: RunPromptDto,
)

/**
 * POST /api/sessions/with-box — the box mirror of [LaunchWorktreeDto]. The
 * server copies the project folder and runs [prompt] in the background; no
 * worktree key is sent because a box and a worktree cannot coexist.
 */
@Serializable
data class LaunchBoxDto(
    val cwd: String? = null,
    val projectId: String? = null,
    val title: String? = null,
    val modelId: String? = null,
    val provider: String? = null,
    val approvalMode: String? = null,
    val thinkingLevel: String? = null,
    val prompt: RunPromptDto,
)

@Serializable
data class UpdateSessionDto(
    /** Send an explicit `projectId: null` — the server moves the chat to "No project". */
    @kotlinx.serialization.Transient val clearProject: Boolean = false,
    val title: String? = null,
    val cwd: String? = null,
    val projectId: String? = null,
    val modelId: String? = null,
    val provider: String? = null,
    val approvalMode: String? = null,
    val thinkingLevel: String? = null,
    val pinned: Boolean? = null,
)

@Serializable
data class RunPromptDto(
    val prompt: String,
    val modelId: String? = null,
    val provider: String? = null,
    val approvalMode: String? = null,
    // The run request carries its own level; the server does not fall back to
    // the one saved on the session, so the picker's choice has to ride along.
    val thinkingLevel: String? = null,
    val attachments: List<ImageAttachment> = emptyList(),
    val contextFiles: List<String> = emptyList(),
    /** The same on every resend of one prompt, so a server that already has it does not run it twice. */
    val clientMessageId: String? = null,
)

/**
 * An image staged in the composer draft.
 *
 * Held as raw bytes rather than a base64 [String]: base64 costs an extra 33% of
 * the image size, and every thumbnail would decode it straight back out again.
 * [ImageAttachmentSerializer] produces the base64 form only at the boundary
 * where base64 is actually needed — the `/api` request body — so it keeps the
 * exact `{"data", "mimeType"}` shape the server expects. Attachments are never
 * persisted locally; the synced draft carries none.
 *
 * Identity equality (a ByteArray compares by reference anyway): the composer
 * strip and the preview dialog both rely on the instance in the list being the
 * same one the user tapped. `thumbnailBytes` is a small decode used only by
 * the strip; the serializer ignores it because the wire form needs full bytes.
 */
class StagedFile(
    val id: String,
    val fileName: String,
    val bytes: ByteArray,
    val mimeType: String,
    /** True while the pick-time upload is in flight; the strip shows a spinner. */
    val uploading: Boolean = false,
)

@Serializable
data class UploadResult(
    val name: String,
    val path: String,
    val size: Long = 0,
)

@Serializable(with = ImageAttachmentSerializer::class)
class ImageAttachment(
    val id: String,
    val bytes: ByteArray,
    val mimeType: String,
    val thumbnailBytes: ByteArray? = null,
    /** Server path once the image is uploaded; the run request then carries it instead of the bytes. */
    val uploadedPath: String? = null,
    /** True while the add-time upload is in flight; sending waits for it. */
    val uploading: Boolean = false,
) {
    fun withUpload(
        path: String? = uploadedPath,
        uploading: Boolean = this.uploading,
    ) = ImageAttachment(id, bytes, mimeType, thumbnailBytes, path, uploading)
}

/** The on-the-wire / on-disk shape of an [ImageAttachment]. */
@Serializable
private data class ImageAttachmentWire(
    val data: String? = null,
    val path: String? = null,
    val mimeType: String,
)

object ImageAttachmentSerializer : kotlinx.serialization.KSerializer<ImageAttachment> {
    private val wire = ImageAttachmentWire.serializer()

    override val descriptor: kotlinx.serialization.descriptors.SerialDescriptor get() = wire.descriptor

    override fun serialize(
        encoder: kotlinx.serialization.encoding.Encoder,
        value: ImageAttachment,
    ) = wire.serialize(
        encoder,
        if (value.uploadedPath != null) {
            ImageAttachmentWire(path = value.uploadedPath, mimeType = value.mimeType)
        } else {
            ImageAttachmentWire(data = encodeBase64(value.bytes), mimeType = value.mimeType)
        },
    )

    override fun deserialize(decoder: kotlinx.serialization.encoding.Decoder): ImageAttachment {
        val w = wire.deserialize(decoder)
        return ImageAttachment(newAttachmentId(), decodeBase64(w.data.orEmpty()), w.mimeType)
    }
}

private var attachmentSeq = 0L

internal fun newAttachmentId(): String = "att-${++attachmentSeq}"

internal fun encodeBase64(bytes: ByteArray): String = android.util.Base64.encodeToString(bytes, android.util.Base64.NO_WRAP)

/** Returns an empty array for undecodable input rather than throwing, so one
 * corrupt cached attachment cannot drop the whole draft. */
internal fun decodeBase64(data: String): ByteArray =
    try {
        if (data.isBlank()) ByteArray(0) else android.util.Base64.decode(data, android.util.Base64.DEFAULT)
    } catch (_: Exception) {
        ByteArray(0)
    }

// QueuedPrompt moved to the shared protobuf schema (console.v1.QueuedPrompt
// from proto/console/v1): attachments/annotations reuse the message schema,
// created_at stays the server's RFC3339 string, optionals stay absent.

@Serializable
data class OAuthLoginUrlDto(
    val provider: String,
)

/** Body of POST /api/auth/github/pat. The token is sent once and never kept. */
@Serializable
data class GitHubTokenDto(
    val token: String,
)

/**
 * One repository from GET /api/github/repos — the connected account's repos,
 * shown in the project pickers' GitHub section. `cloneUrl` is what
 * POST /api/projects/clone takes as its url.
 */
@Serializable
data class GithubRepo(
    val fullName: String,
    val name: String,
    val private: Boolean,
    val description: String? = null,
    val htmlUrl: String,
    val cloneUrl: String,
    val pushedAt: String? = null,
)

/**
 * Body for PUT /api/providers/:id/credential.
 *
 * camelCase `apiKey` to match the server's protojson field name — this is the
 * one place a wire name is hand-written rather than generated, so it is named
 * explicitly rather than relying on a naming strategy.
 */
@Serializable
data class ProviderCredentialRequest(
    val apiKey: String,
)

@Serializable
data class OAuthCallbackDto(
    val provider: String,
    val code: String,
    val state: String? = null,
)

@Serializable
data class AnswerQuestionDto(
    val requestId: String,
    val answer: JsonElement,
)

// SlashCommandInfo and FileSearchResponse moved to the shared protobuf schema
// (console.v1 from proto/console/v1/assist.proto): SlashCommandInfo is now
// console.v1.SlashCommandInfo and the search envelope console.v1.AssistFileSearchResponse.
// Wire types are decoded through WireJsonAdapterFactory in OkHttpConsoleApi, not
// kotlinx, so these deliberately stay non-@Serializable.

/** One user prompt from `GET /api/sessions/:id/prompts`; `id` matches the loaded message's id. */
@Serializable
data class SessionPrompt(
    val id: String,
    val createdAt: Long = 0,
    val preview: String = "",
)

// ProjectInfo moved to the shared protobuf schema (console.v1 from
// proto/console/v1): timestamps now arrive as protojson strings, so the
// hand-written data class with Long timestamps was deleted.

// ProviderAuthStatus moved to the shared protobuf schema (console.v1).

// Header is the shared Wire type; messages stay hand-written until the
// messages slice migrates. Deliberately NOT @Serializable: decoded manually
// in OkHttpConsoleApi.getSession (envelope + Moshi header + kotlinx messages).
data class SessionDetailResponse(
    val header: console.v1.SessionHeader,
    val turns: List<com.console.mobile.core.chat.TranscriptTurn> = emptyList(),
    val hasMore: Boolean = false,
    val nextCursor: Long? = null,
)

// One-call chat open: `GET /api/sessions/:id/bootstrap`. Decoded manually in
// OkHttpConsoleApi.getSessionBootstrap, like SessionDetailResponse.
data class SessionBootstrapResponse(
    val detail: SessionDetailResponse,
    val changes: List<console.v1.SessionFileChange> = emptyList(),
    val fileChangeSummary: console.v1.FileChangeSummary? = null,
    val suggestions: List<String> = emptyList(),
    val queuedPrompts: List<console.v1.QueuedPrompt> = emptyList(),
    val backgroundWork: List<BackgroundWork> = emptyList(),
    val draft: console.v1.ChatDraft? = null,
    val pendingQuestions: List<console.v1.AskQuestionRequest> = emptyList(),
    /** [changes] covers only the turns on this page. */
    val changesPartial: Boolean = false,
)

// FsTreeEntry moved to the shared protobuf schema (console.v1 from
// proto/console/v1): sizes now arrive as protojson strings, and the
// never-populated git status is gone. Unset sizes decode as absent.

// Git working-tree types moved to the shared protobuf schema (console.v1
// from proto/console/v1): status codes stay plain strings, numstat counts
// narrow to uint32 so they stay JSON numbers.

@Serializable
data class FsChangeEvent(
    val type: String = "fsChange",
    val projectPath: String,
    val eventPath: String? = null,
)
