package com.console.mobile.data.repo

import com.console.mobile.AppContainer
import com.console.mobile.core.notification.LocalNotificationPresenter
import com.console.mobile.core.realtime.ServerSignals
import com.console.mobile.core.util.changeSummary
import com.console.mobile.data.api.ServerConnections
import com.console.mobile.data.local.PreferencesStore
import com.console.mobile.data.local.SavedCopies
import com.console.mobile.data.model.ApprovalMode
import com.console.mobile.data.model.CreateSessionDto
import com.console.mobile.data.model.SessionDetailResponse
import com.console.mobile.data.model.SessionPrompt
import com.console.mobile.data.model.SessionStatus
import com.console.mobile.data.model.UpdateSessionDto
import com.console.mobile.data.model.toList
import com.console.mobile.data.store.AppStateHolder
import com.console.mobile.data.store.ChatStateHolder
import com.console.mobile.data.store.EnvironmentsStateHolder
import com.console.mobile.data.store.NewChatDraftStore
import com.console.mobile.data.store.NewChatPicks
import com.console.mobile.data.store.ProjectStateHolder
import com.console.mobile.data.store.ServerHealth
import com.console.mobile.data.store.SessionStateHolder
import com.console.mobile.data.store.SessionViewState
import com.console.mobile.data.store.saveFromView
import com.console.mobile.data.store.toNewChatPicks
import com.console.mobile.data.store.toSessionView
import console.v1.FileChangeSummary
import console.v1.SessionFileChange
import console.v1.SessionHeader
import console.v1.SessionListItem
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.async
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/**
 * Everything about chats: the list Home shows, one chat's detail and paging,
 * and the actions on a chat (create, rename, settle, read, delete, fork).
 * Projects are [ProjectRepository]'s. There is one session list, held in
 * [ProjectStateHolder.state]; nothing here keeps a second copy.
 */
