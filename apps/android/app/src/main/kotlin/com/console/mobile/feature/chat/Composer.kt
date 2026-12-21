package com.console.mobile.feature.chat

import androidx.compose.animation.core.FastOutSlowInEasing
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.exclude
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.console.mobile.AppContainer
import com.console.mobile.SharedNative
import com.console.mobile.core.chat.isNewChatId
import com.console.mobile.core.util.ComposerTrigger
import com.console.mobile.core.util.SEARCH_DEBOUNCE_MS
import com.console.mobile.core.util.detectComposerTrigger
import com.console.mobile.core.util.filterChatRefs
import com.console.mobile.core.util.parseFileMentions
import com.console.mobile.core.util.sessionSlug
import com.console.mobile.data.store.collectFor
import com.console.mobile.ui.components.FileIcon
import com.console.mobile.ui.components.common.new.BlurredBottomBar
import com.console.mobile.ui.theme.NewTheme
import java.util.UUID
import console.v1.FileSearchResult
import console.v1.SessionListItem
import console.v1.SlashCommandInfo
import io.github.lyxnx.compose.ui.tablericons.TablerIcons
import io.github.lyxnx.compose.ui.tablericons.outline.ArrowUp
import io.github.lyxnx.compose.ui.tablericons.outline.AlertTriangle
import io.github.lyxnx.compose.ui.tablericons.outline.Folder
import io.github.lyxnx.compose.ui.tablericons.outline.MessageChatbot
import io.github.lyxnx.compose.ui.tablericons.outline.Microphone
import io.github.lyxnx.compose.ui.tablericons.outline.PlayerStop
import io.github.lyxnx.compose.ui.tablericons.outline.Plus
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.launch
import kotlin.math.roundToInt

/**
 * Port of components/chat/composer (composer + composer-input).
 * Multiline input with a send/stop button, image attach, and the
 * slash-command / @file autocomplete. The chips below live in
 * [ComposerBottomStrip], attachments in [ComposerAttachments].
 */
