package com.console.mobile.feature.chat

import android.Manifest
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import com.console.mobile.AppContainer
import com.console.mobile.core.audio.DictationRecorder
import com.console.mobile.core.audio.MAX_RECORD_SECONDS
import com.console.mobile.data.store.collectFor
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/**
 * What the dictation button paints. [elapsedSecs]/[levels] tick at ~18 Hz
 * while recording; they live in [DictationState] (not in the composer) so
 * only the button subtree recomposes on each tick. The on/off flags are
 * cheap reads, kept alongside so the button takes one parameter.
 */
data class DictationUiState(
    val enabled: Boolean,
    val recording: Boolean,
    val transcribing: Boolean,
    val elapsedSecs: Int,
    val levels: List<Float>,
)

/**
 * Speech-to-text dictation for one chat: recorder, permission, ticker and
 * transcribe call. State lives here, keyed by session, instead of in the
 * composer body - the composer only reads [uiState] (for the button and
 * the error line) plus the recording/transcribing flags (for padding).
 *
 * The 55 ms level ticker writes only into this holder; nothing in the
 * text field observes it, so typing does not recompose per tick.
 */
class DictationState internal constructor(
    private val chatServer: String?,
    private val recorder: DictationRecorder,
    private val scope: kotlinx.coroutines.CoroutineScope,
    private val currentDraft: () -> String,
    private val onTranscript: (String) -> Unit,
) {
    var recording by mutableStateOf(false)
        private set
    var transcribing by mutableStateOf(false)
        private set
    var error by mutableStateOf<String?>(null)
        private set
    /** Enabled = the chat server has a speech-to-text credential. */
    var enabled by mutableStateOf(false)
        private set

    private var elapsedSecs by mutableIntStateOf(0)
    private var levels by mutableStateOf<List<Float>>(emptyList())
    private var level by mutableStateOf(0.02f)

    /** Reads the ticking level state; only the button subtree should call this. */
    val uiState: DictationUiState
        get() = DictationUiState(enabled, recording, transcribing, elapsedSecs, levels)

    internal fun setEnabled(value: Boolean) {
        enabled = value
    }

    internal fun clearError() {
        error = null
    }

    internal fun fail(message: String) {
        error = message
    }

    internal fun tick(secs: Int, newLevel: Float) {
        elapsedSecs = secs
        level = newLevel
        levels = (levels + newLevel).takeLast(240)
    }

    internal fun amplitude(): Int = recorder.amplitude()

    internal fun smoothedLevel(target: Float): Float =
        if (target > level) level + (target - level) * 0.7f else level + (target - level) * 0.35f

    internal fun dispose() {
        recorder.cancel()
    }

    internal fun start() {
        error = null
        try {
            recorder.start()
            recording = true
            elapsedSecs = 0
            levels = emptyList()
            level = 0.02f
        } catch (e: Exception) {
            error = "Couldn't start recording. ${e.message.orEmpty().trim()} In Settings, allow microphone access for Console."
        }
    }
    internal fun finish() {
        recording = false
        val bytes =
            try {
                recorder.stop()
            } catch (e: Exception) {
                error = e.message ?: "Recording failed."
                levels = emptyList()
                level = 0.02f
                return
            }
        if (bytes.isEmpty()) {
            error = "Nothing was recorded — check the microphone and try again."
            levels = emptyList()
            level = 0.02f
            return
        }
        transcribing = true
        scope.launch {
            try {
                val text =
                    AppContainer.authRepository
                        .transcribeStt(
                            chatServer ?: error("No server is saved"),
                            bytes,
                            "dictation.m4a",
                            "audio/mp4",
                        ).trim()
                if (text.isEmpty()) {
                    error = "I couldn't hear anything — try again."
                } else {
                    // Append to the draft as it stands when the transcript
                    // lands, not the snapshot from when the take ended:
                    // typing during the wait must survive.
                    val draft = currentDraft()
                    val separator = if (draft.isBlank()) "" else " "
                    onTranscript((draft + separator + text).trimEnd())
                }
            } catch (e: Exception) {
                error = "Transcription failed: ${e.message.orEmpty().ifBlank { "Couldn't reach the server." }}"
            } finally {
                transcribing = false
                levels = emptyList()
                level = 0.02f
            }
        }
    }
    internal fun cancel() {
        recorder.cancel()
        recording = false
        elapsedSecs = 0
        levels = emptyList()
        level = 0.02f
    }
}

