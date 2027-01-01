package com.console.mobile.data.api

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
import com.console.mobile.data.model.McpOAuthCallbackPayload
import com.console.mobile.data.model.McpSavePayload
import com.console.mobile.data.model.MoveModel
import com.console.mobile.data.model.MovedChat
import com.console.mobile.data.model.OAuthCallbackDto
import com.console.mobile.data.model.OAuthLoginUrlDto
import com.console.mobile.data.model.PromptUpdate
import com.console.mobile.data.model.RunPromptDto
import com.console.mobile.data.model.SessionDetailResponse
import com.console.mobile.data.model.UploadResult
import com.console.mobile.data.model.WebhookSubscription
import console.v1.ChatDraft
import console.v1.ConsoleSettings
import console.v1.FileSearchResult
import console.v1.FsBrowseResult
import console.v1.FsDirectoryTree
import console.v1.FsExistsResult
import console.v1.FsFileContent
import console.v1.FsTreeEntry
import console.v1.GitBranchesResponse
import console.v1.GitCommitFilesResponse
import console.v1.GitCommitsResponse
import console.v1.GitDiffResponse
import console.v1.GitStatusSummary
import console.v1.McpServerStatus
import console.v1.McpTool
import console.v1.Model
import console.v1.ModelFavorite
import console.v1.ProjectInfo
import console.v1.ProjectScriptsResult
import console.v1.Prompt
import console.v1.ProviderCatalogEntry
import console.v1.PutDraftResponse
import console.v1.QueuedPrompt
import console.v1.ScriptRun
import console.v1.SessionFileChange
import console.v1.SessionHeader
import console.v1.SessionSettleResponse
import console.v1.SessionSnoozeResponse
import console.v1.UsageReport
import console.v1.UsageStats
import kotlinx.serialization.json.JsonElement

fun getRunStreamPath(
    sessionId: String,
    since: Long? = null,
): String {
    val base = "/api/sessions/$sessionId/run/stream"
    return if (since != null) "$base?since=$since" else base
}

/** `state` is disabled, unknown, up_to_date, available, updating or failed. */
data class ServerUpdate(
    val state: String,
    val latest: String = "",
)

data class EgressPeer(
    val id: String,
    val name: String,
    val share: Boolean,
)

/** Whose internet connection a server's agent browser uses; an empty [via] is direct. */
data class EgressStatus(
    val share: Boolean,
    val via: String,
    val peers: List<EgressPeer>,
    /** Go direct while the chosen server is offline; null from a server too old to do it. */
    val fallback: Boolean?,
    /** True while that is happening. */
    val offline: Boolean,
)

/** Whether the account's other servers may work on a server. */
data class RemoteAccessStatus(
    val allow: Boolean,
)

/** A feature still being tried out, as its server describes it. */
data class ExperimentalFeature(
    val id: String,
    val name: String,
    val description: String,
    val enabled: Boolean,
)

/** A part that failed in the batch is null; the caller fetches it on its own. */
data class RunAftermath(
    val changes: List<SessionFileChange>?,
    val backgroundWork: List<BackgroundWork>?,
    val pullRequests: console.v1.SessionPullRequestsResponse?,
)

interface ConsoleApi {
    /**
     * Fetch these GET paths in one round trip; the matching calls made while
     * it runs take their reply from it. False on a server without batching.
     */
    suspend fun prefetch(paths: List<String>): Boolean = false

    suspend fun getSessions(
        cwd: String? = null,
        projectId: String? = null,
        onlyDeleted: Boolean = false,
        query: String? = null,
    ): List<console.v1.SessionListItem>

    /** The list plus the event cursor to resume `GET /api/events?since=` from. */
    suspend fun getSessionsWithCursor(
        cwd: String? = null,
        projectId: String? = null,
        query: String? = null,
        /** Handed the reply as it came, for the copy kept on the phone. */
        onRaw: (String) -> Unit = {},
    ): com.console.mobile.data.api.SessionListWithCursor

    /** Rebuild a list saved from [getSessionsWithCursor]. */
    fun decodeSessionList(raw: String): List<console.v1.SessionListItem>

    /**
     * Home's chats and projects in one POST /api/batch. Null when the server
     * predates batching; the caller then asks for each on its own.
     */
    suspend fun getSessionsAndProjects(
        onRawSessions: (String) -> Unit = {},
        onRawProjects: (String) -> Unit = {},
    ): Pair<com.console.mobile.data.api.SessionListWithCursor, List<ProjectInfo>>?

