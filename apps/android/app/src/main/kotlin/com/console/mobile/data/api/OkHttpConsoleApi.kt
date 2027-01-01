package com.console.mobile.data.api

import com.console.mobile.data.local.SavedReply
import com.console.mobile.data.model.AgentBrowserTab
import com.console.mobile.data.model.AnswerQuestionDto
import com.console.mobile.data.model.ApprovalModeOption
import com.console.mobile.data.model.Automation
import com.console.mobile.data.model.BackgroundWork
import com.console.mobile.data.model.BackgroundWorkOutput
import com.console.mobile.data.model.ChatMove
import com.console.mobile.data.model.ChatMoveOptions
import com.console.mobile.data.model.ChatMoveStatus
import com.console.mobile.data.model.CreateSessionDto
import com.console.mobile.data.model.GitHubTokenDto
import com.console.mobile.data.model.McpOAuthCallbackPayload
import com.console.mobile.data.model.McpSavePayload
import com.console.mobile.data.model.MoveModel
import com.console.mobile.data.model.MovedChat
import com.console.mobile.data.model.OAuthCallbackDto
import com.console.mobile.data.model.OAuthLoginUrlDto
import com.console.mobile.data.model.PromptUpdate
import com.console.mobile.data.model.ProviderCredentialRequest
import com.console.mobile.data.model.RunPromptDto
import com.console.mobile.data.model.SessionBootstrapResponse
import com.console.mobile.data.model.SessionDetailResponse
import com.console.mobile.data.model.UpdateSessionDto
import com.console.mobile.data.model.UploadResult
import com.console.mobile.data.model.WebhookSubscription
import com.console.mobile.data.model.toUi
import com.squareup.moshi.JsonReader
import com.squareup.moshi.Moshi
import com.squareup.wire.WireJsonAdapterFactory
import console.v1.AssistFileSearchResponse
import console.v1.AuthStatusResponse
import console.v1.ChatDraft
import console.v1.ConsoleSettings
import console.v1.CreateDirRequest
import console.v1.DeviceActionRequest
import console.v1.DeviceDescriptor
import console.v1.DeviceDiagnostics
import console.v1.FileSearchResult
import console.v1.ForwardedPort
import console.v1.FsBrowseResult
import console.v1.FsDirectoryTree
import console.v1.FsExistsResult
import console.v1.FsFileContent
import console.v1.FsTreeEntry
import console.v1.GitBranchesResponse
import console.v1.GitCheckoutRequest
import console.v1.GitCommitFilesResponse
import console.v1.GitCommitsResponse
import console.v1.GitDiffResponse
import console.v1.GitStatusSummary
import console.v1.McpServerStatus
import console.v1.McpTool
import console.v1.Model
import console.v1.ModelFavorite
import console.v1.OAuthLoginUrlResponse
import console.v1.ProjectInfo
import console.v1.ProjectScriptsResult
import console.v1.Prompt
import console.v1.ProviderCatalogEntry
import console.v1.ProviderCredentialStatus
import console.v1.ProviderCredentialStatuses
import console.v1.ProviderModelsResponse
import console.v1.PutDraftResponse
import console.v1.QueuedPrompt
import console.v1.ScriptRun
import console.v1.SessionFileChange
import console.v1.SessionHeader
import console.v1.SessionSettleResponse
import console.v1.SessionSnoozeResponse
import console.v1.SetFavoriteRequest
import console.v1.SetProviderCredentialResponse
import console.v1.SlashCommandInfo
import console.v1.UsageReport
import console.v1.UsageStats
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlinx.serialization.builtins.ListSerializer
import kotlinx.serialization.builtins.serializer
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.decodeFromJsonElement
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.longOrNull
import kotlinx.serialization.json.put
import kotlinx.serialization.json.putJsonObject
import okio.ByteString.Companion.toByteString
import java.net.URLEncoder

/** Tries at launching one chat before its prompt goes back to the composer. */
private const val LAUNCH_ATTEMPTS = 4

