package com.console.mobile.data.repo

import com.console.mobile.core.chat.PendingQuestion
import com.console.mobile.core.chat.RunActivityState
import com.console.mobile.core.chat.RunStatus
import com.console.mobile.core.chat.TranscriptTurn
import com.console.mobile.core.chat.abortSessionRun
import com.console.mobile.core.chat.applyChatEvent
import com.console.mobile.core.chat.finalizeSessionRun
import com.console.mobile.core.chat.isNewChatId
import com.console.mobile.core.chat.newMessageId
import com.console.mobile.core.chat.toChatSnapshot
import com.console.mobile.core.net.NetworkMonitor
import com.console.mobile.core.util.mentionPaths
import com.console.mobile.data.api.ConsoleApi
import com.console.mobile.data.api.ConsoleJson
import com.console.mobile.data.local.LocalDraft
import com.console.mobile.data.local.SavedCopies
import com.console.mobile.data.model.AgentSessionEvent
import com.console.mobile.data.model.AskQuestionRequest
import com.console.mobile.data.model.AssistantMessage
import com.console.mobile.data.model.BackgroundWork
import com.console.mobile.data.model.BackgroundWorkOutputFrame
import com.console.mobile.data.model.ImageAttachment
import com.console.mobile.data.model.RunPromptDto
import com.console.mobile.data.model.SessionStatus
import com.console.mobile.data.model.StagedFile
import com.console.mobile.data.model.TextPart
import com.console.mobile.data.model.UserMessage
import com.console.mobile.data.model.encodeBase64
import com.console.mobile.data.store.ChatStateHolder
import com.console.mobile.data.store.NewChatDraftStore
import com.console.mobile.data.store.SessionStateHolder
import com.console.mobile.data.store.saveFromView
import com.console.mobile.data.stream.ChatStreamClient
import com.console.mobile.data.stream.RunStreamController
import com.squareup.moshi.Moshi
import com.squareup.wire.WireJsonAdapterFactory
import console.v1.SubagentInfo
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.serialization.json.JsonElement
import java.io.IOException
import java.util.UUID

/** The server's stand-in session id for files whose chat does not exist yet. */
private const val UNSENT_UPLOADS = "unsent"