    /** What a finished run leaves to refresh, in one POST /api/batch. Null when the server predates batching. */
    suspend fun getRunAftermath(sessionId: String): RunAftermath?

    suspend fun getSessionHeader(id: String): SessionHeader

    suspend fun getSession(
        id: String,
        limit: Int? = null,
        before: Long? = null,
    ): SessionDetailResponse

    suspend fun getToolResult(
        sessionId: String,
        messageId: String,
        callId: String,
    ): com.console.mobile.data.model.ToolResult

    /** GET /api/sessions/:id/messages/:messageId/calls/:callId — a tool call with the script history pages leave out. */
    suspend fun getToolCall(
        sessionId: String,
        messageId: String,
        callId: String,
    ): com.console.mobile.data.model.ToolCall

    /**
     * Header, first message page and every side panel in one request. With the
     * copy [saved] last time, only the turns that changed since are downloaded.
     */
    suspend fun getSessionBootstrap(
        id: String,
        saved: com.console.mobile.data.local.SavedReply? = null,
        /** Handed the content type and full body, for the copy kept on the phone. */
        onRaw: (String, ByteArray) -> Unit = { _, _ -> },
    ): com.console.mobile.data.model.SessionBootstrapResponse

    /** Rebuild a chat saved from [getSessionBootstrap]. */
    fun decodeSessionBootstrap(
        contentType: String,
        bytes: ByteArray,
    ): com.console.mobile.data.model.SessionBootstrapResponse

    /** What this server can do beyond the base API; empty from a server that does not say. */
    suspend fun getServerFeatures(): Set<String>

    /** This server's build state; [apply] asks it to update. */
    suspend fun serverUpdate(apply: Boolean): ServerUpdate

    /** Asks this server to seal notifications for this phone with [publicKey]. */
    suspend fun registerPush(
        deviceId: String,
        publicKey: String,
    )

    suspend fun egressStatus(): EgressStatus

    /** Replaces only the settings given. */
    suspend fun updateEgress(
        share: Boolean? = null,
        via: String? = null,
        fallback: Boolean? = null,
    ): EgressStatus

    /** The address websites see from this server's agent browser. */
    suspend fun testEgress(): String

    /** Null while the server has the feature off, or is too old for it. */
    suspend fun remoteAccess(): RemoteAccessStatus?

    suspend fun setRemoteAccess(allow: Boolean): RemoteAccessStatus?

    /** Null when the server is too old to move chats, or does not have this one. */
    suspend fun chatMove(sessionId: String): ChatMoveStatus?

    suspend fun chatMoveOptions(
        sessionId: String,
        serverId: String,
    ): ChatMoveOptions

    /** [model] only when the user picked another one for the new server. */
    suspend fun startChatMove(
        sessionId: String,
        serverId: String,
        model: MoveModel?,
        confirmLarge: Boolean,
    ): ChatMove

    /** Cancels a move, or clears a failed one. The answer is done when it had already happened. */
    suspend fun cancelChatMove(sessionId: String): ChatMove?

    /** Makes an old, moved chat usable again. [force] skips asking the other server. */
    suspend fun unlockMovedChat(
        sessionId: String,
        force: Boolean,
    )

    /** This server's old chats that moved, deleted ones included. Null when it is too old to move any. */
    suspend fun movedChats(): List<MovedChat>?

    /** Null when the server is too old to list them. */
    suspend fun experimentalFeatures(): List<ExperimentalFeature>?

    suspend fun setExperimentalFeature(
        id: String,
        enabled: Boolean,
    ): List<ExperimentalFeature>?

    /** Bytes for a transcript image whose inline data was replaced by a ref marker. */
    suspend fun getSessionImage(
        sessionId: String,
        ref: String,
    ): ByteArray

    suspend fun getSessionPrompts(id: String): List<com.console.mobile.data.model.SessionPrompt>

    suspend fun createSession(payload: CreateSessionDto): SessionHeader

    /**
     * POST /api/sessions/with-prompt — create chat [id] and start its first run
     * in one request. Null when the server predates the endpoint.
     */
    suspend fun launchPromptSession(
        id: String,
        payload: CreateSessionDto,
        prompt: com.console.mobile.data.model.RunPromptDto,
    ): SessionHeader?

    /** The body [launchPromptSession] sends, for the streamed launch. */
    fun promptLaunchBody(
        id: String,
        payload: CreateSessionDto,
        prompt: com.console.mobile.data.model.RunPromptDto,
    ): String

