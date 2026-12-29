package com.console.mobile.data.repo

import com.console.mobile.data.store.ChatStateHolder
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch

/**
 * Turns finished takes into draft text. The server transcribes; the result is
 * added to the draft of the chat the take was recorded in, whether or not that
 * chat is still on screen when it arrives.
 */
class DictationRepository(
    private val authRepo: AuthRepository,
    private val chatRepo: ChatRepository,
    private val chats: ChatStateHolder,
    private val scope: CoroutineScope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate),
) {
    private val _transcribing = MutableStateFlow<Set<String>>(emptySet())

    /** Chats with a take still being transcribed. */
    val transcribing: StateFlow<Set<String>> = _transcribing.asStateFlow()

    private val _errors = MutableStateFlow<Map<String, String>>(emptyMap())

    /** The last failure per chat, kept until its composer has shown it. */
    val errors: StateFlow<Map<String, String>> = _errors.asStateFlow()

    fun clearError(sessionId: String) {
        _errors.update { it - sessionId }
    }

    fun transcribe(
        sessionId: String,
        serverId: String?,
        audio: ByteArray,
    ) {
        clearError(sessionId)
        chatRepo.forgetSentAs(sessionId)
        _transcribing.update { it + sessionId }
        scope.launch {
            try {
                val text =
                    authRepo
                        .transcribeStt(serverId ?: error("No server is saved"), audio, "dictation.m4a", "audio/mp4")
                        .trim()
                val target = chatRepo.sentAs(sessionId)
                if (text.isEmpty()) {
                    _errors.update { it + (target to "I couldn't hear anything — try again.") }
                } else {
                    // Added to the draft as it stands now: typing during the wait must survive.
                    val draft = chats.get(target).input
                    chatRepo.setInput(target, if (draft.isBlank()) text else "$draft $text")
                }
            } catch (e: Exception) {
                val reason = e.message.orEmpty().ifBlank { "Couldn't reach the server." }
                _errors.update { it + (chatRepo.sentAs(sessionId) to "Transcription failed: $reason") }
            } finally {
                _transcribing.update { it - sessionId }
            }
        }
    }
}