class ChatRepository(
    private val router: ChatServerRouter,
    private val streamClient: ChatStreamClient,
    private val chats: ChatStateHolder,
    private val sessions: SessionStateHolder,
    private val projectState: com.console.mobile.data.store.ProjectStateHolder? = null,
    private val providerRepo: ProviderRepository? = null,
    private val preferencesStore: com.console.mobile.data.local.PreferencesStore? = null,
    /** Mirrors a restored floating draft's picks into the durable new-chat store. */
    private val newChatPicks: NewChatDraftStore? = null,
    /** Keeps unsynced composer text on the phone until the server has it. */
    private val savedCopies: SavedCopies? = null,
    private val scope: CoroutineScope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate),
) {
    /** Mention paths for a prompt; a bare `#model-id` takes its provider from the loaded catalog. */
    fun mentionPathsFor(prompt: String): List<String> = mentionPaths(prompt) { providerRepo?.providerForModel(it) }

    private val controllers = mutableMapOf<String, RunStreamController>()

    /**
     * Refetch path for `streamReset`, wired by SessionRepository to loadDetail:
     * the run hub's replay buffer evicted frames our cursor can no longer
     * cover, so the transcript is refetched while the stream keeps running.
     */
    var refetchOnStreamReset: ((String) -> Unit)? = null

    // A bootstrap fetched before an answer landed can still list the question.
    private val answeredQuestionIds = mutableSetOf<String>()

    /** Prompts shown as "Sending…" until the server accepts the run POST; see startRun. */
    private val pendingRuns = mutableMapOf<String, PendingRun>()

    private class PendingRun(
        val turnId: String,
        val messageId: String,
        val prompt: String,
        var attachments: List<ImageAttachment>,
        val clientMessageId: String,
        val fromComposer: Boolean,
    )

    /** A prompt given back to the composer; sent again unchanged, it keeps its id. */
    private class UnsentPrompt(
        val prompt: String,
        val attachmentIds: List<String>,
        val clientMessageId: String,
    )

    private val unsentPrompts = mutableMapOf<String, UnsentPrompt>()

    /** Prompts taken from the composer whose queueing the server has not confirmed, oldest first. */
    private val pendingQueues = mutableMapOf<String, List<UnsentPrompt>>()

    /** Stop requests still on their way; the run must not be re-attached meanwhile. */
    private val stopJobs = mutableMapOf<String, Job>()

    /** Chats with a steer on its way, so a second tap does not send it twice. */
    private val steering = mutableSetOf<String>()

    /** Whether each server recognises a repeated prompt. Missing means not asked yet. */
    private val safeResend = mutableMapOf<String, Boolean>()

    /** Ask a server once per launch whether it recognises repeated prompts. */
    fun noteServerFeatures(serverId: String) {
        if (serverId in safeResend) return
        scope.launch { askSafeResend(serverId) }
    }

    private suspend fun askSafeResend(serverId: String): Boolean {
        safeResend[serverId]?.let { return it }
        val api = router.apiForServer(serverId) ?: return false
        return try {
            val supported = "clientMessageId" in withContext(Dispatchers.IO) { api.getServerFeatures() }
            safeResend[serverId] = supported
            supported
        } catch (e: Exception) {
            if (e is CancellationException) throw e
            false
        }
    }

    private suspend fun supportsSafeResend(sessionId: String): Boolean = serverOf(sessionId)?.let { askSafeResend(it) } ?: false

    /**
     * Run [send] again after a broken connection, but only where the server can
     * tell a repeat from a second prompt.
     */
    private suspend fun <T> sendWithRetry(
        sessionId: String,
        send: suspend (ConsoleApi) -> T,
    ): T {
        var attempt = 0
        while (true) {
            try {
                return withContext(Dispatchers.IO) { send(apiFor(sessionId)) }
            } catch (e: IOException) {
                if (attempt >= RunStreamController.MAX_SEND_RETRIES || !supportsSafeResend(sessionId)) throw e
                NetworkMonitor.waitForRetry(RunStreamController.RECONNECT_BACKOFF_MS[attempt])
                attempt += 1
            }
        }
    }

    private fun clientMessageIdFor(
        sessionId: String,
        prompt: String,
        attachments: List<ImageAttachment>,
    ): String {
        val unsent = unsentPrompts.remove(sessionId)
        val unchanged = unsent != null && unsent.prompt == prompt && unsent.attachmentIds == attachments.map { it.id }
        return if (unsent != null && unchanged) unsent.clientMessageId else UUID.randomUUID().toString()
    }

    /** Put a prompt that did not go out back in the composer, above anything typed since. */
    private fun giveBack(
        sessionId: String,
        prompt: String,
        attachments: List<ImageAttachment>,
    ) {
        chats.update(sessionId) { s ->
            s.copy(
                input = if (s.input.isBlank()) prompt else prompt + "\n\n" + s.input,
                attachments = attachments + s.attachments.filter { kept -> attachments.none { it.id == kept.id } },
                draftUpdatedAt = System.currentTimeMillis(),
            )
        }
        scheduleDraftPush(sessionId)
    }

    /** The server that owns this chat, or the one a new chat is going to. */
    private fun serverOf(sessionId: String): String? = router.serverIdFor(sessionId) ?: router.serverForNewChat()

    /** The api for the server that owns this chat; new chats go to the active server. */
    private fun apiFor(sessionId: String): ConsoleApi = router.apiFor(sessionId)

    fun snapshot(sessionId: String) = toChatSnapshot(chats.get(sessionId))

    /** Whether this device is streaming this chat's run right now. */
    fun isRunning(sessionId: String): Boolean = chats.get(sessionId).running || controllers[sessionId]?.isActive == true

    fun setInput(
        sessionId: String,
        value: String,
    ) {
        if (value.isNotEmpty() &&
            com.console.mobile.core.chat
                .isNewChatId(sessionId) && sessionId != floatingConsumedDraftId
        ) {
            floatingClearedAt = 0L
            floatingConsumedDraftId = null
        }
        chats.update(sessionId) {
            it.copy(
                input = value,
                draftUpdatedAt = if (value.trim().isNotEmpty() || it.attachments.isNotEmpty()) System.currentTimeMillis() else null,
            )
        }
        scheduleDraftPush(sessionId)
    }

    private val sentDrafts = mutableMapOf<String, String>()

    /** A new chat's draft id became a real session; late results for the draft follow it. */
    fun noteSentAs(
        draftId: String,
        sessionId: String,
    ) {
        sentDrafts[draftId] = sessionId
    }

    /** Every new chat reuses one draft id, so a forward left by the last send must not catch the next one. */
    fun forgetSentAs(draftId: String) {
        sentDrafts.remove(draftId)
    }

    /** The session a new chat's draft was sent as, or [id] itself. */
    fun sentAs(id: String): String = sentDrafts[id] ?: id

    /** Clear a one-shot focus request once the composer has acted on it. */
    fun consumeFocusRequest(sessionId: String) {
        chats.update(sessionId) { if (it.focusRequest > 0) it.copy(focusRequest = 0) else it }
    }

    /** Append a quoted reply to the draft. Reads the current input here, so callers need not capture it. */
    fun appendQuote(
        sessionId: String,
        quote: String,
    ) {
        val current = chats.get(sessionId).input
        val next =
            if (current.isBlank()) {
                quote
            } else {
                val separator = if (current.endsWith("\n")) "\n" else "\n\n"
                "$current$separator$quote"
            }
        setInput(sessionId, next)
        chats.update(sessionId) { it.copy(focusRequest = it.focusRequest + 1) }
    }

    // Text only on this slice. The server keeps one draft per chat and
    // replaces it whole, so the file comments another device staged are held
    // here from the last pull and echoed back on every push; dropping them
    // would delete them from the desktop.
    private val serverDrafts = mutableMapOf<String, console.v1.ChatDraft>()

    /** Draft key to its session id and pending push job; the id is what a background flush re-pushes. */
    private val draftPushJobs = mutableMapOf<String, Pair<String, kotlinx.coroutines.Job>>()

    /** Draft keys with an edit the server has not confirmed. */
    private val dirtyDrafts = mutableSetOf<String>()

    /** Failed pushes in a row per draft key; the wait before the next one grows with it. */
    private val draftFailures = mutableMapOf<String, Int>()

    /** Draft keys already read back from the phone; what is in memory after that is newer. */
    private val restoredDrafts = mutableSetOf<String>()

    /** Bring back text typed (or sent without an answer) before the app was last closed. */
    suspend fun restoreLocalDraft(sessionId: String) {
        val key = draftKey(sessionId)
        val copies = savedCopies ?: return
        if (!restoredDrafts.add(key)) return
        val saved = copies.readDraft(key) ?: return
        val state = chats.get(sessionId)
        if (saved.updatedAt <= (sentClearedAt[key] ?: 0L) || state.input.isNotEmpty() || state.running) return
        chats.update(sessionId) { it.copy(input = saved.text, draftUpdatedAt = saved.updatedAt) }
        saved.clientMessageId?.let { unsentPrompts[sessionId] = UnsentPrompt(saved.text, emptyList(), it) }
        dirtyDrafts.add(key)
    }

    private fun saveLocalDraft(sessionId: String) {
        val copies = savedCopies ?: return
        if (sessionId == floatingConsumedDraftId) return
        val key = draftKey(sessionId)
        val state = chats.get(sessionId)
        // Prompts still being queued exist nowhere else, so they are saved above what was typed since.
        val waiting = pendingQueues[sessionId].orEmpty()
        val text = (waiting.map { it.prompt } + state.input).filter { it.isNotBlank() }.joinToString("\n\n")
        if (waiting.isNotEmpty()) {
            val only = waiting.singleOrNull()?.takeIf { state.input.isBlank() && it.attachmentIds.isEmpty() }
            copies.saveDraft(
                key,
                LocalDraft(text, System.currentTimeMillis(), serverOf(sessionId).orEmpty(), only?.clientMessageId),
            )
        } else if (state.input.isNotBlank()) {
            val unsent = unsentPrompts[sessionId]?.takeIf { it.prompt == state.input.trim() && state.attachments.isEmpty() && it.attachmentIds.isEmpty() }
            copies.saveDraft(
                key,
                LocalDraft(
                    text = state.input,
                    updatedAt = state.draftUpdatedAt ?: System.currentTimeMillis(),
                    serverId = if (key == FLOATING_DRAFT_KEY) "" else serverOf(sessionId).orEmpty(),
                    clientMessageId = unsent?.clientMessageId,
                ),
            )
        } else if (sessionId !in pendingRuns) {
            // While a prompt is being sent, its saved copy is the only one left.
            copies.removeDraft(key)
        }
    }

    private fun draftConfirmed(key: String) {
        dirtyDrafts.remove(key)
        draftFailures.remove(key)
        // Only existing chats queue prompts, and their draft key is the session id.
        if (key in pendingQueues) saveLocalDraft(key) else savedCopies?.removeDraft(key)
    }

    /** Push an edit made before the server's own draft was known, now that it lost to ours. */
    private fun pushIfDirty(sessionId: String) {
        val key = draftKey(sessionId)
        if (key in dirtyDrafts && draftPushJobs[key]?.second?.isActive != true) scheduleDraftPush(sessionId)
    }

    /**
     * When the floating draft was last consumed by a send. Pushes stamped from
     * edits older than this are stood down: the debounced push armed by the
     * last keystrokes rebuilds its timestamp when it fires, so without this it
     * landed after the clear tombstone and the sent prompt came back in the
     * next new chat. Typing again (or opening a fresh new chat) re-arms.
     */
    private var floatingClearedAt: Long = 0L

    /**
     * When a send last emptied each draft key's composer. A synced draft
     * stamped at or before it is the sent prompt (or older): a pull or a
     * realtime draft event racing the send's empty push must not put it back.
     * Not reset when a new chat opens, so the next new chat cannot pull the
     * last prompt back before the clear reaches the server.
     */
    private val sentClearedAt = mutableMapOf<String, Long>()

    private fun markSentClear(sessionId: String) {
        val key = draftKey(sessionId)
        sentClearedAt[key] = maxOf(sentClearedAt[key] ?: 0L, System.currentTimeMillis())
    }

    /** A fresh new chat may push its (possibly picks-only) draft again. */
    fun rearmFloatingDraft() {
        floatingClearedAt = 0L
        floatingConsumedDraftId = null
    }

    private fun draftKey(sessionId: String): String =
        if (com.console.mobile.core.chat
                .isNewChatId(sessionId)
        ) {
            FLOATING_DRAFT_KEY
        } else {
            sessionId
        }

    /** Pull the chat's synced draft on open; adopt it when it is newer than ours. */
    fun loadDraft(sessionId: String) {
        val key = draftKey(sessionId)
        scope.launch {
            restoreLocalDraft(sessionId)
            try {
                val remote = withContext(Dispatchers.IO) { apiFor(sessionId).getDraft(key) }
                if (remote != null) adoptDraft(sessionId, remote)
            } catch (e: Exception) {
                if (e is CancellationException) throw e
                android.util.Log.w("ChatRepository", "Draft load failed", e)
            }
            pushIfDirty(sessionId)
        }
    }

    private fun adoptDraft(
        sessionId: String,
        remote: console.v1.ChatDraft,
    ) {
        val key = draftKey(sessionId)
        serverDrafts[key] = remote
        val local = chats.get(sessionId)
        if (remote.updated_at <= maxOf(local.draftUpdatedAt ?: 0L, sentClearedAt[key] ?: 0L)) return
        draftConfirmed(key)
        chats.update(sessionId) {
            it.copy(
                input = remote.text,
                draftUpdatedAt = if (remote.text.trim().isNotEmpty() || remote.floating != null) remote.updated_at else null,
            )
        }
        if (com.console.mobile.core.chat
                .isNewChatId(sessionId)
        ) {
            remote.floating?.let { applyFloatingChoices(sessionId, it) }
        }
    }

    private fun applyFloatingChoices(
        sessionId: String,
        choices: console.v1.FloatingDraftChoices,
    ) {
        val current = sessions.getView(sessionId)
        val boxPending = choices.box
        val worktreePending = !boxPending && choices.branch_mode == "new_worktree"

        // The draft names the server it was composed on. It must still be
        // saved; blank (an older draft) or a since-removed server falls back to
        // the derived default, with the view's own pick kept while that stays
        // valid.
        val saved = router.savedServerIds()
        val serverId =
            when {
                choices.server_id.isNotBlank() && choices.server_id in saved -> choices.server_id
                current.serverId in saved -> current.serverId
                else -> router.serverForNewChat()
            }

        // The restored project must belong to the restored server, like
        // onServer's first-project pick. A project list that has not loaded yet
        // cannot disprove the id, so the pick is kept rather than dropped.
        val projects =
            projectState
                ?.state
                ?.value
                ?.projectsOf(serverId)
                .orEmpty()
        val pick = choices.project_id.takeIf { it.isNotBlank() }
        val (projectId, cwd) =
            when {
                pick == null -> {
                    current.projectId to current.sessionCwd
                }

                projects.isEmpty() -> {
                    pick to current.sessionCwd
                }

                else -> {
                    // A pick missing from the loaded list is kept, not
                    // substituted: the list may be partial, and a project that
                    // is really gone fails at commit time, where the user
                    // sees it.
                    val found = projects.firstOrNull { it.id == pick }
                    (found?.id ?: pick) to (found?.path ?: current.sessionCwd)
                }
            }

        val provider = choices.provider.takeIf { it.isNotBlank() }
        val modelId = choices.model_id.takeIf { it.isNotBlank() }
        sessions.setView(
            sessionId,
            current.copy(
                serverId = serverId,
                projectId = projectId,
                sessionCwd = cwd,
                sessionProvider = provider ?: current.sessionProvider,
                sessionModelId = modelId ?: current.sessionModelId,
                thinkingLevel = choices.thinking_level.takeIf { it.isNotBlank() } ?: current.thinkingLevel,
                approvalMode = choices.approval_mode.takeIf { it.isNotBlank() } ?: current.approvalMode,
                worktreePending = worktreePending,
                boxPending = boxPending,
                worktreeBase = if (boxPending) null else choices.worktree_base.takeIf { it.isNotBlank() },
                worktreeBranch =
                    if (boxPending) {
                        null
                    } else if (worktreePending) {
                        "New worktree"
                    } else {
                        choices.branch_name.takeIf { it.isNotBlank() }
                    },
            ),
        )
        // The restored picks become the next new chat's starting point here too.
        newChatPicks?.saveFromView(sessions.getView(sessionId))
        // The catalog may not have loaded when the draft lands; re-check the
        // restored model once it has and drop model, provider and thinking
        // level if the catalog lacks the model. A newer pick by the user wins.
        if (providerRepo != null && modelId != null) {
            scope.launch {
                val (_, known) = providerRepo.awaitValidatedModel(serverId, provider, modelId)
                if (known != null) return@launch
                val cur = sessions.getView(sessionId)
                if (cur.sessionModelId != modelId) return@launch
                val dropped = cur.copy(sessionProvider = null, sessionModelId = null, thinkingLevel = null)
                sessions.setView(sessionId, dropped)
                newChatPicks?.saveFromView(dropped)
            }
        }
    }

    private fun buildFloatingChoices(sessionId: String): console.v1.FloatingDraftChoices {
        val view = sessions.getView(sessionId)
        val (branchMode, branchName) =
            when {
                view.boxPending -> "project" to ""
                view.worktreePending -> "new_worktree" to ""
                !view.worktreeBranch.isNullOrBlank() -> "from_branch" to view.worktreeBranch
                else -> "project" to ""
            }
        return console.v1.FloatingDraftChoices(
            project_id = view.projectId.orEmpty(),
            branch_mode = branchMode,
            branch_name = branchName,
            worktree_base = view.worktreeBase.orEmpty(),
            provider = view.sessionProvider.orEmpty(),
            model_id = view.sessionModelId.orEmpty(),
            thinking_level = view.thinkingLevel.orEmpty(),
            approval_mode = view.approvalMode,
            server_id = view.serverId.orEmpty(),
            box = view.boxPending,
        )
    }

    /**
     * Fold a bootstrap response's side panels into chat state with the same
     * rules the individual loaders use: the server is authoritative for
     * suggestions, background work and the queue, and a draft only
     * wins when it is newer than the local one. Messages and changes are
     * applied by [SessionRepository].
     */
    fun applyBootstrap(
        sessionId: String,
        b: com.console.mobile.data.model.SessionBootstrapResponse,
    ) {
        setSuggestions(sessionId, if (chats.get(sessionId).running) emptyList() else b.suggestions)
        val bootstrapQuestions =
            b.pendingQuestions
                .filter { it.request_id.isNotBlank() && it.question.isNotBlank() }
                .filter { it.request_id !in answeredQuestionIds }
                .map { PendingQuestion(it.toUi()) }
        chats.update(sessionId) {
            it.copy(
                backgroundWork = if (it.backgroundWork == b.backgroundWork) it.backgroundWork else b.backgroundWork,
                queuedPrompt = b.queuedPrompts.firstOrNull(),
                // The server's list is authoritative: a missed questionResolved must not leave a stale prompt.
                pendingQuestions = bootstrapQuestions,
            )
        }
        if (bootstrapQuestions.isNotEmpty()) {
            sessions.setStatus(sessionId, SessionStatus.NeedsAttention)
        }
        dropDeliveredPrompt(sessionId)
        b.draft?.let { adoptDraft(sessionId, it) }
        pushIfDirty(sessionId)
    }

    /**
     * A prompt restored from the phone may have reached the server just before
     * the app closed. If the chat ends with it, it must not wait in the composer
     * as if it still had to be sent.
     */
    private fun dropDeliveredPrompt(sessionId: String) {
        val unsent = unsentPrompts[sessionId] ?: return
        val state = chats.get(sessionId)
        val last = state.turns.lastOrNull { it.userMessage != null }?.userMessage ?: return
        val sentAt = last.createdAt ?: return
        val typedAt = state.draftUpdatedAt ?: return
        if (state.input.trim() != unsent.prompt || sentAt < typedAt - CLOCK_SLACK_MS) return
        if (last.content !=
            com.console.mobile.core.util
                .sentPromptText(unsent.prompt)
        ) {
            return
        }
        unsentPrompts.remove(sessionId)
        chats.update(sessionId) { it.copy(input = "", draftUpdatedAt = null) }
        markSentClear(sessionId)
        scheduleDraftPush(sessionId)
    }

    fun scheduleDraftPush(sessionId: String) {
        val key = draftKey(sessionId)
        dirtyDrafts.add(key)
        draftPushJobs.remove(key)?.second?.cancel()
        draftPushJobs[key] = sessionId to
            scope.launch {
                kotlinx.coroutines.delay(DRAFT_PUSH_DEBOUNCE_MS)
                saveLocalDraft(sessionId)
                val failures = draftFailures[key] ?: 0
                if (failures > 0) NetworkMonitor.waitForRetry((1_000L shl minOf(failures - 1, 6)).coerceAtMost(MAX_DRAFT_RETRY_MS))
                pushDraft(sessionId)
            }
    }

    /** Push immediately, e.g. when leaving the chat; also used after a send clears the composer. */
    fun flushDraft(sessionId: String) {
        val key = draftKey(sessionId)
        // Uploads edit the text without scheduling a push, so compare it too.
        if (key !in dirtyDrafts && chats.get(sessionId).input == serverDrafts[key]?.text.orEmpty()) return
        draftPushJobs.remove(key)?.second?.cancel()
        dirtyDrafts.add(key)
        saveLocalDraft(sessionId)
        scope.launch { pushDraft(sessionId) }
    }

    /**
     * Push every draft with a pending debounce now. Called when the app goes to
     * background: the process may be killed before the timer fires, and the
     * latest typing would be lost.
     */
    fun flushPendingDrafts() {
        val pending = draftPushJobs.values.toList()
        draftPushJobs.clear()
        for ((sessionId, job) in pending) {
            job.cancel()
            // The list keeps finished jobs; only an unconfirmed edit needs sending.
            if (draftKey(sessionId) !in dirtyDrafts) continue
            saveLocalDraft(sessionId)
            scope.launch { pushDraft(sessionId) }
        }
    }

    fun clearFloatingDraft(
        consumedDraftId: String? = null,
        consumedText: String? = null,
    ) {
        draftPushJobs.remove(FLOATING_DRAFT_KEY)?.second?.cancel()
        draftConfirmed(FLOATING_DRAFT_KEY)
        // The sent prompt's picks stay: only the text is dropped, so the next
        // new chat still opens on the same server/project/model. The choices
        // are captured from the consumed draft's view before commit discards
        // it; without them the tombstone would also wipe the picks from the
        // other device's next new chat.
        val choices =
            consumedDraftId
                ?.takeIf {
                    com.console.mobile.core.chat
                        .isNewChatId(it)
                }?.let { buildFloatingChoices(it) }
        // Stand down pushes armed by edits made up to this send; the matching
        // text is remembered so the dispose flush of the consumed draft (same
        // text, empty state) cannot re-push it either.
        val now = System.currentTimeMillis()
        sentClearedAt[FLOATING_DRAFT_KEY] = maxOf(sentClearedAt[FLOATING_DRAFT_KEY] ?: 0L, now)
        floatingClearedAt = maxOf(floatingClearedAt, now)
        floatingConsumedDraftId = consumedDraftId
        val draft =
            console.v1.ChatDraft(
                session_id = FLOATING_DRAFT_KEY,
                text = "",
                updated_at = now,
                floating = choices,
            )
        // The draft follows the server the composer was opened on, which
        // can change before a send. A tombstone on one server would leave
        // the old text on the other, so every saved server gets one. One
        // failed put used to leave the sent prompt there forever, where
        // the next new chat pulled it straight back.
        for (api in router.allApis()) {
            scope.launch {
                var attempt = 0
                while (true) {
                    try {
                        val result = withContext(Dispatchers.IO) { api.putDraft(draft) }
                        result.draft?.let { serverDrafts[FLOATING_DRAFT_KEY] = it }
                        break
                    } catch (e: Exception) {
                        if (e is CancellationException) throw e
                        attempt++
                        if (attempt >= 6) {
                            android.util.Log.w("ChatRepository", "Clearing the sent floating draft failed", e)
                            break
                        }
                        NetworkMonitor.waitForRetry(500L shl attempt)
                    }
                }
            }
        }
    }

    /** The new-chat draft a send consumed; its late flushes must not re-push. */
    private var floatingConsumedDraftId: String? = null

    private suspend fun pushDraft(sessionId: String) {
        // The dispose flush for a draft a send already consumed must not push
        // again: its state is gone (or the sent text itself), and either way
        // the write lands beside the clear tombstone.
        if (sessionId == floatingConsumedDraftId) return
        val key = draftKey(sessionId)
        val isFloating =
            com.console.mobile.core.chat
                .isNewChatId(sessionId)
        val state = chats.get(sessionId)
        val text = state.input
        // The empty composer is a prompt still being sent; its saved copy must stay until the server has it.
        if (text.isBlank() && (sessionId in pendingRuns || sessionId in pendingQueues)) return
        val held = serverDrafts[key]
        val draft =
            console.v1.ChatDraft(
                session_id = key,
                text = text,
                mentions = if (held?.text == text) held.mentions else emptyList(),
                comments = held?.comments ?: emptyList(),
                // Always stamp the push time: a picks-only edit (model, project…) leaves
                // draftUpdatedAt at the last keystroke, and the server would reject
                // the equal/older stamp and keep the previous choices.
                updated_at = System.currentTimeMillis(),
                floating = if (isFloating) buildFloatingChoices(sessionId) else null,
            )
        try {
            val result = withContext(Dispatchers.IO) { apiFor(sessionId).putDraft(draft) }
            val stored = result.draft
            if (stored != null) serverDrafts[key] = stored
            // Typed on meanwhile: that edit has its own push waiting.
            if (chats.get(sessionId).input == text) draftConfirmed(key) else draftFailures.remove(key)
            if (result.applied) {
                chats.update(sessionId) { it.copy(draftUpdatedAt = draft.updated_at) }
            }
            if (!result.applied &&
                stored != null &&
                stored.updated_at > (sentClearedAt[key] ?: 0L) &&
                chats.get(sessionId).input == text
            ) {
                chats.update(sessionId) {
                    it.copy(
                        input = stored.text,
                        draftUpdatedAt = if (stored.text.trim().isNotEmpty() || stored.floating != null) stored.updated_at else null,
                    )
                }
                if (isFloating) {
                    stored.floating?.let { applyFloatingChoices(sessionId, it) }
                }
            }
        } catch (e: Exception) {
            if (e is CancellationException) throw e
            android.util.Log.w("ChatRepository", "Draft push failed", e)
            val failures = (draftFailures[key] ?: 0) + 1
            draftFailures[key] = failures
            // A server that keeps answering "no" will not change its mind; the next edit or open tries again.
            if (e is IOException || failures < MAX_REFUSED_DRAFT_PUSHES) scheduleDraftPush(sessionId)
        }
    }

    fun addAttachments(
        sessionId: String,
        attachments: List<ImageAttachment>,
    ) {
        if (attachments.isEmpty()) return
        chats.update(sessionId) { current ->
            current.copy(
                attachments = current.attachments + attachments,
                draftUpdatedAt = System.currentTimeMillis(),
            )
        }
    }

    /**
     * Upload freshly added images now so send only has to name them. A new
     * chat has no session to upload into yet, and a failed upload leaves the
     * image inline — both fall back to sending the bytes with the prompt.
     */
    fun uploadImages(
        sessionId: String,
        images: List<ImageAttachment>,
    ) {
        if (images.isEmpty() || isNewChatId(sessionId)) return
        chats.update(sessionId) { current ->
            current.copy(attachments = current.attachments.map { if (images.any { i -> i.id == it.id }) it.withUpload(uploading = true) else it })
        }
        scope.launch {
            val api = apiFor(sessionId)
            for (image in images) {
                val path = uploadImage(api, sessionId, image)
                var kept = false
                chats.update(sessionId) { current ->
                    kept = current.attachments.any { it.id == image.id }
                    current.copy(
                        attachments = current.attachments.map { if (it.id == image.id) it.withUpload(path = path, uploading = false) else it },
                    )
                }
                // Removed or sent while the upload was in flight: nothing references it.
                if (!kept && path != null) deleteUploads(sessionId, listOf(path))
            }
        }
    }

    /** The image's server path, or null when it could not be uploaded. */
    private suspend fun uploadImage(
        api: ConsoleApi,
        sessionId: String,
        image: ImageAttachment,
    ): String? {
        repeat(IMAGE_UPLOAD_TRIES) { attempt ->
            try {
                return withContext(Dispatchers.IO) { api.uploadFile(sessionId, "image", image.bytes, image.mimeType).path }
            } catch (_: IOException) {
                // Not after the last try: the caller is waiting to send the image inline.
                if (attempt < IMAGE_UPLOAD_TRIES - 1) NetworkMonitor.waitForRetry(RunStreamController.RECONNECT_BACKOFF_MS[attempt])
            } catch (e: Exception) {
                if (e is CancellationException) throw e
                return null
            }
        }
        return null
    }

    private fun deleteUploads(
        sessionId: String,
        paths: List<String>,
    ) {
        if (paths.isEmpty()) return
        scope.launch {
            val api = apiFor(sessionId)
            for (path in paths) {
                try {
                    withContext(Dispatchers.IO) { api.deleteUpload(sessionId, path) }
                } catch (_: Exception) {
                    // The server's sweeper reclaims what a failed delete leaves behind.
                }
            }
        }
    }

    /**
     * Upload a large pasted block and swap its [placeholder] mention in the
     * draft for the server path. Fails soft like desktop: the raw text goes
     * back into the draft and the error is surfaced.
     */
    fun uploadLargePaste(
        sessionId: String,
        placeholder: String,
        text: String,
        onMentioned: (String) -> Unit = {},
    ) {
        val token = "@$placeholder "
        chats.update(sessionId) { current ->
            current.copy(
                uploadingMentions = current.uploadingMentions + placeholder,
                draftUpdatedAt = System.currentTimeMillis(),
            )
        }
        scope.launch {
            val api = apiFor(sessionId)
            try {
                val path = withContext(Dispatchers.IO) { api.createPaste(sessionId, text).path }
                chats.update(sessionId) { current ->
                    current.copy(
                        input = current.input.replaceFirst(token, "@$path "),
                        uploadingMentions = current.uploadingMentions - placeholder,
                        draftUpdatedAt = System.currentTimeMillis(),
                    )
                }
                onMentioned(path)
            } catch (e: Exception) {
                chats.update(sessionId) { current ->
                    current.copy(
                        input = current.input.replaceFirst(token, text),
                        uploadingMentions = current.uploadingMentions - placeholder,
                        draftUpdatedAt = System.currentTimeMillis(),
                    )
                }
                markError(sessionId, "Paste upload failed: ${e.message ?: "upload failed"}")
            }
        }
    }

    fun addPendingFiles(
        sessionId: String,
        files: List<StagedFile>,
    ) {
        if (files.isEmpty()) return
        chats.update(sessionId) { current ->
            current.copy(
                pendingFiles = current.pendingFiles + files,
                draftUpdatedAt = System.currentTimeMillis(),
            )
        }
    }

    /**
     * Upload generic files now — not at send time — and fold each server path
     * into the composer text as a `@path` mention, so the chip shows before
     * send the way desktop's does and the bytes don't sit in memory until the
     * user hits send. [onMentioned] fires per path so the composer can mark
     * the mention confirmed (atomic backspace). Failed files are dropped and
     * surfaced as an error bubble; the rest keep going.
     */
    fun uploadAndMentionFiles(
        sessionId: String,
        files: List<StagedFile>,
        onMentioned: (String) -> Unit = {},
    ) {
        if (files.isEmpty()) return
        // A new chat has no session yet, so its files go to the server's holding area.
        val uploadTo = if (isNewChatId(sessionId)) UNSENT_UPLOADS else sessionId
        scope.launch {
            // Chip in place (desktop parity): each picked file lands a
            // `@placeholder` mention in the composer immediately — a spinner
            // chip until its upload returns. Whitespace becomes `_` so the
            // mention stays one parser token.
            val placeholders = files.map { file -> file.fileName.replace(Regex("\\s"), "_") }
            chats.update(sessionId) { current ->
                val sb = StringBuilder(current.input)
                if (sb.isNotEmpty() && !sb.endsWith(" ") && !sb.endsWith("\n")) sb.append(" ")
                for (p in placeholders) sb.append('@').append(p).append(' ')
                current.copy(
                    input = sb.toString(),
                    pendingFiles =
                        current.pendingFiles.map { staged ->
                            if (files.any { it.id == staged.id }) {
                                StagedFile(staged.id, staged.fileName, staged.bytes, staged.mimeType, uploading = true)
                            } else {
                                staged
                            }
                        },
                    uploadingMentions = current.uploadingMentions + placeholders,
                    draftUpdatedAt = System.currentTimeMillis(),
                )
            }
            val api = apiFor(sessionId)
            for ((index, file) in files.withIndex()) {
                val placeholder = placeholders[index]
                try {
                    val path =
                        withContext(Dispatchers.IO) {
                            api
                                .uploadFile(uploadTo, file.fileName, file.bytes, file.mimeType) { sent ->
                                    val percent = (sent * 100 / file.bytes.size.coerceAtLeast(1)).coerceIn(0, 100)
                                    chats.update(sessionId) { current ->
                                        current.copy(uploadPercent = current.uploadPercent + (placeholder to percent))
                                    }
                                }.path
                        }
                    chats.update(sessionId) { current ->
                        val token = "@$placeholder "
                        val input =
                            if (token in current.input) {
                                current.input.replaceFirst(token, "@$path ")
                            } else {
                                current.input
                            }
                        current.copy(
                            input = input,
                            uploadingMentions = current.uploadingMentions - placeholder,
                            uploadPercent = current.uploadPercent - placeholder,
                            draftUpdatedAt = System.currentTimeMillis(),
                        )
                    }
                    onMentioned(path)
                } catch (e: Exception) {
                    chats.update(sessionId) { current ->
                        current.copy(
                            uploadingMentions = current.uploadingMentions - placeholder,
                            failedMentions = current.failedMentions + placeholder,
                            uploadPercent = current.uploadPercent - placeholder,
                            draftUpdatedAt = System.currentTimeMillis(),
                        )
                    }
                    markError(sessionId, "File upload failed: ${file.fileName}: ${e.message ?: "upload failed"}")
                }
            }
            chats.update(sessionId) { current ->
                current.copy(
                    pendingFiles =
                        current.pendingFiles.filter { staged ->
                            files.none { it.id == staged.id }
                        },
                    draftUpdatedAt = System.currentTimeMillis(),
                )
            }
        }
    }

    /** Files uploaded for a new chat stay on the server they were sent to. */
    fun failUnsentUploads(sessionId: String) {
        val stranded = mentionPathsFor(chats.get(sessionId).input).filter { "/uploads/$UNSENT_UPLOADS/" in it.replace('\\', '/') }
        if (stranded.isEmpty()) return
        chats.update(sessionId) { it.copy(failedMentions = it.failedMentions + stranded) }
        markError(sessionId, "Attach the file again for this server.")
    }

    fun removePendingFile(
        sessionId: String,
        index: Int,
    ) {
        chats.update(sessionId) { current ->
            val next = current.pendingFiles.filterIndexed { i, _ -> i != index }
            current.copy(
                pendingFiles = next,
                draftUpdatedAt = if (current.input.trim().isNotEmpty() || current.attachments.isNotEmpty() || next.isNotEmpty()) System.currentTimeMillis() else null,
            )
        }
    }

    /**
     * Upload each staged generic file to [sessionId] and return their server
     * paths plus any failure. Runs on IO; a failed file yields no path — the
     * caller surfaces the failures and still sends the rest of the prompt.
     */
    suspend fun resolvePendingFiles(
        sessionId: String,
        files: List<StagedFile>,
    ): Pair<List<String>, List<String>> =
        withContext(Dispatchers.IO) {
            val api = apiFor(sessionId)
            val paths = mutableListOf<String>()
            val errors = mutableListOf<String>()
            for (file in files) {
                try {
                    paths += api.uploadFile(sessionId, file.fileName, file.bytes, file.mimeType).path
                } catch (e: Exception) {
                    errors += "${file.fileName}: ${e.message ?: "upload failed"}"
                }
            }
            paths to errors
        }

    fun removeAttachment(
        sessionId: String,
        index: Int,
    ) {
        val removedPath =
            chats
                .get(sessionId)
                .attachments
                .getOrNull(index)
                ?.uploadedPath
        if (removedPath != null) deleteUploads(sessionId, listOf(removedPath))
        chats.update(sessionId) { current ->
            val next = current.attachments.filterIndexed { i, _ -> i != index }
            current.copy(
                attachments = next,
                draftUpdatedAt = if (current.input.trim().isNotEmpty() || next.isNotEmpty()) System.currentTimeMillis() else null,
            )
        }
    }

    fun clearAttachments(sessionId: String) {
        chats.update(sessionId) { current ->
            current.copy(
                attachments = emptyList(),
                draftUpdatedAt = if (current.input.trim().isNotEmpty()) System.currentTimeMillis() else null,
            )
        }
    }

    fun clearSubagents(sessionId: String) {
        chats.update(sessionId) { it.copy(subagents = emptyList()) }
    }

    fun setSuggestions(
        sessionId: String,
        items: List<String>,
    ) {
        chats.update(sessionId) { if (it.suggestions == items) it else it.copy(suggestions = items) }
    }

    /**
     * Fetch the chat's stored follow-ups: on open, and after the notification
     * stream reconnects, when a push may have been missed. The server is
     * authoritative, so an empty reply clears stale chips. A chat that started
     * running meanwhile keeps none.
     */
    fun loadSuggestions(sessionId: String) {
        scope.launch {
            try {
                val items = withContext(Dispatchers.IO) { apiFor(sessionId).getSuggestions(sessionId) }
                setSuggestions(sessionId, if (chats.get(sessionId).running) emptyList() else items)
            } catch (e: Exception) {
                if (e is CancellationException) throw e
                android.util.Log.w("ChatRepository", "Suggestions load failed", e)
            }
        }
    }

    /** A chip tap: a normal turn (or a queued one mid-run) that leaves the typed draft and attachments in the composer. */
    fun sendSuggestion(
        sessionId: String,
        text: String,
    ) {
        val prompt = text.trim()
        if (prompt.isEmpty()) return
        // Mid-run it is staged for after the turn, like any prompt sent then.
        if (chats.get(sessionId).running) {
            setSuggestions(sessionId, emptyList())
            queuePrompt(sessionId, prompt, clearComposer = false)
            return
        }
        startRun(sessionId, prompt, attachments = emptyList(), contextFiles = emptyList(), clearComposer = false)
    }

    /** Fill the composer with a suggestion for editing, replacing its draft. */
    fun editSuggestion(
        sessionId: String,
        text: String,
    ) {
        val prompt = text.trim()
        if (prompt.isEmpty()) return
        chats.update(sessionId) { current ->
            current.copy(
                input = prompt,
                attachments = emptyList(),
                draftUpdatedAt = System.currentTimeMillis(),
                focusRequest = current.focusRequest + 1,
            )
        }
        setSuggestions(sessionId, emptyList())
    }

    /**
     * A subagent that outlives its parent run emits its end event into a
     * stream that has already closed, so the work list is the reliable
     * signal that it finished.
     */
    private fun settleFinishedSubagents(
        subagents: List<SubagentInfo>,
        work: List<BackgroundWork>,
    ): List<SubagentInfo> {
        val finished =
            work
                .filter { it.kind == "subagent" && it.status != "running" }
                .mapNotNull { w -> w.metadata["subagent_id"]?.let { it to w } }
                .toMap()
        if (subagents.none { it.status == "running" && it.subagent_id in finished }) return subagents
        return subagents.mapNotNull { s ->
            val w = finished[s.subagent_id] ?: return@mapNotNull s
            when (w.status) {
                "completed" -> {
                    null
                }

                else -> {
                    s.copy(
                        status = if (w.status == "cancelled") "aborted" else "error",
                        summary = w.summary ?: s.summary,
                        error = w.error ?: s.error,
                    )
                }
            }
        }
    }

    /** Hydrate the chat's detached shell list; the chip filters it to running shells. */

    /** Bumps the agent-browser tabs tick so an open chat refetches its tabs. */
    fun bumpAgentBrowserTabs() = chats.bumpAgentBrowserTabs()

    fun loadBackgroundWork(sessionId: String) {
        scope.launch {
            try {
                val work = withContext(Dispatchers.IO) { apiFor(sessionId).getBackgroundWork(sessionId) }
                chats.update(sessionId) {
                    val settled = settleFinishedSubagents(it.subagents, work)
                    if (it.backgroundWork == work && settled === it.subagents) {
                        it
                    } else {
                        it.copy(backgroundWork = work, subagents = settled)
                    }
                }
            } catch (e: Exception) {
                if (e is CancellationException) throw e
                android.util.Log.w("ChatRepository", "Background work load failed", e)
            }
        }
    }

    /** Stop one detached shell and fold the server's cancelled record back into state. */
    fun cancelBackgroundWork(
        sessionId: String,
        workId: String,
    ) {
        scope.launch {
            try {
                val work = withContext(Dispatchers.IO) { apiFor(sessionId).cancelBackgroundWork(sessionId, workId) }
                chats.update(sessionId) { state ->
                    state.copy(backgroundWork = state.backgroundWork.map { if (it.id == work.id) work else it })
                }
            } catch (_: Exception) {
                // A completed shell's cancel can 404; refresh so the chip drops it.
                loadBackgroundWork(sessionId)
            }
        }
    }

    /**
     * Live output for the background-shell sheet, pushed by the server as the
     * shell writes. Emits one frame per update and completes when the shell is
     * no longer running; it throws if the stream cannot be opened.
     */
    fun backgroundWorkOutputStream(
        sessionId: String,
        workId: String,
    ): Flow<BackgroundWorkOutputFrame> = streamClient.shellOutput(router.baseUrl(sessionId), sessionId, workId, router.authToken(sessionId))

    /** Load any staged next-turn prompt into state on session open. */
    fun loadQueuedPrompt(sessionId: String) {
        scope.launch {
            try {
                val queued = withContext(Dispatchers.IO) { apiFor(sessionId).getQueuedPrompt(sessionId) }
                chats.update(sessionId) { it.copy(queuedPrompt = queued) }
            } catch (e: Exception) {
                if (e is CancellationException) throw e
                android.util.Log.w("ChatRepository", "Queued prompt load failed", e)
            }
        }
    }

    /** One-off fetch so the ring has a value before the first live update. */
    fun loadContext(sessionId: String) {
        scope.launch {
            try {
                val snap = withContext(Dispatchers.IO) { apiFor(sessionId).getSessionContext(sessionId) } ?: return@launch
                chats.update(sessionId) { if (it.context == null) it.copy(context = snap) else it }
            } catch (e: Exception) {
                if (e is CancellationException) throw e
                android.util.Log.w("ChatRepository", "Context load failed", e)
            }
        }
    }

    /** Compact the history now. Runs in the repository scope so closing the sheet does not cancel it. */
    fun compact(sessionId: String) {
        if (chats.get(sessionId).compacting) return
        chats.update(sessionId) { it.copy(compacting = true, compactError = null) }
        scope.launch {
            val error =
                try {
                    withContext(Dispatchers.IO) { apiFor(sessionId).compactSession(sessionId) }
                    null
                } catch (e: Exception) {
                    e.message ?: "Could not compact."
                }
            val snap =
                if (error == null) {
                    try {
                        withContext(Dispatchers.IO) { apiFor(sessionId).getSessionContext(sessionId) }
                    } catch (_: Exception) {
                        null
                    }
                } else {
                    null
                }
            chats.update(sessionId) { it.copy(compacting = false, compactError = error, context = snap ?: it.context) }
        }
    }

    /**
     * Take the server's newest turns. Older turns already loaded stay when the
     * new page lines up with them; returns whether they did, because the paging
     * cursor then still belongs to them.
     */
    fun loadTurns(
        sessionId: String,
        turns: List<TranscriptTurn>,
    ): Boolean {
        if (turns.isEmpty()) return false
        var keptOlder = false
        chats.update(sessionId) { current ->
            val older = turnsBefore(current.turns, turns)
            keptOlder = older.isNotEmpty()
            val fresh = keepLoadedData(current.turns, turns)
            if (current.running) {
                val serverIds = turns.mapTo(HashSet()) { it.id }
                val localTail = current.turns.lastOrNull()?.takeIf { it.id !in serverIds && it.run?.status == RunStatus.Working }
                // Local turns carry random ids, so the server's copy of the same
                // turn never matches by id; compare the user message or wake label.
                val serverTail = turns.lastOrNull()
                val stillSending = localTail?.userMessage != null && localTail.userMessage.id == current.sendingMessageId
                val sameTurn =
                    localTail != null && serverTail != null && !stillSending &&
                        if (localTail.userMessage != null) {
                            serverTail.userMessage?.content == localTail.userMessage.content
                        } else {
                            serverTail.wakeLabel == localTail.wakeLabel
                        }
                val merged =
                    if (localTail != null && !sameTurn && serverTail?.run?.status != RunStatus.Working) {
                        fresh + localTail
                    } else {
                        fresh
                    }
                current.copy(turns = older + merged)
            } else {
                current.copy(
                    turns = older + fresh,
                    streamingText = "",
                    streamingThinking = "",
                    activeToolCalls = emptyList(),
                    pendingQuestions = emptyList(),
                )
            }
        }
        return keptOlder
    }

    /** The loaded turns that come before [fresh], or none when the two do not line up. */
    private fun turnsBefore(
        loaded: List<TranscriptTurn>,
        fresh: List<TranscriptTurn>,
    ): List<TranscriptTurn> {
        fresh.forEachIndexed { index, turn ->
            val at = loaded.indexOfFirst { it.id == turn.id }
            if (at >= 0) return loaded.subList(0, (at - index).coerceAtLeast(0)).toList()
        }
        return emptyList()
    }

    /** History pages leave out image bytes and large tool output; keep what this phone already has. */
    private fun keepLoadedData(
        loaded: List<TranscriptTurn>,
        fresh: List<TranscriptTurn>,
    ): List<TranscriptTurn> {
        if (loaded.isEmpty()) return fresh
        val recent = loaded.takeLast(fresh.size + 1)
        return fresh.map { turn ->
            val message = turn.userMessage
            val had =
                recent.firstOrNull { it.id == turn.id }
                    ?: recent.lastOrNull { message != null && it.userMessage?.content == message.content }
                    ?: return@map turn
            val images = had.userMessage?.attachments.orEmpty()
            val keepImages =
                message != null && images.isNotEmpty() && images.size == message.attachments.size &&
                    images.none { ChatImageLoader.refOf(it.data) != null }
            val bodies =
                had.run
                    ?.events
                    .orEmpty()
                    .mapNotNull { (it as? com.console.mobile.core.chat.ActivityEvent.ToolCallEvent)?.result }
                    .filter { it.omittedSize == 0 && it.content != null }
                    .associateBy { it.toolCallId }
            turn.copy(
                userMessage = if (keepImages) message?.copy(attachments = images) else message,
                run =
                    if (bodies.isEmpty()) {
                        turn.run
                    } else {
                        turn.run?.let { run ->
                            run.copy(
                                events =
                                    run.events.map { event ->
                                        val result = (event as? com.console.mobile.core.chat.ActivityEvent.ToolCallEvent)?.result
                                        val body = if (result != null && result.omittedSize > 0) bodies[result.toolCallId] else null
                                        if (result != null && body != null && event is com.console.mobile.core.chat.ActivityEvent.ToolCallEvent) {
                                            event.copy(result = body.copy(resultMessageId = result.resultMessageId))
                                        } else {
                                            event
                                        }
                                    },
                            )
                        }
                    },
            )
        }
    }

    /**
     * Show a saved copy of a chat while the real one loads. It is history only:
     * nothing in it runs, and a chat that already shows something is left alone.
     */
    fun showSavedTurns(
        sessionId: String,
        turns: List<TranscriptTurn>,
        hasMore: Boolean,
        nextCursor: Long?,
    ): Boolean {
        if (turns.isEmpty()) return false
        var shown = false
        chats.update(sessionId) { current ->
            shown = current.turns.isEmpty() && !current.running
            if (shown) current.copy(turns = turns.map(::settledCopy), hasMoreMessages = hasMore, nextCursor = nextCursor) else current
        }
        return shown
    }

    private fun settledCopy(turn: TranscriptTurn): TranscriptTurn {
        val run = turn.run ?: return turn
        if (run.status != RunStatus.Working) return turn
        return turn.copy(
            run =
                run.copy(
                    status = RunStatus.Completed,
                    events =
                        run.events.map { event ->
                            if (event is com.console.mobile.core.chat.ActivityEvent.ToolCallEvent && event.result == null) {
                                event.copy(
                                    result =
                                        com.console.mobile.data.model
                                            .ToolResult(toolCallId = event.call.id, toolName = event.call.name),
                                )
                            } else {
                                event
                            }
                        },
                ),
        )
    }

    fun setPagination(
        sessionId: String,
        hasMore: Boolean,
        nextCursor: Long?,
    ) {
        chats.update(sessionId) { it.copy(hasMoreMessages = hasMore, nextCursor = nextCursor) }
    }

    fun setLoadingOlder(
        sessionId: String,
        loading: Boolean,
    ) {
        chats.update(sessionId) { it.copy(loadingOlder = loading) }
    }

    fun prependTurns(
        sessionId: String,
        older: List<TranscriptTurn>,
    ) {
        if (older.isEmpty()) return
        chats.update(sessionId) { current ->
            val seen = current.turns.mapTo(HashSet()) { it.id }
            val fresh = older.filterNot { it.id in seen }
            if (fresh.isEmpty()) current else current.copy(turns = fresh + current.turns)
        }
    }

    fun fetchToolResult(
        sessionId: String,
        messageId: String,
        callId: String,
    ) {
        scope.launch {
            try {
                val full = withContext(Dispatchers.IO) { apiFor(sessionId).getToolResult(sessionId, messageId, callId) }
                updateToolCall(sessionId, callId) { it.copy(result = full) }
            } catch (e: Exception) {
                if (e is CancellationException) throw e
                android.util.Log.w("ChatRepository", "Tool result load failed", e)
            }
        }
    }

    /** Load a script that history pages leave out. */
    fun fetchToolArguments(
        sessionId: String,
        messageId: String,
        callId: String,
    ) {
        scope.launch {
            try {
                val call = withContext(Dispatchers.IO) { apiFor(sessionId).getToolCall(sessionId, messageId, callId) }
                updateToolCall(sessionId, callId) { it.copy(call = call) }
            } catch (e: Exception) {
                if (e is CancellationException) throw e
                android.util.Log.w("ChatRepository", "Tool arguments load failed", e)
            }
        }
    }

    private fun updateToolCall(
        sessionId: String,
        callId: String,
        update: (com.console.mobile.core.chat.ActivityEvent.ToolCallEvent) -> com.console.mobile.core.chat.ActivityEvent,
    ) {
        chats.update(sessionId) { current ->
            val updatedTurns =
                current.turns.map { turn ->
                    val run = turn.run ?: return@map turn
                    var changed = false
                    val updatedEvents =
                        run.events.map { ev ->
                            if (ev is com.console.mobile.core.chat.ActivityEvent.ToolCallEvent && ev.call.id == callId) {
                                changed = true
                                update(ev)
                            } else {
                                ev
                            }
                        }
                    if (changed) turn.copy(run = run.copy(events = updatedEvents)) else turn
                }
            current.copy(turns = updatedTurns)
        }
    }

    fun handleEvent(
        sessionId: String,
        event: AgentSessionEvent,
    ) {
        if (event.type == "askQuestion") {
            sessions.setStatus(sessionId, SessionStatus.NeedsAttention)
        }
        when (event.type) {
            "askQuestion" -> {
                val req = parseQuestion(event) ?: return
                chats.update(sessionId) {
                    if (it.pendingQuestions.any { q -> q.request.requestId == req.requestId }) {
                        it
                    } else {
                        it.copy(pendingQuestions = it.pendingQuestions + PendingQuestion(req))
                    }
                }
                return
            }

            "questionResolved" -> {
                val resolvedId = event.requestId?.takeIf { it.isNotBlank() } ?: return
                var remainingEmpty = false
                var stillRunning = false
                chats.update(sessionId) {
                    val next = it.pendingQuestions.filterNot { q -> q.request.requestId == resolvedId }
                    remainingEmpty = next.isEmpty()
                    stillRunning = it.running
                    it.copy(pendingQuestions = next)
                }
                if (remainingEmpty && stillRunning) {
                    sessions.setStatus(sessionId, SessionStatus.Working)
                }
                return
            }

            "sessionTitleUpdated" -> {
                val title = event.title?.trim()
                if (!title.isNullOrEmpty()) {
                    projectState?.updateSessionTitle(sessionId, title)
                }
                return
            }

            "sessionApprovalModeUpdated" -> {
                val mode = event.approvalMode?.trim()
                if (!mode.isNullOrEmpty()) {
                    sessions.updateApprovalMode(sessionId, mode)
                }
                return
            }

            else -> {
                chats.update(sessionId) { applyChatEvent(it, event) }
            }
        }
    }

    /**
     * Upload the draft's staged generic files to [sessionId] and fold their
     * server paths into the composer text as `@path` mentions, so the paths
     * ride `contextFiles` like any other mention. Uploads run while the draft
     * stays staged: failures surface as an error bubble and their files are
     * dropped, but the rest of the prompt still sends. Returns false when
     * nothing remains worth sending (empty text, no images, no uploads).
     */
    suspend fun uploadDraftFiles(sessionId: String): Boolean {
        // Rows already uploading from a pick-time upload are owned by that
        // flow — their mention appends when it lands; re-uploading here would
        // duplicate both the file and the chip.
        val files = chats.get(sessionId).pendingFiles.filter { !it.uploading }
        if (files.isEmpty()) return true
        val (paths, errors) = resolvePendingFiles(sessionId, files)
        chats.update(sessionId) { current ->
            val remaining = current.pendingFiles.filter { it !in files }
            var input = current.input
            if (paths.isNotEmpty()) {
                val sb = StringBuilder(current.input)
                if (sb.isNotEmpty() && !sb.endsWith(" ") && !sb.endsWith("\n")) sb.append(" ")
                for (p in paths) sb.append("@").append(p).append(" ")
                input = sb.toString()
            }
            current.copy(input = input, pendingFiles = remaining)
        }
        if (errors.isNotEmpty()) {
            markError(sessionId, "File upload failed: " + errors.joinToString("; "))
        }
        val now = chats.get(sessionId)
        return now.input.trim().isNotEmpty() || now.attachments.isNotEmpty()
    }

    /**
     * The first message of a new chat, ready to ride along with its creation.
     * Null when the model cannot take the staged images: [startRun] owns that error.
     */
    fun firstPrompt(
        serverId: String,
        view: com.console.mobile.data.store.SessionViewState,
        prompt: String,
        attachments: List<ImageAttachment>,
    ): RunPromptDto? {
        if (attachments.isNotEmpty() && providerRepo?.supportsImages(serverId, view.sessionProvider, view.sessionModelId) == false) return null
        return RunPromptDto(
            prompt =
                com.console.mobile.core.util
                    .sentPromptText(prompt),
            modelId = view.sessionModelId,
            provider = view.sessionProvider,
            approvalMode = view.approvalMode.takeIf { it.isNotBlank() },
            thinkingLevel =
                providerRepo?.validThinkingLevel(serverId, view.sessionProvider, view.sessionModelId, view.thinkingLevel)
                    ?: view.thinkingLevel.takeIf { providerRepo == null },
            attachments = attachments,
            contextFiles = mentionPathsFor(prompt),
        )
    }

    /** Send a prompt — appends the user bubble then opens POST /run SSE (or queues if running). */
    fun sendMessage(
        sessionId: String,
        promptOverride: String? = null,
    ) {
        scope.launch {
            if (!uploadDraftFiles(sessionId)) return@launch
            val session = chats.get(sessionId)
            val prompt = (promptOverride ?: session.input).trim()
            if (prompt.isEmpty()) return@launch
            if (session.running) {
                queuePrompt(sessionId, prompt)
                return@launch
            }
            startRun(sessionId, prompt, session.attachments, contextFiles = mentionPathsFor(prompt), clearComposer = true)
        }
    }

    /**
     * Open POST /run with `prompt` after appending the user bubble. Callers
     * must have already verified the session is idle. A queued prompt's
     * send-now path passes [clearComposer] = false so the composer's freshly
     * typed note survives the click.
     */
    private fun startRun(
        sessionId: String,
        prompt: String,
        attachments: List<ImageAttachment>,
        contextFiles: List<String>,
        clearComposer: Boolean,
    ) {
        val view = sessions.getView(sessionId)

        if (attachments.isNotEmpty() &&
            providerRepo?.supportsImages(serverOf(sessionId), view.sessionProvider, view.sessionModelId) == false
        ) {
            chats.update(sessionId) { current ->
                val errMsg =
                    AssistantMessage(
                        id = newMessageId(),
                        createdAt = System.currentTimeMillis(),
                        content =
                            listOf(
                                TextPart("Error: The selected model '${view.sessionModelId}' does not support image attachments."),
                            ),
                    )
                val turns = current.turns.toMutableList()
                if (turns.isEmpty()) {
                    turns.add(TranscriptTurn(id = newMessageId(), createdAt = System.currentTimeMillis(), responses = listOf(errMsg)))
                } else {
                    turns[turns.lastIndex] = turns.last().let { it.copy(responses = it.responses + errMsg) }
                }
                current.copy(turns = turns)
            }
            return
        }

        // ImageAttachment holds raw bytes; the transcript and the request body
        // are the boundaries where base64 is actually needed.
        val userMessageAttachments =
            attachments.map {
                com.console.mobile.data.model
                    .ImagePart(data = encodeBase64(it.bytes), mimeType = it.mimeType)
            }

        // The run request and the stored message carry the desktop's chip text
        // (label + padding, no `@`); the raw prompt goes back to the composer
        // if the send fails.
        val sentPrompt =
            com.console.mobile.core.util
                .sentPromptText(prompt)
        val now = System.currentTimeMillis()
        val userMessage =
            UserMessage(
                id = newMessageId(),
                createdAt = now,
                content = sentPrompt,
                attachments = userMessageAttachments,
                contextFiles = contextFiles,
                approvalMode = view.approvalMode.takeIf { it.isNotBlank() },
            )
        val turn =
            TranscriptTurn(
                id = newMessageId(),
                createdAt = now,
                userMessage = userMessage,
                run = RunActivityState(runId = newMessageId(), startedAt = now, status = RunStatus.Working),
            )
        // The bubble shows at once, marked as sending. Until the server accepts
        // the run POST the prompt is only held here: a rejected one leaves the
        // transcript again and goes back to the composer.
        val pending =
            PendingRun(
                turnId = turn.id,
                messageId = userMessage.id.orEmpty(),
                prompt = prompt,
                attachments = attachments,
                clientMessageId = clientMessageIdFor(sessionId, prompt, attachments),
                fromComposer = clearComposer,
            )
        pendingRuns[sessionId] = pending
        controllers.remove(sessionId)?.cancel()
        projectState?.unsettleSession(sessionId)
        chats.update(sessionId) {
            it.copy(
                turns = it.turns + turn,
                sendingMessageId = userMessage.id,
                input = if (clearComposer) "" else it.input,
                draftUpdatedAt = if (clearComposer) null else it.draftUpdatedAt,
                streamingText = "",
                streamingThinking = "",
                activeToolCalls = emptyList(),
                suggestions = emptyList(),
                running = true,
                reconnecting = false,
                attachments = if (clearComposer) emptyList() else it.attachments,
            )
        }
        if (clearComposer) {
            markSentClear(sessionId)
            // The synced draft is cleared once the server has the prompt (onRunOpened);
            // until then this copy survives the app being closed.
            draftPushJobs.remove(draftKey(sessionId))?.second?.cancel()
            if (attachments.isEmpty()) {
                savedCopies?.saveDraft(draftKey(sessionId), LocalDraft(prompt, now, serverOf(sessionId).orEmpty(), pending.clientMessageId))
            }
        }
        sessions.setStatus(sessionId, SessionStatus.Working)

        val thinkingLevel =
            providerRepo?.validThinkingLevel(serverOf(sessionId), view.sessionProvider, view.sessionModelId, view.thinkingLevel)
                ?: view.thinkingLevel.takeIf { providerRepo == null }
        scope.launch {
            // A stop still on its way would end this run instead of the last one.
            stopJobs[sessionId]?.join()
            pending.attachments = uploadBeforeSend(sessionId, attachments)
            val body =
                RunPromptDto(
                    prompt = sentPrompt,
                    modelId = view.sessionModelId,
                    provider = view.sessionProvider,
                    approvalMode = view.approvalMode.takeIf { it.isNotBlank() },
                    thinkingLevel = thinkingLevel,
                    attachments = pending.attachments,
                    contextFiles = contextFiles,
                    clientMessageId = pending.clientMessageId,
                )
            val bodyJson = withContext(Dispatchers.Default) { ConsoleJson.encodeToString(RunPromptDto.serializer(), body) }
            // Stopped (or the chat was deleted) while the images uploaded.
            if (pendingRuns[sessionId] !== pending) return@launch
            getOrCreate(sessionId, bodyJson).startRun(streamClient)
        }
    }

    /**
     * A chat that did not exist when its images were added could not take them
     * then. Upload them now, so a resend repeats a path instead of the bytes. An
     * image that will not upload stays inline.
     */
    private suspend fun uploadBeforeSend(
        sessionId: String,
        attachments: List<ImageAttachment>,
    ): List<ImageAttachment> {
        if (attachments.none { it.uploadedPath == null }) return attachments
        // No server for this chat: the send itself reports it.
        val api = router.serverIdFor(sessionId)?.let { router.apiForServer(it) } ?: return attachments
        return attachments.map { image ->
            if (image.uploadedPath != null) image else uploadImage(api, sessionId, image)?.let { image.withUpload(path = it, uploading = false) } ?: image
        }
    }

    /** Take a prompt that will not go out off the transcript and give it back to the composer. */
    private fun takeBack(
        sessionId: String,
        pending: PendingRun,
    ) {
        chats.update(sessionId) { s ->
            s.copy(
                turns = s.turns.filterNot { it.id == pending.turnId },
                sendingMessageId = null,
                running = false,
                reconnecting = false,
            )
        }
        // A suggestion never left the composer, so it must not push into text typed there.
        if (pending.fromComposer || chats.get(sessionId).input.isBlank()) giveBack(sessionId, pending.prompt, pending.attachments)
    }

    private fun onNotSent(
        sessionId: String,
        message: String,
    ) {
        controllers.remove(sessionId)
        val pending = pendingRuns.remove(sessionId)
        if (pending != null) {
            takeBack(sessionId, pending)
            unsentPrompts[sessionId] = UnsentPrompt(pending.prompt, pending.attachments.map { it.id }, pending.clientMessageId)
        }
        sessions.setStatus(sessionId, SessionStatus.Done)
        markError(sessionId, "Not sent. Your message is back in the composer; send it again when you are ready. ($message)")
    }

    /** User stop — kill stream/timers, abort server run, mark aborted. */
    fun abort(sessionId: String) {
        // Remove (not just cancel): a cancelled controller stays inert and a
        // reused one would swallow the next send's events.
        controllers.remove(sessionId)?.cancel()
        // It may have reached the server already, so the stop still goes out.
        pendingRuns.remove(sessionId)?.let { takeBack(sessionId, it) }
        chats.update(sessionId) { abortSessionRun(it) }
        sessions.setStatus(sessionId, SessionStatus.Done)
        if (stopJobs[sessionId]?.isActive == true) return
        stopJobs[sessionId] =
            scope.launch {
                var attempt = 0
                while (true) {
                    try {
                        withContext(Dispatchers.IO) { apiFor(sessionId).abortRun(sessionId) }
                        return@launch
                    } catch (e: IOException) {
                        if (attempt >= STOP_RETRIES) break
                        NetworkMonitor.waitForRetry(RunStreamController.RECONNECT_BACKOFF_MS[attempt])
                        attempt += 1
                    } catch (e: Exception) {
                        if (e is CancellationException) throw e
                        return@launch
                    }
                }
                stopJobs.remove(sessionId)
                if (chats.get(sessionId).running) return@launch
                markError(sessionId, "The server could not be reached to stop this run, so it may still be going.")
                attachServerRun(sessionId)
            }
    }

    /** Stage prompt to run right after the active turn settles (POST /api/sessions/:id/queue). */
    fun queuePrompt(
        sessionId: String,
        promptText: String? = null,
        clearComposer: Boolean = true,
    ) {
        scope.launch {
            // Only the composer path (clearComposer) owns staged files; a
            // send-now chip must not consume the draft's uploads.
            if (clearComposer && !uploadDraftFiles(sessionId)) return@launch
            queuePromptUploaded(sessionId, promptText, clearComposer)
        }
    }

    private fun queuePromptUploaded(
        sessionId: String,
        promptText: String?,
        clearComposer: Boolean,
    ) {
        val session = chats.get(sessionId)
        val prompt = (promptText ?: session.input).trim()
        if (prompt.isEmpty()) return
        val view = sessions.getView(sessionId)
        // A chip carries no attachments of its own, and must not take the draft's.
        val attachments = if (clearComposer) session.attachments else emptyList()
        val clientMessageId = clientMessageIdFor(sessionId, prompt, attachments)
        val pending = UnsentPrompt(prompt, attachments.map { it.id }, clientMessageId)

        if (clearComposer) {
            // Clear local input so user can type subsequent notes
            chats.update(sessionId) {
                it.copy(
                    input = "",
                    draftUpdatedAt = null,
                    attachments = emptyList(),
                )
            }
            markSentClear(sessionId)
            // The synced draft is cleared once the server has the prompt; until then
            // the saved copy survives the app being closed.
            draftPushJobs.remove(draftKey(sessionId))?.second?.cancel()
            pendingQueues[sessionId] = pendingQueues[sessionId].orEmpty() + pending
            saveLocalDraft(sessionId)
        }
        projectState?.unsettleSession(sessionId)

        val body =
            RunPromptDto(
                prompt =
                    com.console.mobile.core.util
                        .sentPromptText(prompt),
                modelId = view.sessionModelId,
                provider = view.sessionProvider,
                approvalMode = view.approvalMode.takeIf { it.isNotBlank() },
                thinkingLevel =
                    providerRepo?.validThinkingLevel(serverOf(sessionId), view.sessionProvider, view.sessionModelId, view.thinkingLevel)
                        ?: view.thinkingLevel.takeIf { providerRepo == null },
                attachments = attachments,
                contextFiles = mentionPathsFor(prompt),
                clientMessageId = clientMessageId,
            )
        scope.launch {
            try {
                var tries = 0
                val queued =
                    sendWithRetry(sessionId) {
                        tries += 1
                        it.queuePrompt(sessionId, body)
                    }
                if (clearComposer) {
                    queueSettled(sessionId, pending)
                    dirtyDrafts.add(draftKey(sessionId))
                    flushDraft(sessionId)
                }
                // A repeat is answered with the first try's prompt, which may have run by now.
                if (tries > 1) loadQueuedPrompt(sessionId) else chats.update(sessionId) { it.copy(queuedPrompt = it.queuedPrompt ?: queued) }
            } catch (e: Exception) {
                // Restore draft on failure. A chip never took the draft, so
                // there is nothing to give back.
                if (clearComposer) {
                    queueSettled(sessionId, pending)
                    giveBack(sessionId, prompt, attachments)
                    unsentPrompts[sessionId] = pending
                }
                markError(sessionId, "Not queued. " + (e.message ?: "Check the connection and try again."))
            }
        }
    }

    private fun queueSettled(
        sessionId: String,
        pending: UnsentPrompt,
    ) {
        val left = pendingQueues[sessionId].orEmpty() - pending
        if (left.isEmpty()) pendingQueues.remove(sessionId) else pendingQueues[sessionId] = left
    }

    /** Discard staged prompt from server (DELETE /api/sessions/:id/queue). */
    fun deleteQueuedPrompt(sessionId: String) {
        val q = chats.get(sessionId).queuedPrompt ?: return
        scope.launch {
            try {
                withContext(Dispatchers.IO) { apiFor(sessionId).deleteQueuedPrompt(sessionId, q.id) }
                chats.update(sessionId) { it.copy(queuedPrompt = null) }
                loadQueuedPrompt(sessionId)
            } catch (e: Exception) {
                if (e is CancellationException) throw e
                markError(sessionId, "Queued message not removed. " + (e.message ?: "Check the connection and try again."))
            }
        }
    }

    /** Pop queued prompt back into composer for editing. */
    fun editQueuedPrompt(sessionId: String) {
        val session = chats.get(sessionId)
        val q = session.queuedPrompt ?: return
        scope.launch {
            try {
                withContext(Dispatchers.IO) { apiFor(sessionId).deleteQueuedPrompt(sessionId, q.id) }
            } catch (e: Exception) {
                if (e is CancellationException) throw e
                markError(sessionId, "Queued message not opened for editing. " + (e.message ?: "Check the connection and try again."))
                return@launch
            }
            loadQueuedPrompt(sessionId)
            chats.update(sessionId) { current ->
                val attachments =
                    q.attachments.map {
                        ImageAttachment(
                            id = UUID.randomUUID().toString(),
                            bytes = android.util.Base64.decode(it.data_, android.util.Base64.DEFAULT),
                            mimeType = it.mime_type,
                        )
                    }
                current.copy(
                    queuedPrompt = null,
                    input = q.prompt,
                    attachments = attachments,
                    draftUpdatedAt = System.currentTimeMillis(),
                )
            }
        }
    }

    /**
     * Steer the active turn with the freshly typed composer text (POST
     * /api/sessions/:id/steer): the run halts and this prompt runs next. A
     * prompt already queued stays staged behind it. The server owns the
     * settle race now — a steer that lands after the run ended starts fresh
     * instead of 404ing — so failure here is a real error and the draft
     * stays in the composer untouched.
     */
    fun steerComposerPrompt(sessionId: String) {
        if (!chats.get(sessionId).running) return
        scope.launch {
            if (!uploadDraftFiles(sessionId)) return@launch
            steerComposerPromptUploaded(sessionId)
        }
    }

    private fun steerComposerPromptUploaded(sessionId: String) {
        val session = chats.get(sessionId)
        val prompt = session.input.trim()
        if ((prompt.isEmpty() && session.attachments.isEmpty()) || !session.running) return
        if (!steering.add(sessionId)) return
        val clientMessageId = clientMessageIdFor(sessionId, prompt, session.attachments)
        val view = sessions.getView(sessionId)
        val body =
            RunPromptDto(
                prompt =
                    com.console.mobile.core.util
                        .sentPromptText(prompt),
                modelId = view.sessionModelId,
                provider = view.sessionProvider,
                approvalMode = view.approvalMode.takeIf { it.isNotBlank() },
                thinkingLevel =
                    providerRepo?.validThinkingLevel(serverOf(sessionId), view.sessionProvider, view.sessionModelId, view.thinkingLevel)
                        ?: view.thinkingLevel.takeIf { providerRepo == null },
                attachments = session.attachments,
                contextFiles = mentionPathsFor(prompt),
                clientMessageId = clientMessageId,
            )
        // Snapshot the draft so only this text is cleared on success; any
        // newer typing meanwhile is the user's newer draft and stays.
        val typedInput = session.input
        scope.launch {
            try {
                sendWithRetry(sessionId) { it.steerRun(sessionId, body) }
                // Clear only the text that was steered; newer typing survives.
                var cleared = false
                chats.update(sessionId) { current ->
                    if (current.input == typedInput) {
                        cleared = true
                        current.copy(input = "", draftUpdatedAt = null, attachments = emptyList())
                    } else {
                        current
                    }
                }
                if (cleared) markSentClear(sessionId)
                flushDraft(sessionId)
                // The steered turn opens on the run hub with a full
                // turnStart payload; just keep this chat marked working
                // until it paints the bubble.
                if (controllers[sessionId]?.isActive == true) {
                    chats.update(sessionId) { it.copy(running = true) }
                    sessions.setStatus(sessionId, SessionStatus.Working)
                } else {
                    // The old run ended while the steer was on its way: nothing
                    // local would ever end a run marked here, so follow the new one.
                    chats.update(sessionId) { it.copy(running = false) }
                    attachServerRun(sessionId)
                }
            } catch (e: Exception) {
                unsentPrompts[sessionId] = UnsentPrompt(prompt, session.attachments.map { it.id }, clientMessageId)
                markError(sessionId, "Couldn't steer the run: " + (e.message ?: "steer failed"))
            } finally {
                steering.remove(sessionId)
            }
        }
    }

    /** Steer active turn immediately with the queued prompt (POST /api/sessions/:id/steer/:queueId). */
    fun steerQueuedPrompt(sessionId: String) {
        val q = chats.get(sessionId).queuedPrompt ?: return
        scope.launch {
            try {
                withContext(Dispatchers.IO) { apiFor(sessionId).steerQueued(sessionId, q.id) }
                // The server popped the card; its queueUpdated follow and
                // the full turnStart payload paint the rest.
                chats.update(sessionId) { it.copy(queuedPrompt = null, running = true) }
                sessions.setStatus(sessionId, SessionStatus.Working)
                if (controllers[sessionId]?.isActive != true) {
                    // No local stream (a fresh send-now run, or the old
                    // stream ended): attach so the replay paints the bubble.
                    chats.update(sessionId) { it.copy(running = false) }
                    attachServerRun(sessionId)
                }
            } catch (_: Exception) {
                // Gone server-side (another device drained or deleted it):
                // drop the stale card and let the queue refetch settle it.
                chats.update(sessionId) { it.copy(queuedPrompt = null) }
                loadQueuedPrompt(sessionId)
            }
        }
    }

    /**
     * Attach to a server-side active run (re-attach). Called when entering a
     * session whose server status is working but no local stream exists.
     */

    /**
     * The server reports the chat settled while this device still thinks it runs:
     * the run stream missed its end. Close the run locally so the transcript stops
     * showing it as working. Returns whether it did.
     */
    fun settleStaleRun(sessionId: String): Boolean {
        val current = chats.get(sessionId)
        if (!isRunning(sessionId) || pendingRuns.containsKey(sessionId) || current.queuedPrompt != null) return false
        val startedAt =
            current.turns
                .lastOrNull()
                ?.run
                ?.startedAt
        // A late "done" from the previous run must not cut off a prompt just sent.
        if (startedAt != null && System.currentTimeMillis() - startedAt < STALE_RUN_GRACE_MS) return false
        controllers.remove(sessionId)?.cancel()
        chats.update(sessionId) { finalizeSessionRun(it, false) }
        return true
    }

    /** Drop a run stream that may have died silently while backgrounded and resume from its cursor. */
    fun hasPendingQuestions(sessionId: String): Boolean = chats.get(sessionId).pendingQuestions.isNotEmpty()

    fun reattachRun(sessionId: String) {
        controllers[sessionId]?.reopen()
    }

    /** The phone moved to another network: sockets on the old one are dead even if they do not say so. */
    fun reattachAllRuns() {
        for (controller in controllers.values.toList()) controller.reopen()
    }

    fun attachServerRun(sessionId: String) {
        val current = chats.get(sessionId)
        if (current.running || controllers[sessionId]?.isActive == true || stopJobs[sessionId]?.isActive == true) return
        chats.update(sessionId) { it.copy(running = true) }
        sessions.setStatus(sessionId, SessionStatus.Working)
        try {
            // since=0 replays the whole current run buffer, which is what an
            // attach wants — a run this device never saw start has no local
            // cursor. The reducer is idempotent on turn and tool-call id, so the
            // overlap with the loaded history is dropped rather than duplicated.
            getOrCreate(sessionId, "{}").attach(0, streamClient)
        } catch (_: Exception) {
            finalize(sessionId, false)
        }
    }

    fun answerQuestion(
        sessionId: String,
        requestId: String,
        answer: JsonElement,
    ) {
        scope.launch {
            try {
                withContext(Dispatchers.IO) {
                    apiFor(sessionId).answerQuestion(
                        sessionId,
                        com.console.mobile.data.model
                            .AnswerQuestionDto(requestId, answer),
                    )
                }
            } catch (e: Exception) {
                // Keep the card: the agent is still waiting for this answer, and
                // a failed request must not look like a successful one.
                markError(sessionId, e.message ?: "Failed to send your answer. Check the connection and try again.")
                return@launch
            }
            answeredQuestionIds.add(requestId)
            chats.update(sessionId) { s ->
                s.copy(pendingQuestions = s.pendingQuestions.filterNot { it.request.requestId == requestId })
            }
        }
    }

    fun clear(sessionId: String) = chats.clear(sessionId)

    /**
     * The session no longer exists: stop its stream and drop everything held
     * locally, including the unsent draft, so the chat leaves no row behind.
     */
    fun discard(sessionId: String) {
        controllers.remove(sessionId)?.cancel()
        pendingRuns.remove(sessionId)
        unsentPrompts.remove(sessionId)
        pendingQueues.remove(sessionId)
        // A push still waiting would keep asking for a chat that is gone.
        val key = draftKey(sessionId)
        if (key == sessionId) {
            draftPushJobs.remove(key)?.second?.cancel()
            dirtyDrafts.remove(key)
        }
        chats.remove(sessionId)
    }

    private fun getOrCreate(
        sessionId: String,
        bodyJson: String,
    ): RunStreamController {
        // A finished or user-cancelled controller stays inert (it drops every
        // event), so it must be replaced rather than reused for a new send.
        controllers[sessionId]?.takeIf { it.isActive }?.let { return it }
        val controller =
            RunStreamController(
                sessionId,
                object : RunStreamController.Deps {
                    override fun handleEvent(event: AgentSessionEvent) = this@ChatRepository.handleEvent(sessionId, event)

                    override fun onNotSent(message: String) = this@ChatRepository.onNotSent(sessionId, message)

                    override fun markError(message: String) = this@ChatRepository.markError(sessionId, message)

                    override fun onReconnecting(reconnecting: Boolean) {
                        if (chats.get(sessionId).reconnecting != reconnecting) {
                            chats.update(sessionId) { it.copy(reconnecting = reconnecting) }
                        }
                    }

                    override suspend fun supportsSafeResend(): Boolean = supportsSafeResend(sessionId)

                    override fun finalize(hadError: Boolean) {
                        this@ChatRepository.finalize(sessionId, hadError)
                        controllers.remove(sessionId)
                    }

                    override fun onRunOpened() = this@ChatRepository.onRunOpened(sessionId)

                    override fun onStreamReset() {
                        refetchOnStreamReset?.invoke(sessionId)
                    }

                    override fun baseUrl(): String = router.baseUrl(sessionId)

                    override fun authToken(): String? = router.authToken(sessionId)

                    override fun runBodyJson(): String = bodyJson

                    override fun scope(): CoroutineScope = this@ChatRepository.scope
                },
            )
        controllers[sessionId] = controller
        return controller
    }

    private fun onRunOpened(sessionId: String) {
        val pending = pendingRuns.remove(sessionId) ?: return
        chats.update(sessionId) { if (it.sendingMessageId == pending.messageId) it.copy(sendingMessageId = null) else it }
        if (pending.fromComposer) {
            // Clears the synced draft and this phone's copy of the prompt.
            dirtyDrafts.add(draftKey(sessionId))
            flushDraft(sessionId)
        }
    }

    private fun markError(
        sessionId: String,
        msg: String,
    ) {
        chats.update(sessionId) { s ->
            val errMsg =
                com.console.mobile.data.model.AssistantMessage(
                    id = newMessageId(),
                    createdAt = System.currentTimeMillis(),
                    content =
                        listOf(
                            com.console.mobile.data.model
                                .TextPart("Error: $msg"),
                        ),
                )
            val turns = s.turns.toMutableList()
            if (turns.isEmpty()) {
                turns.add(TranscriptTurn(id = newMessageId(), createdAt = System.currentTimeMillis(), responses = listOf(errMsg)))
            } else {
                turns[turns.lastIndex] = turns.last().let { it.copy(responses = it.responses + errMsg) }
            }
            s.copy(
                turns = turns,
                streamingText = "",
                streamingThinking = "",
            )
        }
    }

    private fun finalize(
        sessionId: String,
        hadError: Boolean,
    ) {
        chats.update(sessionId) { finalizeSessionRun(it, hadError) }
        sessions.setStatus(sessionId, if (hadError) SessionStatus.NeedsAttention else SessionStatus.Done)
    }

    // Interactive request payloads are console.v1 (args as JSON bytes),
    // decoded with Moshi; the hand types stay as the UI render models.
    private val wireMoshi: Moshi = Moshi.Builder().add(WireJsonAdapterFactory()).build()
    private val askAdapter = wireMoshi.adapter(console.v1.AskQuestionRequest::class.java)

    private fun console.v1.AskQuestionRequest.toUi(): AskQuestionRequest =
        AskQuestionRequest(
            requestId = request_id,
            question = question,
            options = options,
            isMultiSelect = is_multi_select,
            // The server always sets skippable, but the tool input defaults
            // it to true, so default to true when the key is missing.
            skippable = skippable ?: true,
            batchId = batch_id,
        )

    private fun parseQuestion(event: AgentSessionEvent): AskQuestionRequest? {
        val raw = event.request?.toString() ?: return null
        val req =
            runCatching { askAdapter.fromJson(raw) }
                .onFailure { android.util.Log.w("ChatRepository", "Failed to parse askQuestion payload", it) }
                .getOrNull() ?: return null
        if (req.request_id.isBlank() || req.question.isBlank()) return null
        return req.toUi()
    }

    private companion object {
        const val DRAFT_PUSH_DEBOUNCE_MS = 500L
        const val FLOATING_DRAFT_KEY = "__floating__"
        const val STALE_RUN_GRACE_MS = 10_000L
        const val MAX_DRAFT_RETRY_MS = 60_000L
        const val MAX_REFUSED_DRAFT_PUSHES = 5
        const val IMAGE_UPLOAD_TRIES = 3
        const val STOP_RETRIES = 4

        /** How far the phone's clock and a server's may disagree. */
        const val CLOCK_SLACK_MS = 300_000L
    }
}