    /** A streamed launch's "session" frame. */
    fun decodeSessionHeader(json: String): SessionHeader

    /** A streamed launch answered with JSON. Null when the server predates the endpoint; an error reply throws. */
    fun decodeLaunchReply(
        code: Int,
        body: String,
    ): SessionHeader?

    /**
     * POST /api/sessions/with-worktree — instant launch: the session header
     * returns immediately, the worktree provisions and the prompt runs in the
     * background (header launchState tracks it).
     */
    suspend fun launchWorktreeSession(payload: com.console.mobile.data.model.LaunchWorktreeDto): SessionHeader

    /** POST /api/sessions/:id/with-worktree/retry — re-run a failed launch. */
    suspend fun retryWorktreeLaunch(id: String)

    /**
     * POST /api/sessions/with-box — instant launch into a private copy of the
     * project folder. The header carries the box and launch state.
     */
    suspend fun launchBoxSession(payload: com.console.mobile.data.model.LaunchBoxDto): SessionHeader

    /** POST /api/sessions/:id/with-box/retry — re-run a failed box launch. */
    suspend fun retryBoxLaunch(id: String)

    suspend fun updateSession(
        id: String,
        payload: com.console.mobile.data.model.UpdateSessionDto,
    ): SessionHeader

    suspend fun deleteSession(id: String)

    suspend fun restoreSession(id: String)

    /** POST /api/sessions/trash/restore-all — the server works through the list on its own. */
    suspend fun restoreSessions(ids: List<String>)

    /** POST /api/sessions/trash/delete-all — the server works through the list on its own. */
    suspend fun permanentlyDeleteSessions(ids: List<String>)

    /** POST /api/sessions/:id/settle — refused while a run is active or a prompt is queued. */
    suspend fun settleSession(id: String): SessionSettleResponse

    /** POST /api/sessions/:id/read — this chat was shown. Idempotent; clears a seen needs-attention. */
    suspend fun markSessionRead(id: String): SessionHeader?

    /** POST /api/sessions/:id/unread — make a read chat unread; refused while running or settled. */
    suspend fun markSessionUnread(id: String)

    /** POST /api/sessions/:id/unsettle — bring a settled chat back to active. */
    suspend fun unsettleSession(id: String): SessionSettleResponse

    /** POST /api/sessions/:id/snooze — park until an epoch-millis deadline; refused while running/queued/settled. */
    suspend fun snoozeSession(
        id: String,
        untilMs: Long,
    ): SessionSnoozeResponse

    /** POST /api/sessions/:id/unsnooze — bring a snoozed chat back now. */
    suspend fun unsnoozeSession(id: String): SessionSnoozeResponse

    suspend fun permanentlyDeleteSession(id: String)

    /** POST /api/sessions/:id/fork — duplicate history through messageId into a new idle session. */
    suspend fun forkSession(
        id: String,
        messageId: String,
    ): SessionHeader

    /** GET /api/sessions/:id/suggestions — follow-up prompts kept until the next run starts. */
    suspend fun getSuggestions(id: String): List<String>

    suspend fun getBackgroundWork(id: String): List<BackgroundWork>

    suspend fun cancelBackgroundWork(
        id: String,
        workId: String,
    ): BackgroundWork

    suspend fun getBackgroundWorkOutput(
        id: String,
        workId: String,
        cursor: Int = 0,
        limit: Int = 50_000,
    ): BackgroundWorkOutput

    suspend fun getChanges(id: String): List<SessionFileChange>

    suspend fun getChangeDiff(
        id: String,
        path: String,
        turnIndex: Int,
    ): console.v1.SessionFileChangeDiff?

    suspend fun markChangeReviewed(
        id: String,
        path: String,
        turnIndex: Int,
        reviewed: Boolean,
    )

    // queue (staged next-turn prompt; Wire decode, hand request bodies)
    suspend fun getQueuedPrompt(id: String): QueuedPrompt?

    suspend fun queuePrompt(
        id: String,
        payload: RunPromptDto,
    ): QueuedPrompt

    suspend fun editQueuedPrompt(
        id: String,
        payload: RunPromptDto,
    ): QueuedPrompt

    suspend fun clearQueuedPrompt(id: String): Boolean

    suspend fun deleteQueuedPrompt(
        id: String,
        queueId: String,
    ): Boolean

    suspend fun steerRun(
        id: String,
        payload: RunPromptDto,
    )

    /** POST /api/sessions/:id/uploads — store one generic file on the server. */
    suspend fun uploadFile(
        id: String,
        fileName: String,
        bytes: ByteArray,
        contentType: String,
        onProgress: ((Int) -> Unit)? = null,
    ): UploadResult

