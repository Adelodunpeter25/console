package com.console.mobile.data.repo

import com.console.mobile.data.api.ConsoleApi
import com.console.mobile.data.model.ImageAttachment
import com.console.mobile.data.model.RunPromptDto
import com.console.mobile.data.model.SessionStatus
import com.console.mobile.data.store.ChatStateHolder
import com.console.mobile.data.store.ProjectStateHolder
import com.console.mobile.data.store.SessionStateHolder
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.util.UUID

/** Prompts sent while a run is going: queued behind it, or steering it. */
internal class ChatPromptQueue(
    private val router: ChatServerRouter,
    private val chats: ChatStateHolder,
    private val sessions: SessionStateHolder,
    private val projectState: ProjectStateHolder?,
    private val providerRepo: ProviderRepository?,
    private val drafts: ChatDrafts,
    private val scope: CoroutineScope,
    private val deps: Deps,
) {
    interface Deps {
        /** Whether this device follows the chat's run right now. */
        fun isStreaming(sessionId: String): Boolean

        fun attachServerRun(sessionId: String)

        fun mentionPathsFor(prompt: String): List<String>

        suspend fun uploadDraftFiles(sessionId: String): Boolean

        suspend fun <T> sendWithRetry(
            sessionId: String,
            send: suspend (ConsoleApi) -> T,
        ): T

        fun markError(
            sessionId: String,
            message: String,
        )
    }

    /** Chats with a steer on its way, so a second tap does not send it twice. */
    private val steering = mutableSetOf<String>()

    private fun serverOf(sessionId: String): String? = router.serverIdFor(sessionId) ?: router.serverForNewChat()

    private fun apiFor(sessionId: String): ConsoleApi = router.apiFor(sessionId)

    /** Load any staged next-turn prompt into state on session open. */
    fun loadQueuedPrompt(sessionId: String) {
        scope.launch {
            try {
                val queued = withContext(Dispatchers.IO) { apiFor(sessionId).getQueuedPrompt(sessionId) }
                chats.update(sessionId) { current ->
                    val list =
                        when {
                            queued == null -> current.queuedPrompts.drop(1)
                            current.queuedPrompts.any { it.id == queued.id } -> current.queuedPrompts
                            else -> listOf(queued) + current.queuedPrompts
                        }
                    current.copy(queuedPrompts = list)
                }
            } catch (e: Exception) {
                if (e is CancellationException) throw e
                android.util.Log.w("ChatPromptQueue", "Queued prompt load failed", e)
            }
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
            if (clearComposer && !deps.uploadDraftFiles(sessionId)) return@launch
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
        val clientMessageId = drafts.clientMessageIdFor(sessionId, prompt, attachments)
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
            drafts.markSentClear(sessionId)
            // The synced draft is cleared once the server has the prompt; until then
            // the saved copy survives the app being closed.
            drafts.cancelPush(sessionId)
            drafts.holdForQueue(sessionId, pending)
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
                contextFiles = deps.mentionPathsFor(prompt),
                clientMessageId = clientMessageId,
            )
        scope.launch {
            try {
                var tries = 0
                val queued =
                    deps.sendWithRetry(sessionId) {
                        tries += 1
                        it.queuePrompt(sessionId, body)
                    }
                if (clearComposer) {
                    drafts.queueSettled(sessionId, pending)
                    drafts.flushSent(sessionId)
                }
                // A repeat is answered with the first try's prompt, which may have run by now.
                if (tries > 1) loadQueuedPrompt(sessionId) else chats.update(sessionId) { current ->
                    current.copy(queuedPrompts = if (current.queuedPrompts.any { it.id == queued.id }) current.queuedPrompts else current.queuedPrompts + queued)
                }
            } catch (e: Exception) {
                // Restore draft on failure. A chip never took the draft, so
                // there is nothing to give back.
                if (clearComposer) {
                    drafts.queueSettled(sessionId, pending)
                    drafts.giveBack(sessionId, prompt, attachments)
                    drafts.noteUnsent(sessionId, pending)
                }
                deps.markError(sessionId, "Not queued. " + (e.message ?: "Check the connection and try again."))
            }
        }
    }

    /** Discard staged prompt from server (DELETE /api/sessions/:id/queue). */
    fun deleteQueuedPrompt(sessionId: String, queueId: String) {
        val q = chats.get(sessionId).queuedPrompts.firstOrNull { it.id == queueId } ?: return
        scope.launch {
            try {
                withContext(Dispatchers.IO) { apiFor(sessionId).deleteQueuedPrompt(sessionId, q.id) }
                chats.update(sessionId) { it.copy(queuedPrompts = it.queuedPrompts.filterNot { p -> p.id == q.id }) }
            } catch (e: Exception) {
                if (e is CancellationException) throw e
                deps.markError(sessionId, "Queued message not removed. " + (e.message ?: "Check the connection and try again."))
            }
        }
    }

    /** Pop queued prompt back into composer for editing. */
    fun editQueuedPrompt(sessionId: String, queueId: String) {
        val session = chats.get(sessionId)
        val q = session.queuedPrompts.firstOrNull { it.id == queueId } ?: return
        scope.launch {
            val attachments: List<ImageAttachment>
            try {
                // Decoded first: a damaged image must not cost the user the queued prompt.
                attachments =
                    q.attachments.map {
                        ImageAttachment(
                            id = UUID.randomUUID().toString(),
                            bytes = android.util.Base64.decode(it.data_, android.util.Base64.DEFAULT),
                            mimeType = it.mime_type,
                        )
                    }
                withContext(Dispatchers.IO) { apiFor(sessionId).deleteQueuedPrompt(sessionId, q.id) }
            } catch (e: Exception) {
                if (e is CancellationException) throw e
                deps.markError(sessionId, "Queued message not opened for editing. " + (e.message ?: "Check the connection and try again."))
                return@launch
            }
            loadQueuedPrompt(sessionId)
            chats.update(sessionId) { current ->
                current.copy(
                    queuedPrompts = current.queuedPrompts.filterNot { p -> p.id == q.id },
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
            if (!deps.uploadDraftFiles(sessionId)) return@launch
            steerComposerPromptUploaded(sessionId)
        }
    }

    private fun steerComposerPromptUploaded(sessionId: String) {
        val session = chats.get(sessionId)
        val prompt = session.input.trim()
        if ((prompt.isEmpty() && session.attachments.isEmpty()) || !session.running) return
        if (!steering.add(sessionId)) return
        val clientMessageId = drafts.clientMessageIdFor(sessionId, prompt, session.attachments)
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
                contextFiles = deps.mentionPathsFor(prompt),
                clientMessageId = clientMessageId,
            )
        // Snapshot the draft so only this text is cleared on success; any
        // newer typing meanwhile is the user's newer draft and stays.
        val typedInput = session.input
        scope.launch {
            try {
                deps.sendWithRetry(sessionId) { it.steerRun(sessionId, body) }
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
                if (cleared) drafts.markSentClear(sessionId)
                drafts.flushDraft(sessionId)
                // The steered turn opens on the run hub with a full
                // turnStart payload; just keep this chat marked working
                // until it paints the bubble.
                if (deps.isStreaming(sessionId)) {
                    chats.update(sessionId) { it.copy(running = true) }
                    sessions.setStatus(sessionId, SessionStatus.Working)
                } else {
                    // The old run ended while the steer was on its way: nothing
                    // local would ever end a run marked here, so follow the new one.
                    chats.update(sessionId) { it.copy(running = false) }
                    deps.attachServerRun(sessionId)
                }
            } catch (e: Exception) {
                drafts.noteUnsent(sessionId, UnsentPrompt(prompt, session.attachments.map { it.id }, clientMessageId))
                deps.markError(sessionId, "Couldn't steer the run: " + (e.message ?: "steer failed"))
            } finally {
                steering.remove(sessionId)
            }
        }
    }

    /** Steer active turn immediately with the queued prompt (POST /api/sessions/:id/steer/:queueId). */
    fun steerQueuedPrompt(sessionId: String, queueId: String) {
        val q = chats.get(sessionId).queuedPrompts.firstOrNull { it.id == queueId } ?: return
        scope.launch {
            try {
                withContext(Dispatchers.IO) { apiFor(sessionId).steerQueued(sessionId, q.id) }
                // The server popped the card; its queueUpdated follow and
                // the full turnStart payload paint the rest.
                chats.update(sessionId) { it.copy(queuedPrompts = it.queuedPrompts.filterNot { p -> p.id == q.id }, running = true) }
                sessions.setStatus(sessionId, SessionStatus.Working)
                if (!deps.isStreaming(sessionId)) {
                    // No local stream (a fresh send-now run, or the old
                    // stream ended): attach so the replay paints the bubble.
                    chats.update(sessionId) { it.copy(running = false) }
                    deps.attachServerRun(sessionId)
                }
            } catch (_: Exception) {
                // Gone server-side (another device drained or deleted it):
                // drop the stale card and let the queue refetch settle it.
                chats.update(sessionId) { it.copy(queuedPrompts = it.queuedPrompts.filterNot { p -> p.id == q.id }) }
                loadQueuedPrompt(sessionId)
            }
        }
    }
}