class SessionRepository(
    private val projectState: ProjectStateHolder,
    private val sessions: SessionStateHolder,
    private val appState: AppStateHolder,
    private val chats: ChatStateHolder,
    private val chatRepo: ChatRepository,
    private val router: ChatServerRouter,
    private val preferencesStore: PreferencesStore,
    private val newChatPicks: NewChatDraftStore,
    private val settingsServers: SettingsServers,
    private val environmentsState: EnvironmentsStateHolder? = null,
    private val connections: ServerConnections? = null,
    private val eventBusCursors: com.console.mobile.core.realtime.EventBusCursors? = null,
    /** Called once a session is gone for good, so chat state (and its draft) can be dropped. */
    private val onSessionGone: (String) -> Unit = {},
    /** True when a deleted chat may have moved to another server, and what happens to it is decided there. */
    private val takeOverDeleted: (String) -> Boolean = { false },
    /** Returns once a request can carry a token, so none goes out without one.
     *  Null (tests, previews) never waits. */
    private val awaitTokens: (suspend () -> Unit)? = null,
    /** The last lists and opened chats, shown until the server answers. */
    private val savedCopies: SavedCopies? = null,
    private val scope: CoroutineScope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate),
) {
    init {
        // A run stream that reconnects past the server's replay buffer asks for
        // a transcript refetch; loadDetail merges it without disturbing the
        // live stream (loadTurns dedupes by turn id and keeps the local tail).
        chatRepo.refetchOnStreamReset = { sessionId -> scope.launch { loadRecent(sessionId) } }
    }

    companion object {
        /**
         * Newest-page size when a bootstrap fetch fails and the chat is loaded
         * through the paginated detail endpoint instead. Older pages use
         * [OLDER_PAGE]; bootstrap itself carries a smaller opening page.
         */
        const val FIRST_PAGE = 40

        /** Older-page size once the user scrolls to the top. */
        const val OLDER_PAGE = 40

        /** Turns refetched into a chat that is already loaded, when only its end can have changed. */
        const val RECENT_TURNS = 5

        /** How long a run's own stream gets to end it before the header does. */
        const val STREAM_END_GRACE_MS = 2_000L

        /** A folder copy or `git worktree add` is seconds; this is a generous ceiling. */
        private const val LAUNCH_TIMEOUT_MS = 5 * 60_000L

        /** Covers a change made before the wait began, a dropped event stream and older servers. */
        private const val LAUNCH_RECHECK_MS = 3_000L
    }

    /** The list load running for each server, so one started twice is shared. */
    private val listJobs = java.util.concurrent.ConcurrentHashMap<String, Job>()

    /** Servers whose running list load began before a change it may have missed. */
    private val listQueued: MutableSet<String> =
        java.util.concurrent.ConcurrentHashMap
            .newKeySet()

    /** Servers whose lists have come from the server since launch. */
    private val listedServers: MutableSet<String> =
        java.util.concurrent.ConcurrentHashMap
            .newKeySet()

    private fun environments() =
        environmentsState
            ?.state
            ?.value
            ?.environments
            .orEmpty()

    /** Refresh every saved server's chats and projects; the jobs can be awaited. */
    fun loadAllServers(): List<Job> {
        val envs = environments()
        connections?.sync(envs)
        return envs.mapNotNull { loadServer(it.id) }
    }

    /**
     * Load the lists Home has no current answer for. A server whose event stream
     * is up keeps its lists current by itself, so opening Home costs it nothing.
     */
    fun loadMissingServers() {
        val envs = environments()
        connections?.sync(envs)
        for (env in envs) {
            val online = projectState.state.value.serverHealth[env.id] == ServerHealth.Online
            if (!online || env.id !in listedServers) loadServer(env.id)
        }
    }

    /** The lists on screen are saved copies or missed a change; events alone will not repair them. */
    fun needsLists(serverId: String): Boolean = serverId !in listedServers

    /** Show the lists saved last time until the servers answer. */
    fun showSavedLists() {
        val copies = savedCopies ?: return
        for (env in environments()) {
            scope.launch {
                val api = router.apiForServer(env.id) ?: return@launch
                val saved = copies.readLists(env.id)
                val (savedSessions, savedProjects) =
                    withContext(Dispatchers.Default) {
                        val list = saved.sessions?.let { raw -> runCatching { api.decodeSessionList(raw).map(::settledRow) }.getOrNull() }
                        val projects = saved.projects?.let { raw -> runCatching { api.decodeProjects(raw) }.getOrNull() }
                        list to projects
                    }
                if (environments().none { it.id == env.id }) return@launch
                projectState.seedServer(env.id, savedSessions, savedProjects)
                sessions.setStatusesSeed(savedSessions.orEmpty().associate { it.id to SessionStatus.fromValue(it.status) })
            }
        }
    }

    /** A saved row says how the chat was left, never that it is running now. */
    private fun settledRow(item: SessionListItem): SessionListItem = if (item.status != "working" && item.row_status != "running") item else item.copy(status = "idle", row_status = "quiet")

    /**
     * Refresh one server's chats and projects. A load already running is shared;
     * [changed] says something happened since it began, so one more follows it.
     */
    fun loadServer(
        serverId: String,
        changed: Boolean = false,
    ): Job? {
        if (changed) listedServers.remove(serverId)
        val registry = connections ?: return null
        val env = environments().firstOrNull { it.id == serverId } ?: return null
        listJobs[serverId]?.takeIf { it.isActive }?.let {
            if (changed) listQueued.add(serverId)
            return it
        }
        val connection = registry.upsert(env)
        val job =
            scope.launch {
                projectState.setServerLoading(serverId, true)
                try {
                    awaitTokens?.invoke()
                    val (serverSessions, serverProjects) =
                        withContext(Dispatchers.IO) {
                            // One round trip; an older server answers both in parallel
                            // so the list paints when the slower of the two answers.
                            val batched =
                                connection.api.getSessionsAndProjects(
                                    onRawSessions = { savedCopies?.saveSessionList(serverId, it) },
                                    onRawProjects = { savedCopies?.saveProjects(serverId, it) },
                                )
                            if (batched != null) {
                                eventBusCursors?.note(serverId, batched.first.seq)
                                return@withContext batched.first.sessions to batched.second
                            }
                            coroutineScope {
                                val sessionsDeferred =
                                    async { connection.api.getSessionsWithCursor(onRaw = { savedCopies?.saveSessionList(serverId, it) }) }
                                val projectsDeferred = async { connection.api.getProjects(onRaw = { savedCopies?.saveProjects(serverId, it) }) }
                                val withCursor = sessionsDeferred.await()
                                eventBusCursors?.note(serverId, withCursor.seq)
                                withCursor.sessions to projectsDeferred.await()
                            }
                        }
                    // Removed while the request was out: keep nothing of it, on screen or on disk.
                    if (environments().none { it.id == serverId }) {
                        savedCopies?.forgetServer(serverId)
                        return@launch
                    }
                    registry.report(serverId, null)
                    listedServers.add(serverId)
                    projectState.setServerSessions(serverId, serverSessions)
                    projectState.setServerProjects(serverId, serverProjects)
                    projectState.setServerError(serverId, null)
                    projectState.setServerHealth(serverId, ServerHealth.Online)
                    sessions.setStatuses(serverSessions.associate { h -> h.id to SessionStatus.fromValue(h.status) })
                } catch (e: Exception) {
                    if (e is kotlinx.coroutines.CancellationException) throw e
                    registry.report(serverId, e)
                    // A list failure is a list error, not proof the server is
                    // down. The stream plus its grace window decide reachability.
                    projectState.setServerError(serverId, e.message ?: "Failed to load chats")
                } finally {
                    projectState.setServerLoading(serverId, false)
                }
            }
        listJobs[serverId] = job
        job.invokeOnCompletion {
            if (listQueued.remove(serverId)) scope.launch { loadServer(serverId, changed = true) }
        }
        return job
    }

    fun envIdForSession(sessionId: String): String? = router.serverIdFor(sessionId)

    /**
     * A chat reopened before its server's list has arrived has no owner yet.
     * Asking "the first server" would fetch a chat that lives elsewhere and
     * leave the screen empty, so wait for the owner instead. False means no
     * saved server lists this chat, and the caller must not fetch it at all.
     */
    private suspend fun awaitOwner(sessionId: String): Boolean {
        if (com.console.mobile.core.chat
                .isNewChatId(sessionId)
        ) {
            return true
        }
        if (router.serverIdFor(sessionId) != null) return true
        return router.awaitServerId(sessionId) != null
    }

    /** The bus stream connected; the server is reachable. */
    fun markServerOnline(serverId: String) {
        projectState.setServerHealth(serverId, ServerHealth.Online)
    }

    /** The stream dropped and is retrying; not yet a confirmed outage. */
    fun markServerReconnecting(serverId: String) {
        projectState.setServerHealth(serverId, ServerHealth.Reconnecting)
    }

    /** The stream stayed down for the whole grace window. */
    fun markServerOffline(serverId: String) {
        projectState.setServerHealth(serverId, ServerHealth.Offline)
    }

    fun markServerUnauthorized(serverId: String) {
        projectState.setServerHealth(serverId, ServerHealth.Unauthorized)
    }

    /** A chat's header from whichever server's list has it. */
    private fun headerOf(id: String): SessionListItem? = findSessionHeader(id, projectState.state.value.sessionsByServer)

    suspend fun searchSessions(query: String) {
        val trimmed = query.trim()
        if (trimmed.isEmpty()) return
        val registry = connections ?: return
        for (env in environmentsState
            ?.state
            ?.value
            ?.environments
            .orEmpty()) {
            val connection = registry.upsert(env)
            try {
                val list = withContext(Dispatchers.IO) { connection.api.getSessions(query = trimmed) }
                withContext(Dispatchers.Main.immediate) {
                    projectState.mergeSessions(env.id, list)
                    list.forEach { h ->
                        sessions.setStatus(
                            h.id,
                            com.console.mobile.data.model.SessionStatus
                                .fromValue(h.status),
                        )
                    }
                }
            } catch (_: Exception) {
            }
        }
    }

    /** The deleted chats of the server the settings pages show. */
    fun loadDeletedSessions(serverId: String?) {
        val api = serverId?.let { settingsServers.api(it) }
        if (api == null) {
            projectState.setDeleted(emptyList())
            return
        }
        scope.launch {
            projectState.patchDeletedLoading(true)
            try {
                val list = withContext(Dispatchers.IO) { api.getSessions(onlyDeleted = true) }
                projectState.setDeleted(list)
                // The trash is one server's now; a failure from a different
                // server's chat list must not read as a trash-load failure.
                projectState.setServerError(serverId, null)
            } catch (e: Exception) {
                projectState.patchDeletedLoading(false)
                projectState.setServerError(serverId, e.message ?: "Failed to load deleted chats.")
            }
        }
    }

    /** Open a new chat locally; nothing reaches the server until [commitNewChat]. */
    fun startNewChat(
        serverId: String?,
        projectId: String?,
        cwd: String?,
    ): String {
        val id =
            com.console.mobile.core.chat
                .newChatId()
        // The picks the last new chat left are this one's starting point; only
        // an explicit project from the caller (Home's per-project button)
        // overrides them. A stored server that is no longer saved falls back
        // to the derived starting server.
        val stored = newChatPicks.current
        val picks =
            when {
                projectId != null -> {
                    (stored ?: NewChatPicks(approvalMode = ApprovalMode.PlanMode.value)).copy(
                        serverId = serverId,
                        projectId = projectId,
                        projectCwd = cwd,
                        projectCleared = false,
                    )
                }

                stored != null -> {
                    stored.copy(serverId = stored.serverId?.takeIf { it in router.savedServerIds() } ?: serverId)
                }

                else -> {
                    NewChatPicks(
                        serverId = serverId,
                        projectId = projectId,
                        projectCwd = cwd,
                        approvalMode = ApprovalMode.PlanMode.value,
                    )
                }
            }
        newChatPicks.set(picks)
        sessions.setView(id, picks.toSessionView())
        chatRepo.rearmFloatingDraft()
        chatRepo.loadDraft(id)
        return id
    }

    /**
     * Change the server a new chat will be created on. The old server's project
     * does not exist on the new one, so the new server's first project replaces
     * it; the branch choice and the model survive the switch (re-validated at
     * commit time and against the provider catalog respectively). A draft push
     * is scheduled so the synced floating draft follows the new server.
     */
    fun setNewChatServer(
        id: String,
        serverId: String,
    ) {
        if (!com.console.mobile.core.chat
                .isNewChatId(id)
        ) {
            return
        }
        val first =
            projectState.state.value
                .projectsOf(serverId)
                .firstOrNull()
        val moved = sessions.getView(id).serverId != serverId
        sessions.setView(id, sessions.getView(id).onServer(serverId, first))
        if (moved) chatRepo.failUnsentUploads(id)
        newChatPicks.saveFromView(sessions.getView(id))
        chatRepo.scheduleDraftPush(id)
    }

    /**
     * A commit consumed the new chat. Its project and server seed the next new
     * chat, minus the launch-specific state: the pending worktree is spent and
     * its base and error do not carry. Leaving a new chat without sending does
     * not come through here — those picks stay exactly as they are.
     */
    fun discardNewChat(id: String) {
        if (!com.console.mobile.core.chat
                .isNewChatId(id)
        ) {
            return
        }
        newChatPicks.set(
            sessions
                .getView(id)
                .copy(
                    worktreePending = false,
                    worktreeBase = null,
                    worktreeBranch = null,
                    launchError = null,
                ).toNewChatPicks(),
        )
        sessions.removeView(id)
    }

    /** The result of committing a new chat to the server. */
    data class CommitResult(
        val sessionId: String,
        val serverLaunched: Boolean,
        /** The prompt the draft carried, for the plain path's explicit send. */
        val prompt: String = "",
    )

    /**
     * Create the real session from a new chat's picks, move its composer over,
     * and return the new id.
     *
     * The first prompt goes to the server together with the chat, so nothing is
     * left to send from here. Staged files are the exception: they upload to
     * the session, which must exist first.
     *
     * A pending box or worktree takes its instant-launch endpoint: the session
     * header returns immediately and the server provisions the folder and runs
     * the draft's prompt in the background, so nothing is sent client-side
     * afterwards — [watchLaunch] attaches to the run when it starts.
     */
    suspend fun commitNewChat(draftId: String): CommitResult {
        val view = sessions.getView(draftId)
        // The server this chat was created on is fixed from here on: it is the
        // draft's own pick, never whichever server happens to be first.
        val serverId = view.serverId ?: router.serverForNewChat() ?: error("No server is saved")
        val api = router.apiForServer(serverId) ?: error("That server is no longer saved.")
        // Generic staged files upload to the REAL session, which does not
        // exist until creation below — so an instant launch (which runs the
        // prompt server-side at creation) cannot carry them yet. Force the
        // plain path when files are staged: create first, upload, then send
        // via the normal run. The box/worktree fields still ride on createSession.
        val hasPendingFiles = chats.get(draftId).pendingFiles.isNotEmpty()
        val draftNow = chats.get(draftId)
        val prompt = draftNow.input.trim()
        val provisions = view.boxPending || view.worktreePending
        val firstPrompt = if (provisions) null else chatRepo.firstPrompt(serverId, view, prompt, draftNow.attachments)
        if ((provisions || firstPrompt != null) && prompt.isNotEmpty() && !hasPendingFiles) {
            // The serializer base64-encodes raw bytes at the request boundary.
            val launchPrompt =
                com.console.mobile.data.model.RunPromptDto(
                    prompt = prompt,
                    modelId = view.sessionModelId,
                    provider = view.sessionProvider,
                    approvalMode = view.approvalMode,
                    thinkingLevel = view.thinkingLevel,
                    attachments = draftNow.attachments,
                    contextFiles = chatRepo.mentionPathsFor(prompt),
                )
            var runStream: kotlinx.coroutines.channels.ReceiveChannel<com.console.mobile.data.stream.StreamOutcome>? = null
            val created =
                if (firstPrompt != null) {
                    chatRepo
                        .launchPromptStreamed(
                            serverId,
                            java.util.UUID
                                .randomUUID()
                                .toString(),
                            api,
                            CreateSessionDto(
                                clearProject = view.projectCleared,
                                cwd = view.sessionCwd,
                                projectId = view.projectId,
                                modelId = view.sessionModelId,
                                provider = view.sessionProvider,
                                approvalMode = view.approvalMode,
                                thinkingLevel = view.thinkingLevel,
                            ),
                            firstPrompt,
                        )?.let { (header, stream) ->
                            runStream = stream
                            header
                        }
                } else {
                    withContext(Dispatchers.IO) {
                        if (view.boxPending) {
                            api.launchBoxSession(
                                com.console.mobile.data.model.LaunchBoxDto(
                                    cwd = view.sessionCwd,
                                    projectId = view.projectId,
                                    title = null,
                                    modelId = view.sessionModelId,
                                    provider = view.sessionProvider,
                                    approvalMode = view.approvalMode,
                                    thinkingLevel = view.thinkingLevel,
                                    prompt = launchPrompt,
                                ),
                            )
                        } else {
                            api.launchWorktreeSession(
                                com.console.mobile.data.model.LaunchWorktreeDto(
                                    cwd = view.sessionCwd,
                                    projectId = view.projectId,
                                    title = null,
                                    modelId = view.sessionModelId,
                                    provider = view.sessionProvider,
                                    approvalMode = view.approvalMode,
                                    thinkingLevel = view.thinkingLevel,
                                    worktree =
                                        com.console.mobile.data.model
                                            .CreateWorktreeDto(baseBranch = view.worktreeBase),
                                    prompt = launchPrompt,
                                ),
                            )
                        }
                    }
                }
            // Null: a server without the one-request endpoint. The two-step path below handles it.
            if (created != null) {
                withContext(Dispatchers.Main.immediate) {
                    noteLastChatProject(view.projectId, serverId)
                    projectState.prependSession(serverId, created.toList().copy(title_pending = true))
                    applyHeader(created.id, created)
                    if (created.thinking_level.isNullOrBlank() && view.thinkingLevel != null) {
                        sessions.setView(created.id, sessions.getView(created.id).copy(thinkingLevel = view.thinkingLevel))
                    }
                    // The prompt lives on the server now; show it optimistically
                    // above the provisioning banner, and start the new chat's
                    // composer clean.
                    val contextFiles =
                        chatRepo.mentionPathsFor(prompt)
                    val optimisticUserMessage =
                        com.console.mobile.data.model.UserMessage(
                            id =
                                com.console.mobile.core.chat
                                    .newMessageId(),
                            createdAt = System.currentTimeMillis(),
                            content = firstPrompt?.prompt ?: prompt,
                            attachments =
                                draftNow.attachments.map {
                                    com.console.mobile.data.model.ImagePart(
                                        data =
                                            com.console.mobile.data.model
                                                .encodeBase64(it.bytes),
                                        mimeType = it.mimeType,
                                    )
                                },
                            contextFiles = contextFiles,
                            approvalMode = view.approvalMode.takeIf { it.isNotBlank() },
                        )
                    chats.update(created.id) { state ->
                        state.copy(
                            turns =
                                state.turns +
                                    com.console.mobile.core.chat.TranscriptTurn(
                                        id =
                                            com.console.mobile.core.chat
                                                .newMessageId(),
                                        createdAt = optimisticUserMessage.createdAt,
                                        userMessage = optimisticUserMessage,
                                    ),
                            input = "",
                            attachments = emptyList(),
                            draftUpdatedAt = null,
                        )
                    }
                    chatRepo.noteSentAs(draftId, created.id)
                    discardNewChat(draftId)
                    chats.remove(draftId)
                    // The prompt runs server-side, so no local startRun will clear
                    // the cached draft. Drop it here or the image comes back in
                    // the next new chat's composer.
                    chatRepo.clearFloatingDraft(consumedDraftId = draftId)
                }
                val stream = runStream
                when {
                    provisions -> watchLaunch(created.id)
                    stream != null -> chatRepo.followLaunch(created.id, stream)
                    else -> chatRepo.attachServerRun(created.id)
                }
                return CommitResult(created.id, serverLaunched = true, prompt = prompt)
            }
        }
        val created =
            withContext(Dispatchers.IO) {
                api.createSession(
                    CreateSessionDto(
                        clearProject = view.projectCleared,
                        cwd = view.sessionCwd,
                        projectId = view.projectId,
                        modelId = view.sessionModelId,
                        provider = view.sessionProvider,
                        title = null,
                        approvalMode = view.approvalMode,
                        thinkingLevel = view.thinkingLevel,
                        box = view.boxPending && !view.worktreePending,
                        worktree =
                            if (view.worktreePending && !view.boxPending) {
                                com.console.mobile.data.model.CreateWorktreeDto(
                                    baseBranch = view.worktreeBase,
                                )
                            } else {
                                null
                            },
                    ),
                )
            }
        withContext(Dispatchers.Main.immediate) {
            // The prompt is about to be sent, so the row reads "Generating title…" like desktop.
            noteLastChatProject(view.projectId, serverId)
            projectState.prependSession(serverId, created.toList().copy(title_pending = true))
            applyHeader(created.id, created)
            if (created.thinking_level.isNullOrBlank() && view.thinkingLevel != null) {
                sessions.setView(created.id, sessions.getView(created.id).copy(thinkingLevel = view.thinkingLevel))
            }
            val draft = chats.get(draftId)
            // The prompt travels to the send call explicitly (CommitResult.prompt)
            // instead of sitting in the created chat's composer for it to clear:
            // the composer is clean from the first frame, uploads still fold
            // their @path mentions into the send, and a failed run POST hands
            // the prompt back through the usual restore path.
            chats.update(created.id) {
                it.copy(
                    input = "",
                    attachments = draftNow.attachments,
                    pendingFiles = draft.pendingFiles,
                    draftUpdatedAt = null,
                )
            }
            chatRepo.noteSentAs(draftId, created.id)
            discardNewChat(draftId)
            chats.remove(draftId)
            chatRepo.clearFloatingDraft(consumedDraftId = draftId)
        }
        if (view.boxPending) watchLaunch(created.id)
        return CommitResult(created.id, serverLaunched = false, prompt = draftNow.input.trim())
    }

    /**
     * Follow a pending box or worktree launch until it leaves provisioning.
     * The server reports each header change on the event bus.
     * Ready → [loadDetail] refreshes the header (the launch re-pointed the
     * cwd) and the chat screen attaches to the auto-started run through its
     * existing working-status watcher. Failed → the error lands on the header
     * (`launch_state`/`launch_error`) and the chat's banner offers Retry and
     * Discard.
     */
    fun watchLaunch(sessionId: String) {
        scope.launch {
            val deadline = System.currentTimeMillis() + LAUNCH_TIMEOUT_MS
            val key = ServerSignals.session(sessionId)
            var seen = ServerSignals.count(key)
            while (System.currentTimeMillis() < deadline) {
                ServerSignals.awaitChange(key, seen, LAUNCH_RECHECK_MS)
                seen = ServerSignals.count(key)
                val detail =
                    try {
                        withContext(Dispatchers.IO) { router.apiFor(sessionId).getSession(sessionId, 1, null) }
                    } catch (_: Exception) {
                        continue
                    }
                // An attached folder means provisioning is done even if the
                // server's in-memory launch flag was never cleared (crash
                // between attach and clear, or a restart).
                if ((detail.header.box != null || detail.header.worktree != null) && detail.header.launch_state != "failed") {
                    loadDetail(sessionId)
                    return@launch
                }
                when (detail.header.launch_state) {
                    null -> {
                        loadDetail(sessionId)
                        return@launch
                    }

                    "failed" -> {
                        applyHeader(sessionId, detail.header)
                        return@launch
                    }
                }
            }
        }
    }

    /** Remember a launched chat's project so the next new chat starts there. */
    private fun noteLastChatProject(
        projectId: String?,
        serverId: String,
    ) {
        if (projectId.isNullOrBlank()) {
            // A "No project" chat is the last pick too; keeping the older
            // project would bring it back on a cold start.
            preferencesStore.lastChatProjectId = null
            return
        }
        preferencesStore.lastChatProjectId = projectId
        appState.setSelectedProjectId(projectId)
        AppContainer.lastChatServerId = serverId
    }

    /** Retry a failed worktree launch from the server's stored payload; re-arms the watcher. */
    fun retryWorktreeLaunch(sessionId: String) = retryLaunch(sessionId, box = false)

    /** Retry a failed box launch from the server's stored payload; re-arms the watcher. */
    fun retryBoxLaunch(sessionId: String) = retryLaunch(sessionId, box = true)

    private fun retryLaunch(
        sessionId: String,
        box: Boolean,
    ) {
        scope.launch {
            try {
                withContext(Dispatchers.IO) {
                    if (box) {
                        router.apiFor(sessionId).retryBoxLaunch(sessionId)
                    } else {
                        router.apiFor(sessionId).retryWorktreeLaunch(sessionId)
                    }
                }
                watchLaunch(sessionId)
            } catch (e: Exception) {
                // Keep the failed header; the banner stays and can retry again.
                val kind = if (box) "Box" else "Worktree"
                android.util.Log.w("SessionRepository", "retry${kind}Launch($sessionId) failed", e)
            }
        }
    }

    private fun updateNewChat(
        id: String,
        dto: UpdateSessionDto,
    ): SessionListItem {
        val view = sessions.getView(id)
        val next =
            when {
                // No folder means no worktree to cut from, and the server refuses one.
                dto.clearProject -> {
                    view.copy(
                        sessionCwd = null,
                        projectId = null,
                        projectCleared = true,
                        worktreePending = false,
                        worktreeBase = null,
                        worktreeBranch = null,
                    )
                }

                // A project pick carries the id, not just the folder: a
                // worktree chat's cwd moves outside the project path, so the
                // id is what survives the move.
                dto.cwd != null || dto.projectId != null -> {
                    view.copy(
                        sessionCwd = dto.cwd ?: view.sessionCwd,
                        projectId = dto.projectId,
                        projectCleared = false,
                    )
                }

                else -> {
                    view
                }
            }.let {
                it.copy(
                    sessionModelId = dto.modelId ?: it.sessionModelId,
                    sessionProvider = dto.provider ?: it.sessionProvider,
                    approvalMode = dto.approvalMode ?: it.approvalMode,
                    thinkingLevel = dto.thinkingLevel ?: it.thinkingLevel,
                )
            }
        sessions.setView(id, next)
        newChatPicks.saveFromView(next)
        chatRepo.scheduleDraftPush(id)
        return com.console.mobile.core.chat.createEphemeralDraftHeader(
            id,
            com.console.mobile.core.chat
                .createChatSessionState(),
            next.projectId,
            next.sessionCwd,
        )
    }

    fun requestNewChatWorktree(id: String) {
        val next =
            sessions.getView(id).copy(
                worktreePending = true,
                worktreeBranch = "New worktree",
                boxPending = false,
            )
        sessions.setView(id, next)
        chatRepo.scheduleDraftPush(id)
    }

    /** Own box and worktree are exclusive: turning one on drops the other's picks. */
    fun setNewChatBox(
        id: String,
        enabled: Boolean,
    ) {
        val view = sessions.getView(id)
        val next =
            if (enabled) {
                view.copy(
                    boxPending = true,
                    worktreePending = false,
                    worktreeBase = null,
                    worktreeBranch = null,
                )
            } else {
                view.copy(boxPending = false)
            }
        sessions.setView(id, next)
        newChatPicks.saveFromView(next)
        chatRepo.scheduleDraftPush(id)
    }

    fun setNewChatWorktreeBase(
        id: String,
        base: String?,
    ) {
        val next = sessions.getView(id).copy(worktreeBase = base)
        sessions.setView(id, next)
        newChatPicks.saveFromView(next)
        chatRepo.scheduleDraftPush(id)
    }

    /** Back to working in the project folder: drops the pending worktree and its base. */
    fun clearNewChatWorktree(id: String) {
        val next = sessions.getView(id).copy(worktreePending = false, worktreeBase = null, worktreeBranch = null)
        sessions.setView(id, next)
        newChatPicks.saveFromView(next)
        chatRepo.scheduleDraftPush(id)
    }

    fun updateLocalApprovalMode(
        sessionId: String,
        mode: String,
    ) {
        sessions.updateApprovalMode(sessionId, mode)
        if (com.console.mobile.core.chat
                .isNewChatId(sessionId)
        ) {
            newChatPicks.saveFromView(sessions.getView(sessionId))
            chatRepo.scheduleDraftPush(sessionId)
        }
    }

    suspend fun updateSession(
        id: String,
        dto: UpdateSessionDto,
    ): SessionListItem =
        withContext(Dispatchers.IO) {
            if (com.console.mobile.core.chat
                    .isNewChatId(id)
            ) {
                return@withContext updateNewChat(id, dto)
            }
            val updated = router.apiFor(id).updateSession(id, dto)
            withContext(Dispatchers.Main.immediate) {
                projectState.patchSession(id, updated.toList())
            }
            updated.toList()
        }

    /**
     * Settle (or un-settle) a chat. The server refuses settling while a run is
     * active or a prompt is queued; the exception carries its message and the
     * local mark is only applied after the call succeeds.
     */
    suspend fun snoozeSession(
        id: String,
        untilMs: Long,
    ) = withContext(Dispatchers.IO) {
        router.apiFor(id).snoozeSession(id, untilMs)
        withContext(Dispatchers.Main.immediate) {
            headerOf(id)?.let { h -> projectState.patchSession(id, h.copy(snoozed_until = untilMs, settled_at = null, pinned_at = null)) }
        }
        LocalNotificationPresenter.clear(AppContainer.appContext, id)
    }

    suspend fun unsnoozeSession(id: String) =
        withContext(Dispatchers.IO) {
            router.apiFor(id).unsnoozeSession(id)
            withContext(Dispatchers.Main.immediate) {
                headerOf(id)?.let { h -> projectState.patchSession(id, h.copy(snoozed_until = null)) }
            }
        }

    suspend fun settleSession(
        id: String,
        settled: Boolean,
    ) = withContext(Dispatchers.IO) {
        if (settled) router.apiFor(id).settleSession(id) else router.apiFor(id).unsettleSession(id)
        withContext(Dispatchers.Main.immediate) {
            headerOf(id)?.let { header ->
                val patch =
                    if (settled) {
                        // Pinned and settled are mutually exclusive: settling unpins.
                        header.copy(settled_at = System.currentTimeMillis(), pinned_at = null, snoozed_until = null)
                    } else {
                        header.copy(settled_at = null)
                    }
                projectState.patchSession(id, patch)
            }
        }
    }

    /**
     * Tell the server this chat was shown, which clears its unread dot (and a
     * seen needs-attention) on every device. The local header is cleared first
     * so the dot does not linger until the next refresh, and the call is
     * skipped for a chat already read. Best-effort: a failure only means the
     * dot clears on the next refresh.
     */
    suspend fun markSessionRead(
        id: String,
        force: Boolean = false,
    ) {
        val header = headerOf(id) ?: return
        // `force` is for a run that just finished on screen: the local header is
        // stale (it has not been refreshed since the run ended), so it still
        // reads as already-read while the server has just marked it unread.
        // Reading is seeing, so the banner goes even for a chat the local
        // header already reads as read (the server may disagree).
        LocalNotificationPresenter.clear(AppContainer.appContext, id)
        if (!force && !header.unread && header.status != "needs_attention") return
        // A needs-attention chat with no run behind it settles to done on read.
        val settled = if (header.status == "needs_attention") "done" else header.status
        projectState.patchSession(id, header.copy(unread = false, status = settled))
        try {
            val fresh =
                withContext(Dispatchers.IO) {
                    val api = router.apiFor(id)
                    api.markSessionRead(id) ?: if (force) api.getSessionHeader(id) else null
                }
            if (fresh != null) applyHeader(id, fresh)
        } catch (e: Exception) {
            android.util.Log.d("ProjectRepository", "markSessionRead($id) failed", e)
        }
    }

    /**
     * Make a read chat unread again. The dot appears at once; a refusal from
     * the server (a running or settled chat) rolls it back and rethrows so the
     * caller can show the reason.
     */
    suspend fun markSessionUnread(id: String) {
        val header = headerOf(id) ?: return
        if (header.unread) return
        projectState.patchSession(id, header.copy(unread = true))
        try {
            withContext(Dispatchers.IO) { router.apiFor(id).markSessionUnread(id) }
        } catch (e: Exception) {
            headerOf(id)?.let {
                projectState.patchSession(id, it.copy(unread = false))
            }
            throw e
        }
    }

    suspend fun deleteSession(id: String) =
        withContext(Dispatchers.IO) {
            try {
                router.apiFor(id).deleteSession(id)
            } catch (e: com.console.mobile.data.api.ApiException) {
                // Already gone server-side (deleted from the desktop): the local row
                // and its draft are all that's left, and those still need clearing.
                if (e.code != "404") throw e
            }
            withContext(Dispatchers.Main.immediate) { forgetSession(id) }
        }

    /** The server deleted a chat (another device, or the settled-chat sweep). Main thread only. */
    fun onSessionDeletedRemotely(id: String) {
        if (!takeOverDeleted(id)) dropDeleted(id)
    }

    fun dropDeleted(id: String) {
        projectState.removeDeleted(id)
        if (headerOf(id) != null) forgetSession(id)
    }

    private fun forgetSession(id: String) {
        projectState.removeSession(id)
        sessions.clearStatus(id)
        onSessionGone(id)
        if (appState.state.value.selectedSessionId == id) {
            appState.setSelectedSessionId(null)
            if (appState.state.value.activeTab == com.console.mobile.data.store.MobileTab.Chat) {
                appState.setActiveTab(com.console.mobile.data.store.MobileTab.Home)
            }
        }
    }

    suspend fun restoreSession(
        id: String,
        serverId: String,
    ) = withContext(Dispatchers.IO) {
        settingsServers.requireApi(serverId).restoreSession(id)
        withContext(Dispatchers.Main.immediate) {
            val restored =
                projectState.state.value.deletedSessions
                    .firstOrNull { it.id == id }
            projectState.removeDeleted(id)
            if (restored != null) projectState.prependSession(serverId, restored)
        }
    }

    suspend fun permanentlyDeleteSession(
        id: String,
        serverId: String,
    ) = withContext(Dispatchers.IO) {
        settingsServers.requireApi(serverId).permanentlyDeleteSession(id)
        withContext(Dispatchers.Main.immediate) {
            projectState.removeDeleted(id)
            onSessionGone(id)
        }
    }

    private val _emptyingTrash = MutableStateFlow(false)

    /** A restore or delete of the whole trash is running on the server. */
    val emptyingTrash: StateFlow<Boolean> = _emptyingTrash.asStateFlow()

    /** Restore every listed chat. The server does the work; rows leave the list as it reports them. */
    fun restoreAllSessions(
        serverId: String,
        onFailure: (String) -> Unit,
    ) = applyToTrash(serverId, onFailure) { api, ids -> api.restoreSessions(ids) }

    /** Permanently delete every listed chat, like [restoreAllSessions]. */
    fun permanentlyDeleteAllSessions(
        serverId: String,
        onFailure: (String) -> Unit,
    ) = applyToTrash(serverId, onFailure) { api, ids ->
        api.permanentlyDeleteSessions(ids)
        ids.forEach(onSessionGone)
    }

    private fun applyToTrash(
        serverId: String,
        onFailure: (String) -> Unit,
        work: suspend (com.console.mobile.data.api.ConsoleApi, List<String>) -> Unit,
    ) {
        val ids =
            projectState.state.value.deletedSessions
                .map { it.id }
        if (ids.isEmpty() || _emptyingTrash.value) return
        _emptyingTrash.value = true
        scope.launch {
            try {
                work(settingsServers.requireApi(serverId), ids)
            } catch (e: Exception) {
                onFailure(e.message ?: "Check the connection and try again.")
            } finally {
                _emptyingTrash.value = false
                loadDeletedSessions(serverId)
                loadServer(serverId)
            }
        }
    }

    /** Fork a session through messageId; the new idle session is prepended like a fresh chat. */
    suspend fun forkSession(
        id: String,
        messageId: String,
    ): SessionHeader =
        withContext(Dispatchers.IO) {
            val forked = router.apiFor(id).forkSession(id, messageId)
            withContext(Dispatchers.Main.immediate) {
                router.serverIdFor(id)?.let { projectState.prependSession(it, forked.toList()) }
                sessions.setStatus(
                    forked.id,
                    com.console.mobile.data.model.SessionStatus
                        .fromValue(forked.status),
                )
            }
            forked
        }

    /**
     * Sessions whose older-page fetch is in flight. Held in memory rather than
     * in [ChatSessionState] so a fast scroll can't enqueue a second request
     * before the `loadingOlder` flag round-trips through the state flow.
     */
    private val olderInFlight = mutableSetOf<String>()

    /** One open-chat reload at a time; a burst of bus events adds one more. */
    private val busRefreshInFlight = mutableSetOf<String>()
    private val busRefreshQueued = mutableSetOf<String>()

    /**
     * Newest page for a session, plus the header. Suspends until the fetch
     * lands and returns the status the server reported, so a caller that has
     * to decide something from the status (attach to a live run) can read the
     * value this call produced instead of a stale one from the session list.
     * Fails soft: a failed fetch returns null and leaves existing state alone.
     */
    suspend fun loadDetail(
        sessionId: String,
        limit: Int = FIRST_PAGE,
    ): SessionHeader? {
        if (!awaitOwner(sessionId)) return null
        return try {
            val detail: SessionDetailResponse = withContext(Dispatchers.IO) { router.apiFor(sessionId).getSession(sessionId, limit, null) }
            applyDetail(sessionId, detail)
            chatRepo.loadQueuedPrompt(sessionId)
            detail.header
        } catch (e: Exception) {
            if (e is kotlinx.coroutines.CancellationException) throw e
            android.util.Log.w("SessionRepository", "loadDetail($sessionId) failed; chat keeps empty state", e)
            null
        }
    }

    /**
     * Refetch the end of a chat that is already loaded: only the last turns can
     * have changed, and the older ones stay as they are. Falls back to a whole
     * page when the two do not line up.
     */
    suspend fun loadRecent(sessionId: String): SessionHeader? {
        val loaded = chats.get(sessionId).turns.mapTo(HashSet()) { it.id }
        if (loaded.isEmpty()) return loadDetail(sessionId)
        if (!awaitOwner(sessionId)) return null
        return try {
            val detail = withContext(Dispatchers.IO) { router.apiFor(sessionId).getSession(sessionId, RECENT_TURNS, null) }
            if (detail.hasMore && detail.turns.none { it.id in loaded }) return loadDetail(sessionId)
            applyDetail(sessionId, detail)
            // A queued prompt may have started or been dropped while nothing was streaming.
            if (chats.get(sessionId).queuedPrompts.isNotEmpty()) chatRepo.loadQueuedPrompt(sessionId)
            detail.header
        } catch (e: Exception) {
            if (e is kotlinx.coroutines.CancellationException) throw e
            android.util.Log.w("SessionRepository", "loadRecent($sessionId) failed", e)
            null
        }
    }

    /**
     * Show the copy of a chat saved when it was last opened, until the server
     * answers. Returns whether anything was shown. Side panels, questions and
     * queued prompts are left out: they only mean something when current.
     */
    suspend fun showSavedChat(sessionId: String): Boolean {
        val copies = savedCopies ?: return false
        val serverId = router.serverIdFor(sessionId) ?: return false
        if (chats.get(sessionId).turns.isNotEmpty()) return false
        val api = router.apiForServer(serverId) ?: return false
        val saved = copies.readChat(serverId, sessionId) ?: return false
        val b =
            withContext(Dispatchers.Default) {
                runCatching { api.decodeSessionBootstrap(saved.contentType, saved.bytes) }.getOrNull()
            } ?: return false
        val shown = chatRepo.showSavedTurns(sessionId, b.detail.turns, b.detail.hasMore, b.detail.nextCursor)
        if (!shown) return false
        if (sessions.views.value[sessionId] == null) sessions.setView(sessionId, viewOf(b.detail.header))
        if (sessions.sessionChanges.value[sessionId] == null) {
            sessions.setSessionChanges(sessionId, b.changes)
            sessions.setChangeSummary(sessionId, b.fileChangeSummary ?: fallbackSummary(b.changes))
        }
        return true
    }

    /**
     * Opening a chat in one request: the newest page plus the draft, tasks,
     * follow-ups, queue, background shells and file changes. Returns null when
     * it could not be done, so the caller falls back to [loadDetail] and the
     * individual loaders. A server that predates the endpoint answers 404; any
     * other failure also falls back rather than leaving the chat empty.
     */
    suspend fun loadBootstrap(sessionId: String): SessionHeader? {
        if (!awaitOwner(sessionId)) return null
        return try {
            chatRepo.restoreLocalDraft(sessionId)
            val serverId = router.serverIdFor(sessionId)
            val b =
                withContext(Dispatchers.IO) {
                    router.apiFor(sessionId).getSessionBootstrap(
                        sessionId,
                        saved = serverId?.let { savedCopies?.readChat(it, sessionId) },
                        onRaw = { type, bytes ->
                            // Not for a server removed (or signed out of) while this was on its way.
                            if (serverId != null && environments().any { it.id == serverId }) {
                                savedCopies?.saveChat(serverId, sessionId, type, bytes)
                            }
                        },
                    )
                }
            applyDetail(sessionId, b.detail)
            chatRepo.applyBootstrap(sessionId, b)
            sessions.setSessionChanges(sessionId, b.changes)
            sessions.setChangeSummary(sessionId, b.fileChangeSummary ?: fallbackSummary(b.changes))
            if (b.changesPartial) partialChanges.add(sessionId) else partialChanges.remove(sessionId)
            // Older pages that stayed loaded need their changes too.
            if (chats.get(sessionId).turns.size > b.detail.turns.size) completeChanges(sessionId)
            b.detail.header
        } catch (e: Exception) {
            if (e is kotlinx.coroutines.CancellationException) throw e
            android.util.Log.w("SessionRepository", "loadBootstrap($sessionId) failed; falling back", e)
            com.console.mobile.core.net.SyncLog
                .note("chat $sessionId: open failed: $e")
            null
        }
    }

    private fun applyDetail(
        sessionId: String,
        detail: SessionDetailResponse,
    ) {
        applyHeader(sessionId, detail.header)
        val keptOlder = chatRepo.loadTurns(sessionId, detail.turns)
        if (!keptOlder) chatRepo.setPagination(sessionId, detail.hasMore, detail.nextCursor)
    }

    /**
     * Fetch the next older page and prepend it. Mirrors the desktop's
     * `load_older_messages_for_pane`: no-op unless the session reports more
     * messages and nothing is already in flight, and a failure leaves the
     * cursor untouched so the user can retry by scrolling again.
     *
     * Returns whether the request was actually dispatched, so an auto-trigger
     * caller can hold off instead of spinning on a failing backend.
     */
    fun loadOlder(
        sessionId: String,
        limit: Int = OLDER_PAGE,
    ): Boolean {
        val before = chats.get(sessionId).nextCursor ?: return false
        if (!chats.get(sessionId).hasMoreMessages) return false
        if (!olderInFlight.add(sessionId)) return false
        chatRepo.setLoadingOlder(sessionId, true)
        scope.launch {
            try {
                val detail = withContext(Dispatchers.IO) { router.apiFor(sessionId).getSession(sessionId, limit, before) }
                chatRepo.prependTurns(sessionId, detail.turns)
                chatRepo.setPagination(sessionId, detail.hasMore, detail.nextCursor)
                completeChanges(sessionId)
            } catch (e: Exception) {
                android.util.Log.w("SessionRepository", "loadOlder($sessionId, before=$before) failed", e)
            } finally {
                olderInFlight.remove(sessionId)
                chatRepo.setLoadingOlder(sessionId, false)
            }
        }
        return true
    }

    /**
     * A chat's full prompt list as last fetched, with the newest loaded user
     * message it was fetched for. The list is refetched only when that message
     * changes (a new prompt), never just because the popup was reopened.
     */
    data class PromptList(
        val prompts: List<SessionPrompt>,
        val forLatestUserId: String?,
    )

    private val _promptLists = MutableStateFlow<Map<String, PromptList>>(emptyMap())
    val promptLists: StateFlow<Map<String, PromptList>> = _promptLists.asStateFlow()

    /** Fetch the prompt list unless the cached one already covers [latestUserId]. Returns false if the fetch failed. */
    suspend fun ensurePrompts(
        sessionId: String,
        latestUserId: String?,
    ): Boolean {
        if (_promptLists.value[sessionId]?.forLatestUserId == latestUserId) return true
        return try {
            val prompts = withContext(Dispatchers.IO) { router.apiFor(sessionId).getSessionPrompts(sessionId) }
            _promptLists.update { it + (sessionId to PromptList(prompts, latestUserId)) }
            true
        } catch (e: kotlinx.coroutines.CancellationException) {
            throw e
        } catch (e: Exception) {
            android.util.Log.w("SessionRepository", "ensurePrompts($sessionId) failed", e)
            false
        }
    }

    /**
     * Page older history in until at least [count] user messages are loaded.
     * Loaded history is always the newest contiguous slice, so the prompt that
     * is Nth from the newest is loaded exactly when N+1 user messages are.
     * Returns false when the start of history is reached or a fetch fails first.
     */
    suspend fun loadUntilUserMessages(
        sessionId: String,
        count: Int,
    ): Boolean {
        while (true) {
            val state = chats.get(sessionId)
            if (state.turns.count { it.userMessage != null } >= count) return true
            val before = state.nextCursor
            if (!state.hasMoreMessages || before == null) return false
            // A scroll-triggered page may be in flight; wait for it, then re-check.
            if (!olderInFlight.add(sessionId)) {
                delay(50)
                continue
            }
            chatRepo.setLoadingOlder(sessionId, true)
            try {
                val detail = withContext(Dispatchers.IO) { router.apiFor(sessionId).getSession(sessionId, OLDER_PAGE, before) }
                chatRepo.prependTurns(sessionId, detail.turns)
                chatRepo.setPagination(sessionId, detail.hasMore, detail.nextCursor)
                completeChanges(sessionId)
            } catch (e: Exception) {
                android.util.Log.w("SessionRepository", "loadUntilUserMessages($sessionId, $count) failed", e)
                return false
            } finally {
                olderInFlight.remove(sessionId)
                chatRepo.setLoadingOlder(sessionId, false)
            }
        }
    }

    /** Older servers have no bootstrap summary; the rows still carry the counts. */
    private fun fallbackSummary(changes: List<SessionFileChange>): FileChangeSummary {
        val totals = changeSummary(changes)
        return FileChangeSummary(
            files = totals.files,
            additions = totals.additions,
            deletions = totals.deletions,
        )
    }

    /** One file-change refetch at a time per chat; a burst adds one more. */
    private val fileChangesInFlight = mutableSetOf<String>()
    private val fileChangesQueued = mutableSetOf<String>()

    /** Chats whose loaded file changes cover only the newest page. */
    private val partialChanges = mutableSetOf<String>()

    private fun completeChanges(sessionId: String) {
        if (partialChanges.remove(sessionId)) loadSessionChanges(sessionId)
    }

    /** Load a session's file changes into state. Empty when none. */
    fun loadSessionChanges(sessionId: String) {
        if (!fileChangesInFlight.add(sessionId)) {
            fileChangesQueued.add(sessionId)
            return
        }
        scope.launch {
            try {
                val changes = withContext(Dispatchers.IO) { router.apiFor(sessionId).getChanges(sessionId) }
                sessions.setSessionChanges(sessionId, changes)
                sessions.setChangeSummary(sessionId, fallbackSummary(changes))
            } catch (_: Exception) {
            } finally {
                fileChangesInFlight.remove(sessionId)
                if (fileChangesQueued.remove(sessionId)) loadSessionChanges(sessionId)
            }
        }
    }

    /**
     * Refresh what a run that just ended on screen leaves behind: its file
     * changes, background work and pull requests in one round trip, with the
     * read mark sent alongside. An older server gets the individual calls.
     */
    suspend fun refreshAfterRun(sessionId: String) {
        coroutineScope {
            launch { markSessionRead(sessionId, force = true) }
            val serverId = router.serverIdFor(sessionId)
            val after =
                try {
                    withContext(Dispatchers.IO) { router.apiFor(sessionId).getRunAftermath(sessionId) }
                } catch (e: Exception) {
                    if (e is kotlinx.coroutines.CancellationException) throw e
                    null
                }
            val changes = after?.changes
            if (changes != null) {
                sessions.setSessionChanges(sessionId, changes)
                sessions.setChangeSummary(sessionId, fallbackSummary(changes))
            } else {
                loadSessionChanges(sessionId)
            }
            val work = after?.backgroundWork
            if (work != null) chatRepo.applyBackgroundWork(sessionId, work) else chatRepo.loadBackgroundWork(sessionId)
            if (serverId != null) {
                val prs = after?.pullRequests
                if (prs != null) {
                    AppContainer.pullRequestRepository.setSessionPullRequests(serverId, sessionId, prs)
                } else {
                    launch { AppContainer.pullRequestRepository.sessionPullRequests(serverId, sessionId) }
                }
            }
        }
    }

    /** Toggle a change's reviewed flag with an optimistic update + revert. */
    fun toggleChangeReviewed(
        sessionId: String,
        path: String,
        turnIndex: Int,
        reviewed: Boolean,
    ) {
        scope.launch {
            sessions.patchReviewed(sessionId, path, turnIndex, reviewed)
            try {
                withContext(Dispatchers.IO) { router.apiFor(sessionId).markChangeReviewed(sessionId, path, turnIndex, reviewed) }
            } catch (_: Exception) {
                sessions.patchReviewed(sessionId, path, turnIndex, !reviewed)
            }
        }
    }

    suspend fun loadChangeDiff(
        sessionId: String,
        path: String,
        turnIndex: Int,
    ): console.v1.SessionFileChangeDiff? =
        withContext(Dispatchers.IO) {
            try {
                router.apiFor(sessionId).getChangeDiff(sessionId, path, turnIndex)
            } catch (_: Exception) {
                null
            }
        }

    /** Turn a message-less session into a worktree session; the header carries the new cwd/branch. */
    suspend fun attachWorktree(sessionId: String): SessionHeader {
        val header = withContext(Dispatchers.IO) { router.apiFor(sessionId).attachWorktree(sessionId, null, null) }
        applyHeader(sessionId, header)
        return header
    }

    /**
     * Adopt a header delivered by the event bus. The list row follows at once,
     * and a chat already on screen that just started working attaches to its
     * run stream instead of waiting for a reopen.
     */
    fun applyRemoteSessionHeader(
        header: SessionHeader,
        serverId: String? = null,
    ) {
        // A chat made elsewhere is only known from its event until the list reloads.
        if (serverId != null && header.deleted_at == null && headerOf(header.id) == null) {
            projectState.prependSession(serverId, header.toList())
            com.console.mobile.core.net.SyncLog
                .note("events $serverId: new chat ${header.id} added from its event")
        }
        applyHeader(header.id, header)
        // Restored on another device, or by a restore of the whole trash.
        projectState.removeDeleted(header.id)
        // Only when the header and the chat disagree about an open question: the
        // run stream normally delivers both a question and its answer.
        if ((header.status == "needs_attention") != chatRepo.hasPendingQuestions(header.id)) {
            refreshQuestions(header.id, open = header.status == "needs_attention")
        }
        if (header.status == "working") {
            refreshOpenChat(header.id)
        } else if (chatRepo.isRunning(header.id)) {
            settleIfStale(header.id)
        }
    }

    /** Lists a chat that [serverId] has not announced here yet, so it can be opened. Main thread only. */
    suspend fun adoptChat(
        serverId: String,
        id: String,
    ) {
        val header = withContext(Dispatchers.IO) { settingsServers.requireApi(serverId).getSessionHeader(id) }
        projectState.mergeSessions(serverId, listOf(header.toList()))
        applyRemoteSessionHeader(header)
    }

    /** A missed question or resolution is only recoverable from the server's pending list. */
    private fun refreshQuestions(
        sessionId: String,
        open: Boolean,
    ) {
        if (appState.state.value.selectedSessionId != sessionId) return
        scope.launch {
            // The run stream usually brings the same news within a moment.
            delay(STREAM_END_GRACE_MS)
            if (chatRepo.hasPendingQuestions(sessionId) != open) loadBootstrap(sessionId)
        }
    }

    /**
     * The open chat may have missed events that will not be replayed: load it
     * again. With a kept cursor there is no need, the replay brings it up to date.
     */
    fun resyncOpenChat() {
        val sessionId = appState.state.value.selectedSessionId ?: return
        if (com.console.mobile.core.chat
                .isNewChatId(sessionId)
        ) {
            return
        }
        scope.launch {
            val header = loadBootstrap(sessionId) ?: loadDetail(sessionId) ?: return@launch
            if (header.status == "working") {
                if (chatRepo.isRunning(sessionId)) chatRepo.reattachRun(sessionId) else chatRepo.attachServerRun(sessionId)
            } else if (chatRepo.isRunning(sessionId)) {
                if (chatRepo.hasPendingQuestions(sessionId)) {
                    chatRepo.reattachRun(sessionId)
                } else if (chatRepo.settleStaleRun(sessionId)) {
                    loadRecent(sessionId)
                }
            }
        }
    }

    /** The open chat's run stream may have died silently; reopen it from its cursor. */
    fun reopenOpenRun() {
        appState.state.value.selectedSessionId
            ?.let { chatRepo.reattachRun(it) }
    }

    private val settling = mutableSetOf<String>()

    /**
     * The server says a run is over while this device still follows it. Its own
     * stream normally ends it a moment later; only if that does not happen is
     * the run closed here.
     */
    private fun settleIfStale(sessionId: String) {
        if (!settling.add(sessionId)) return
        scope.launch {
            try {
                delay(STREAM_END_GRACE_MS)
                if (!chatRepo.isRunning(sessionId)) return@launch
                val header = withContext(Dispatchers.IO) { router.apiFor(sessionId).getSessionHeader(sessionId) }
                // A run waiting on a question is paused, not over.
                if (header.status == "working" || chatRepo.hasPendingQuestions(sessionId)) return@launch
                if (chatRepo.settleStaleRun(sessionId)) loadRecent(sessionId)
            } catch (e: Exception) {
                if (e is kotlinx.coroutines.CancellationException) throw e
            } finally {
                settling.remove(sessionId)
            }
        }
    }

    /**
     * Reload the chat the user is looking at, then attach to its run stream if
     * it is working. Called for bus message/session events: another device's
     * prompt appears here, and live text continues over the run SSE.
     *
     * The reload deliberately does not report the chat read, so a quiet update
     * cannot clear its unread dot.
     */
    fun refreshOpenChat(sessionId: String) {
        if (appState.state.value.selectedSessionId != sessionId) return
        if (chatRepo.isRunning(sessionId)) return
        if (!busRefreshInFlight.add(sessionId)) {
            busRefreshQueued.add(sessionId)
            return
        }
        scope.launch {
            try {
                val header = loadRecent(sessionId)
                if (header?.status == "working") chatRepo.attachServerRun(sessionId)
            } finally {
                busRefreshInFlight.remove(sessionId)
                if (busRefreshQueued.remove(sessionId)) refreshOpenChat(sessionId)
            }
        }
    }

    /** Re-read one chat's header into the list and the chat's view state. */
    fun refreshHeader(sessionId: String) {
        if (com.console.mobile.core.chat
                .isNewChatId(sessionId)
        ) {
            return
        }
        scope.launch {
            try {
                applyHeader(sessionId, withContext(Dispatchers.IO) { router.apiFor(sessionId).getSessionHeader(sessionId) })
            } catch (_: Exception) {
            }
        }
    }

    private fun viewOf(header: SessionHeader) =
        SessionViewState(
            sessionModelId = header.model_id,
            sessionProvider = header.provider,
            sessionCwd = header.cwd,
            approvalMode = header.approval_mode.ifBlank { ApprovalMode.PlanMode.value },
            thinkingLevel = header.thinking_level?.takeIf { it.isNotBlank() },
            worktreeBranch = header.worktree?.branch?.takeIf { it.isNotBlank() },
            boxName = header.box?.name?.takeIf { it.isNotBlank() },
            projectId = header.project_id?.takeIf { it.isNotBlank() },
            launchError = header.launch_error?.takeIf { it.isNotBlank() },
        )

    private fun applyHeader(
        sessionId: String,
        header: SessionHeader,
    ) {
        sessions.setView(sessionId, viewOf(header))
        sessions.setStatus(
            sessionId,
            com.console.mobile.data.model.SessionStatus
                .fromValue(header.status),
        )
        projectState.patchSession(sessionId, header.toList())
    }
}
