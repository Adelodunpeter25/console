package com.console.mobile.feature.chat

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.exclude
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.console.mobile.AppContainer
import com.console.mobile.data.store.collectFor
import com.console.mobile.ui.components.common.new.BlurredBottomBar
import com.console.mobile.ui.theme.NewTheme

/**
 * Port of components/chat/composer (composer + composer-input).
 * Multiline input with a send/stop button, image attach, and the
 * slash-command / @file autocomplete. The chips below live in
 * [ComposerBottomStrip], attachments in [ComposerAttachments], dictation
 * in [DictationState], mentions in [MentionState], autocomplete in
 * [AutocompleteState], and focus/expansion in [ComposerExpansionState].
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
    val chatServer = AppContainer.chatServerRouter.serverOrDefault(sessionId)
    // Mention/text state first: dictation appends to the live draft via
    // [MentionState.fieldValue], read at transcript-arrival time.
    val mentions =
        remember(sessionId) {
            MentionState(sessionId, onChange).also { it.syncExternal(value) }
        }
    mentions.syncExternal(value)
    val derived = rememberMentionDerived(mentions, sessionId)
    val (dictation, requestMic) =
        rememberDictationState(
            sessionId = sessionId,
            chatServer = chatServer,
            currentDraft = { mentions.fieldValue.text },
            onTranscript = { text ->
                mentions.fieldValue =
                    mentions.fieldValue.copy(text = text)
                onChange(text)
            },
        )
    val autocomplete =
        rememberAutocompleteState(
            sessionId = sessionId,
            trigger = derived.trigger,
            chatServer = chatServer,
            projectRoot = projectRoot,
            projectIdArg = sessionViews[sessionId]?.projectId,
            sessionCwd = sessionCwd,
        )
    val expansionState =
        rememberComposerExpansion(
            sessionId = sessionId,
            mentions = mentions,
            onSend = onSend,
            onSteer = onSteer,
        )
    val hold = expansionState.hold
    val expansion = expansionState.expansion

    // ime minus nav bars: Scaffold already pads the nav bar, so only lift
    // by the keyboard itself - otherwise the gap doubles when typing.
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
                    fieldValue = mentions.fieldValue,
                    mentionVisual = derived.mentionVisual,
                    onFieldValueChange = { new -> handleFieldChange(mentions, new) },
                    onCoordinatesChange = { mentions.fieldCoordinates = it },
                    attach = { expansionState.pickImages() },
                    sessionId = sessionId,
                    running = running,
                    canSend = canSend,
                    onSend = expansionState.sendAndCollapse,
                    onSteer = expansionState.steerAndCollapse,
                    onStop = onStop,
                    expansion = expansion,
                    focusRequester = expansionState.focusRequester,
                    onFocusChange = expansionState.onFieldFocusChange,
                    onTapBubble = expansionState.focusField,
                    dictation = dictation.uiState,
                    dictationRecording = dictation.recording,
                    dictationTranscribing = dictation.transcribing,
                    onCancelDictation = { dictation.cancel() },
                    onMicClick = requestMic,
                )
                if (dictation.error != null) {
                    Row(
                        verticalAlignment = Alignment.CenterVertically,
                        modifier = Modifier.padding(horizontal = 6.dp, vertical = 4.dp),
                    ) {
                        Text(
                            dictation.error!!,
                            color = NewTheme.Danger,
                            fontSize = 12.sp,
                            modifier = Modifier.weight(1f),
                        )
                        Text(
                            "✕",
                            color = NewTheme.Danger,
                            fontSize = 12.sp,
                            modifier =
                                Modifier.clickable { dictation.clearError() }
                                    .padding(horizontal = 6.dp, vertical = 2.dp),
                        )
                    }
                }
                ComposerAutocompleteHost(
                    trigger = derived.trigger,
                    fieldCoordinates = mentions.fieldCoordinates,
                    data = autocomplete,
                    mentions = mentions,
                    providerState = providerState,
                    sessionId = sessionId,
                )
                Collapsible(progress = expansion, modifier = Modifier.fillMaxWidth()) {
                    ComposerBottomStrip(sessionId = sessionId)
                }
            }
        }
    }
}