class OkHttpConsoleApi(
    private val http: HttpTransport,
) : ConsoleApi {
    // Moshi JSON layer for Wire types (shared protobuf schema). kotlinx stays
    // for the {success, data} envelope and all non-wire types.
    private val wireMoshi: Moshi by lazy { Moshi.Builder().add(WireJsonAdapterFactory()).build() }
    private val chatDraftAdapter by lazy { wireMoshi.adapter(ChatDraft::class.java) }
    private val putDraftResponseAdapter by lazy { wireMoshi.adapter(PutDraftResponse::class.java) }
    private val favoriteAdapter by lazy { wireMoshi.adapter(ModelFavorite::class.java) }
    private val setFavoriteAdapter by lazy { wireMoshi.adapter(SetFavoriteRequest::class.java) }
    private val settingsAdapter by lazy { wireMoshi.adapter(ConsoleSettings::class.java) }
    private val projectAdapter by lazy { wireMoshi.adapter(ProjectInfo::class.java) }
    private val usageReportAdapter by lazy { wireMoshi.adapter(UsageReport::class.java) }
    private val usageStatsAdapter by lazy { wireMoshi.adapter(UsageStats::class.java) }
    private val sessionAdapter by lazy { wireMoshi.adapter(SessionHeader::class.java) }
    private val sessionListItemAdapter by lazy { wireMoshi.adapter(console.v1.SessionListItem::class.java) }
    private val settleResponseAdapter by lazy { wireMoshi.adapter(SessionSettleResponse::class.java) }
    private val snoozeResponseAdapter by lazy { wireMoshi.adapter(SessionSnoozeResponse::class.java) }
    private val providerCatalogAdapter by lazy { wireMoshi.adapter(ProviderCatalogEntry::class.java) }
    private val providerModelsAdapter by lazy { wireMoshi.adapter(ProviderModelsResponse::class.java) }
    private val sessionChangeAdapter by lazy { wireMoshi.adapter(SessionFileChange::class.java) }
    private val sessionChangeDiffAdapter by lazy { wireMoshi.adapter(console.v1.SessionFileChangeDiff::class.java) }
    private val queuedPromptAdapter by lazy { wireMoshi.adapter(QueuedPrompt::class.java) }
    private val turnMoshi by lazy { wireMoshi.adapter(console.v1.TranscriptTurn::class.java) }
    private val toolResultMoshi by lazy { wireMoshi.adapter(console.v1.ToolResult::class.java) }
    private val gitDiffAdapter by lazy { wireMoshi.adapter(GitDiffResponse::class.java) }
    private val gitStatusAdapter by lazy { wireMoshi.adapter(GitStatusSummary::class.java) }
    private val gitBranchesAdapter by lazy { wireMoshi.adapter(GitBranchesResponse::class.java) }
    private val gitCommitsAdapter by lazy { wireMoshi.adapter(GitCommitsResponse::class.java) }
    private val gitCommitFilesAdapter by lazy { wireMoshi.adapter(GitCommitFilesResponse::class.java) }
    private val contextAdapter by lazy { wireMoshi.adapter(console.v1.ContextSnapshot::class.java) }
    private val gitCheckoutAdapter by lazy { wireMoshi.adapter(GitCheckoutRequest::class.java) }
    private val fsBrowseAdapter by lazy { wireMoshi.adapter(FsBrowseResult::class.java) }
    private val fsTreeAdapter by lazy { wireMoshi.adapter(FsDirectoryTree::class.java) }
    private val fsExistsAdapter by lazy { wireMoshi.adapter(FsExistsResult::class.java) }
    private val fsEntryAdapter by lazy { wireMoshi.adapter(FsTreeEntry::class.java) }
    private val fileSearchAdapter by lazy { wireMoshi.adapter(FileSearchResult::class.java) }
    private val slashCommandAdapter by lazy { wireMoshi.adapter(SlashCommandInfo::class.java) }
    private val promptAdapter by lazy { wireMoshi.adapter(Prompt::class.java) }
    private val authStatusAdapter by lazy { wireMoshi.adapter(AuthStatusResponse::class.java) }
    private val loginUrlAdapter by lazy { wireMoshi.adapter(OAuthLoginUrlResponse::class.java) }
    private val accountMutationAdapter by lazy { wireMoshi.adapter(console.v1.AccountMutationResponse::class.java) }
    private val githubStatusAdapter by lazy { wireMoshi.adapter(console.v1.GitHubAuthStatus::class.java) }
    private val providerCredentialsAdapter by lazy { wireMoshi.adapter(console.v1.ProviderCredentialStatuses::class.java) }
    private val setProviderCredentialAdapter by lazy { wireMoshi.adapter(console.v1.SetProviderCredentialResponse::class.java) }
    private val sttStatusAdapter by lazy { wireMoshi.adapter(console.v1.SttStatus::class.java) }
    private val setSttConfigAdapter by lazy { wireMoshi.adapter(console.v1.SetSttConfigResponse::class.java) }
    private val sttTranscriptAdapter by lazy { wireMoshi.adapter(console.v1.SttTranscript::class.java) }
    private val integrationsAdapter by lazy { wireMoshi.adapter(console.v1.IntegrationsResponse::class.java) }
    private val deviceAdapter by lazy { wireMoshi.adapter(DeviceDescriptor::class.java) }
    private val prListAdapter by lazy { wireMoshi.adapter(console.v1.PullRequestListResponse::class.java) }
    private val prDetailAdapter by lazy { wireMoshi.adapter(console.v1.PullRequestDetail::class.java) }
    private val prFilesAdapter by lazy { wireMoshi.adapter(console.v1.PullRequestFilesResponse::class.java) }
    private val prFileDiffAdapter by lazy { wireMoshi.adapter(console.v1.PullRequestFileDiffResponse::class.java) }
    private val prMergeAdapter by lazy { wireMoshi.adapter(console.v1.MergePullRequestResponse::class.java) }
    private val sessionPrsAdapter by lazy { wireMoshi.adapter(console.v1.SessionPullRequestsResponse::class.java) }
    private val prUnlinkAdapter by lazy { wireMoshi.adapter(console.v1.UnlinkPullRequestResponse::class.java) }
    private val forwardedPortAdapter by lazy { wireMoshi.adapter(ForwardedPort::class.java) }
    private val projectScriptsResultAdapter by lazy { wireMoshi.adapter(ProjectScriptsResult::class.java) }
    private val scriptRunAdapter by lazy { wireMoshi.adapter(ScriptRun::class.java) }
    private val stopScriptRunAdapter by lazy { wireMoshi.adapter(console.v1.StopScriptRunResponse::class.java) }
    private val deviceDiagnosticsAdapter by lazy { wireMoshi.adapter(DeviceDiagnostics::class.java) }
    private val deviceActionAdapter by lazy { wireMoshi.adapter(DeviceActionRequest::class.java) }
    private val assistSearchAdapter by lazy { wireMoshi.adapter(AssistFileSearchResponse::class.java) }
    private val fsFileContentAdapter by lazy { wireMoshi.adapter(FsFileContent::class.java) }
    private val createDirAdapter by lazy { wireMoshi.adapter(CreateDirRequest::class.java) }
    private val pairDeviceAdapter by lazy { wireMoshi.adapter(console.v1.PairDeviceRequest::class.java) }
    private val pairDeviceResponseAdapter by lazy { wireMoshi.adapter(console.v1.PairDeviceResponse::class.java) }

    private fun enc(v: String): String = URLEncoder.encode(v, "UTF-8")

    override suspend fun getSessions(
        cwd: String?,
        projectId: String?,
        onlyDeleted: Boolean,
        query: String?,
    ): List<console.v1.SessionListItem> {
        val params = mutableMapOf<String, String?>()
        if (cwd != null) params["cwd"] = cwd
        if (projectId != null) params["projectId"] = projectId
        if (onlyDeleted) params["onlyDeleted"] = "true"
        if (!query.isNullOrBlank()) params["query"] = query
        val raw = http.get("/api/sessions", params)
        val element = http.unwrap(raw, JsonElement.serializer(), "list sessions")
        val array = element as? JsonArray ?: throw ApiException("Failed to list sessions")
        return array.map { item ->
            sessionListItemAdapter.fromJson(item.toString())
                ?: throw ApiException("Failed to list sessions")
        }
    }

    override suspend fun getSessionsWithCursor(
        cwd: String?,
        projectId: String?,
        query: String?,
        onRaw: (String) -> Unit,
    ): SessionListWithCursor {
        val params = mutableMapOf<String, String?>()
        if (cwd != null) params["cwd"] = cwd
        if (projectId != null) params["projectId"] = projectId
        if (!query.isNullOrBlank()) params["query"] = query
        val raw = http.getLarge("/api/sessions", params)
        val list = decodeSessionListWithCursor(raw)
        onRaw(raw)
        return list
    }

    override fun decodeSessionList(raw: String): List<console.v1.SessionListItem> = decodeSessionListWithCursor(raw).sessions

    // Read straight off the reply: the list is the biggest thing the app
    // downloads, and parsing it to a tree first and then re-encoding every row
    // for the row decoder tripled the work.
    private fun decodeSessionListWithCursor(raw: String): SessionListWithCursor {
        val fail = "Failed to list sessions"
        try {
            val reader = JsonReader.of(okio.Buffer().writeUtf8(raw))
            var success = true
            var error: String? = null
            var items: List<console.v1.SessionListItem>? = null
            var seq: Long? = null
            reader.beginObject()
            while (reader.hasNext()) {
                val name = reader.nextName()
                val token = reader.peek()
                when {
                    name == "success" && token == JsonReader.Token.BOOLEAN -> success = reader.nextBoolean()
                    name == "error" && token == JsonReader.Token.STRING -> error = reader.nextString()
                    name == "seq" && (token == JsonReader.Token.NUMBER || token == JsonReader.Token.STRING) -> seq = reader.nextString().toLongOrNull()
                    name == "data" && token == JsonReader.Token.BEGIN_ARRAY -> items = readArray(reader, sessionListItemAdapter, fail)
                    else -> reader.skipValue()
                }
            }
            if (!success) throw ApiException(error ?: fail)
            return SessionListWithCursor(items ?: throw ApiException(fail), seq)
        } catch (e: java.io.IOException) {
            throw ApiException(fail)
        } catch (e: com.squareup.moshi.JsonDataException) {
            throw ApiException(fail)
        }
    }

    private fun <T> readArray(
        reader: JsonReader,
        adapter: com.squareup.moshi.JsonAdapter<T>,
        fail: String,
    ): List<T> {
        val out = ArrayList<T>()
        reader.beginArray()
        while (reader.hasNext()) out.add(adapter.fromJson(reader) ?: throw ApiException(fail))
        reader.endArray()
        return out
    }

    override suspend fun getSessionsAndProjects(
        onRawSessions: (String) -> Unit,
        onRawProjects: (String) -> Unit,
    ): Pair<SessionListWithCursor, List<ProjectInfo>>? {
        val (sessions, projects) = batch(listOf("/api/sessions", "/api/projects")) ?: return null
        val sessionsBody = sessions.body?.takeIf { sessions.status in 200..299 } ?: throw replyError(sessions.status, sessions.body, "list sessions")
        val projectsBody = projects.body?.takeIf { projects.status in 200..299 } ?: throw replyError(projects.status, projects.body, "list projects")
        val list = decodeSessionListWithCursor(sessionsBody)
        val projectList = decodeProjects(projectsBody)
        onRawSessions(sessionsBody)
        onRawProjects(projectsBody)
        return list to projectList
    }

    override suspend fun getRunAftermath(sessionId: String): RunAftermath? {
        val id = enc(sessionId)
        val replies =
            batch(
                listOf(
                    "/api/sessions/$id/changes?includeDiff=false",
                    "/api/sessions/$id/background-work",
                    "/api/sessions/$id/pull-requests",
                ),
            ) ?: return null
        fun <T> part(
            index: Int,
            decode: (String) -> T,
        ): T? = replies[index].body?.takeIf { replies[index].status in 200..299 }?.let { runCatching { decode(it) }.getOrNull() }
        return RunAftermath(
            changes = part(0) { decodeChanges(it) },
            backgroundWork = part(1) { http.unwrap(it, ListSerializer(BackgroundWork.serializer()), "get background work") },
            pullRequests = part(2) { http.unwrapOrRawAdapter(it, sessionPrsAdapter, "load session pull requests") },
        )
    }

    /** The server answered 404 to a batch once; its connection is rebuilt if its address changes. */
    @Volatile private var batchMissing = false

    private class BatchReply(
        val status: Int,
        /** The inner reply as sent; null when it was not JSON. */
        val body: String?,
    )

    /** POST /api/batch: GETs answered in one round trip, in order. Null when the server predates it. */
    private suspend fun batch(paths: List<String>): List<BatchReply>? {
        if (batchMissing) return null
        val body =
            buildJsonObject {
                put("requests", kotlinx.serialization.json.JsonArray(paths.map { buildJsonObject { put("path", it) } }))
            }.toString()
        val raw =
            try {
                http.postLarge("/api/batch", body)
            } catch (e: ApiException) {
                if (e.code == "404" || e.code == "405") {
                    batchMissing = true
                    return null
                }
                throw e
            }
        val fail = "Failed to load"
        val replies = ArrayList<BatchReply>()
        try {
            val reader = JsonReader.of(okio.Buffer().writeUtf8(raw))
            reader.beginObject()
            while (reader.hasNext()) {
                if (reader.nextName() != "data" || reader.peek() != JsonReader.Token.BEGIN_OBJECT) {
                    reader.skipValue()
                    continue
                }
                reader.beginObject()
                while (reader.hasNext()) {
                    if (reader.nextName() != "responses" || reader.peek() != JsonReader.Token.BEGIN_ARRAY) {
                        reader.skipValue()
                        continue
                    }
                    reader.beginArray()
                    while (reader.hasNext()) {
                        var status = 0
                        var reply: String? = null
                        reader.beginObject()
                        while (reader.hasNext()) {
                            when (reader.nextName()) {
                                "status" -> status = reader.nextInt()
                                // Kept as sent: the list is saved on the phone byte for byte.
                                "body" -> reply = if (reader.peek() == JsonReader.Token.NULL) reader.nextNull() else reader.nextSource().use { it.readUtf8() }
                                else -> reader.skipValue()
                            }
                        }
                        reader.endObject()
                        replies.add(BatchReply(status, reply))
                    }
                    reader.endArray()
                }
                reader.endObject()
            }
        } catch (e: java.io.IOException) {
            throw ApiException(fail)
        } catch (e: com.squareup.moshi.JsonDataException) {
            throw ApiException(fail)
        }
        if (replies.size != paths.size) throw ApiException(fail)
        return replies
    }

    override suspend fun getSessionHeader(id: String): SessionHeader {
        val raw = http.get("/api/sessions/${enc(id)}/header")
        return http.unwrapOrRawAdapter(raw, sessionAdapter, "load session header")
    }

    override suspend fun getSession(
        id: String,
        limit: Int?,
        before: Long?,
    ): SessionDetailResponse {
        val params = mutableMapOf<String, String?>("lazy" to "scripts")
        if (limit != null) params["limit"] = limit.toString()
        if (before != null) params["before"] = before.toString()
        val (contentType, bytes) = http.getRaw("/api/sessions/${enc(id)}", "application/x-protobuf", params)
        if (contentType.startsWith("application/x-protobuf")) {
            val page =
                console.v1.SessionMessagesPage.ADAPTER
                    .decode(bytes.toByteString())
            val header =
                page.header_ ?: if (before != null) {
                    console.v1.SessionHeader()
                } else {
                    throw ApiException("Failed to load session")
                }
            return SessionDetailResponse(
                header = header,
                turns = page.turns.map { it.toUi() },
                hasMore = page.has_more,
                nextCursor = page.next_cursor,
            )
        }
        return decodeSessionDetail(
            http.unwrap(bytes.toString(Charsets.UTF_8), JsonObject.serializer(), "load session"),
            allowMissingHeader = before != null,
        )
    }

    override suspend fun getSessionImage(
        sessionId: String,
        ref: String,
    ): ByteArray =
        withContext(Dispatchers.IO) {
            http.getBytes("/api/sessions/${enc(sessionId)}/images/${enc(ref)}")
        }

    override suspend fun getToolResult(
        sessionId: String,
        messageId: String,
        callId: String,
    ): com.console.mobile.data.model.ToolResult {
        val (contentType, bytes) =
            http.getRaw(
                "/api/sessions/${enc(sessionId)}/messages/${enc(messageId)}/results/${enc(callId)}",
                "application/x-protobuf",
            )
        if (contentType.startsWith("application/x-protobuf")) {
            return console.v1.ToolResult.ADAPTER
                .decode(bytes.toByteString())
                .toUi()
        }
        val obj = http.unwrap(bytes.toString(Charsets.UTF_8), JsonObject.serializer(), "load tool result")
        return toolResultMoshi.fromJson(obj.toString())?.toUi()
            ?: throw ApiException("Failed to decode tool result")
    }

    override suspend fun getToolCall(
        sessionId: String,
        messageId: String,
        callId: String,
    ): com.console.mobile.data.model.ToolCall {
        val raw = http.get("/api/sessions/${enc(sessionId)}/messages/${enc(messageId)}/calls/${enc(callId)}")
        val obj = http.unwrap(raw, JsonObject.serializer(), "load tool call")
        return wireMoshi.adapter(console.v1.ToolCall::class.java).fromJson(obj.toString())?.toUi()
            ?: throw ApiException("Failed to decode tool call")
    }

    private fun decodeSessionDetail(
        obj: JsonObject,
        allowMissingHeader: Boolean = false,
    ): SessionDetailResponse {
        val header =
            obj["header"]?.let { sessionAdapter.fromJson(it.toString()) }
                ?: if (allowMissingHeader) {
                    console.v1.SessionHeader()
                } else {
                    throw ApiException("Failed to load session")
                }
        val turns =
            obj["turns"]?.jsonArray?.mapNotNull { item ->
                runCatching { turnMoshi.fromJson(item.toString())?.toUi() }.getOrNull()
            } ?: emptyList()
        return SessionDetailResponse(
            header = header,
            turns = turns,
            hasMore = obj["hasMore"]?.jsonPrimitive?.booleanOrNull ?: false,
            nextCursor = obj["nextCursor"]?.jsonPrimitive?.longOrNull,
        )
    }

    override suspend fun prefetch(paths: List<String>): Boolean = http.batch(paths)

    override suspend fun getServerFeatures(): Set<String> {
        val root = ConsoleJson.parseToJsonElement(http.get("/api/version")) as? JsonObject ?: return emptySet()
        val features = (root["features"] ?: (root["data"] as? JsonObject)?.get("features")) as? JsonArray ?: return emptySet()
        return features.mapNotNullTo(HashSet()) { (it as? JsonPrimitive)?.contentOrNull }
    }

    override suspend fun serverUpdate(apply: Boolean): ServerUpdate {
        val raw = if (apply) http.post("/api/update") else http.get("/api/update")
        val root = ConsoleJson.parseToJsonElement(raw) as? JsonObject

        fun field(name: String) = (root?.get(name) as? JsonPrimitive)?.contentOrNull.orEmpty()
        return ServerUpdate(state = field("state"), latest = field("latest"))
    }

    override suspend fun registerPush(
        deviceId: String,
        publicKey: String,
    ) {
        http.post(
            "/api/push/register",
            buildJsonObject {
                put("device_id", deviceId)
                put("public_key", publicKey)
            }.toString(),
        )
    }

    override suspend fun egressStatus(): EgressStatus = parseEgress(http.get("/api/egress"))

    override suspend fun updateEgress(
        share: Boolean?,
        via: String?,
        fallback: Boolean?,
    ): EgressStatus {
        val body =
            buildJsonObject {
                share?.let { put("share", it) }
                via?.let { put("via", it) }
                fallback?.let { put("fallback", it) }
            }
        return parseEgress(http.put("/api/egress", body.toString()))
    }

    override suspend fun testEgress(): String {
        val root = ConsoleJson.parseToJsonElement(http.post("/api/egress/test", timeoutSeconds = 45)) as? JsonObject
        return (root?.get("ip") as? JsonPrimitive)?.contentOrNull ?: throw ApiException("The check did not return an address.")
    }

    /** Null when the server does not have the route. */
    private suspend fun replyIfKnown(send: suspend () -> String): JsonObject? {
        val raw =
            try {
                send()
            } catch (e: ApiException) {
                if (e.code == "404") return null
                throw e
            }
        return ConsoleJson.parseToJsonElement(raw) as? JsonObject ?: throw ApiException("Unexpected reply from the server.")
    }

    override suspend fun experimentalFeatures(): List<ExperimentalFeature>? = featureList { http.get("/api/features") }

    override suspend fun setExperimentalFeature(
        id: String,
        enabled: Boolean,
    ): List<ExperimentalFeature>? =
        featureList {
            http.put(
                "/api/features",
                buildJsonObject {
                    put("id", id)
                    put("enabled", enabled)
                }.toString(),
            )
        }

    private suspend fun featureList(send: suspend () -> String): List<ExperimentalFeature>? {
        val rows = replyIfKnown(send)?.get("features") as? JsonArray ?: return null
        return rows.filterIsInstance<JsonObject>().map { row ->
            fun text(name: String) = (row[name] as? JsonPrimitive)?.contentOrNull.orEmpty()
            ExperimentalFeature(
                id = text("id"),
                name = text("name"),
                description = text("description"),
                enabled = (row["enabled"] as? JsonPrimitive)?.booleanOrNull ?: false,
            )
        }
    }

    override suspend fun remoteAccess(): RemoteAccessStatus? = remoteAccessReply { http.get("/api/remote-servers") }

    override suspend fun setRemoteAccess(allow: Boolean): RemoteAccessStatus? =
        remoteAccessReply { http.put("/api/remote-servers", buildJsonObject { put("allow", allow) }.toString()) }

    private suspend fun remoteAccessReply(send: suspend () -> String): RemoteAccessStatus? {
        val root = replyIfKnown(send) ?: return null

        fun flag(name: String) =
            (root[name] as? JsonPrimitive)?.booleanOrNull ?: throw ApiException("Unexpected reply from the server.")
        return RemoteAccessStatus(allow = flag("allow"))
    }

    private fun movePath(sessionId: String) = "/api/sessions/${enc(sessionId)}/move"

    private inline fun <reified T> moveData(root: JsonObject): T? =
        root["data"]?.takeUnless { it is JsonNull }?.let { ConsoleJson.decodeFromJsonElement<T>(it) }

    private inline fun <reified T> moveReply(raw: String): T? =
        moveData(ConsoleJson.parseToJsonElement(raw) as? JsonObject ?: throw ApiException("Unexpected reply from the server."))

    override suspend fun chatMove(sessionId: String): ChatMoveStatus? = replyIfKnown { http.get(movePath(sessionId)) }?.let { moveData(it) }

    override suspend fun chatMoveOptions(
        sessionId: String,
        serverId: String,
    ): ChatMoveOptions = moveReply(http.get("${movePath(sessionId)}/options", mapOf("serverId" to serverId))) ?: ChatMoveOptions()

    override suspend fun startChatMove(
        sessionId: String,
        serverId: String,
        model: MoveModel?,
        confirmLarge: Boolean,
    ): ChatMove {
        val body =
            buildJsonObject {
                put("serverId", serverId)
                put("confirmLarge", confirmLarge)
                if (model != null) {
                    put("provider", model.provider)
                    put("modelId", model.id)
                }
            }
        return moveReply(http.post(movePath(sessionId), body.toString())) ?: ChatMove()
    }

    override suspend fun cancelChatMove(sessionId: String): ChatMove? = moveReply(http.delete(movePath(sessionId)))

    override suspend fun unlockMovedChat(
        sessionId: String,
        force: Boolean,
    ) {
        http.post("${movePath(sessionId)}/unlock", buildJsonObject { put("force", force) }.toString())
    }

    override suspend fun movedChats(): List<MovedChat>? = replyIfKnown { http.get("/api/sessions/moved") }?.let { moveData<List<MovedChat>>(it).orEmpty() }

    private fun parseEgress(raw: String): EgressStatus {
        val root = ConsoleJson.parseToJsonElement(raw) as? JsonObject ?: throw ApiException("Unexpected reply from the server.")

        fun JsonObject.text(name: String) = (get(name) as? JsonPrimitive)?.contentOrNull.orEmpty()

        fun JsonObject.flag(name: String) = (get(name) as? JsonPrimitive)?.booleanOrNull ?: false
        val peers =
            (root["peers"] as? JsonArray).orEmpty().filterIsInstance<JsonObject>().map {
                EgressPeer(id = it.text("id"), name = it.text("name"), share = it.flag("share"))
            }
        return EgressStatus(
            share = root.flag("share"),
            via = root.text("via"),
            peers = peers,
            fallback = (root["fallback"] as? JsonPrimitive)?.booleanOrNull,
            offline = root.flag("offline"),
        )
    }

    override suspend fun getSessionBootstrap(
        id: String,
        saved: SavedReply?,
        onRaw: (String, ByteArray) -> Unit,
    ): SessionBootstrapResponse {
        val path = "/api/sessions/${enc(id)}/bootstrap"
        val proto = "application/x-protobuf"
        val lazy = mapOf("lazy" to "scripts,changes")
        val base = saved?.let(::bootstrapBase)
        val known =
            base?.let { mapOf("have" to it.turn_hashes.joinToString(","), "haveChanges" to it.changes_hash) }.orEmpty()
        var (contentType, bytes) = http.getRaw(path, proto, lazy + known)
        if (base != null && contentType.startsWith(proto)) {
            val merged =
                mergeBootstrap(
                    base,
                    console.v1.SessionBootstrapResponse.ADAPTER
                        .decode(bytes.toByteString()),
                )
            if (merged != null) {
                bytes = merged.encode()
            } else {
                val whole = http.getRaw(path, proto, lazy)
                contentType = whole.first
                bytes = whole.second
            }
        }
        val decoded = decodeSessionBootstrap(contentType, bytes)
        onRaw(contentType, bytes)
        return decoded
    }

    /** The saved copy, when it can be built on: an older server's reply carries no fingerprints. */
    private fun bootstrapBase(saved: SavedReply): console.v1.SessionBootstrapResponse? {
        if (!saved.contentType.startsWith("application/x-protobuf")) return null
        return runCatching {
            console.v1.SessionBootstrapResponse.ADAPTER
                .decode(saved.bytes.toByteString())
        }.getOrNull()
            ?.takeIf { it.turns.isNotEmpty() && it.turns.size == it.turn_hashes.size }
    }

    /** [reply] with what it left out taken from [base], or null when the two do not add up. */
    private fun mergeBootstrap(
        base: console.v1.SessionBootstrapResponse,
        reply: console.v1.SessionBootstrapResponse,
    ): console.v1.SessionBootstrapResponse? {
        // An older server ignored the query and sent everything.
        if (reply.turn_hashes.isEmpty()) return reply
        val known = base.turn_hashes.zip(base.turns).toMap()
        val sent = reply.turns.iterator()
        val turns =
            reply.turn_hashes.map { hash ->
                known[hash] ?: if (sent.hasNext()) sent.next() else return null
            }
        if (sent.hasNext()) return null
        val changes = if (reply.changes_hash == base.changes_hash) base.changes else reply.changes
        return reply.copy(turns = turns, changes = changes)
    }

    override fun decodeSessionBootstrap(
        contentType: String,
        bytes: ByteArray,
    ): SessionBootstrapResponse {
        if (contentType.startsWith("application/x-protobuf")) {
            val wire =
                console.v1.SessionBootstrapResponse.ADAPTER
                    .decode(bytes.toByteString())
            return SessionBootstrapResponse(
                detail =
                    SessionDetailResponse(
                        header = wire.header_ ?: throw ApiException("Session bootstrap is missing its header"),
                        turns = wire.turns.map { it.toUi() },
                        hasMore = wire.has_more,
                        nextCursor = wire.next_cursor,
                    ),
                changes = wire.changes,
                fileChangeSummary = wire.file_change_summary,
                suggestions = wire.suggestions,
                queuedPrompts = wire.queued_prompts,
                backgroundWork = wire.background_work.map { it.toUi() },
                draft = wire.draft,
                pendingQuestions = wire.pending_questions,
                changesPartial = wire.changes_partial,
            )
        }
        val raw = bytes.toString(Charsets.UTF_8)
        val obj = http.unwrap(raw, JsonObject.serializer(), "load session bootstrap")

        fun <T : Any> list(
            key: String,
            decode: (JsonElement) -> T?,
        ): List<T> = (obj[key] as? JsonArray)?.mapNotNull { decode(it) } ?: emptyList()
        return SessionBootstrapResponse(
            detail = decodeSessionDetail(obj),
            changes = list("changes") { sessionChangeAdapter.fromJson(it.toString()) },
            fileChangeSummary =
                obj["fileChangeSummary"]
                    ?.takeIf { it !is JsonNull }
                    ?.let { wireMoshi.adapter(console.v1.FileChangeSummary::class.java).fromJson(it.toString()) },
            suggestions = list("suggestions") { it.jsonPrimitive.content },
            queuedPrompts = list("queuedPrompts") { queuedPromptAdapter.fromJson(it.toString()) },
            backgroundWork =
                list("backgroundWork") {
                    runCatching { ConsoleJson.decodeFromJsonElement(BackgroundWork.serializer(), it) }.getOrNull()
                },
            draft = obj["draft"]?.takeIf { it !is JsonNull }?.let { chatDraftAdapter.fromJson(it.toString()) },
            pendingQuestions =
                list("pendingQuestions") {
                    wireMoshi.adapter(console.v1.AskQuestionRequest::class.java).fromJson(it.toString())
                },
            changesPartial = obj["changesPartial"]?.jsonPrimitive?.booleanOrNull ?: false,
        )
    }

    override suspend fun getSessionPrompts(id: String): List<com.console.mobile.data.model.SessionPrompt> {
        val raw = http.get("/api/sessions/${enc(id)}/prompts")
        return http.unwrap(
            raw,
            ListSerializer(
                com.console.mobile.data.model.SessionPrompt
                    .serializer(),
            ),
            "list session prompts",
        )
    }

    override suspend fun createSession(payload: CreateSessionDto): SessionHeader {
        val raw = http.post("/api/sessions", createBody(payload).toString())
        val element = http.unwrap(raw, JsonElement.serializer(), "create session")
        return sessionAdapter.fromJson(element.toString())
            ?: throw ApiException("Failed to create session")
    }

    private fun createBody(payload: CreateSessionDto): kotlinx.serialization.json.JsonObject {
        val body = ConsoleJson.encodeToJsonElement(CreateSessionDto.serializer(), payload) as kotlinx.serialization.json.JsonObject
        if (!payload.clearProject) return body
        return kotlinx.serialization.json.JsonObject(body + ("projectId" to kotlinx.serialization.json.JsonNull))
    }

    override suspend fun launchPromptSession(
        id: String,
        payload: CreateSessionDto,
        prompt: com.console.mobile.data.model.RunPromptDto,
    ): SessionHeader? {
        val body = promptLaunchBody(id, payload, prompt)
        var attempt = 0
        while (true) {
            val raw =
                try {
                    http.postLarge("/api/sessions/with-prompt", body)
                } catch (e: ApiException) {
                    if (e.code == "404" || e.code == "405") return null
                    throw e
                } catch (e: java.io.IOException) {
                    // The reply was lost, not necessarily the request. Sent again under
                    // the same id, it cannot start a second chat.
                    try {
                        return getSessionHeader(id)
                    } catch (cancelled: kotlinx.coroutines.CancellationException) {
                        throw cancelled
                    } catch (_: Exception) {
                    }
                    attempt += 1
                    if (attempt >= LAUNCH_ATTEMPTS) throw e
                    com.console.mobile.core.net.NetworkMonitor
                        .waitForRetry(1_000L shl attempt)
                    continue
                }
            val element = http.unwrap(raw, JsonElement.serializer(), "start chat")
            return sessionAdapter.fromJson(element.toString())
                ?: throw ApiException("Failed to start chat")
        }
    }

    override fun promptLaunchBody(
        id: String,
        payload: CreateSessionDto,
        prompt: com.console.mobile.data.model.RunPromptDto,
    ): String =
        kotlinx.serialization.json
            .JsonObject(
                createBody(payload) +
                    mapOf(
                        "id" to kotlinx.serialization.json.JsonPrimitive(id),
                        "prompt" to
                            ConsoleJson.encodeToJsonElement(
                                com.console.mobile.data.model.RunPromptDto
                                    .serializer(),
                                prompt.copy(clientMessageId = id),
                            ),
                    ),
            ).toString()

    override fun decodeSessionHeader(json: String): SessionHeader = sessionAdapter.fromJson(json) ?: throw ApiException("Failed to start chat")

    override fun decodeLaunchReply(
        code: Int,
        body: String,
    ): SessionHeader? {
        if (code == 404 || code == 405) return null
        if (code !in 200..299) throw replyError(code, body, "start chat")
        val element = http.unwrap(body, JsonElement.serializer(), "start chat")
        return decodeSessionHeader(element.toString())
    }

    private fun replyError(
        code: Int,
        body: String?,
        action: String,
    ): ApiException {
        val message = body?.let { runCatching { (ConsoleJson.parseToJsonElement(it) as? JsonObject)?.get("error")?.jsonPrimitive?.contentOrNull }.getOrNull() }
        return ApiException(message ?: "Failed to $action", code = code.toString())
    }

    override suspend fun launchWorktreeSession(payload: com.console.mobile.data.model.LaunchWorktreeDto): SessionHeader {
        val raw =
            http.post(
                "/api/sessions/with-worktree",
                http.encodeBody(
                    com.console.mobile.data.model.LaunchWorktreeDto
                        .serializer(),
                    payload,
                ),
            )
        val element = http.unwrap(raw, JsonElement.serializer(), "launch worktree session")
        return sessionAdapter.fromJson(element.toString())
            ?: throw ApiException("Failed to launch worktree session")
    }

    override suspend fun retryWorktreeLaunch(id: String) {
        val raw = http.post("/api/sessions/${enc(id)}/with-worktree/retry")
        ensureOk(raw, "retry worktree launch")
    }

    override suspend fun launchBoxSession(payload: com.console.mobile.data.model.LaunchBoxDto): SessionHeader {
        val raw =
            http.post(
                "/api/sessions/with-box",
                http.encodeBody(
                    com.console.mobile.data.model.LaunchBoxDto
                        .serializer(),
                    payload,
                ),
            )
        val element = http.unwrap(raw, JsonElement.serializer(), "launch box session")
        return sessionAdapter.fromJson(element.toString()) ?: throw ApiException("Failed to launch box session")
    }

    override suspend fun retryBoxLaunch(id: String) {
        val raw = http.post("/api/sessions/${enc(id)}/with-box/retry")
        ensureOk(raw, "retry box launch")
    }

    override suspend fun updateSession(
        id: String,
        payload: UpdateSessionDto,
    ): SessionHeader {
        var body = http.encodeBody(UpdateSessionDto.serializer(), payload)
        if (payload.clearProject) {
            val obj =
                kotlinx.serialization.json.Json
                    .parseToJsonElement(body) as kotlinx.serialization.json.JsonObject
            body =
                kotlinx.serialization.json
                    .JsonObject(obj + ("projectId" to kotlinx.serialization.json.JsonNull))
                    .toString()
        }
        val raw = http.patch("/api/sessions/${enc(id)}", body)
        val element = http.unwrap(raw, JsonElement.serializer(), "update session")
        return sessionAdapter.fromJson(element.toString())
            ?: throw ApiException("Failed to update session")
    }

    override suspend fun deleteSession(id: String) {
        val raw = http.delete("/api/sessions/${enc(id)}")
        ensureOk(raw, "delete session")
    }

    override suspend fun restoreSession(id: String) {
        val raw = http.post("/api/sessions/${enc(id)}/restore")
        ensureOk(raw, "restore session")
    }

    override suspend fun restoreSessions(ids: List<String>) {
        ensureOk(http.postJob("/api/sessions/trash/restore-all", idsBody(ids)), "restore chats")
    }

    override suspend fun permanentlyDeleteSessions(ids: List<String>) {
        ensureOk(http.postJob("/api/sessions/trash/delete-all", idsBody(ids)), "delete chats")
    }

    private fun idsBody(ids: List<String>): String =
        kotlinx.serialization.json
            .JsonObject(
                mapOf("ids" to JsonArray(ids.map { kotlinx.serialization.json.JsonPrimitive(it) })),
            ).toString()

    override suspend fun settleSession(id: String): SessionSettleResponse {
        val raw = http.post("/api/sessions/${enc(id)}/settle")
        val element = http.unwrap(raw, JsonElement.serializer(), "settle session")
        return settleResponseAdapter.fromJson(element.toString())
            ?: throw ApiException("Failed to settle session")
    }

    override suspend fun unsettleSession(id: String): SessionSettleResponse {
        val raw = http.post("/api/sessions/${enc(id)}/unsettle")
        val element = http.unwrap(raw, JsonElement.serializer(), "unsettle session")
        return settleResponseAdapter.fromJson(element.toString())
            ?: throw ApiException("Failed to unsettle session")
    }

    override suspend fun snoozeSession(
        id: String,
        untilMs: Long,
    ): SessionSnoozeResponse {
        val raw = http.post("/api/sessions/${enc(id)}/snooze", "{\"until\":$untilMs}")
        val element = http.unwrap(raw, JsonElement.serializer(), "snooze session")
        return snoozeResponseAdapter.fromJson(element.toString())
            ?: throw ApiException("Failed to snooze session")
    }

    override suspend fun unsnoozeSession(id: String): SessionSnoozeResponse {
        val raw = http.post("/api/sessions/${enc(id)}/unsnooze")
        val element = http.unwrap(raw, JsonElement.serializer(), "unsnooze session")
        return snoozeResponseAdapter.fromJson(element.toString())
            ?: throw ApiException("Failed to unsnooze session")
    }

    override suspend fun markSessionRead(id: String): SessionHeader? {
        val raw = http.post("/api/sessions/${enc(id)}/read")
        ensureOk(raw, "mark session read")
        return runCatching { http.unwrapOrRawAdapter(raw, sessionAdapter, "mark session read") }
            .getOrNull()
            ?.takeIf { it.id == id }
    }

    override suspend fun markSessionUnread(id: String) {
        val raw = http.post("/api/sessions/${enc(id)}/unread")
        ensureOk(raw, "mark session unread")
    }

    override suspend fun permanentlyDeleteSession(id: String) {
        val raw = http.delete("/api/sessions/${enc(id)}/permanent")
        ensureOk(raw, "permanently delete session")
    }

    override suspend fun forkSession(
        id: String,
        messageId: String,
    ): SessionHeader {
        val body = buildJsonObject { put("messageId", messageId) }.toString()
        val raw = http.post("/api/sessions/${enc(id)}/fork", body)
        val element = http.unwrap(raw, JsonElement.serializer(), "fork session")
        return sessionAdapter.fromJson(element.toString())
            ?: throw ApiException("Failed to fork session")
    }

    override suspend fun getSuggestions(id: String): List<String> {
        val raw = http.get("/api/sessions/${enc(id)}/suggestions")
        val element = http.unwrap(raw, JsonElement.serializer(), "get session suggestions")
        val array = element as? JsonArray ?: throw ApiException("Failed to get session suggestions")
        return array.map { it.jsonPrimitive.content }
    }

    override suspend fun getBackgroundWork(id: String): List<BackgroundWork> {
        val raw = http.get("/api/sessions/${enc(id)}/background-work")
        return http.unwrap(raw, ListSerializer(BackgroundWork.serializer()), "get background work")
    }

    override suspend fun cancelBackgroundWork(
        id: String,
        workId: String,
    ): BackgroundWork {
        val raw = http.post("/api/sessions/${enc(id)}/background-work/${enc(workId)}/cancel")
        return http.unwrap(raw, BackgroundWork.serializer(), "cancel background work")
    }

    override suspend fun getBackgroundWorkOutput(
        id: String,
        workId: String,
        cursor: Int,
        limit: Int,
    ): BackgroundWorkOutput {
        val raw =
            http.get(
                "/api/sessions/${enc(id)}/background-work/${enc(workId)}/output",
                mapOf("cursor" to cursor.toString(), "limit" to limit.toString()),
            )
        return http.unwrap(raw, BackgroundWorkOutput.serializer(), "get background work output")
    }

    override suspend fun getChanges(id: String): List<SessionFileChange> {
        // Rows come without diff text; the diff sheet fetches it on demand.
        return decodeChanges(http.get("/api/sessions/${enc(id)}/changes", mapOf("includeDiff" to "false")))
    }

    private fun decodeChanges(raw: String): List<SessionFileChange> {
        val element = http.unwrap(raw, JsonElement.serializer(), "get session changes")
        val array = element as? JsonArray ?: throw ApiException("Failed to get session changes")
        return array.map { item ->
            sessionChangeAdapter.fromJson(item.toString())
                ?: throw ApiException("Failed to get session changes")
        }
    }

    override suspend fun getChangeDiff(
        id: String,
        path: String,
        turnIndex: Int,
    ): console.v1.SessionFileChangeDiff? {
        val raw =
            http.get(
                "/api/sessions/${enc(id)}/changes/diff",
                mapOf("path" to path, "turnIndex" to turnIndex.toString()),
            )
        val element = http.unwrap(raw, JsonElement.serializer(), "load change diff")
        return sessionChangeDiffAdapter.fromJson(element.toString())
    }

    override suspend fun markChangeReviewed(
        id: String,
        path: String,
        turnIndex: Int,
        reviewed: Boolean,
    ) {
        val body =
            buildJsonObject {
                put("path", path)
                put("turnIndex", turnIndex)
                put("reviewed", reviewed)
            }.toString()
        http.post("/api/sessions/${enc(id)}/changes/reviewed", body)
    }

    override suspend fun getQueuedPrompt(id: String): QueuedPrompt? {
        val raw = http.get("/api/sessions/${enc(id)}/queue")
        val element = http.unwrap(raw, JsonElement.serializer(), "get queued prompt")
        if (element is JsonNull) return null
        return queuedPromptAdapter.fromJson(element.toString())
    }

    override suspend fun queuePrompt(
        id: String,
        payload: RunPromptDto,
    ): QueuedPrompt {
        val raw = http.post("/api/sessions/${enc(id)}/queue", http.encodeBody(RunPromptDto.serializer(), payload))
        val element = http.unwrap(raw, JsonElement.serializer(), "queue prompt")
        return queuedPromptAdapter.fromJson(element.toString())
            ?: throw ApiException("Failed to queue prompt")
    }

    override suspend fun editQueuedPrompt(
        id: String,
        payload: RunPromptDto,
    ): QueuedPrompt {
        val raw = http.put("/api/sessions/${enc(id)}/queue", http.encodeBody(RunPromptDto.serializer(), payload))
        val element = http.unwrap(raw, JsonElement.serializer(), "edit queued prompt")
        return queuedPromptAdapter.fromJson(element.toString())
            ?: throw ApiException("Failed to edit queued prompt")
    }

    override suspend fun clearQueuedPrompt(id: String): Boolean {
        val raw = http.delete("/api/sessions/${enc(id)}/queue")
        val element = http.unwrap(raw, JsonElement.serializer(), "clear queued prompt")
        return (element as? JsonObject)?.get("deleted")?.jsonPrimitive?.booleanOrNull ?: false
    }

    override suspend fun deleteQueuedPrompt(
        id: String,
        queueId: String,
    ): Boolean {
        val raw = http.delete("/api/sessions/${enc(id)}/queue/${enc(queueId)}")
        val element = http.unwrap(raw, JsonElement.serializer(), "delete queued prompt")
        return (element as? JsonObject)?.get("deleted")?.jsonPrimitive?.booleanOrNull ?: false
    }

    override suspend fun deleteUpload(
        id: String,
        path: String,
    ) {
        val body = buildJsonObject { put("path", path) }.toString()
        http.unwrap(http.delete("/api/sessions/${enc(id)}/uploads", bodyJson = body), JsonElement.serializer(), "delete upload")
    }

    override suspend fun uploadFile(
        id: String,
        fileName: String,
        bytes: ByteArray,
        contentType: String,
        onProgress: ((Int) -> Unit)?,
    ): UploadResult {
        val raw =
            if (bytes.isEmpty()) {
                http.postMultipart("/api/sessions/${enc(id)}/uploads", "file", fileName, bytes, contentType, onProgress)
            } else {
                http.postChunked("/api/sessions/${enc(id)}/uploads/chunks", fileName, bytes, onProgress)
            }
        return http.unwrap(raw, UploadResult.serializer(), "upload file")
    }

    override suspend fun createPaste(
        id: String,
        text: String,
    ): UploadResult {
        val body = buildJsonObject { put("text", text) }.toString()
        val raw = http.post("/api/sessions/${enc(id)}/pastes", body)
        return http.unwrap(raw, UploadResult.serializer(), "create paste")
    }

    override suspend fun steerRun(
        id: String,
        payload: RunPromptDto,
    ) {
        val raw = http.post("/api/sessions/${enc(id)}/steer", http.encodeBody(RunPromptDto.serializer(), payload))
        ensureOk(raw, "steer run")
    }

    override suspend fun steerQueued(
        id: String,
        queueId: String,
    ) {
        val raw = http.post("/api/sessions/${enc(id)}/steer/${enc(queueId)}")
        ensureOk(raw, "steer queued prompt")
    }

    override suspend fun abortRun(sessionId: String) {
        val raw = http.post("/api/sessions/${enc(sessionId)}/abort")
        ensureOk(raw, "abort run")
    }

    override suspend fun compactSession(sessionId: String) {
        val raw = http.postJob("/api/sessions/${enc(sessionId)}/compact")
        ensureOk(raw, "compact session")
    }

    override suspend fun answerQuestion(
        sessionId: String,
        payload: AnswerQuestionDto,
    ) {
        val raw =
            http.post(
                "/api/sessions/${enc(sessionId)}/answer",
                http.encodeBody(AnswerQuestionDto.serializer(), payload),
            )
        ensureOk(raw, "answer question")
    }

    override suspend fun getProjects(onRaw: (String) -> Unit): List<ProjectInfo> {
        val raw = http.getLarge("/api/projects")
        val projects = decodeProjects(raw)
        onRaw(raw)
        return projects
    }

    override fun decodeProjects(raw: String): List<ProjectInfo> {
        val fail = "Failed to list projects"
        try {
            val reader = JsonReader.of(okio.Buffer().writeUtf8(raw))
            // Envelope or a bare array (older servers).
            if (reader.peek() == JsonReader.Token.BEGIN_ARRAY) return readArray(reader, projectAdapter, fail)
            var success = true
            var error: String? = null
            var items: List<ProjectInfo>? = null
            reader.beginObject()
            while (reader.hasNext()) {
                val name = reader.nextName()
                val token = reader.peek()
                when {
                    name == "success" && token == JsonReader.Token.BOOLEAN -> success = reader.nextBoolean()
                    name == "error" && token == JsonReader.Token.STRING -> error = reader.nextString()
                    name == "data" && token == JsonReader.Token.BEGIN_ARRAY -> items = readArray(reader, projectAdapter, fail)
                    else -> reader.skipValue()
                }
            }
            if (!success) throw ApiException(error ?: fail)
            return items ?: throw ApiException(fail)
        } catch (e: java.io.IOException) {
            throw ApiException(fail)
        } catch (e: com.squareup.moshi.JsonDataException) {
            throw ApiException(fail)
        }
    }

    override suspend fun addProject(path: String): ProjectInfo {
        val body = buildJsonObject { put("path", path) }.toString()
        val raw = http.post("/api/projects", body)
        val element = http.unwrapOrRaw(raw, JsonElement.serializer(), "add project")
        return projectAdapter.fromJson(element.toString())
            ?: throw ApiException("Failed to add project")
    }

    override suspend fun initProject(
        name: String,
        parentDir: String,
    ): ProjectInfo {
        val body =
            buildJsonObject {
                put("name", name)
                put("parentDir", parentDir)
            }.toString()
        val raw = http.post("/api/projects/init", body)
        return http.unwrapOrRawAdapter(raw, projectAdapter, "create project")
    }

    override suspend fun deleteProject(projectId: String) {
        val raw = http.delete("/api/projects/${enc(projectId)}")
        http.unwrapOrRaw(raw, JsonElement.serializer(), "delete project")
    }

    override suspend fun getFsBrowse(
        path: String?,
        showHidden: Boolean,
    ): FsBrowseResult {
        val raw =
            http.get(
                "/api/fs/browse",
                mapOf(
                    "path" to path,
                    "hidden" to if (showHidden) "true" else null,
                ),
            )
        // Envelope stays kotlinx; only the data payload is a Wire type.
        val data = http.unwrapOrRaw(raw, JsonObject.serializer(), "browse fs")
        return fsBrowseAdapter.fromJson(data.toString())
            ?: throw ApiException("Failed to browse fs")
    }

    override suspend fun getFsTree(path: String?): FsDirectoryTree {
        val raw = http.get("/api/fs/tree", mapOf("path" to path))
        val data = http.unwrapOrRaw(raw, JsonObject.serializer(), "load fs tree")
        return fsTreeAdapter.fromJson(data.toString())
            ?: throw ApiException("Failed to load fs tree")
    }

    override suspend fun fsExists(path: String): FsExistsResult {
        val raw = http.get("/api/fs/exists", mapOf("path" to path))
        val data = http.unwrapOrRaw(raw, JsonObject.serializer(), "check file")
        return fsExistsAdapter.fromJson(data.toString())
            ?: throw ApiException("Failed to check file")
    }

    override suspend fun getFsEntries(
        path: String,
        depth: Int,
        showHidden: Boolean,
    ): List<FsTreeEntry> {
        val raw =
            http.get(
                "/api/fs/entries",
                mapOf("path" to path, "depth" to depth.toString(), "hidden" to if (showHidden) "true" else null),
            )
        val element = http.unwrapOrRaw(raw, JsonElement.serializer(), "load fs entries")
        val array = element as? JsonArray ?: throw ApiException("Failed to load fs entries")
        return array.map { item ->
            fsEntryAdapter.fromJson(item.toString())
                ?: throw ApiException("Failed to load fs entries")
        }
    }

    override suspend fun searchFiles(
        root: String,
        query: String,
        limit: Int,
        includeDirs: Boolean,
    ): List<FileSearchResult> {
        val raw =
            http.get(
                "/api/fs/search",
                mapOf("root" to root, "q" to query, "limit" to limit.toString(), "includeDirs" to includeDirs.toString()),
            )
        return try {
            val element = http.unwrapOrRaw(raw, JsonElement.serializer(), "search files")
            val array = element as? JsonArray ?: return emptyList()
            array.mapNotNull { item -> fileSearchAdapter.fromJson(item.toString()) }
        } catch (_: Exception) {
            emptyList()
        }
    }

    override suspend fun readFile(path: String): FsFileContent {
        val raw = http.getLarge("/api/fs/file", mapOf("path" to path))
        val data = http.unwrapOrRaw(raw, JsonObject.serializer(), "read file")
        return fsFileContentAdapter.fromJson(data.toString())
            ?: throw ApiException("Failed to read file")
    }

    override suspend fun readFileRaw(path: String): ByteArray = withContext(Dispatchers.IO) { http.getBytes("/api/fs/file/raw", mapOf("path" to path)) }

    override suspend fun downloadFile(
        path: String,
        target: java.io.File,
    ) = http.getToFile("/api/fs/file/download", mapOf("path" to path), target)

    override suspend fun readFileRawTo(
        path: String,
        target: java.io.File,
    ) = http.getToFile("/api/fs/file/raw", mapOf("path" to path), target)

    override fun fsMediaUrl(path: String): String = http.mediaUrl(path)

    override fun fsHtmlUrl(
        path: String,
        theme: String,
    ): String = http.htmlUrl(path, theme)

    override suspend fun deleteFile(path: String) {
        val raw = http.delete("/api/fs/file", mapOf("path" to path))
        http.unwrapOrRaw(raw, JsonElement.serializer(), "delete file")
    }

    override suspend fun createDir(path: String) {
        val body = createDirAdapter.toJson(CreateDirRequest(path = path))
        val raw = http.post("/api/fs/dir", body)
        http.unwrapOrRaw(raw, JsonElement.serializer(), "create dir")
    }

    override suspend fun deleteDir(path: String) {
        val raw = http.delete("/api/fs/dir", mapOf("path" to path))
        http.unwrapOrRaw(raw, JsonElement.serializer(), "delete dir")
    }

    // These three deliberately do NOT swallow failures into a null/empty result.
    // A null here used to be indistinguishable from "no changes", so a dead backend
    // rendered as "The working tree is clean." Callers (ChangesScreen,
    // GitRepository) already handle the throw.

    override suspend fun getGitStatus(path: String): GitStatusSummary? {
        val raw = http.get("/api/git/status", mapOf("path" to path))
        val element = http.unwrap(raw, JsonElement.serializer(), "load git status")
        if (element is JsonNull) return null
        return gitStatusAdapter.fromJson(element.toString())
    }

    override suspend fun getGitCommits(
        path: String,
        limit: Int,
        before: String?,
        query: String?,
    ): GitCommitsResponse? {
        val raw =
            http.get(
                "/api/git/log",
                mapOf(
                    "path" to path,
                    "limit" to limit.toString(),
                    "before" to before,
                    "q" to query?.takeIf { it.isNotBlank() },
                ),
            )
        val element = http.unwrap(raw, JsonElement.serializer(), "load git commits")
        if (element is JsonNull) return null
        return gitCommitsAdapter.fromJson(element.toString())
    }

    override suspend fun getGitCommitFiles(
        path: String,
        commit: String,
    ): GitCommitFilesResponse? {
        val raw = http.get("/api/git/commit-files", mapOf("path" to path, "commit" to commit))
        val element = http.unwrap(raw, JsonElement.serializer(), "load commit files")
        if (element is JsonNull) return null
        return gitCommitFilesAdapter.fromJson(element.toString())
    }

    override suspend fun getGitDiff(
        repoPath: String,
        path: String,
        commit: String?,
    ): GitDiffResponse? {
        val raw =
            http.get(
                "/api/git/diff",
                mapOf("repoPath" to repoPath, "path" to path, "commit" to commit),
            )
        val element = http.unwrap(raw, JsonElement.serializer(), "load git diff")
        if (element is JsonNull) return null
        return gitDiffAdapter.fromJson(element.toString())
    }

    override suspend fun listBranches(repoPath: String): GitBranchesResponse? {
        val raw = http.get("/api/git/branches", mapOf("path" to repoPath))
        val element = http.unwrap(raw, JsonElement.serializer(), "list git branches")
        if (element is JsonNull) return null
        return gitBranchesAdapter.fromJson(element.toString())
    }

    override suspend fun getSessionContext(sessionId: String): console.v1.ContextSnapshot? {
        val raw = http.get("/api/sessions/${enc(sessionId)}/context")
        val element = http.unwrap(raw, JsonElement.serializer(), "get session context")
        if (element is JsonNull) return null
        return contextAdapter.fromJson(element.toString())
    }

    override suspend fun attachWorktree(
        sessionId: String,
        branch: String?,
        baseBranch: String?,
    ): SessionHeader {
        val body =
            kotlinx.serialization.json
                .buildJsonObject {
                    if (!branch.isNullOrBlank()) put("branch", kotlinx.serialization.json.JsonPrimitive(branch))
                    if (!baseBranch.isNullOrBlank()) put("baseBranch", kotlinx.serialization.json.JsonPrimitive(baseBranch))
                }.toString()
        val raw = http.post("/api/sessions/${enc(sessionId)}/worktree", body)
        val element = http.unwrap(raw, JsonElement.serializer(), "attach worktree")
        return sessionAdapter.fromJson(element.toString()) ?: throw ApiException("Failed to attach worktree")
    }

    override suspend fun checkoutBranch(
        repoPath: String,
        branch: String,
    ) {
        // Same bytes as the old hand-built object: path, branch.
        val body = gitCheckoutAdapter.toJson(GitCheckoutRequest(path = repoPath, branch = branch))
        val raw = http.post("/api/git/checkout", body)
        ensureOk(raw, "checkout branch")
    }

    override suspend fun getProviders(): List<ProviderCatalogEntry> {
        val raw = http.get("/api/providers")
        // Envelope stays kotlinx; the catalog items are Wire types.
        val element = http.unwrap(raw, JsonElement.serializer(), "list providers")
        val array = element as? JsonArray ?: throw ApiException("Failed to list providers")
        return array.map { item ->
            providerCatalogAdapter.fromJson(item.toString())
                ?: throw ApiException("Failed to list providers")
        }
    }

    override suspend fun getProviderModels(providerId: String): List<Model> {
        val raw = http.get("/api/providers/${enc(providerId)}/models")
        val element = http.unwrapOrRaw(raw, JsonElement.serializer(), "list provider models")
        return providerModelsAdapter.fromJson(element.toString())?.models.orEmpty()
    }

    override suspend fun getApprovalModes(): List<ApprovalModeOption> {
        val raw = http.get("/api/config/approval-modes")
        return http.unwrap(raw, ListSerializer(ApprovalModeOption.serializer()), "list approval modes")
    }

    override suspend fun pairWithUrl(
        baseUrl: String,
        request: console.v1.PairDeviceRequest,
    ): console.v1.PairDeviceResponse {
        val body = pairDeviceAdapter.toJson(request)
        val raw = http.postAbsolute(baseUrl, "/api/auth/pair", body)
        return http.unwrapOrRawAdapter(raw, pairDeviceResponseAdapter, "pair with server")
    }

    override suspend fun getAuthStatus(): AuthStatusResponse {
        val raw = http.get("/api/auth/status")
        return http.unwrapOrRawAdapter(raw, authStatusAdapter, "get auth status")
    }

    override suspend fun getLoginUrl(payload: OAuthLoginUrlDto): OAuthLoginUrlResponse {
        val raw = http.post("/api/auth/login/url", http.encodeBody(OAuthLoginUrlDto.serializer(), payload))
        return http.unwrapOrRawAdapter(raw, loginUrlAdapter, "get login url")
    }

    override suspend fun handleCallback(payload: OAuthCallbackDto) {
        val raw = http.post("/api/auth/login/callback", http.encodeBody(OAuthCallbackDto.serializer(), payload))
        http.unwrap(raw, JsonElement.serializer(), "handle auth callback")
    }

    override suspend fun patchAccount(
        provider: String,
        id: String,
        active: Boolean?,
        label: String?,
    ): console.v1.AccountMutationResponse {
        val body =
            buildJsonObject {
                if (active != null) put("active", active)
                if (label != null) put("label", label)
            }.toString()
        val raw =
            http.patch(
                "/api/auth/accounts/${enc(provider)}/${enc(id)}",
                body,
            )
        return http.unwrapOrRawAdapter(raw, accountMutationAdapter, "patch account")
    }

    override suspend fun deleteAccount(
        provider: String,
        id: String,
    ): console.v1.AccountMutationResponse {
        val raw = http.delete("/api/auth/accounts/${enc(provider)}/${enc(id)}")
        return http.unwrapOrRawAdapter(raw, accountMutationAdapter, "delete account")
    }

    override suspend fun connectGitHub(payload: GitHubTokenDto): console.v1.GitHubAuthStatus {
        val raw = http.post("/api/auth/github/pat", http.encodeBody(GitHubTokenDto.serializer(), payload))
        return http.unwrapOrRawAdapter(raw, githubStatusAdapter, "connect GitHub")
    }

    override suspend fun getGitHubStatus(): console.v1.GitHubAuthStatus {
        val raw = http.get("/api/auth/github/status")
        return http.unwrapOrRawAdapter(raw, githubStatusAdapter, "get GitHub status")
    }

    override suspend fun disconnectGitHub() {
        val raw = http.post("/api/auth/github/logout")
        http.unwrapOrRaw(raw, JsonElement.serializer(), "disconnect GitHub")
    }

    override suspend fun getGithubRepos(page: Int): List<com.console.mobile.data.model.GithubRepo> {
        val raw = http.get("/api/github/repos?page=$page")
        return http.unwrapOrRaw(
            raw,
            ListSerializer(
                com.console.mobile.data.model.GithubRepo
                    .serializer(),
            ),
            "list GitHub repos",
        )
    }

    override suspend fun cloneProject(
        url: String,
        parentDir: String,
        name: String?,
        onProgress: (JobProgress) -> Unit,
    ): ProjectInfo {
        val body =
            buildJsonObject {
                put("url", url)
                put("parentDir", parentDir)
                if (name != null) put("name", name)
            }.toString()
        val raw = http.postJob("/api/projects/clone", body, timeoutSeconds = 600, onProgress = onProgress)
        return http.unwrapOrRawAdapter(raw, projectAdapter, "clone project")
    }

    override suspend fun getProviderCredentials(): Map<String, ProviderCredentialStatus> {
        val raw = http.get("/api/providers/credentials")
        val statuses = http.unwrapOrRawAdapter(raw, providerCredentialsAdapter, "get provider credentials")
        // Wire synthesizes the map field as a nullable property even though
        // protojson omits an empty map entirely, so an absent map reads as
        // null rather than {}.
        return statuses.providers
    }

    override suspend fun setProviderCredential(
        provider: String,
        apiKey: String,
    ): SetProviderCredentialResponse {
        // The key is sent once and dropped: the response reports only whether
        // one is configured and where it came from.
        val body = http.encodeBody(ProviderCredentialRequest.serializer(), ProviderCredentialRequest(apiKey))
        val raw = http.put("/api/providers/$provider/credential", body)
        return http.unwrapOrRawAdapter(raw, setProviderCredentialAdapter, "set provider credential")
    }

    override suspend fun clearProviderCredential(provider: String): SetProviderCredentialResponse {
        val raw = http.delete("/api/providers/$provider/credential")
        return http.unwrapOrRawAdapter(raw, setProviderCredentialAdapter, "clear provider credential")
    }

    override suspend fun getSttStatus(): console.v1.SttStatus {
        val raw = http.get("/api/stt/status")
        return http.unwrapOrRawAdapter(raw, sttStatusAdapter, "get speech-to-text status")
    }

    override suspend fun setSttConfig(
        provider: String,
        accountId: String?,
        apiKey: String,
    ): console.v1.SetSttConfigResponse {
        // The key is sent once and dropped: the response reports only which
        // accounts exist and where they came from.
        val body =
            buildJsonObject {
                put("provider", provider)
                accountId?.let { put("accountId", it) }
                put("apiKey", apiKey)
            }.toString()
        val raw = http.put("/api/stt/config", body)
        return http.unwrapOrRawAdapter(raw, setSttConfigAdapter, "set speech-to-text config")
    }

    override suspend fun setActiveSttProvider(provider: String): console.v1.SetSttConfigResponse {
        val body = buildJsonObject { put("provider", provider) }.toString()
        val raw = http.post("/api/stt/active", body)
        return http.unwrapOrRawAdapter(raw, setSttConfigAdapter, "set active speech-to-text provider")
    }

    override suspend fun clearSttConfig(): console.v1.SetSttConfigResponse {
        val raw = http.delete("/api/stt/config")
        return http.unwrapOrRawAdapter(raw, setSttConfigAdapter, "clear speech-to-text config")
    }

    override suspend fun transcribeStt(
        audio: ByteArray,
        fileName: String,
        contentType: String,
    ): console.v1.SttTranscript {
        val raw = http.awaitJob(http.postMultipart("/api/stt/transcribe?async=1", "audio", fileName, audio, contentType))
        return http.unwrapOrRawAdapter(raw, sttTranscriptAdapter, "transcribe recording")
    }

    override suspend fun getIntegrations(): console.v1.IntegrationsResponse {
        val raw = http.get("/api/integrations")
        return http.unwrapOrRawAdapter(raw, integrationsAdapter, "get integrations")
    }

    override suspend fun updateIntegration(id: String): console.v1.IntegrationsResponse {
        val raw = http.postJob("/api/integrations/${enc(id)}/update")
        return http.unwrapOrRawAdapter(raw, integrationsAdapter, "update integration")
    }

    override suspend fun installIntegration(id: String): console.v1.IntegrationsResponse {
        val raw = http.postJob("/api/integrations/${enc(id)}/install")
        return http.unwrapOrRawAdapter(raw, integrationsAdapter, "install integration")
    }

    override suspend fun saveProjectId(
        provider: String,
        projectId: String?,
    ) {
        val body =
            buildJsonObject {
                put("provider", provider)
                projectId?.let { put("projectId", it) }
            }.toString()
        val raw = http.post("/api/auth/project-id", body)
        http.unwrapOrRaw(raw, JsonElement.serializer(), "save project id")
    }

    override suspend fun listSlashCommands(sessionId: String?, root: String?): List<SlashCommandInfo> {
        val path = if (sessionId != null) "/api/assist/${enc(sessionId)}/commands" else "/api/assist/commands"
        val params = root?.takeIf { it.isNotBlank() }?.let { mapOf("root" to it) } ?: emptyMap()
        val raw = http.get(path, params)
        val items = http.unwrapOrRaw(raw, JsonArray.serializer(), "list slash commands")
        return items.mapNotNull { slashCommandAdapter.fromJson(it.toString()) }
    }

    override suspend fun getPrompts(projectId: String?): List<Prompt> {
        val params = projectId?.takeIf { it.isNotBlank() }?.let { mapOf("projectId" to it) } ?: emptyMap()
        val raw = http.get("/api/prompts", params)
        val items = http.unwrap(raw, JsonArray.serializer(), "list prompts")
        return items.mapNotNull { promptAdapter.fromJson(it.toString()) }
    }

    override suspend fun createPrompt(
        name: String,
        content: String,
        projectId: String?,
    ): Prompt {
        val body =
            buildJsonObject {
                put("name", name.trim())
                put("content", content.trim())
                put("projectId", projectId?.trim().orEmpty())
            }.toString()
        val raw = http.post("/api/prompts", body)
        return http.unwrapOrRawAdapter(raw, promptAdapter, "create prompt")
    }

    override suspend fun updatePrompt(
        id: String,
        payload: PromptUpdate,
    ): Prompt {
        val body =
            buildJsonObject {
                payload.name?.let { put("name", it) }
                payload.content?.let { put("content", it) }
                payload.enabled?.let { put("enabled", it) }
                if (payload.clearProjectId) {
                    put("projectId", "")
                } else {
                    payload.projectId?.let { put("projectId", it) }
                }
            }.toString()
        val raw = http.patch("/api/prompts/${enc(id)}", body)
        return http.unwrapOrRawAdapter(raw, promptAdapter, "update prompt")
    }

    override suspend fun deletePrompt(id: String) {
        val raw = http.delete("/api/prompts/${enc(id)}")
        ensureOk(raw, "delete prompt")
    }

    override suspend fun assistSearchFiles(
        sessionId: String?,
        query: String,
        root: String?,
    ): AssistFileSearchResponse {
        val path = if (sessionId != null) "/api/assist/${enc(sessionId)}/search" else "/api/assist/search"
        val params = mutableMapOf("q" to query)
        if (root != null) params["root"] = root
        val raw = http.get(path, params)
        return http.unwrapOrRawAdapter(raw, assistSearchAdapter, "assist search")
    }

    // Same reasoning as the git endpoints: an empty/null usage result must mean
    // "genuinely no usage", never "the request failed". UsageRepository already
    // surfaces thrown ApiExceptions through UsageState.error.

    override suspend fun getProviderUsage(providerId: String): UsageReport? {
        val raw = http.get("/api/providers/${enc(providerId)}/usage")
        // Nullable: a logged-out provider comes back as JSON null.
        val element = http.unwrap(raw, JsonElement.serializer(), "get usage for $providerId")
        if (element is JsonNull) return null
        return usageReportAdapter.fromJson(element.toString())
            ?: throw ApiException("Failed to get usage for $providerId")
    }

    override suspend fun getAllUsage(): Map<String, UsageReport?> {
        val raw = http.get("/api/usage")
        val obj = http.unwrap(raw, JsonObject.serializer(), "get all usage")
        return obj.mapValues { (_, value) ->
            if (value is JsonNull) {
                null
            } else {
                usageReportAdapter.fromJson(value.toString())
            }
        }
    }

    override suspend fun getUsageStats(days: Int): UsageStats {
        val raw =
            http.get(
                "/api/usage/stats?days=$days&tzOffset=${java.util.TimeZone
                    .getDefault()
                    .getOffset(System.currentTimeMillis()) / 60_000}",
            )
        val element = http.unwrap(raw, JsonElement.serializer(), "get usage stats")
        return usageStatsAdapter.fromJson(element.toString())
            ?: throw ApiException("Failed to get usage stats")
    }

    override suspend fun getDraft(sessionId: String): ChatDraft? {
        val raw = http.get("/api/drafts/${enc(sessionId)}")
        val data = http.unwrap(raw, JsonObject.serializer(), "get draft")
        val draft = data["draft"]
        if (draft == null || draft is JsonNull) return null
        return chatDraftAdapter.fromJson(draft.toString())
    }

    override suspend fun putDraft(draft: ChatDraft): PutDraftResponse {
        val raw = http.put("/api/drafts/${enc(draft.session_id)}", chatDraftAdapter.toJson(draft))
        val data = http.unwrap(raw, JsonObject.serializer(), "save draft")
        return putDraftResponseAdapter.fromJson(data.toString())
            ?: throw ApiException("Failed to save draft")
    }

    override suspend fun listFavorites(): List<ModelFavorite> {
        val raw = http.get("/api/model-favorites")
        val array = http.unwrap(raw, JsonArray.serializer(), "list model favorites")
        return array.map { element ->
            favoriteAdapter.fromJson(element.toString())
                ?: throw ApiException("Failed to list model favorites")
        }
    }

    override suspend fun setFavorite(
        favorite: ModelFavorite,
        isFavorite: Boolean,
    ) {
        // Canonical bytes match the old hand-built object: provider, modelId, favorite.
        val body =
            setFavoriteAdapter.toJson(
                SetFavoriteRequest(
                    provider = favorite.provider,
                    model_id = favorite.model_id,
                    favorite = isFavorite,
                ),
            )
        val raw = http.put("/api/model-favorites", body)
        http.unwrap(raw, JsonElement.serializer(), "update model favorite")
    }

    override suspend fun getSettings(): ConsoleSettings {
        val raw = http.get("/api/settings")
        // Envelope stays kotlinx; only the data payload is a Wire type.
        val data = http.unwrap(raw, JsonObject.serializer(), "load settings")
        return settingsAdapter.fromJson(data.toString())
            ?: throw ApiException("Failed to load settings")
    }

    override suspend fun updateModelRoles(roles: Map<String, String?>): ConsoleSettings {
        // Request stays hand-built: a null reference clears the role, so it
        // must be sent as JSON null rather than dropped from the patch.
        val body =
            buildJsonObject {
                putJsonObject("modelRoles") {
                    for ((role, ref) in roles) {
                        if (ref == null) put(role, JsonNull) else put(role, ref)
                    }
                }
            }.toString()
        val raw = http.patch("/api/settings", body)
        val data = http.unwrap(raw, JsonObject.serializer(), "save model roles")
        return settingsAdapter.fromJson(data.toString())
            ?: throw ApiException("Failed to save model roles")
    }

    private val mcpServerAdapter = wireMoshi.adapter(McpServerStatus::class.java)
    private val mcpToolAdapter = wireMoshi.adapter(McpTool::class.java)

    override suspend fun listMcpServers(): List<McpServerStatus> {
        val raw = http.get("/api/mcp/servers", mapOf("tools" to "0"))
        // Envelope stays kotlinx; the rows are Wire types.
        val element = http.unwrap(raw, JsonElement.serializer(), "list MCP servers")
        val array = element as? JsonArray ?: throw ApiException("Failed to list MCP servers")
        return array.map { item ->
            mcpServerAdapter.fromJson(item.toString())
                ?: throw ApiException("Failed to list MCP servers")
        }
    }

    override suspend fun getMcpServerTools(id: String): List<McpTool> {
        val raw = http.get("/api/mcp/servers/${enc(id)}")
        val detail = http.unwrap(raw, JsonObject.serializer(), "load MCP tools")
        return (detail["tools"] as? JsonArray).orEmpty().map { item ->
            mcpToolAdapter.fromJson(item.toString())
                ?: throw ApiException("Failed to load MCP tools")
        }
    }

    override suspend fun saveMcpServer(payload: McpSavePayload): McpServerStatus {
        val raw = http.post("/api/mcp/servers", http.encodeBody(McpSavePayload.serializer(), payload))
        val element = http.unwrap(raw, JsonElement.serializer(), "save MCP server")
        return mcpServerAdapter.fromJson(element.toString())
            ?: throw ApiException("Failed to save MCP server")
    }

    override suspend fun updateMcpServer(
        id: String,
        payload: McpSavePayload,
    ): McpServerStatus {
        val raw = http.put("/api/mcp/servers/${enc(id)}", http.encodeBody(McpSavePayload.serializer(), payload))
        val element = http.unwrap(raw, JsonElement.serializer(), "update MCP server")
        return mcpServerAdapter.fromJson(element.toString())
            ?: throw ApiException("Failed to update MCP server")
    }

    override suspend fun deleteMcpServer(id: String) {
        val raw = http.delete("/api/mcp/servers/${enc(id)}")
        ensureOk(raw, "delete MCP server")
    }

    override suspend fun connectMcpServer(
        id: String,
        redirectUri: String?,
    ) {
        val body =
            if (redirectUri != null) {
                buildJsonObject { put("redirectUri", redirectUri) }.toString()
            } else {
                null
            }
        val raw = http.post("/api/mcp/servers/${enc(id)}/connect", body)
        ensureOk(raw, "connect MCP server")
    }

    override suspend fun disconnectMcpServer(id: String) {
        val raw = http.post("/api/mcp/servers/${enc(id)}/disconnect")
        ensureOk(raw, "disconnect MCP server")
    }

    override suspend fun mcpAppView(requestJson: String): String = http.post("/api/mcp/apps/view", requestJson)

    override suspend fun mcpAppRpc(requestJson: String): JsonElement? {
        // A proxied tool call can run as long as the server's own MCP call timeout.
        val raw = http.post("/api/mcp/apps/rpc", requestJson, timeoutSeconds = 150)
        return http.unwrap(raw, JsonElement.serializer(), "run MCP app request")
    }

    override suspend fun forwardMcpOAuthCallback(
        id: String,
        payload: McpOAuthCallbackPayload,
    ) {
        val raw =
            http.post(
                "/api/mcp/servers/${enc(id)}/oauth/callback",
                http.encodeBody(McpOAuthCallbackPayload.serializer(), payload),
            )
        ensureOk(raw, "forward MCP OAuth callback")
    }

    override suspend fun getDevices(): List<DeviceDescriptor> {
        val raw = http.get("/api/devices")
        val items = http.unwrapOrRaw(raw, JsonArray.serializer(), "load devices")
        return items.mapNotNull { deviceAdapter.fromJson(it.toString()) }
    }

    override suspend fun getDeviceDiagnostics(): DeviceDiagnostics {
        val raw = http.get("/api/devices/diagnostics")
        return http.unwrapOrRawAdapter(raw, deviceDiagnosticsAdapter, "load device diagnostics")
    }

    override suspend fun bootDevice(
        id: String,
        platform: String,
    ) {
        val raw = http.post("/api/devices/${enc(id)}/boot?platform=${enc(platform)}", "{}")
        ensureOk(raw, "boot device")
    }

    override suspend fun shutdownDevice(
        id: String,
        platform: String,
    ) {
        val raw = http.post("/api/devices/${enc(id)}/shutdown?platform=${enc(platform)}", "{}")
        ensureOk(raw, "shutdown device")
    }

    override suspend fun interactDevice(
        id: String,
        platform: String,
        action: DeviceActionRequest,
    ) {
        // Wire type: encoded through Moshi, not kotlinx.
        val body = deviceActionAdapter.toJson(action)
        val raw = http.post("/api/devices/${enc(id)}/interact?platform=${enc(platform)}", body)
        ensureOk(raw, "interact with device")
    }

    override suspend fun listPullRequests(
        scope: String,
        state: String,
        projectId: String?,
        draft: Boolean?,
        cursor: String?,
    ): console.v1.PullRequestListResponse {
        val raw =
            http.get(
                "/api/pull-requests",
                mapOf(
                    "scope" to scope,
                    "state" to state,
                    "project_id" to projectId,
                    "draft" to draft?.toString(),
                    "cursor" to cursor,
                ),
            )
        return http.unwrapOrRawAdapter(raw, prListAdapter, "load pull requests")
    }

    override suspend fun getPullRequest(
        owner: String,
        repo: String,
        number: Int,
    ): console.v1.PullRequestDetail {
        val raw = http.get("/api/pull-requests/${enc(owner)}/${enc(repo)}/$number")
        return http.unwrapOrRawAdapter(raw, prDetailAdapter, "load the pull request")
    }

    override suspend fun getPullRequestFiles(
        owner: String,
        repo: String,
        number: Int,
        cursor: String?,
    ): console.v1.PullRequestFilesResponse {
        val raw = http.get("/api/pull-requests/${enc(owner)}/${enc(repo)}/$number/files", mapOf("cursor" to cursor))
        return http.unwrapOrRawAdapter(raw, prFilesAdapter, "load the changed files")
    }

    override suspend fun getPullRequestFileDiff(
        owner: String,
        repo: String,
        number: Int,
        path: String,
    ): console.v1.PullRequestFileDiffResponse {
        val raw = http.get("/api/pull-requests/${enc(owner)}/${enc(repo)}/$number/files/${path.split('/').joinToString("/") { enc(it) }}")
        return http.unwrapOrRawAdapter(raw, prFileDiffAdapter, "load the diff")
    }

    override suspend fun mergePullRequest(
        owner: String,
        repo: String,
        number: Int,
        method: String,
        expectedHead: String,
        deleteBranch: Boolean,
    ): console.v1.MergePullRequestResponse {
        val body =
            buildJsonObject {
                put("method", method)
                put("expectedHead", expectedHead)
                put("deleteBranch", deleteBranch)
            }.toString()
        val raw = http.post("/api/pull-requests/${enc(owner)}/${enc(repo)}/$number/merge", body)
        return http.unwrapOrRawAdapter(raw, prMergeAdapter, "merge the pull request")
    }

    override suspend fun markPullRequestReady(
        owner: String,
        repo: String,
        number: Int,
    ) {
        val raw = http.patch("/api/pull-requests/${enc(owner)}/${enc(repo)}/$number", buildJsonObject { put("draft", false) }.toString())
        http.unwrapOrRaw(raw, JsonObject.serializer(), "mark the pull request ready")
    }

    override suspend fun getAgentBrowserTabs(sessionId: String): List<AgentBrowserTab> {
        val raw = http.get("/api/sessions/${enc(sessionId)}/browser/tabs")
        val items = http.unwrapOrRaw(raw, JsonArray.serializer(), "load agent browser tabs")
        return items.mapNotNull { item ->
            val obj = item as? JsonObject ?: return@mapNotNull null
            val id = obj["id"]?.jsonPrimitive?.contentOrNull ?: return@mapNotNull null
            AgentBrowserTab(
                id = id,
                url = obj["url"]?.jsonPrimitive?.contentOrNull.orEmpty(),
                title = obj["title"]?.jsonPrimitive?.contentOrNull.orEmpty(),
                active = obj["active"]?.jsonPrimitive?.booleanOrNull ?: false,
            )
        }
    }

    override suspend fun getSessionPullRequests(sessionId: String): console.v1.SessionPullRequestsResponse {
        val raw = http.get("/api/sessions/${enc(sessionId)}/pull-requests")
        return http.unwrapOrRawAdapter(raw, sessionPrsAdapter, "load session pull requests")
    }

    override suspend fun unlinkPullRequest(
        sessionId: String,
        owner: String,
        repo: String,
        number: Int,
    ): console.v1.UnlinkPullRequestResponse {
        val raw = http.delete("/api/sessions/${enc(sessionId)}/pull-requests/${enc(owner)}/${enc(repo)}/$number")
        return http.unwrapOrRawAdapter(raw, prUnlinkAdapter, "unlink the pull request")
    }

    override suspend fun getPorts(projectId: String?): List<ForwardedPort> {
        val raw = http.get("/api/ports", mapOf("projectId" to projectId))
        val items = http.unwrapOrRaw(raw, JsonArray.serializer(), "load ports")
        return items.mapNotNull { forwardedPortAdapter.fromJson(it.toString()) }
    }

    override suspend fun forwardPort(
        port: Int,
        projectId: String?,
    ): ForwardedPort {
        val body =
            buildJsonObject {
                put("port", port)
                if (projectId != null) put("projectId", projectId)
            }.toString()
        val raw = http.post("/api/ports/forward", body)
        return http.unwrapOrRawAdapter(raw, forwardedPortAdapter, "forward port")
    }

    override suspend fun unforwardPort(
        port: Int,
        projectId: String?,
    ) {
        val raw = http.delete("/api/ports/$port", mapOf("projectId" to projectId))
        ensureOk(raw, "unforward port")
    }

    override suspend fun getProjectScripts(
        projectId: String,
        cwd: String?,
    ): ProjectScriptsResult {
        val raw = http.get("/api/projects/${enc(projectId)}/scripts", mapOf("cwd" to cwd))
        return http.unwrapOrRawAdapter(raw, projectScriptsResultAdapter, "load run scripts")
    }

    override suspend fun startScriptRun(
        projectId: String,
        scriptId: String,
        cwd: String?,
    ): ScriptRun {
        val raw =
            http.post(
                "/api/projects/${enc(projectId)}/scripts/${enc(scriptId)}/runs" +
                    (cwd?.let { "?cwd=${enc(it)}" } ?: ""),
            )
        return http.unwrapOrRawAdapter(raw, scriptRunAdapter, "run script")
    }

    override suspend fun listScriptRuns(
        projectId: String,
        cwd: String?,
    ): List<ScriptRun> {
        val raw = http.get("/api/projects/${enc(projectId)}/scripts/runs", mapOf("cwd" to cwd))
        val items = http.unwrapOrRaw(raw, JsonArray.serializer(), "load script runs")
        return items.mapNotNull { scriptRunAdapter.fromJson(it.toString()) }
    }

    override suspend fun getScriptRun(
        projectId: String,
        runId: String,
        cwd: String?,
    ): ScriptRun {
        val raw =
            http.get(
                "/api/projects/${enc(projectId)}/scripts/runs/${enc(runId)}",
                mapOf("cwd" to cwd),
            )
        return http.unwrapOrRawAdapter(raw, scriptRunAdapter, "load script run")
    }

    override suspend fun stopScriptRun(
        projectId: String,
        runId: String,
        cwd: String?,
    ): Boolean {
        val raw =
            http.post(
                "/api/projects/${enc(projectId)}/scripts/runs/${enc(runId)}/stop" +
                    (cwd?.let { "?cwd=${enc(it)}" } ?: ""),
            )
        val stopped = http.unwrapOrRawAdapter(raw, stopScriptRunAdapter, "stop script run")
        return stopped.stopped
    }

    override suspend fun getAutomations(sessionId: String?): List<Automation> {
        val raw = http.get("/api/automations", mapOf("sessionId" to sessionId))
        return http.unwrap(raw, ListSerializer(Automation.serializer()), "load automations")
    }

    override suspend fun pauseAutomation(id: String): Automation {
        val raw = http.post("/api/automations/${enc(id)}/pause")
        return http.unwrap(raw, Automation.serializer(), "pause automation")
    }

    override suspend fun resumeAutomation(id: String): Automation {
        val raw = http.post("/api/automations/${enc(id)}/resume")
        return http.unwrap(raw, Automation.serializer(), "resume automation")
    }

    override suspend fun deleteAutomation(id: String) {
        val raw = http.delete("/api/automations/${enc(id)}")
        ensureOk(raw, "delete automation")
    }

    override suspend fun getWebhooks(sessionId: String?): List<WebhookSubscription> {
        val raw = http.get("/api/webhooks", mapOf("sessionId" to sessionId))
        return http.unwrap(raw, ListSerializer(WebhookSubscription.serializer()), "load webhooks")
    }

    override suspend fun deleteWebhook(id: String) {
        val raw = http.delete("/api/webhooks/${enc(id)}")
        ensureOk(raw, "delete webhook")
    }

    private fun ensureOk(
        raw: String,
        action: String,
    ) {
        try {
            val root = ConsoleJson.parseToJsonElement(raw) as? JsonObject
            val success = (root?.get("success") as? JsonPrimitive)?.booleanOrNull
            if (success == false) {
                throw ApiException((root.get("error") as? JsonPrimitive)?.contentOrNull ?: "Failed to $action")
            }
        } catch (e: ApiException) {
            throw e
        } catch (_: Exception) {
        }
    }
}