@Composable
fun Composer(
    sessionId: String,
    value: String,
    onChange: (String) -> Unit,
    running: Boolean,
    projectLocked: Boolean,
    onAddProject: (String?) -> Unit,
    onConnectGithub: () -> Unit = {},
    topBanner: (@Composable () -> Unit)? = null,
    onSend: () -> Unit,
    onSteer: () -> Unit,
    onStop: () -> Unit,
) {
    val chatSessions by AppContainer.chatStateHolder.sessions.collectAsStateWithLifecycle()
    val attachments = chatSessions[sessionId]?.attachments ?: emptyList()
    val pendingFilesForSend = chatSessions[sessionId]?.pendingFiles ?: emptyList()
    // Files still uploading (or failed) hold placeholder mentions: sending now
    // would name files the server has not stored, so the send button waits.
    val uploadsSettled =
        attachments.none { it.uploading } &&
            (chatSessions[sessionId]?.uploadingMentions ?: emptySet()).isEmpty() &&
            (chatSessions[sessionId]?.failedMentions ?: emptySet()).isEmpty()
    val canSend =
        uploadsSettled &&
            (value.trim().isNotEmpty() || attachments.isNotEmpty() || pendingFilesForSend.isNotEmpty())
    val sessionViews by AppContainer.sessionStateHolder.views.collectAsStateWithLifecycle()
    val projectState by AppContainer.projectStateHolder.state.collectAsStateWithLifecycle()
    val providerState by AppContainer.providerStateHolder
        .flowFor(
            AppContainer.chatServerRouter.serverOrDefault(sessionId),
        ).collectAsStateWithLifecycle(
            com.console.mobile.data.store
                .ProviderState(),
        )
    val sessionCwd = sessionViews[sessionId]?.sessionCwd
    val projectRoot =
        projectState
            .projectsForChat(sessionId, AppContainer.chatServerRouter.serverOrDefault(sessionId))
            .firstOrNull { p ->
                sessionCwd !=
                    null &&
                    (p.path == sessionCwd || sessionCwd.startsWith(p.path + "/"))
            }?.path
            ?: sessionCwd
    // Speech-to-text dictation. Enabled only when the server has a
    // credential; the status loads at app start, never only from Providers.
    // The chat's own server decides: its speech-to-text credential is the one that counts.
    val chatServer = AppContainer.chatServerRouter.serverOrDefault(sessionId)
    val authState by AppContainer.authStateHolder.slices.collectFor(chatServer)
    androidx.compose.runtime.LaunchedEffect(authState.sttStatus, chatServer) {
        val id = chatServer
        if (authState.sttStatus == null && id != null) {
            AppContainer.authRepository.loadSttStatus(id)
        }
    }
    val dictationEnabled = authState.sttStatus?.configured == true
    var dictationRecording by remember(sessionId) { mutableStateOf(false) }
    var dictationTranscribing by remember(sessionId) { mutableStateOf(false) }
    var dictationElapsedSecs by remember(sessionId) { mutableStateOf(0) }
    var dictationLevels by remember(sessionId) { mutableStateOf<List<Float>>(emptyList()) }
    var dictationLevel by remember(sessionId) { mutableStateOf(0.02f) }
    var dictationError by remember(sessionId) { mutableStateOf<String?>(null) }
    // Dictation failures are transient: vanish after a few seconds like the
    // desktop banner instead of sitting under the composer forever. Re-keyed
    // on the message, so a newer failure restarts the countdown.
    androidx.compose.runtime.LaunchedEffect(dictationError) {
        if (dictationError != null) {
            kotlinx.coroutines.delay(5000)
            dictationError = null
        }
    }
    val context = androidx.compose.ui.platform.LocalContext.current
    val scope = rememberCoroutineScope()
    val recorder =
        remember(sessionId) {
            com.console.mobile.core.audio
                .DictationRecorder(context.applicationContext)
        }
    androidx.compose.runtime.DisposableEffect(sessionId) {
        onDispose { recorder.cancel() }
    }
    // Keep the screen on while dictating (and while the take transcribes):
    // a long take would otherwise hit the phone's idle screen timeout.
    val keepScreenOn = dictationRecording || dictationTranscribing
    androidx.compose.runtime.DisposableEffect(keepScreenOn) {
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

    fun startDictation() {
        dictationError = null
        try {
            recorder.start()
            dictationRecording = true
            dictationElapsedSecs = 0
            dictationLevels = emptyList()
            dictationLevel = 0.02f
        } catch (e: Exception) {
            dictationError = "Couldn't start recording. ${e.message.orEmpty().trim()} In Settings, allow microphone access for Console."
        }
    }

    fun finishDictation() {
        dictationRecording = false
        val bytes =
            try {
                recorder.stop()
            } catch (e: Exception) {
                dictationError = e.message ?: "Recording failed."
                dictationLevels = emptyList()
                dictationLevel = 0.02f
                return
            }
        if (bytes.isEmpty()) {
            dictationError = "Nothing was recorded — check the microphone and try again."
            dictationLevels = emptyList()
            dictationLevel = 0.02f
            return
        }
        dictationTranscribing = true
        val draft = value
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
                    dictationError = "I couldn't hear anything — try again."
                } else {
                    val separator = if (draft.isBlank()) "" else " "
                    onChange((draft + separator + text).trimEnd())
                }
            } catch (e: Exception) {
                dictationError = "Transcription failed: ${e.message.orEmpty().ifBlank { "Couldn't reach the server." }}"
            } finally {
                dictationTranscribing = false
                dictationLevels = emptyList()
                dictationLevel = 0.02f
            }
        }
    }
    fun cancelDictation() {
        recorder.cancel()
        dictationRecording = false
        dictationElapsedSecs = 0
        dictationLevels = emptyList()
        dictationLevel = 0.02f
    }

    val micPermission =
        androidx.activity.compose.rememberLauncherForActivityResult(
            androidx.activity.result.contract.ActivityResultContracts
                .RequestPermission(),
        ) { granted ->
            if (granted) {
                startDictation()
            } else {
                dictationError = "Microphone access denied. Allow it in Settings → Apps → Console → Permissions."
            }
        }
    // The elapsed label ticks while a take runs; at 120s the take ends on its
    // own, since longer audio would exceed the server's 4 MB cap. The take
    // also samples the recorder's peak level here (~18 Hz) for the waveform:
    // smoothed fast-attack / slower-release so bars ramp through pauses.
    androidx.compose.runtime.LaunchedEffect(dictationRecording) {
        if (!dictationRecording) return@LaunchedEffect
        val startedAt = System.currentTimeMillis()
        while (true) {
            kotlinx.coroutines.delay(55)
            val secs = ((System.currentTimeMillis() - startedAt) / 1000).toInt()
            dictationElapsedSecs = secs
            val target = (recorder.amplitude() / 32767f * 1.8f).coerceIn(0.02f, 1f)
            dictationLevel =
                if (target > dictationLevel) {
                    dictationLevel + (target - dictationLevel) * 0.7f
                } else {
                    dictationLevel + (target - dictationLevel) * 0.35f
                }
            dictationLevels = (dictationLevels + dictationLevel).takeLast(240)
            if (secs >= com.console.mobile.core.audio.MAX_RECORD_SECONDS) {
                finishDictation()
                break
            }
        }
    }

    var fieldValue by remember(sessionId) { mutableStateOf(TextFieldValue(text = value, selection = TextRange(value.length))) }
    if (fieldValue.text != value) {
        fieldValue = fieldValue.copy(text = value, selection = TextRange(minOf(fieldValue.selection.start, value.length)))
    }
    // Paths inserted from the autocomplete popup. Only these count as
    // confirmed chips for atomic backspace — freshly typed `@query` text
    // (even when it parses as a mention) keeps char-by-char deletion.
    var confirmedPaths by remember(sessionId) { mutableStateOf(setOf<String>()) }
    var confirmedSkills by remember(sessionId) { mutableStateOf(setOf<String>()) }
    var confirmedChatRefs by remember(sessionId) { mutableStateOf(setOf<String>()) }
    var confirmedModelRefs by remember(sessionId) { mutableStateOf(setOf<String>()) }
    var confirmedModelProviders by remember(sessionId) { mutableStateOf<Map<String, String>>(emptyMap()) }
    // Upload states for pick-time file chips: in-flight mentions show a
    // spinner pill, failed ones a red chip you can delete.
    val uploadingMentions by AppContainer.chatStateHolder.sessions
        .map { it[sessionId]?.uploadingMentions ?: emptySet() }
        .collectAsStateWithLifecycle(initialValue = emptySet())
    val failedMentions by AppContainer.chatStateHolder.sessions
        .map { it[sessionId]?.failedMentions ?: emptySet() }
        .collectAsStateWithLifecycle(initialValue = emptySet())
    val uploadPercent by AppContainer.chatStateHolder.sessions
        .map { it[sessionId]?.uploadPercent ?: emptyMap() }
        .collectAsStateWithLifecycle(initialValue = emptyMap())
    var fieldCoordinates by remember { mutableStateOf<LayoutCoordinates?>(null) }
    val trigger = remember(fieldValue) { detectComposerTrigger(fieldValue.text, fieldValue.selection.start) }
    // Accent-wash styling for @-mention ranges (desktop file_mention_chip parity).
    // The in-progress autocomplete query keeps its raw `@query` text — only
    // confirmed mentions (picked from the popup) collapse to filename pills.
    val confirmedMentions =
        remember(fieldValue.text, trigger) {
            val all = parseFileMentions(fieldValue.text)
            val t = trigger
            if (t is ComposerTrigger.Mention) {
                val cursor = fieldValue.selection.start
                all.filterNot { it.range.first < cursor && it.range.last + 1 > t.start }
            } else {
                all
            }
        }
    val confirmedSkillMentions =
        remember(fieldValue.text, trigger, confirmedSkills) {
            val all =
                com.console.mobile.core.util
                    .parseSkillMentions(fieldValue.text)
                    .filter { it.name in confirmedSkills }
            val t = trigger
            if (t is ComposerTrigger.Slash) {
                val cursor = fieldValue.selection.start
                all.filterNot { it.range.first < cursor && it.range.last + 1 > t.start }
            } else {
                all
            }
        }
    val confirmedChatMentions =
        remember(fieldValue.text, trigger, confirmedChatRefs) {
            val all =
                com.console.mobile.core.util
                    .parseChatMentions(fieldValue.text)
                    .filter { it.slug in confirmedChatRefs }
            val t = trigger
            if (t is ComposerTrigger.Chat) {
                val cursor = fieldValue.selection.start
                all.filterNot { it.range.first < cursor && it.range.last + 1 > t.start }
            } else {
                all
            }
        }
    val mentionVisual =
        remember(fieldValue.text, confirmedMentions, confirmedSkillMentions, confirmedChatMentions, confirmedModelProviders, uploadingMentions, failedMentions, uploadPercent) {
            val modelMentions =
                com.console.mobile.core.util
                    .parseModelMentions(fieldValue.text)
                    .map { it.copy(provider = confirmedModelProviders[it.modelId]) }
            buildMentionVisual(
                fieldValue.text,
                confirmedMentions,
                confirmedSkillMentions,
                confirmedChatMentions,
                modelMentions,
                uploadingMentions,
                failedMentions,
                uploadPercent,
            )
        }

    var slashCommands by remember(sessionId) { mutableStateOf<List<SlashCommandInfo>>(emptyList()) }
    LaunchedEffect(sessionId, trigger is ComposerTrigger.Slash) {
        if (trigger is ComposerTrigger.Slash && slashCommands.isEmpty()) {
            slashCommands = AppContainer.assistRepository.listSlashCommands(sessionId, chatServer)
        }
    }
    var chatRefSessions by remember(sessionId) { mutableStateOf<List<SessionListItem>>(emptyList()) }
    LaunchedEffect(sessionId, trigger is ComposerTrigger.Chat) {
        if (chatRefSessions.isEmpty() || trigger is ComposerTrigger.Chat) {
            chatRefSessions =
                AppContainer.assistRepository.listChatRefs(
                    sessionId,
                    projectId = sessionViews[sessionId]?.projectId,
                    cwd = sessionCwd,
                    newChatServerId = chatServer,
                )
        }
    }
    var mentionResults by remember { mutableStateOf<List<FileSearchResult>>(emptyList()) }
    LaunchedEffect(trigger) {
        val t = trigger
        if (t is ComposerTrigger.Mention) {
            delay(SEARCH_DEBOUNCE_MS)
            mentionResults = AppContainer.assistRepository.searchMentionFiles(sessionId, t.query, projectRoot, chatServer)
        } else {
            mentionResults = emptyList()
        }
    }

    fun applySuggestion(
        insert: String,
        replaceFrom: Int,
    ) {
        val current = fieldValue.text
        val cursor = fieldValue.selection.start.coerceIn(0, current.length)
        val newText = current.substring(0, replaceFrom) + insert + current.substring(cursor)
        fieldValue = TextFieldValue(text = newText, selection = TextRange(replaceFrom + insert.length))
        onChange(newText)
    }

    fun applyChatSuggestion(
        session: SessionListItem,
        replaceFrom: Int,
    ) {
        val slug = sessionSlug(session).ifBlank { session.id }
        confirmedChatRefs = confirmedChatRefs + slug
        applySuggestion("\$$slug ", replaceFrom)
    }

    fun applyFileSuggestion(
        file: console.v1.FileSearchResult,
        replaceFrom: Int,
    ) {
        val path = if (file.is_dir && !file.relative_path.endsWith('/')) "${file.relative_path}/" else file.relative_path
        confirmedPaths = confirmedPaths + path
        applySuggestion("@$path ", replaceFrom)
    }

    fun applyModelSuggestion(
        provider: String,
        modelId: String,
        replaceFrom: Int,
    ) {
        confirmedModelRefs = confirmedModelRefs + modelId
        confirmedModelProviders = confirmedModelProviders + (modelId to provider)
        applySuggestion("#" + modelId + " ", replaceFrom)
    }

    fun applySkillSuggestion(
        command: SlashCommandInfo,
        replaceFrom: Int,
    ) {
        confirmedSkills = confirmedSkills + command.name
        applySuggestion("/${command.name} ", replaceFrom)
    }

    // Collapsed to a one-line pill until the field is focused. Things the composer
    // launches (sheets, the image picker) steal window focus; [hold] keeps it open
    // for as long as they are showing so it doesn't fold up underneath them.
    val hold = remember { ComposerHold() }
    val pickImages =
        rememberAttachmentPicker(sessionId, hold) { path ->
            // Uploaded mentions count as confirmed chips: atomic backspace.
            confirmedPaths = confirmedPaths + path
        }
    val focusRequester = remember { FocusRequester() }
    val focusManager = LocalFocusManager.current
    val keyboard = LocalSoftwareKeyboardController.current
    val focusRequest by AppContainer.chatStateHolder.sessions
        .map { it[sessionId]?.focusRequest ?: 0 }
        .collectAsStateWithLifecycle(initialValue = 0)
    // The user's intent, not raw focus. A sheet or the picker steals window focus,
    // which would otherwise look like "the user left"; focus changes seen while
    // something is held are ignored, so intent survives and is restored after.
    var wantsOpen by remember(sessionId) { mutableStateOf(false) }
    // The composer's openness follows the keyboard's own animated height, so the
    // two move together instead of one after the other. The reference is the
    // tallest keyboard seen (a plain holder, not state: it is only read here).
    val density = androidx.compose.ui.platform.LocalDensity.current
    val imeBottomPx =
        androidx.compose.foundation.layout.WindowInsets.ime
            .getBottom(density)
    val imeRef = remember { intArrayOf(with(density) { DEFAULT_IME_HEIGHT_DP.dp.roundToPx() }) }
    if (imeBottomPx > imeRef[0]) imeRef[0] = imeBottomPx
    val imeOpen = imeBottomPx > 0
    val imeOpenNow = androidx.compose.runtime.rememberUpdatedState(imeOpen)

    fun focusField() {
        try {
            focusRequester.requestFocus()
            keyboard?.show()
        } catch (_: Exception) {
            // Not attached yet; the next tap will do it.
        }
    }
    LaunchedEffect(focusRequest) {
        if (focusRequest > 0) {
            // Consume the one-shot request so reopening a draft never refocuses.
            AppContainer.chatRepository.consumeFocusRequest(sessionId)
            fieldValue = fieldValue.copy(selection = TextRange(fieldValue.text.length))
            wantsOpen = true
            // The chip row is removed in the same state update that bumps this
            // counter; request focus after that composition settles.
            kotlinx.coroutines.android.awaitFrame()
            focusField()
        }
    }
    // Open for reasons other than the keyboard: a sheet/picker is showing, focus
    // is coming back to the field after one closed (the keyboard has not started
    // yet), or the field is focused with no on-screen keyboard (hardware keyboard).
    var restoring by remember { mutableStateOf(false) }
    var focusedWithoutIme by remember(sessionId) { mutableStateOf(false) }
    LaunchedEffect(wantsOpen) {
        if (wantsOpen) {
            kotlinx.coroutines.delay(400)
            focusedWithoutIme = !imeOpenNow.value
        } else {
            focusedWithoutIme = false
        }
    }
    val pinnedOpen = hold.held || restoring || focusedWithoutIme
    // Short and only for the cases the keyboard is not driving.
    val pinned by animateFloatAsState(
        targetValue = if (pinnedOpen) 1f else 0f,
        animationSpec = tween(durationMillis = 50, easing = FastOutSlowInEasing),
        label = "composerPinned",
    )
    // One value drives every part of the morph (corner, heights, strips), so they
    // can never drift out of step with each other.
    val expansion = maxOf(pinned, imeExpansion(imeBottomPx, imeRef[0]))

    // Back (or any keyboard dismissal) hides the IME without taking focus from the
    // field, so focus alone would leave the field "wanting" the composer open.
    // Reset intent on the visible -> hidden transition only: right after a tap the
    // keyboard is still on its way up and also reads as hidden, which must not
    // count as a close. A held composer (sheet/picker) hides it on purpose.
    var imeWasVisible by remember { mutableStateOf(false) }
    LaunchedEffect(imeOpen) {
        if (imeWasVisible && !imeOpen && !hold.held) {
            wantsOpen = false
            focusManager.clearFocus()
        }
        imeWasVisible = imeOpen
    }
    val onFieldFocusChange: (Boolean) -> Unit = { hasFocus ->
        if (!hold.held) wantsOpen = hasFocus
    }
    // Whatever was holding the composer open has closed; if the user was typing,
    // hand focus back so they are typing again rather than facing a stale pill.
    LaunchedEffect(hold.held) {
        if (!hold.held && wantsOpen) {
            restoring = true
            try {
                focusField()
                // Bridges the gap until the keyboard's own animation takes over.
                kotlinx.coroutines.delay(500)
            } finally {
                restoring = false
            }
        }
    }
    // Sending is the end of composing: fold back to the pill so the reply has room.
    val sendAndCollapse = {
        wantsOpen = false
        focusManager.clearFocus()
        onSend()
    }
    val steerAndCollapse = {
        wantsOpen = false
        focusManager.clearFocus()
        onSteer()
    }

    // ime minus nav bars: Scaffold already pads the nav bar, so only lift
    // by the keyboard itself — otherwise the gap doubles when typing.
    CompositionLocalProvider(LocalComposerHold provides hold) {
        BlurredBottomBar(
            modifier =
                Modifier
                    .windowInsetsPadding(WindowInsets.ime.exclude(WindowInsets.navigationBars)),
        ) {
            Column(
                modifier =
                    Modifier
                        .fillMaxWidth()
                        .padding(horizontal = 10.dp)
                        .padding(top = 8.dp, bottom = 8.dp),
            ) {
                if (topBanner != null) topBanner()
                // Kept in composition while collapsed (just zero-height) so a sheet it owns
                // and its loaded branch list survive the composer folding up.
                // Project and branch are only chosen before the first message, so the strip is gone after.
                if (!projectLocked) {
                    Collapsible(progress = expansion, anchorBottom = true, modifier = Modifier.fillMaxWidth()) {
                        ComposerTopStrip(
                            sessionId = sessionId,
                            running = running,
                            projectLocked = projectLocked,
                            onAddProject = onAddProject,
                            onConnectGithub = onConnectGithub,
                        )
                    }
                }
                // Attachments are content, not configuration, so they stay visible collapsed.
                if (attachments.isNotEmpty()) {
                    AttachmentStrip(sessionId = sessionId, attachments = attachments)
                }
                val pendingFiles = chatSessions[sessionId]?.pendingFiles ?: emptyList()
                if (pendingFiles.isNotEmpty()) {
                    PendingFileStrip(sessionId = sessionId, files = pendingFiles)
                }
                ComposerInput(
                    value = value,
                    fieldValue = fieldValue,
                    mentionVisual = mentionVisual,
                    onFieldValueChange = paste@{ new ->
                        val pasted = insertedText(fieldValue, new)
                        if (pasted != null && !isNewChatId(sessionId) && SharedNative.isLargePaste(pasted.second)) {
                            val (at, text) = pasted
                            val placeholder = "pasted_" + UUID.randomUUID().toString().take(8)
                            val token = "@$placeholder "
                            val collapsed = fieldValue.text.substring(0, at) + token + fieldValue.text.substring(at)
                            fieldValue = TextFieldValue(text = collapsed, selection = TextRange(at + token.length))
                            onChange(collapsed)
                            AppContainer.chatRepository.uploadLargePaste(sessionId, placeholder, text) { path ->
                                confirmedPaths = confirmedPaths + path
                            }
                            return@paste
                        }
                        // Chip-atomic backspace: a single delete ending inside a
                        // confirmed mention removes the whole `@path` instead of
                        // one character (which would drop back to plain text).
                        // Freshly typed queries are never confirmed, so typing
                        // keeps char-by-char deletion.
                        val old = fieldValue
                        var nextText = new.text
                        var nextSelection: TextRange? = null
                        if (old.selection.collapsed &&
                            new.selection.collapsed &&
                            new.text.length == old.text.length - 1 &&
                            new.selection.start + 1 == old.selection.start
                        ) {
                            val deletedAt = new.selection.start
                            if (deletedAt >= 0 &&
                                deletedAt < old.text.length &&
                                old.text.removeRange(deletedAt, deletedAt + 1) == new.text
                            ) {
                                val mentions = parseFileMentions(old.text)
                                val skills =
                                    com.console.mobile.core.util
                                        .parseSkillMentions(old.text)
                                val chats =
                                    com.console.mobile.core.util
                                        .parseChatMentions(old.text)
                                val models =
                                    com.console.mobile.core.util
                                        .parseModelMentions(old.text)
                                var targetStart: Int? = null
                                var targetEnd: Int? = null
                                var targetModel: com.console.mobile.core.util.ModelMention? = null

                                val modelTarget =
                                    models.firstOrNull { deletedAt in it.range && it.modelId in confirmedModelRefs }
                                        ?: if (old.text[deletedAt].isWhitespace()) {
                                            models.firstOrNull {
                                                it.range.last + 1 == deletedAt &&
                                                    it.modelId in confirmedModelRefs
                                            }
                                        } else {
                                            null
                                        }
                                if (modelTarget != null) {
                                    targetStart = modelTarget.range.first
                                    targetEnd =
                                        if (old.text[deletedAt].isWhitespace() &&
                                            modelTarget.range.last + 1 == deletedAt
                                        ) {
                                            deletedAt + 1
                                        } else {
                                            modelTarget.range.last + 1
                                        }
                                    targetModel = modelTarget
                                }

                                val fileTarget =
                                    mentions.firstOrNull { deletedAt in it.range && it.path in confirmedPaths }
                                        ?: if (old.text[deletedAt].isWhitespace()) {
                                            mentions.firstOrNull {
                                                it.range.last + 1 == deletedAt &&
                                                    it.path in confirmedPaths
                                            }
                                        } else {
                                            null
                                        }
                                if (fileTarget != null) {
                                    targetStart = fileTarget.range.first
                                    targetEnd =
                                        if (old.text[deletedAt].isWhitespace() &&
                                            fileTarget.range.last + 1 == deletedAt
                                        ) {
                                            deletedAt + 1
                                        } else {
                                            fileTarget.range.last + 1
                                        }
                                } else {
                                    val skillTarget =
                                        skills.firstOrNull { deletedAt in it.range && it.name in confirmedSkills }
                                            ?: if (old.text[deletedAt].isWhitespace()) {
                                                skills.firstOrNull {
                                                    it.range.last + 1 == deletedAt &&
                                                        it.name in confirmedSkills
                                                }
                                            } else {
                                                null
                                            }
                                    if (skillTarget != null) {
                                        targetStart = skillTarget.range.first
                                        targetEnd =
                                            if (old.text[deletedAt].isWhitespace() &&
                                                skillTarget.range.last + 1 == deletedAt
                                            ) {
                                                deletedAt + 1
                                            } else {
                                                skillTarget.range.last + 1
                                            }
                                    } else {
                                        val chatTarget =
                                            chats.firstOrNull { deletedAt in it.range && it.slug in confirmedChatRefs }
                                                ?: if (old.text[deletedAt].isWhitespace()) {
                                                    chats.firstOrNull {
                                                        it.range.last + 1 == deletedAt &&
                                                            it.slug in confirmedChatRefs
                                                    }
                                                } else {
                                                    null
                                                }
                                        if (chatTarget != null) {
                                            targetStart = chatTarget.range.first
                                            targetEnd =
                                                if (old.text[deletedAt].isWhitespace() &&
                                                    chatTarget.range.last + 1 == deletedAt
                                                ) {
                                                    deletedAt + 1
                                                } else {
                                                    chatTarget.range.last + 1
                                                }
                                        }
                                    }
                                }

                                if (targetModel != null) confirmedModelRefs = confirmedModelRefs - targetModel.modelId
                                if (targetModel != null) confirmedModelProviders = confirmedModelProviders - targetModel.modelId
                                if (targetStart != null && targetEnd != null) {
                                    nextText = old.text.removeRange(targetStart, targetEnd)
                                    nextSelection = TextRange(targetStart)
                                }
                            }
                        }
                        // Prune confirmations whose text is gone.
                        confirmedPaths = confirmedPaths.filter { "@$it" in nextText }.toSet()
                        confirmedSkills = confirmedSkills.filter { "/$it" in nextText }.toSet()
                        confirmedChatRefs = confirmedChatRefs.filter { "\$$it" in nextText }.toSet()
                        confirmedModelRefs = confirmedModelRefs.filter { "#" + it in nextText }.toSet()
                        confirmedModelProviders = confirmedModelProviders.filterKeys { it in confirmedModelRefs }
                        // Pending upload mentions track their placeholder text too: a
                        // deleted chip must not block send or poison a later upload.
                        AppContainer.chatStateHolder.update(sessionId) { current ->
                            current.copy(
                                uploadingMentions = current.uploadingMentions.filter { "@$it" in nextText }.toSet(),
                                failedMentions = current.failedMentions.filter { "@$it" in nextText }.toSet(),
                            )
                        }
                        fieldValue =
                            if (nextSelection != null) {
                                TextFieldValue(text = nextText, selection = nextSelection)
                            } else {
                                new
                            }
                        onChange(nextText)
                    },
                    onCoordinatesChange = { fieldCoordinates = it },
                    attach = { pickImages() },
                    sessionId = sessionId,
                    running = running,
                    canSend = canSend,
                    onSend = sendAndCollapse,
                    onSteer = steerAndCollapse,
                    onStop = onStop,
                    expansion = expansion,
                    focusRequester = focusRequester,
                    onFocusChange = onFieldFocusChange,
                    onTapBubble = ::focusField,
                    dictationEnabled = dictationEnabled,
                    dictationRecording = dictationRecording,
                    dictationTranscribing = dictationTranscribing,
                    dictationElapsedSecs = dictationElapsedSecs,
                    dictationLevels = dictationLevels,
                    onCancelDictation = ::cancelDictation,
                    onMicClick = {
                        if (dictationRecording) {
                            finishDictation()
                        } else if (!dictationTranscribing) {
                            micPermission.launch(android.Manifest.permission.RECORD_AUDIO)
                        }
                    },
                )
                if (dictationError != null) {
                    Row(
                        verticalAlignment = Alignment.CenterVertically,
                        modifier = Modifier.padding(horizontal = 6.dp, vertical = 4.dp),
                    ) {
                        Text(
                            dictationError!!,
                            color = NewTheme.Danger,
                            fontSize = 12.sp,
                            modifier = Modifier.weight(1f),
                        )
                        Text(
                            "✕",
                            color = NewTheme.Danger,
                            fontSize = 12.sp,
                            modifier =
                                Modifier.clickable { dictationError = null }
                                    .padding(horizontal = 6.dp, vertical = 2.dp),
                        )
                    }
                }
                val anchor = fieldCoordinates
                if (anchor != null) {
                    when (val t = trigger) {
                        is ComposerTrigger.Slash -> {
                            val items = slashCommands.filter { it.name.contains(t.query, ignoreCase = true) }
                            if (items.isNotEmpty()) {
                                ComposerAutocompletePopup(anchor = anchor) {
                                    items.take(20).forEach { cmd ->
                                        SlashCommandSuggestionRow(command = cmd) {
                                            applySkillSuggestion(cmd, t.start)
                                        }
                                    }
                                }
                            }
                        }
                        is ComposerTrigger.Chat -> {
                            val items = filterChatRefs(chatRefSessions, sessionId, t.query)
                            if (items.isNotEmpty()) {
                                ComposerAutocompletePopup(anchor = anchor) {
                                    items.take(20).forEach { session ->
                                        ChatRefSuggestionRow(session = session) {
                                            applyChatSuggestion(session, t.start)
                                        }
                                    }
                                }
                            }
                        }
                        is ComposerTrigger.Model -> {
                            // Same catalog the model picker uses: live models per provider
                            // when loaded, static catalog entries otherwise.
                            val items = mutableListOf<Pair<String, String>>()
                            for (prov in providerState.providers) {
                                val models = providerState.modelsByProvider[prov.name] ?: prov.models
                                for (m in models) {
                                    if (t.query.isEmpty() ||
                                        m.id.contains(t.query, ignoreCase = true) ||
                                        prov.name.contains(t.query, ignoreCase = true)
                                    ) {
                                        items += prov.name to m.id
                                    }
                                }
                            }
                            if (items.isNotEmpty()) {
                                ComposerAutocompletePopup(anchor = anchor) {
                                    items.take(20).forEach { (prov, modelId) ->
                                        ModelReferenceSuggestionRow(provider = prov, modelId = modelId) {
                                            applyModelSuggestion(prov, modelId, t.start)
                                        }
                                    }
                                }
                            }
                        }
                        is ComposerTrigger.Mention -> {
                            if (mentionResults.isNotEmpty()) {
                                ComposerAutocompletePopup(anchor = anchor) {
                                    mentionResults.take(20).forEach { file ->
                                        FileMentionSuggestionRow(file = file) {
                                            applyFileSuggestion(file, t.start)
                                        }
                                    }
                                }
                            }
                        }
                        null -> {}
                    }
                }
                Collapsible(progress = expansion, modifier = Modifier.fillMaxWidth()) {
                    ComposerBottomStrip(sessionId = sessionId)
                }
            }
        }
    }
}