/**
 * Wires [DictationState] to composition: loads the STT status for the
 * chat's server, owns the permission launcher and the level ticker, and
 * keeps the screen on during a take. Returns the holder plus the mic-tap
 * action (granted → start, recording → finish, idle → ask permission).
 * Speech-to-text is enabled only when the server has a credential; the
 * status loads here, never only from Providers. The chat's own server
 * decides: its speech-to-text credential is the one that counts.
 */
@Composable
fun rememberDictationState(
    sessionId: String,
    chatServer: String?,
    currentDraft: () -> String,
    onTranscript: (String) -> Unit,
): Pair<DictationState, () -> Unit> {
    val authState by AppContainer.authStateHolder.slices.collectFor(chatServer)
    LaunchedEffect(authState.sttStatus, chatServer) {
        val id = chatServer
        if (authState.sttStatus == null && id != null) {
            AppContainer.authRepository.loadSttStatus(id)
        }
    }
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val recorder =
        remember(sessionId) {
            DictationRecorder(context.applicationContext)
        }
    val state =
        remember(sessionId, chatServer, recorder) {
            DictationState(chatServer, recorder, scope, currentDraft, onTranscript)
        }
    LaunchedEffect(authState.sttStatus) {
        state.setEnabled(authState.sttStatus?.configured == true)
    }
    // Dictation failures are transient: vanish after a few seconds like the
    // desktop banner instead of sitting under the composer forever. Re-keyed
    // on the message, so a newer failure restarts the countdown.
    LaunchedEffect(state.error) {
        if (state.error != null) {
            delay(5000)
            state.clearError()
        }
    }
    DisposableEffect(sessionId) {
        onDispose { state.dispose() }
    }
    // Keep the screen on while dictating (and while the take transcribes):
    // a long take would otherwise hit the phone's idle screen timeout.
    val keepScreenOn = state.recording || state.transcribing
    DisposableEffect(keepScreenOn) {
        var candidate: android.content.Context? = context
        var activity: android.app.Activity? = null
        while (candidate != null && activity == null) {
            if (candidate is android.app.Activity) {
                activity = candidate
            } else {
                candidate = (candidate as? android.content.ContextWrapper)?.baseContext
            }
        }
        if (keepScreenOn) {
            activity?.window?.addFlags(android.view.WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        }
        onDispose {
            activity?.window?.clearFlags(android.view.WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        }
    }
    val micPermission =
        rememberLauncherForActivityResult(
            ActivityResultContracts.RequestPermission(),
        ) { granted ->
            if (granted) {
                state.start()
            } else {
                state.fail("Microphone access denied. Allow it in Settings → Apps → Console → Permissions.")
            }
        }
    // The elapsed label ticks while a take runs; at 120s the take ends on its
    // own, since longer audio would exceed the server's 4 MB cap. The take
    // also samples the recorder's peak level here (~18 Hz) for the waveform:
    // smoothed fast-attack / slower-release so bars ramp through pauses.
    // Writes land only in [state], so the composer body does not recompose.
    LaunchedEffect(state.recording) {
        if (!state.recording) return@LaunchedEffect
        val startedAt = System.currentTimeMillis()
        while (true) {
            delay(55)
            val secs = ((System.currentTimeMillis() - startedAt) / 1000).toInt()
            val target = (state.amplitude() / 32767f * 1.8f).coerceIn(0.02f, 1f)
            state.tick(secs, state.smoothedLevel(target))
            if (secs >= MAX_RECORD_SECONDS) {
                state.finish()
                break
            }
        }
    }
    val requestMic: () -> Unit = {
        if (state.recording) {
            state.finish()
        } else if (!state.transcribing) {
            micPermission.launch(Manifest.permission.RECORD_AUDIO)
        }
    }
    return state to requestMic
}

