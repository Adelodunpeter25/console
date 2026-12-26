package com.console.mobile.data.repo

import com.console.mobile.core.chat.isNewChatId
import com.console.mobile.core.net.NetworkMonitor
import com.console.mobile.data.api.ConsoleApi
import com.console.mobile.data.local.LocalDraft
import com.console.mobile.data.local.SavedCopies
import com.console.mobile.data.model.ImageAttachment
import com.console.mobile.data.store.ChatStateHolder
import com.console.mobile.data.store.NewChatDraftStore
import com.console.mobile.data.store.ProjectStateHolder
import com.console.mobile.data.store.SessionStateHolder
import com.console.mobile.data.store.saveFromView
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.io.IOException
import java.util.UUID

/** A prompt given back to the composer; sent again unchanged, it keeps its id. */
internal class UnsentPrompt(
    val prompt: String,
    val attachmentIds: List<String>,
    val clientMessageId: String,
)

/**
 * The composer text of every chat: kept on the phone until the server has it,
 * synced with the server, and given back when a prompt does not go out.
 */
internal class ChatDrafts(
    private val router: ChatServerRouter,
    private val chats: ChatStateHolder,
    private val sessions: SessionStateHolder,
    private val projectState: ProjectStateHolder?,
    private val providerRepo: ProviderRepository?,
    /** Mirrors a restored floating draft's picks into the durable new-chat store. */
    private val newChatPicks: NewChatDraftStore?,
    private val savedCopies: SavedCopies?,
    private val scope: CoroutineScope,
    /** Whether this chat's prompt is on its way and the server has not accepted it yet. */
    private val isSending: (String) -> Boolean,
) {
    private val unsentPrompts = mutableMapOf<String, UnsentPrompt>()

    /** Prompts taken from the composer whose queueing the server has not confirmed, oldest first. */
    private val pendingQueues = mutableMapOf<String, List<UnsentPrompt>>()

    // Text only on this slice. The server keeps one draft per chat and
    // replaces it whole, so the file comments another device staged are held
    // here from the last pull and echoed back on every push; dropping them
    // would delete them from the desktop.
    private val serverDrafts = mutableMapOf<String, console.v1.ChatDraft>()

    /** Draft key to its session id and pending push job; the id is what a background flush re-pushes. */
    private val draftPushJobs = mutableMapOf<String, Pair<String, Job>>()

    /** Draft keys with an edit the server has not confirmed. */
    private val dirtyDrafts = mutableSetOf<String>()

    /** Failed pushes in a row per draft key; the wait before the next one grows with it. */
    private val draftFailures = mutableMapOf<String, Int>()

    /** Draft keys already read back from the phone; what is in memory after that is newer. */
    private val restoredDrafts = mutableSetOf<String>()

    /**
     * When the floating draft was last consumed by a send. Pushes stamped from
     * edits older than this are stood down: the debounced push armed by the
     * last keystrokes rebuilds its timestamp when it fires, so without this it
     * landed after the clear tombstone and the sent prompt came back in the
     * next new chat. Typing again (or opening a fresh new chat) re-arms.
     */
    private var floatingClearedAt: Long = 0L

    /** The new-chat draft a send consumed; its late flushes must not re-push. */
    private var floatingConsumedDraftId: String? = null

    /**
     * When a send last emptied each draft key's composer. A synced draft
     * stamped at or before it is the sent prompt (or older): a pull or a
     * realtime draft event racing the send's empty push must not put it back.
     * Not reset when a new chat opens, so the next new chat cannot pull the
     * last prompt back before the clear reaches the server.
     */
    private val sentClearedAt = mutableMapOf<String, Long>()

    private fun serverOf(sessionId: String): String? = router.serverIdFor(sessionId) ?: router.serverForNewChat()

    private fun apiFor(sessionId: String): ConsoleApi = router.apiFor(sessionId)

    private fun draftKey(sessionId: String): String =
        if (isNewChatId(sessionId)) {
            FLOATING_DRAFT_KEY
        } else {
            sessionId
        }

    fun setInput(
        sessionId: String,
        value: String,
    ) {
        if (value.isNotEmpty() && isNewChatId(sessionId) && sessionId != floatingConsumedDraftId) {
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

    fun clientMessageIdFor(
        sessionId: String,
        prompt: String,
        attachments: List<ImageAttachment>,
    ): String {
        val unsent = unsentPrompts.remove(sessionId)
        val unchanged = unsent != null && unsent.prompt == prompt && unsent.attachmentIds == attachments.map { it.id }
        return if (unsent != null && unchanged) unsent.clientMessageId else UUID.randomUUID().toString()
    }

    fun noteUnsent(
        sessionId: String,
        prompt: UnsentPrompt,
    ) {
        unsentPrompts[sessionId] = prompt
    }

    /** Put a prompt that did not go out back in the composer, above anything typed since. */
    fun giveBack(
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

    /** Keep a prompt being sent on the phone, so it survives the app being closed before the server has it. */
    fun saveSending(
        sessionId: String,
        prompt: String,
        sentAt: Long,
        clientMessageId: String,
    ) {
        savedCopies?.saveDraft(draftKey(sessionId), LocalDraft(prompt, sentAt, serverOf(sessionId).orEmpty(), clientMessageId))
    }

    /** Hold a prompt taken from the composer until the server confirms it is queued. */
    fun holdForQueue(
        sessionId: String,
        pending: UnsentPrompt,
    ) {
        pendingQueues[sessionId] = pendingQueues[sessionId].orEmpty() + pending
        saveLocalDraft(sessionId)
    }

    fun queueSettled(
        sessionId: String,
        pending: UnsentPrompt,
    ) {
        val left = pendingQueues[sessionId].orEmpty() - pending
        if (left.isEmpty()) pendingQueues.remove(sessionId) else pendingQueues[sessionId] = left
    }

    /** The server has the prompt: clear the synced draft and this phone's copy of it. */
    fun flushSent(sessionId: String) {
        dirtyDrafts.add(draftKey(sessionId))
        flushDraft(sessionId)
    }

    fun cancelPush(sessionId: String) {
        draftPushJobs.remove(draftKey(sessionId))?.second?.cancel()
    }

    /** The chat is gone: a push still waiting would keep asking for it. */
    fun discard(sessionId: String) {
        unsentPrompts.remove(sessionId)
        pendingQueues.remove(sessionId)
        val key = draftKey(sessionId)
        if (key == sessionId) {
            cancelPush(sessionId)
            dirtyDrafts.remove(key)
        }
    }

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
        } else if (!isSending(sessionId)) {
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
    fun pushIfDirty(sessionId: String) {
        val key = draftKey(sessionId)
        if (key in dirtyDrafts && draftPushJobs[key]?.second?.isActive != true) scheduleDraftPush(sessionId)
    }

    fun markSentClear(sessionId: String) {
        val key = draftKey(sessionId)
        sentClearedAt[key] = maxOf(sentClearedAt[key] ?: 0L, System.currentTimeMillis())
    }

    /** A fresh new chat may push its (possibly picks-only) draft again. */
    fun rearmFloatingDraft() {
        floatingClearedAt = 0L
        floatingConsumedDraftId = null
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
                android.util.Log.w("ChatDrafts", "Draft load failed", e)
            }
            pushIfDirty(sessionId)
        }
    }

    fun adoptDraft(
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
        if (isNewChatId(sessionId)) {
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
     * A prompt restored from the phone may have reached the server just before
     * the app closed. If the chat ends with it, it must not wait in the composer
     * as if it still had to be sent.
     */
    fun dropDeliveredPrompt(sessionId: String) {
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
                delay(DRAFT_PUSH_DEBOUNCE_MS)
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

    fun clearFloatingDraft(consumedDraftId: String?) {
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
                    isNewChatId(it)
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
                            android.util.Log.w("ChatDrafts", "Clearing the sent floating draft failed", e)
                            break
                        }
                        NetworkMonitor.waitForRetry(500L shl attempt)
                    }
                }
            }
        }
    }

    private suspend fun pushDraft(sessionId: String) {
        // The dispose flush for a draft a send already consumed must not push
        // again: its state is gone (or the sent text itself), and either way
        // the write lands beside the clear tombstone.
        if (sessionId == floatingConsumedDraftId) return
        val key = draftKey(sessionId)
        val isFloating =
            isNewChatId(sessionId)
        val state = chats.get(sessionId)
        val text = state.input
        // The empty composer is a prompt still being sent; its saved copy must stay until the server has it.
        if (text.isBlank() && (isSending(sessionId) || sessionId in pendingQueues)) return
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
            android.util.Log.w("ChatDrafts", "Draft push failed", e)
            val failures = (draftFailures[key] ?: 0) + 1
            draftFailures[key] = failures
            // A server that keeps answering "no" will not change its mind; the next edit or open tries again.
            if (e is IOException || failures < MAX_REFUSED_DRAFT_PUSHES) scheduleDraftPush(sessionId)
        }
    }

    private companion object {
        const val DRAFT_PUSH_DEBOUNCE_MS = 500L
        const val FLOATING_DRAFT_KEY = "__floating__"
        const val MAX_DRAFT_RETRY_MS = 60_000L
        const val MAX_REFUSED_DRAFT_PUSHES = 5

        /** How far the phone's clock and a server's may disagree. */
        const val CLOCK_SLACK_MS = 300_000L
    }
}