    /** POST /api/sessions/:id/pastes — store a large pasted block as a session file; returns its path. */
    suspend fun createPaste(
        id: String,
        text: String,
    ): UploadResult

    /** DELETE /api/sessions/:id/uploads — drop one uploaded file by the path its upload returned. */
    suspend fun deleteUpload(
        id: String,
        path: String,
    )

    /** Steer a staged prompt by id; the server pops it itself. */
    suspend fun steerQueued(
        id: String,
        queueId: String,
    )

    suspend fun abortRun(sessionId: String)

    /** POST /api/sessions/:id/compact — shrink the history now. */
    suspend fun compactSession(sessionId: String)

    suspend fun answerQuestion(
        sessionId: String,
        payload: AnswerQuestionDto,
    )

    suspend fun getProjects(onRaw: (String) -> Unit = {}): List<ProjectInfo>

    /** Rebuild a list saved from [getProjects]. */
    fun decodeProjects(raw: String): List<ProjectInfo>

    suspend fun addProject(path: String): ProjectInfo

    /** POST /api/projects/init — the server creates <parentDir>/<name>, runs git init and registers it. */
    suspend fun initProject(
        name: String,
        parentDir: String,
    ): ProjectInfo

    suspend fun deleteProject(projectId: String)

    suspend fun getFsBrowse(
        path: String?,
        showHidden: Boolean = false,
    ): FsBrowseResult

    suspend fun getFsTree(path: String?): FsDirectoryTree

    suspend fun fsExists(path: String): FsExistsResult

    suspend fun getFsEntries(
        path: String,
        depth: Int = 1,
        showHidden: Boolean = false,
    ): List<FsTreeEntry>

    suspend fun searchFiles(
        root: String,
        query: String,
        limit: Int = 20,
        includeDirs: Boolean = true,
    ): List<FileSearchResult>

    suspend fun readFile(path: String): FsFileContent

    suspend fun readFileRaw(path: String): ByteArray

    /** Any single file, written to [target] as it arrives. */
    suspend fun downloadFile(
        path: String,
        target: java.io.File,
    )

    /** [readFileRaw] written to [target] as it arrives. */
    suspend fun readFileRawTo(
        path: String,
        target: java.io.File,
    )

    /** Authenticated `/api/fs/file/media` URL for video/audio playback (token in query). */
    fun fsMediaUrl(path: String): String

    fun fsHtmlUrl(
        path: String,
        theme: String = "dark",
    ): String

    suspend fun deleteFile(path: String)

    suspend fun createDir(path: String)

    suspend fun deleteDir(path: String)

    suspend fun getGitStatus(path: String): GitStatusSummary?

    suspend fun getGitCommits(
        path: String,
        limit: Int,
        before: String?,
        query: String?,
    ): GitCommitsResponse?

    suspend fun getGitCommitFiles(
        path: String,
        commit: String,
    ): GitCommitFilesResponse?

    suspend fun getGitDiff(
        repoPath: String,
        path: String,
        commit: String?,
    ): GitDiffResponse?

    suspend fun listBranches(repoPath: String): GitBranchesResponse?

    suspend fun checkoutBranch(
        repoPath: String,
        branch: String,
    )

    suspend fun getSessionContext(sessionId: String): console.v1.ContextSnapshot?

    /** Turn a message-less session into a worktree session, branching off its cwd. */
    suspend fun attachWorktree(
        sessionId: String,
        branch: String?,
        baseBranch: String?,
    ): SessionHeader

    suspend fun getProviders(): List<ProviderCatalogEntry>

    suspend fun getProviderModels(providerId: String): List<Model>

    suspend fun getApprovalModes(): List<ApprovalModeOption>

    /** Pair against a specific server address. Only the debug test harness uses this. */
    suspend fun pairWithUrl(
        baseUrl: String,
        request: console.v1.PairDeviceRequest,
    ): console.v1.PairDeviceResponse

    suspend fun getAuthStatus(): console.v1.AuthStatusResponse

    suspend fun getLoginUrl(payload: OAuthLoginUrlDto): console.v1.OAuthLoginUrlResponse

    suspend fun handleCallback(payload: OAuthCallbackDto)

    /**
     * PATCH /api/auth/accounts/:provider/:id — activate (active == true) or
     * rename (label). The server rejects a PATCH with neither set.
     */
    suspend fun patchAccount(
        provider: String,
        id: String,
        active: Boolean? = null,
        label: String? = null,
    ): console.v1.AccountMutationResponse

