package com.console.mobile.feature.chat

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Icon
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.console.mobile.AppContainer
import com.console.mobile.data.store.collectFor
import com.console.mobile.data.model.ApprovalMode
import com.console.mobile.data.model.UpdateSessionDto
import com.console.mobile.ui.components.picker.ThinkingLevelPickerSheet
import com.console.mobile.ui.components.picker.PickerChip
import com.console.mobile.ui.components.picker.PlanChip
import io.github.lyxnx.compose.ui.tablericons.TablerIcons
import io.github.lyxnx.compose.ui.tablericons.outline.Brain
import io.github.lyxnx.compose.ui.tablericons.outline.Robot
import io.github.lyxnx.compose.ui.tablericons.outline.Shield
import kotlinx.coroutines.launch
import com.console.mobile.ui.theme.NewTheme

/**
 * Plan toggle on the left, context ring on the right. Plan and Full Access are
 * the only modes: the chip lights up while Plan is on and a tap flips it.
 */
@Composable
fun ComposerBottomStrip(sessionId: String) {
    val sessionViews by AppContainer.sessionStateHolder.views.collectAsStateWithLifecycle()
    val chatSessions by AppContainer.chatStateHolder.sessions.collectAsStateWithLifecycle()
    val scope = rememberCoroutineScope()
    val view = sessionViews[sessionId]
    var usageSheet by remember { mutableStateOf(false) }
    HoldComposerOpen(usageSheet)

    // A value before the first live update, so the ring isn't blank on entry.
    LaunchedEffect(sessionId) { if (!com.console.mobile.core.chat.isNewChatId(sessionId)) AppContainer.chatRepository.loadContext(sessionId) }

    val planOn = ApprovalMode.fromValue(view?.approvalMode) == ApprovalMode.PlanMode

    Row(
        modifier = Modifier.fillMaxWidth().padding(top = 8.dp, start = 6.dp, end = 6.dp, bottom = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.SpaceBetween,
    ) {
        PlanChip(on = planOn) {
            val next = if (planOn) ApprovalMode.FullAccess else ApprovalMode.PlanMode
            scope.launch {
                AppContainer.sessionRepository.updateSession(sessionId, UpdateSessionDto(approvalMode = next.value))
                AppContainer.sessionRepository.refreshHeader(sessionId)
            }
        }
        ContextRing(snapshot = chatSessions[sessionId]?.context, onClick = { usageSheet = true })
    }

    if (usageSheet) {
        UsageSheet(sessionId = sessionId, onDismiss = { usageSheet = false })
    }
}

/** Model chip. Thinking is its own cycle chip beside it, as on desktop. */
@Composable
fun ModelChip(sessionId: String, modifier: Modifier = Modifier) {
    val sessionViews by AppContainer.sessionStateHolder.views.collectAsStateWithLifecycle()
    val scope = rememberCoroutineScope()
    val view = sessionViews[sessionId]
    var sheet by remember { mutableStateOf(false) }
    HoldComposerOpen(sheet)
    val modelId = view?.sessionModelId?.ifBlank { null }
    val provider = view?.sessionProvider
    // A chat's model list is its own server's: the server that lists the chat, or
    // the one a brand-new chat is going to.
    val chatServer = AppContainer.chatServerRouter.serverIdFor(sessionId)
        ?: com.console.mobile.data.repo.newChatServerId(AppContainer.environmentsStateHolder.state.value)

    PickerChip(
        icon = TablerIcons.Outline.Robot,
        label = modelId?.let { com.console.mobile.core.util.formatModelName(it) } ?: "Default Model",
        provider = provider,
        surface = NewTheme.Raised,
        modifier = modifier,
    ) {
        chatServer?.let { AppContainer.providerRepository.loadProviders(it) }
        sheet = true
    }

    if (sheet) {
        com.console.mobile.ui.components.picker.ModelPickerSheet(
            serverId = chatServer,
            selectedModel = view?.sessionModelId,
            selectedProvider = provider,
            onDismiss = { sheet = false },
            onSelect = { newModel, newProvider ->
                sheet = false
                scope.launch {
                    AppContainer.sessionRepository.updateSession(sessionId, UpdateSessionDto(modelId = newModel, provider = newProvider))
                    AppContainer.sessionRepository.refreshHeader(sessionId)
                }
            },
        )
    }
}

/**
 * Thinking-level chip showing the active level's label. Tap opens
 * a level picker sheet. Hidden when the model declares no
 * levels. Disabled during a run, where a change would only apply to the next turn.
 */
@Composable
fun ThinkingChip(sessionId: String, running: Boolean, modifier: Modifier = Modifier) {
    val sessionViews by AppContainer.sessionStateHolder.views.collectAsStateWithLifecycle()
    val chatServer = AppContainer.chatServerRouter.serverIdFor(sessionId)
        ?: com.console.mobile.data.repo.newChatServerId(AppContainer.environmentsStateHolder.state.value)
    val providerState by AppContainer.providerStateHolder.slices.collectFor(chatServer)
    val scope = rememberCoroutineScope()
    val view = sessionViews[sessionId]
    val modelId = view?.sessionModelId?.ifBlank { null }
    val provider = view?.sessionProvider

    // The committed model's list has to be in memory for its levels to be known.
    LaunchedEffect(provider, chatServer) {
        val id = chatServer
        if (id != null) provider?.let { AppContainer.providerRepository.loadModels(id, it) }
    }
    val model = provider?.let { providerState.modelsByProvider[it] }?.firstOrNull { it.id == modelId }
        ?: providerState.providers.firstOrNull { it.name == provider }?.models?.firstOrNull { it.id == modelId }
    val supported = model?.supported_thinking_levels.orEmpty()
    val current = com.console.mobile.core.chat.effectiveThinkingLevel(supported, view?.thinkingLevel, model?.default_thinking_level) ?: return
    var sheet by remember { mutableStateOf(false) }
    HoldComposerOpen(sheet)

    Row(
        modifier = modifier.alpha(if (running) 0.45f else 1f)
            .clip(RoundedCornerShape(NewTheme.ChipRadius))
            .background(NewTheme.Raised)
            .clickable(enabled = !running, onClick = { sheet = true })
            .padding(horizontal = 11.dp, vertical = 7.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        androidx.compose.material3.Text(
            current.replaceFirstChar { it.uppercase() },
            color = NewTheme.TextSecondary,
            fontSize = 12.sp,
            fontWeight = androidx.compose.ui.text.font.FontWeight.Medium,
        )
    }

    if (sheet) {
        ThinkingLevelPickerSheet(
            levels = supported,
            current = current,
            onDismiss = { sheet = false },
            onSelect = { level ->
                sheet = false
                scope.launch {
                    AppContainer.sessionRepository.updateSession(sessionId, UpdateSessionDto(thinkingLevel = level))
                    AppContainer.sessionRepository.refreshHeader(sessionId)
                }
            },
        )
    }
}
