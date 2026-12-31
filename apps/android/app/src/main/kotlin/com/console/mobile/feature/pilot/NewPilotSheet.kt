package com.console.mobile.feature.pilot

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.console.mobile.AppContainer
import com.console.mobile.core.chat.effectiveThinkingLevel
import com.console.mobile.core.util.formatModelName
import com.console.mobile.data.api.NewPilot
import com.console.mobile.data.model.ApprovalMode
import com.console.mobile.data.store.collectFor
import com.console.mobile.ui.components.common.new.ActionButton
import com.console.mobile.ui.components.common.new.ActionButtonKind
import com.console.mobile.ui.components.common.new.BaseSheet
import com.console.mobile.ui.components.common.new.OptionRow
import com.console.mobile.ui.components.common.new.SectionCard
import com.console.mobile.ui.components.common.new.SectionDivider
import com.console.mobile.ui.components.common.new.TextInput
import com.console.mobile.ui.components.confirmAlert
import com.console.mobile.ui.components.picker.ModelPickerSheet
import com.console.mobile.ui.components.picker.ProjectPickerSheet
import com.console.mobile.ui.components.picker.ServerPickerSheet
import com.console.mobile.ui.components.common.new.ServerIconVector
import androidx.compose.foundation.layout.Spacer
import com.console.mobile.ui.components.picker.ThinkingLevelPickerSheet
import com.console.mobile.ui.theme.NewTheme
import io.github.lyxnx.compose.ui.tablericons.TablerIcons
import io.github.lyxnx.compose.ui.tablericons.outline.Brain
import io.github.lyxnx.compose.ui.tablericons.outline.Check
import io.github.lyxnx.compose.ui.tablericons.outline.Folder
import io.github.lyxnx.compose.ui.tablericons.outline.Lock
import io.github.lyxnx.compose.ui.tablericons.outline.Robot
import kotlinx.coroutines.launch

private enum class Picking { None, Server, PilotModel, SessionModel, Thinking, Access, OwnProject, MoreProjects }