    /** DELETE /api/auth/accounts/:provider/:id — remove one stored login. */
    suspend fun deleteAccount(
        provider: String,
        id: String,
    ): console.v1.AccountMutationResponse

    // github git credential (personal access token)
    suspend fun connectGitHub(payload: com.console.mobile.data.model.GitHubTokenDto): console.v1.GitHubAuthStatus

    suspend fun getGitHubStatus(): console.v1.GitHubAuthStatus

    suspend fun disconnectGitHub()

    // repos of the connected GitHub account, for the pickers' GitHub section
    suspend fun getGithubRepos(page: Int): List<com.console.mobile.data.model.GithubRepo>

    /** POST /api/projects/clone — clone a remote repo and register it; empty parentDir means the server's projects root. */
    suspend fun cloneProject(
        url: String,
        parentDir: String = "",
        name: String? = null,
        onProgress: (JobProgress) -> Unit = {},
    ): ProjectInfo

    // provider API keys (generic, /api/providers/:id/credential). The key is
    // stored on the server — it is the only party that talks to the provider —
    // and is never read back, so status is the only thing a client can learn.
    suspend fun getProviderCredentials(): Map<String, console.v1.ProviderCredentialStatus>

    suspend fun setProviderCredential(
        provider: String,
        apiKey: String,
    ): console.v1.SetProviderCredentialResponse

    suspend fun clearProviderCredential(provider: String): console.v1.SetProviderCredentialResponse

    // speech-to-text (server-side transcription credentials, /api/stt). Each
    // provider's key is sent once and never read back, so status is the only
    // observable.
    suspend fun getSttStatus(): console.v1.SttStatus

    /** Store a provider's credential and make it active; accountId is Cloudflare-only. */
    suspend fun setSttConfig(
        provider: String,
        accountId: String?,
        apiKey: String,
    ): console.v1.SetSttConfigResponse

    /** Make a stored provider account active without resending its key. */
    suspend fun setActiveSttProvider(provider: String): console.v1.SetSttConfigResponse

    suspend fun clearSttConfig(): console.v1.SetSttConfigResponse

    /** POST /api/stt/transcribe — one recorded audio clip, multipart `audio`. */
    suspend fun transcribeStt(
        audio: ByteArray,
        fileName: String,
        contentType: String,
    ): console.v1.SttTranscript

    // binary integrations (gh CLI, Linux desktop, ...): what the server box has installed
    suspend fun getIntegrations(): console.v1.IntegrationsResponse

    // install one integration the official way for the server's platform; answers the full list
    suspend fun installIntegration(id: String): console.v1.IntegrationsResponse

    // update one outdated integration (gh, Agent Browser) to its latest release; answers the full list
    suspend fun updateIntegration(id: String): console.v1.IntegrationsResponse

    suspend fun saveProjectId(
        provider: String,
        projectId: String?,
    )

    suspend fun listSlashCommands(sessionId: String?, root: String? = null): List<console.v1.SlashCommandInfo>

    // Reusable prompts shown as title-only chips; projectId filters to global plus one project.
    suspend fun getPrompts(projectId: String? = null): List<Prompt>

    suspend fun createPrompt(
        name: String,
        content: String,
        projectId: String?,
    ): Prompt

    suspend fun updatePrompt(
        id: String,
        payload: PromptUpdate,
    ): Prompt

    suspend fun deletePrompt(id: String)

    suspend fun assistSearchFiles(
        sessionId: String?,
        query: String,
        root: String?,
    ): console.v1.AssistFileSearchResponse

    suspend fun getProviderUsage(providerId: String): UsageReport?

    suspend fun getAllUsage(): Map<String, UsageReport?>

    suspend fun getUsageStats(days: Int): UsageStats

    /** Every server with its tool count; [getMcpServerTools] loads the tools of one. */
    suspend fun listMcpServers(): List<McpServerStatus>

    suspend fun getMcpServerTools(id: String): List<McpTool>

    suspend fun saveMcpServer(payload: McpSavePayload): McpServerStatus

    suspend fun updateMcpServer(
        id: String,
        payload: McpSavePayload,
    ): McpServerStatus

    suspend fun deleteMcpServer(id: String)

    suspend fun connectMcpServer(
        id: String,
        redirectUri: String?,
    )

    suspend fun disconnectMcpServer(id: String)

    suspend fun forwardMcpOAuthCallback(
        id: String,
        payload: McpOAuthCallbackPayload,
    )