private val INPUT_LINE_HEIGHT = 19.sp

/** The text one paste added, with its insertion index, or null for any other edit. */
private fun insertedText(
    old: TextFieldValue,
    new: TextFieldValue,
): Pair<Int, String>? {
    val added = new.text.length - old.text.length
    if (added <= 0) return null
    val at = new.selection.start - added
    if (at < 0) return null
    val inserted = new.text.substring(at, at + added)
    return if (old.text.substring(0, at) + inserted + old.text.substring(at) == new.text) at to inserted else null
}

/** The input bubble: one-line pill when idle, full composer when focused. */
@Composable
private fun ComposerInput(
    value: String,
    fieldValue: TextFieldValue,
    mentionVisual: MentionVisual,
    onFieldValueChange: (TextFieldValue) -> Unit,
    onCoordinatesChange: (LayoutCoordinates) -> Unit,
    attach: () -> Unit,
    sessionId: String,
    running: Boolean,
    canSend: Boolean,
    onSend: () -> Unit,
    onSteer: () -> Unit,
    onStop: () -> Unit,
    /** 0 = collapsed pill, 1 = fully expanded. */
    expansion: Float,
    focusRequester: FocusRequester,
    onFocusChange: (Boolean) -> Unit,
    onTapBubble: () -> Unit,
    // Speech-to-text dictation (see DictationButton); owned by Composer.
    dictationEnabled: Boolean,
    dictationRecording: Boolean,
    dictationTranscribing: Boolean,
    dictationElapsedSecs: Int,
    dictationLevels: List<Float>,
    onMicClick: () -> Unit,
    onCancelDictation: () -> Unit,
) {
    val density = androidx.compose.ui.platform.LocalDensity.current
    // Derived from the text's own line height so everything tracks the system font size.
    val lineDp = with(density) { INPUT_LINE_HEIGHT.toDp() }
    // Collapsed, the field row is exactly as tall as the send button so the pill
    // sits level with it; the padding that centres the line shrinks to the
    // normal 6dp as it expands.
    val collapsedPad = ((SEND_SIZE - lineDp) / 2).coerceAtLeast(6.dp)
    val fieldVPad =
        androidx.compose.ui.unit
            .lerp(collapsedPad, 6.dp, expansion)
    // One line when collapsed; two lines of text (three with the button row) when
    // expanded, growing to the same maximum as before as you type.
    val fieldMinHeight =
        androidx.compose.ui.unit
            .lerp(lineDp, lineDp * 2, expansion)
    val fieldMaxHeight =
        androidx.compose.ui.unit
            .lerp(lineDp, maxOf(80.dp, lineDp * 2), expansion)
    // Collapsed, the attach (+) button sits at the start and send sits at the end of the same row.
    val fieldStartPad =
        androidx.compose.ui.unit
            .lerp(SEND_SIZE + 4.dp, 8.dp, expansion)
    val fieldEndPad =
        androidx.compose.ui.unit
            .lerp(SEND_SIZE + 4.dp, 8.dp, expansion) +
            // Collapsed, the pinned waveform sits on the text row, so the
            // field gives up that much width instead of running under it.
            // Expanded, the waveform rides the bottom row below the text.
            if (dictationRecording || dictationTranscribing) {
                200.dp * (1f - expansion)
            } else {
                0.dp
            }
    // Pill when collapsed, the rounded rect when expanded; radii larger than half
    // the height are clamped, so 26dp reads as a full pill at any font scale.
    val bubbleShape =
        RoundedCornerShape(
            androidx.compose.ui.unit
                .lerp(26.dp, 20.dp, expansion),
        )
    val sessionViews by AppContainer.sessionStateHolder.views.collectAsStateWithLifecycle()
    val planOn =
        com.console.mobile.data.model.ApprovalMode
            .fromValue(sessionViews[sessionId]?.approvalMode) ==
            com.console.mobile.data.model.ApprovalMode.PlanMode
    Box(
        modifier =
            Modifier
                .fillMaxWidth()
                .clip(bubbleShape)
                .background(NewTheme.Card)
                .then(if (planOn) Modifier.planModeStripes() else Modifier)
                .onGloballyPositioned(onCoordinatesChange)
                // The whole pill is the tap target, not just the sliver of text.
                .pointerInput(Unit) { detectTapGestures { onTapBubble() } }
                .padding(horizontal = 6.dp, vertical = 6.dp),
    ) {
        Column {
            var mentionLayout by remember { mutableStateOf<androidx.compose.ui.text.TextLayoutResult?>(null) }
            var fieldHeightPx by remember { mutableStateOf(0) }
            // The editable field cannot host icon glyphs, so mention icons ride
            // as an overlay on each collapsed mention's reserved slot. Hidden
            // while the field scrolls internally (layout taller than the box),
            // where slot coordinates would no longer line up.
            Box(
                modifier =
                    Modifier
                        .fillMaxWidth()
                        .padding(start = fieldStartPad, end = fieldEndPad, top = fieldVPad, bottom = fieldVPad)
                        .heightIn(min = fieldMinHeight, max = fieldMaxHeight)
                        .onGloballyPositioned { fieldHeightPx = it.size.height }
                        .clipToBounds(),
            ) {
                BasicTextField(
                    value = fieldValue,
                    onValueChange = onFieldValueChange,
                    modifier = Modifier.fillMaxWidth().focusRequester(focusRequester).onFocusChanged { onFocusChange(it.isFocused) },
                    textStyle =
                        androidx.compose.ui.text.TextStyle(
                            color = NewTheme.TextPrimary,
                            fontSize = 15.sp,
                            lineHeight = INPUT_LINE_HEIGHT,
                        ),
                    cursorBrush = SolidColor(NewTheme.Accent),
                    visualTransformation = mentionVisual.asTransformation(),
                    maxLines = 6,
                    onTextLayout = { mentionLayout = it },
                    decorationBox = { innerTextField ->
                        Box(contentAlignment = Alignment.TopStart) {
                            val layout = mentionLayout
                            val slots = mentionVisual.segments
                            if (layout != null && slots.isNotEmpty() && layout.size.height <= fieldHeightPx) {
                                val density = androidx.compose.ui.platform.LocalDensity.current
                                slots.forEach { seg ->
                                    if (seg.tEnd <= layout.layoutInput.text.length && seg.tSlot < seg.tEnd) {
                                        val startBox = layout.getBoundingBox(seg.tSlot)
                                        val endBox = layout.getBoundingBox((seg.tEnd - 1).coerceAtLeast(seg.tSlot))
                                        val pillHeight = with(density) { 18.dp.toPx() }
                                        val accent =
                                            if (seg.state == MentionChipState.Failed) NewTheme.Danger else MentionAccent
                                        Box(
                                            modifier =
                                                Modifier
                                                    .align(Alignment.TopStart)
                                                    .offset {
                                                        androidx.compose.ui.unit.IntOffset(
                                                            (startBox.left - with(density) { 2.dp.toPx() }).roundToInt(),
                                                            (startBox.top + (startBox.height - pillHeight) / 2).roundToInt(),
                                                        )
                                                    }.width(with(density) { (endBox.right - startBox.left + 5.dp.toPx()).toDp() })
                                                    .height(18.dp)
                                                    .clip(RoundedCornerShape(4.dp))
                                                    .background(accent.copy(alpha = 0.12f))
                                                    .border(1.dp, accent.copy(alpha = 0.28f), RoundedCornerShape(4.dp)),
                                        )
                                    }
                                }
                            }
                            if (value.isEmpty()) {
                                Text("Ask anything…", color = NewTheme.TextMuted, fontSize = 15.sp)
                            }
                            innerTextField()
                        }
                    },
                )
                val layout = mentionLayout
                val slots = mentionVisual.segments
                if (layout != null && slots.isNotEmpty() && layout.size.height <= fieldHeightPx) {
                    val density = androidx.compose.ui.platform.LocalDensity.current
                    slots.forEach { seg ->
                        if (seg.tEnd <= layout.layoutInput.text.length && seg.tSlot < seg.tEnd) {
                            val box = layout.getBoundingBox(seg.tSlot)
                            val iconPx = with(density) { 12.dp.roundToPx() }
                            Box(
                                modifier =
                                    Modifier
                                        .offset {
                                            androidx.compose.ui.unit.IntOffset(
                                                (box.left + with(density) { 1.dp.toPx() }).roundToInt(),
                                                (box.top + (box.height - iconPx) / 2).roundToInt(),
                                            )
                                        }.size(12.dp),
                            ) {
                                if (seg.state == MentionChipState.Uploading) {
                                    androidx.compose.material3.LoadingIndicator(
                                        modifier = Modifier.size(12.dp),
                                        color = MentionAccent,
                                    )
                                } else if (seg.state == MentionChipState.Failed) {
                                    androidx.compose.material3.Icon(
                                        TablerIcons.Outline.AlertTriangle,
                                        contentDescription = null,
                                        tint = NewTheme.Danger,
                                        modifier = Modifier.size(12.dp),
                                    )
                                } else if (seg.kind == MentionKind.Model) {
                                    if (seg.provider != null) {
                                        com.console.mobile.ui.components
                                            .ProviderIcon(provider = seg.provider, sizeDp = 12)
                                    } else {
                                        com.console.mobile.ui.components
                                            .SkillIcon(sizeDp = 12)
                                    }
                                } else if (seg.kind == MentionKind.Skill) {
                                    com.console.mobile.ui.components
                                        .SkillIcon(sizeDp = 12)
                                } else if (seg.kind == MentionKind.Chat) {
                                    androidx.compose.material3.Icon(
                                        TablerIcons.Outline.MessageChatbot,
                                        contentDescription = null,
                                        tint = MentionAccent,
                                    )
                                } else if (seg.path.endsWith('/')) {
                                    androidx.compose.material3.Icon(
                                        TablerIcons.Outline.Folder,
                                        contentDescription = null,
                                        tint = MentionAccent,
                                        modifier = Modifier.size(12.dp),
                                    )
                                } else {
                                    FileIcon(filename = seg.path.substringAfterLast('/'), sizeDp = 12)
                                }
                            }
                        }
                    }
                }
            }
            // Chips only exist once expanded; attach (+) and send/mic are pinned
            // to the bottom corners so they stay visible when collapsed too.
            Collapsible(progress = expansion, modifier = Modifier.fillMaxWidth()) {
                Row(
                    modifier = Modifier.fillMaxWidth().padding(top = 2.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    // Reserves the slot the pinned attach (+) button floats over.
                    Spacer(Modifier.size(SEND_SIZE))
                    // Fills the gap so the chips stay clear of the pinned mic and
                    // send buttons; the model chip truncates rather than pushing
                    // anything off a narrow screen.
                    ThinkingChip(sessionId = sessionId, running = running)
                    Row(
                        modifier = Modifier.weight(1f).padding(horizontal = 4.dp),
                        horizontalArrangement =
                            androidx.compose.foundation.layout.Arrangement
                                .spacedBy(6.dp, Alignment.End),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        ModelChip(sessionId = sessionId, modifier = Modifier.weight(1f, fill = false))
                    }
                    // Reserves the mic + send slots the pinned controls float
                    // over, so the model picker moves aside instead of being
                    // covered. The mic zone widens while recording so the
                    // timer label never reaches the picker either.
                    val micSlot =
                        SEND_SIZE + 8.dp +
                            if (dictationRecording || dictationTranscribing) 168.dp else 0.dp
                    Spacer(Modifier.size(width = micSlot, height = SEND_SIZE))
                    // Reserves the slot the send button floats over.
                    Spacer(Modifier.size(SEND_SIZE))
                }
            }
        }
        // Pinned bottom-end: beside the text when collapsed, at the end of the
        // action row when expanded. The bubble's height animates and the button
        // rides its bottom edge, so it slides into place with no separate animation.
        // The mic pins just left of send in BOTH states — never floating over
        // the model picker (which is pushed aside by the row's reservations).
        Box(
            modifier =
                Modifier
                    .align(Alignment.BottomStart)
                    .size(SEND_SIZE)
                    .clip(CircleShape)
                    .clickable(onClickLabel = "Attach image", onClick = attach),
            contentAlignment = Alignment.Center,
        ) {
            androidx.compose.material3.Icon(
                TablerIcons.Outline.Plus,
                contentDescription = "Attach",
                tint = NewTheme.TextSecondary,
                modifier = Modifier.size(20.dp),
            )
        }
        DictationButton(
            enabled = dictationEnabled,
            recording = dictationRecording,
            transcribing = dictationTranscribing,
            elapsedSecs = dictationElapsedSecs,
            levels = dictationLevels,
            onMicClick = onMicClick,
            onCancelDictation = onCancelDictation,
            modifier =
                Modifier
                    .align(Alignment.BottomEnd)
                    .offset(x = -(SEND_SIZE + 8.dp)),
        )
        SendStopButton(
            running = running,
            canSend = canSend,
            onSend = onSend,
            onSteer = onSteer,
            onStop = onStop,
            modifier = Modifier.align(Alignment.BottomEnd),
        )
    }
}

private val SEND_SIZE = 35.dp

/**
 * Live mic waveform: white mirrored bars on black, newest at the right edge,
 * tiny and dim in pauses. Frozen and dimmed while transcribing.
 */
@Composable
private fun DictationWaveform(
    levels: List<Float>,
    dimmed: Boolean,
    modifier: Modifier = Modifier,
) {
    Box(
        modifier =
            modifier
                .width(118.dp)
                .height(28.dp)
                .clip(RoundedCornerShape(8.dp))
                .background(com.console.mobile.ui.theme.NewTheme.Output)
                .padding(horizontal = 8.dp),
        contentAlignment = Alignment.Center,
    ) {
        Canvas(modifier = Modifier.fillMaxWidth().height(20.dp)) {
            if (levels.isEmpty()) return@Canvas
            val minBar = 2.4.dp.toPx()
            val barW = 2.6.dp.toPx()
            val step = barW + 3.2.dp.toPx()
            val slots = (size.width / step).toInt().coerceAtLeast(1)
            val start = (levels.size - slots).coerceAtLeast(0)
            val cy = size.height / 2f
            for (slot in 0 until slots) {
                val level = levels.getOrNull(start + slot)?.coerceIn(0.02f, 1f) ?: break
                val barH = (level * (size.height - 3.dp.toPx())).coerceAtLeast(minBar)
                val alpha = (0.22f + 0.78f * level) * if (dimmed) 0.45f else 1f
                drawRoundRect(
                    color = Color.White.copy(alpha = alpha),
                    topLeft = Offset(slot * step, cy - barH / 2f),
                    size = Size(barW, barH),
                    cornerRadius = CornerRadius(barW / 2f, barW / 2f),
                )
            }
        }
    }
}

/**
 * Voice dictation control, pinned just left of the send button. Idle: the
 * mic starts a take. Recording: the red stop control takes its place with
 * the live elapsed label. Unconfigured: dimmed and inert.
 */
@Composable
private fun DictationButton(
    enabled: Boolean,
    recording: Boolean,
    transcribing: Boolean,
    elapsedSecs: Int,
    levels: List<Float>,
    onMicClick: () -> Unit,
    onCancelDictation: () -> Unit,
    modifier: Modifier = Modifier,
) {
    Row(
        modifier = modifier,
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement =
            androidx.compose.foundation.layout.Arrangement
                .spacedBy(6.dp, Alignment.End),
    ) {
        if ((recording || transcribing) && levels.isNotEmpty()) {
            DictationWaveform(levels = levels, dimmed = transcribing)
        }
        if (recording) {
            Text(
                text = "%d:%02d".format(elapsedSecs / 60, elapsedSecs % 60),
                color = NewTheme.Danger,
                fontSize = 12.sp,
                fontWeight = androidx.compose.ui.text.font.FontWeight.Medium,
                modifier = Modifier.padding(end = 2.dp),
            )
        }
        when {
            recording -> {
                Box(
                    modifier =
                        Modifier
                            .size(SEND_SIZE)
                            .clip(CircleShape)
                            .background(NewTheme.Danger)
                            .combinedClickable(
                                onClickLabel = "Stop recording",
                                onLongClickLabel = "Discard recording",
                                onClick = onMicClick,
                                onLongClick = onCancelDictation,
                            ),
                    contentAlignment = Alignment.Center,
                ) {
                    androidx.compose.material3.Icon(
                        TablerIcons.Outline.PlayerStop,
                        contentDescription = "Stop recording",
                        tint = NewTheme.OnPrimary,
                        modifier = Modifier.size(14.dp),
                    )
                }
            }
            transcribing -> {
                Box(
                    modifier = Modifier.size(SEND_SIZE),
                    contentAlignment = Alignment.Center,
                ) {
                    androidx.compose.material3.LoadingIndicator(
                        color = NewTheme.TextSecondary,
                        modifier = Modifier.size(16.dp),
                    )
                }
            }
            !enabled -> {
                // Dim and inert until the server has a credential: a button
                // that fails on tap is worse than a visibly disabled one.
                Box(
                    modifier =
                        Modifier
                            .size(SEND_SIZE)
                            .clip(CircleShape)
                            .background(NewTheme.Card),
                    contentAlignment = Alignment.Center,
                ) {
                    androidx.compose.material3.Icon(
                        TablerIcons.Outline.Microphone,
                        contentDescription = "Set up Speech to Text in Settings",
                        tint = NewTheme.TextMuted.copy(alpha = 0.4f),
                        modifier = Modifier.size(16.dp),
                    )
                }
            }
            else -> {
                Box(
                    modifier =
                        Modifier
                            .size(SEND_SIZE)
                            .clip(CircleShape)
                            .background(NewTheme.Card)
                            .clickable(onClickLabel = "Record dictation", onClick = onMicClick),
                    contentAlignment = Alignment.Center,
                ) {
                    androidx.compose.material3.Icon(
                        TablerIcons.Outline.Microphone,
                        contentDescription = "Record dictation",
                        tint = NewTheme.TextSecondary,
                        modifier = Modifier.size(16.dp),
                    )
                }
            }
        }
    }
}

/**
 * While a run is active the button is dual-purpose: a tap queues the typed
 * text for the next turn, a long-press steers it into the running turn now
 * (halting the current turn). With an empty composer it is the red Stop.
 */
@Composable
private fun SendStopButton(
    running: Boolean,
    canSend: Boolean,
    onSend: () -> Unit,
    onSteer: () -> Unit,
    onStop: () -> Unit,
    modifier: Modifier = Modifier,
) {
    // While a run is active, typed text sends (it queues for the next turn);
    // Stop shows only when there is nothing to send.
    if (running && !canSend) {
        // Same footprint as the send button so the composer doesn't resize
        // mid-send, and destructive red so the control's meaning is readable at
        // a glance rather than only from a tiny glyph.
        Box(
            modifier =
                modifier
                    .size(SEND_SIZE)
                    .clip(CircleShape)
                    .background(NewTheme.Danger)
                    .clickable(onClickLabel = "Stop", onClick = onStop),
            contentAlignment = Alignment.Center,
        ) {
            androidx.compose.material3.Icon(
                TablerIcons.Outline.PlayerStop,
                contentDescription = "Stop generating",
                tint = NewTheme.OnPrimary,
                modifier = Modifier.size(14.dp),
            )
        }
    } else {
        val haptics = LocalHapticFeedback.current
        Box(
            modifier =
                modifier
                    .size(SEND_SIZE)
                    .clip(CircleShape)
                    .background(if (canSend) NewTheme.Primary else NewTheme.PrimaryDisabled)
                    .combinedClickable(
                        enabled = canSend,
                        onClickLabel = "Send",
                        onLongClickLabel = if (running) "Steer run" else null,
                        onClick = onSend,
                        onLongClick = {
                            if (running) {
                                haptics.performHapticFeedback(HapticFeedbackType.LongPress)
                                onSteer()
                            }
                        },
                    ),
            contentAlignment = Alignment.Center,
        ) {
            androidx.compose.material3.Icon(
                TablerIcons.Outline.ArrowUp,
                contentDescription =
                    if (running) "Send (queues for next turn); long-press to steer" else null,
                tint = if (canSend) NewTheme.OnPrimary else NewTheme.TextMuted,
                modifier = Modifier.size(15.dp),
            )
        }
    }
}