/** Sets up a new pilot: name, the project it lives in and the others it works in, models, thinking level and access. */
@Composable
fun NewPilotSheet(
    /** The servers that have Pilot on; the first is chosen to begin with. */
    serverIds: List<String>,
    onDismiss: () -> Unit,
    onCreated: (String) -> Unit,
) {
    val projectState by AppContainer.projectStateHolder.state.collectAsStateWithLifecycle()
    val environments by AppContainer.environmentsStateHolder.state.collectAsStateWithLifecycle()
    val servers = environments.environments.filter { it.id in serverIds }
    var serverId by remember { mutableStateOf(servers.firstOrNull()?.id ?: serverIds.first()) }
    val providerState by AppContainer.providerStateHolder.slices.collectFor(serverId)
    val projects = projectState.projectsOf(serverId)

    var name by remember { mutableStateOf("") }
    var ownProject by remember(serverId) { mutableStateOf(projects.firstOrNull()?.id) }
    var extraProjects by remember(serverId) { mutableStateOf(setOf<String>()) }
    var model by remember(serverId) { mutableStateOf<Pair<String, String?>?>(null) }
    var sessionModel by remember(serverId) { mutableStateOf<Pair<String, String?>?>(null) }
    var thinking by remember(serverId) { mutableStateOf<String?>(null) }
    var access by remember { mutableStateOf(ApprovalMode.PlanMode) }
    var picking by remember { mutableStateOf(Picking.None) }
    var creating by remember { mutableStateOf(false) }

    LaunchedEffect(serverId) { AppContainer.providerRepository.loadApprovalModes(serverId) }
    LaunchedEffect(serverId, model) {
        model?.second?.let { AppContainer.providerRepository.loadModels(serverId, it) }
    }

    val modelInfo =
        model?.let { (id, provider) ->
            provider?.let { providerState.modelsByProvider[it] }?.firstOrNull { it.id == id }
        }
    val levels = modelInfo?.supported_thinking_levels.orEmpty()
    val shownThinking = effectiveThinkingLevel(levels, thinking, modelInfo?.default_thinking_level)
    val own = projects.firstOrNull { it.id == ownProject }

    BaseSheet(onDismiss = onDismiss, title = "New pilot", skipPartiallyExpanded = true) {
        if (servers.size > 1) {
            Text("Server", color = NewTheme.Accent, fontSize = 13.sp, modifier = Modifier.padding(start = 12.dp, bottom = 6.dp))
            SectionCard {
                FieldRow(
                    title = "Server",
                    value = servers.firstOrNull { it.id == serverId }?.name ?: "",
                    icon = { Icon(ServerIconVector, null, tint = NewTheme.TextSecondary, modifier = Modifier.size(18.dp)) },
                ) { picking = Picking.Server }
            }
            Spacer(Modifier.size(18.dp))
        }
        TextInput(label = "Name", value = name, onValueChange = { name = it }, placeholder = "Pilot")

        Text("Projects", color = NewTheme.Accent, fontSize = 13.sp, modifier = Modifier.padding(start = 12.dp, top = 18.dp, bottom = 6.dp))
        SectionCard {
            FieldRow(
                title = "Works in",
                value = own?.name ?: "Choose a project",
                icon = { Icon(TablerIcons.Outline.Folder, null, tint = NewTheme.TextSecondary, modifier = Modifier.size(18.dp)) },
            ) { picking = Picking.OwnProject }
            SectionDivider()
            FieldRow(
                title = "Also works in",
                value = if (extraProjects.isEmpty()) "Only its own project" else "${extraProjects.size} more",
                icon = { Icon(TablerIcons.Outline.Folder, null, tint = NewTheme.TextSecondary, modifier = Modifier.size(18.dp)) },
            ) { picking = Picking.MoreProjects }
        }

        Text("Models", color = NewTheme.Accent, fontSize = 13.sp, modifier = Modifier.padding(start = 12.dp, top = 18.dp, bottom = 6.dp))
        SectionCard {
            FieldRow(
                title = "Pilot model",
                value = model?.first?.let { formatModelName(it) } ?: "Same as the project's latest chat",
                icon = { Icon(TablerIcons.Outline.Robot, null, tint = NewTheme.TextSecondary, modifier = Modifier.size(18.dp)) },
            ) { picking = Picking.PilotModel }
            SectionDivider()
            FieldRow(
                title = "Session model",
                value = sessionModel?.first?.let { formatModelName(it) } ?: "Same as the pilot",
                icon = { Icon(TablerIcons.Outline.Robot, null, tint = NewTheme.TextSecondary, modifier = Modifier.size(18.dp)) },
            ) { picking = Picking.SessionModel }
            if (levels.isNotEmpty()) {
                SectionDivider()
                FieldRow(
                    title = "Thinking level",
                    value = (shownThinking ?: "").replaceFirstChar { it.uppercase() },
                    icon = { Icon(TablerIcons.Outline.Brain, null, tint = NewTheme.TextSecondary, modifier = Modifier.size(18.dp)) },
                ) { picking = Picking.Thinking }
            }
        }

        Text("Access", color = NewTheme.Accent, fontSize = 13.sp, modifier = Modifier.padding(start = 12.dp, top = 18.dp, bottom = 6.dp))
        SectionCard {
            FieldRow(
                title = "Access mode",
                value = providerState.approvalModes.firstOrNull { it.value == access }?.label ?: access.value,
                icon = { Icon(TablerIcons.Outline.Lock, null, tint = NewTheme.TextSecondary, modifier = Modifier.size(18.dp)) },
            ) { picking = Picking.Access }
        }

        ActionButton(
            text = "Create pilot",
            kind = ActionButtonKind.Primary,
            enabled = own != null,
            loading = creating,
            modifier = Modifier.fillMaxWidth().padding(top = 22.dp),
            onClick = {
                val projectId = own?.id ?: return@ActionButton
                creating = true
                AppContainer.actionScope.launch {
                    try {
                        val api = AppContainer.settingsServers.requireConnection(serverId).api
                        val id =
                            api.createPilot(
                                projectId,
                                NewPilot(
                                    name = name,
                                    provider = model?.second.orEmpty(),
                                    modelId = model?.first.orEmpty(),
                                    thinkingLevel = if (model != null) thinking.orEmpty() else "",
                                    approvalMode = access.value,
                                    projectIds = extraProjects.filter { it != projectId },
                                    sessionProvider = sessionModel?.second.orEmpty(),
                                    sessionModelId = sessionModel?.first.orEmpty(),
                                ),
                            )
                        AppContainer.sessionRepository.loadServer(serverId, changed = true)
                        onCreated(id)
                    } catch (e: Exception) {
                        creating = false
                        confirmAlert("Couldn't create the pilot", e.message ?: "Check the connection and try again.")
                    }
                }
            },
        )
    }

    when (picking) {
        Picking.None -> Unit
        Picking.Server ->
            ServerPickerSheet(
                servers = servers,
                selectedId = serverId,
                onDismiss = { picking = Picking.None },
                onSelect = {
                    serverId = it.id
                    picking = Picking.None
                },
            )

        Picking.PilotModel ->
            ModelPickerSheet(
                serverId = serverId,
                title = "Pilot model",
                selectedModel = model?.first,
                selectedProvider = model?.second,
                onDismiss = { picking = Picking.None },
                onSelect = { id, provider ->
                    model = id to provider
                    thinking = null
                    picking = Picking.None
                },
                onClear = { model = null; thinking = null; picking = Picking.None },
            )

        Picking.SessionModel ->
            ModelPickerSheet(
                serverId = serverId,
                title = "Session model",
                selectedModel = sessionModel?.first,
                selectedProvider = sessionModel?.second,
                onDismiss = { picking = Picking.None },
                onSelect = { id, provider ->
                    sessionModel = id to provider
                    picking = Picking.None
                },
                onClear = { sessionModel = null; picking = Picking.None },
            )

        Picking.Thinking ->
            ThinkingLevelPickerSheet(
                levels = levels,
                current = shownThinking ?: levels.first(),
                onDismiss = { picking = Picking.None },
                onSelect = { thinking = it; picking = Picking.None },
            )

        Picking.Access ->
            BaseSheet(onDismiss = { picking = Picking.None }, title = "Access mode") {
                SectionCard {
                    providerState.approvalModes.forEachIndexed { index, option ->
                        OptionRow(
                            title = option.label,
                            subtitle = option.description,
                            selected = option.value == access,
                        ) { access = option.value; picking = Picking.None }
                        if (index < providerState.approvalModes.lastIndex) SectionDivider()
                    }
                }
            }

        Picking.OwnProject ->
            ProjectPickerSheet(
                serverId = serverId,
                projects = projects,
                selectedId = ownProject,
                locked = false,
                title = "Works in",
                allowNone = false,
                onDismiss = { picking = Picking.None },
                onSelect = {
                    ownProject = it.id
                    extraProjects = extraProjects - it.id
                    picking = Picking.None
                },
            )

        Picking.MoreProjects ->
            ProjectPickerSheet(
                serverId = serverId,
                projects = projects.filter { it.id != ownProject },
                selectedId = null,
                locked = false,
                title = "Also works in",
                multiple = true,
                selectedIds = extraProjects,
                allowNone = false,
                onDismiss = { picking = Picking.None },
                onSelect = { extraProjects = if (it.id in extraProjects) extraProjects - it.id else extraProjects + it.id },
            )
    }
}

@Composable
private fun FieldRow(
    title: String,
    value: String,
    icon: @Composable () -> Unit,
    onClick: () -> Unit,
) {
    OptionRow(title = title, subtitle = value, leading = icon, onClick = onClick)
}