    /** Host page that frames one MCP App view (`POST /api/mcp/apps/view`), as HTML. */
    suspend fun mcpAppView(requestJson: String): String

    /** Forwards a view's `tools/call` or `resources/read` to its own server. */
    suspend fun mcpAppRpc(requestJson: String): JsonElement?

    // chat drafts (synced composer text; see proto/console/v1/draft.proto)
    suspend fun getDraft(sessionId: String): ChatDraft?

    suspend fun putDraft(draft: ChatDraft): PutDraftResponse

    suspend fun listFavorites(): List<ModelFavorite>

    suspend fun setFavorite(
        favorite: ModelFavorite,
        isFavorite: Boolean,
    )

    suspend fun getSettings(): ConsoleSettings

    /** PATCH /api/settings — a null reference clears the role. */
    suspend fun updateModelRoles(roles: Map<String, String?>): ConsoleSettings

    suspend fun getDevices(): List<console.v1.DeviceDescriptor>

    suspend fun getDeviceDiagnostics(): console.v1.DeviceDiagnostics

    suspend fun bootDevice(
        id: String,
        platform: String,
    )

    suspend fun shutdownDevice(
        id: String,
        platform: String,
    )

    suspend fun interactDevice(
        id: String,
        platform: String,
        action: console.v1.DeviceActionRequest,
    )

    // ports (forwarded dev servers)
    suspend fun getPorts(projectId: String? = null): List<console.v1.ForwardedPort>

    suspend fun forwardPort(
        port: Int,
        projectId: String? = null,
    ): console.v1.ForwardedPort

    suspend fun unforwardPort(
        port: Int,
        projectId: String? = null,
    )

    // project run scripts (console.toml [scripts]; the sixth shared-schema
    // domain, reached from the chat overflow menu). `cwd` scopes a worktree
    // chat to its own checkout, matching the desktop's scripts target.
    suspend fun getProjectScripts(
        projectId: String,
        cwd: String? = null,
    ): ProjectScriptsResult

    suspend fun startScriptRun(
        projectId: String,
        scriptId: String,
        cwd: String? = null,
    ): ScriptRun

    suspend fun listScriptRuns(
        projectId: String,
        cwd: String? = null,
    ): List<ScriptRun>

    suspend fun getScriptRun(
        projectId: String,
        runId: String,
        cwd: String? = null,
    ): ScriptRun

    suspend fun stopScriptRun(
        projectId: String,
        runId: String,
        cwd: String? = null,
    ): Boolean

    // automations & webhooks
    suspend fun getAutomations(sessionId: String? = null): List<Automation>

    suspend fun pauseAutomation(id: String): Automation

    suspend fun resumeAutomation(id: String): Automation

    suspend fun deleteAutomation(id: String)

    suspend fun getWebhooks(sessionId: String? = null): List<WebhookSubscription>

    suspend fun deleteWebhook(id: String)
    // pull requests (GitHub; the server owns every presentation field)

    /** One page of the list; [cursor] is the previous page's cursor, null for the first. */
    suspend fun listPullRequests(
        scope: String,
        state: String,
        projectId: String? = null,
        draft: Boolean? = null,
        cursor: String? = null,
    ): console.v1.PullRequestListResponse

    suspend fun getPullRequest(
        owner: String,
        repo: String,
        number: Int,
    ): console.v1.PullRequestDetail

    /** One page of changed files; [cursor] is the previous page's cursor, null for the first. */
    suspend fun getPullRequestFiles(
        owner: String,
        repo: String,
        number: Int,
        cursor: String? = null,
    ): console.v1.PullRequestFilesResponse

    suspend fun getPullRequestFileDiff(
        owner: String,
        repo: String,
        number: Int,
        path: String,
    ): console.v1.PullRequestFileDiffResponse

    suspend fun mergePullRequest(
        owner: String,
        repo: String,
        number: Int,
        method: String,
        expectedHead: String,
        deleteBranch: Boolean = false,
    ): console.v1.MergePullRequestResponse

    suspend fun markPullRequestReady(
        owner: String,
        repo: String,
        number: Int,
    )

    suspend fun getAgentBrowserTabs(sessionId: String): List<AgentBrowserTab>

    suspend fun getSessionPullRequests(sessionId: String): console.v1.SessionPullRequestsResponse

    suspend fun unlinkPullRequest(
        sessionId: String,
        owner: String,
        repo: String,
        number: Int,
    ): console.v1.UnlinkPullRequestResponse
}
