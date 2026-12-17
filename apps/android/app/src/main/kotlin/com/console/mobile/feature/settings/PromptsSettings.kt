package com.console.mobile.feature.settings

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Icon
import androidx.compose.material3.Switch
import androidx.compose.material3.SwitchDefaults
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.console.mobile.AppContainer
import com.console.mobile.data.store.collectFor
import com.console.mobile.data.store.settingsServerId
import com.console.mobile.ui.components.common.new.ActionButton
import com.console.mobile.ui.components.common.new.TonalIconButton
import com.console.mobile.ui.components.common.new.ActionButtonKind
import com.console.mobile.ui.components.common.new.AddButton
import com.console.mobile.ui.components.common.new.Banner
import com.console.mobile.ui.components.common.new.BaseSheet
import com.console.mobile.ui.components.common.new.ChoiceGroup
import com.console.mobile.ui.components.common.new.EmptyView
import com.console.mobile.ui.components.common.new.LoadingState
import com.console.mobile.ui.components.common.new.OptionRow
import com.console.mobile.ui.components.common.new.PageBottomPadding
import com.console.mobile.ui.components.common.new.PageHeader
import com.console.mobile.ui.components.common.new.PageHeaderHeight
import com.console.mobile.ui.components.common.new.ProvideHazeState
import com.console.mobile.ui.components.common.new.SectionCard
import com.console.mobile.ui.components.common.new.SectionDivider
import com.console.mobile.ui.components.common.new.TextInput
import com.console.mobile.ui.theme.NewTheme
import dev.chrisbanes.haze.hazeSource
import io.github.lyxnx.compose.ui.tablericons.TablerIcons
import io.github.lyxnx.compose.ui.tablericons.outline.Check
import io.github.lyxnx.compose.ui.tablericons.outline.Pencil
import io.github.lyxnx.compose.ui.tablericons.outline.Trash
import kotlinx.coroutines.launch
import console.v1.Prompt as PromptEntry

@Composable
fun PromptsSettings(onBack: () -> Unit) {
    val envState by AppContainer.environmentsStateHolder.state.collectAsStateWithLifecycle()
    val serverId = settingsServerId(AppContainer.settingsSelection, envState)
    val promptState by AppContainer.promptsStateHolder.slices.collectFor(serverId)
    val projectState by AppContainer.projectStateHolder.state.collectAsStateWithLifecycle()
    val projectNames =
        remember(serverId, projectState) {
            serverId
                ?.let { projectState.projectsOf(it) }
                .orEmpty()
                .associate { it.id to it.name.ifBlank { it.path } }
        }
    val visiblePrompts =
        remember(promptState.prompts, projectNames) {
            promptState.prompts.filter { prompt ->
                prompt.project_id.isBlank() || !projectNames[prompt.project_id].isNullOrBlank()
            }
        }
    val editing = remember { mutableStateOf<String?>(null) }
    val editingId = editing.value

    LaunchedEffect(serverId) { serverId?.let { AppContainer.promptsRepository.loadPrompts(it) } }

    Column(modifier = Modifier.fillMaxSize().background(NewTheme.Background)) {
        ProvideHazeState { hazeState ->
            Box(modifier = Modifier.fillMaxSize()) {
                Column(
                    modifier =
                        Modifier
                            .fillMaxSize()
                            .hazeSource(state = hazeState)
                            .verticalScroll(rememberScrollState())
                            .padding(horizontal = 16.dp)
                            .padding(top = PageHeaderHeight, bottom = PageBottomPadding),
                ) {
                    Text(
                        "Reusable prompts appear as chips in chat. Turning one off hides its chip without deleting it.",
                        color = NewTheme.TextSecondary,
                        fontSize = 14.sp,
                        modifier = Modifier.padding(horizontal = 12.dp).padding(top = 8.dp),
                    )
                    promptState.error?.let { Banner(it, modifier = Modifier.padding(top = 16.dp)) }
                    if (promptState.loading && promptState.prompts.isEmpty()) {
                        LoadingState("Loading prompts…")
                    } else if (visiblePrompts.isEmpty()) {
                        EmptyView(
                            title = "No prompts saved",
                            description = "Add a named prompt to reuse its instructions from the chat composer.",
                            action = {
                                ActionButton("Add your first prompt", { editing.value = "__create__" }, kind = ActionButtonKind.Primary)
                            },
                        )
                    } else {
                        SectionCard {
                            visiblePrompts.forEachIndexed { index, prompt ->
                                PromptRow(
                                    prompt = prompt,
                                    scopeLabel =
                                        if (prompt.project_id.isBlank()) {
                                            "Global"
                                        } else {
                                            "Project: ${projectNames.getValue(
                                                prompt.project_id,
                                            )}"
                                        },
                                    busy = prompt.id in promptState.busyPromptIds,
                                    onEnabled = { enabled ->
                                        serverId?.let { AppContainer.promptsRepository.setEnabled(it, prompt.id, enabled) }
                                    },
                                    onEdit = { editing.value = prompt.id },
                                    onDelete = {
                                        serverId?.let { AppContainer.promptsRepository.deletePrompt(it, prompt.id) }
                                    },
                                )
                                if (index < visiblePrompts.lastIndex) SectionDivider()
                            }
                        }
                    }
                }
                PageHeader(
                    title = "Prompts",
                    blurred = true,
                    onBack = onBack,
                    actions = { AddButton("Add prompt") { editing.value = "__create__" } },
                    modifier = Modifier.align(Alignment.TopCenter),
                )
            }
        }
    }

    if (editingId != null) {
        val prompt = promptState.prompts.firstOrNull { it.id == editingId }
        BaseSheet(
            onDismiss = { editing.value = null },
            title = if (prompt == null) "Add prompt" else "Edit prompt",
            skipPartiallyExpanded = true,
        ) {
            PromptEditorForm(
                serverId = serverId,
                prompt = prompt,
                onDone = { editing.value = null },
                modifier = Modifier.fillMaxWidth(),
            )
        }
    }
}

@Composable
private fun PromptRow(
    prompt: PromptEntry,
    scopeLabel: String,
    busy: Boolean,
    onEnabled: (Boolean) -> Unit,
    onEdit: () -> Unit,
    onDelete: () -> Unit,
) {
    Row(
        modifier = Modifier.fillMaxWidth().padding(14.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Column(modifier = Modifier.weight(1f)) {
            Text(prompt.name, color = NewTheme.TextPrimary, fontSize = 15.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
            Text(
                scopeLabel,
                color = NewTheme.TextSecondary,
                fontSize = 12.sp,
                modifier = Modifier.padding(top = 2.dp),
            )
        }
        Switch(
            checked = prompt.enabled,
            onCheckedChange = onEnabled,
            enabled = !busy,
            thumbContent =
                if (prompt.enabled) {
                    { Icon(TablerIcons.Outline.Check, contentDescription = null, modifier = Modifier.size(SwitchDefaults.IconSize)) }
                } else {
                    null
                },
        )
        TonalIconButton(onClick = onEdit, enabled = !busy) {
            Icon(
                TablerIcons.Outline.Pencil,
                contentDescription = "Edit prompt",
                tint = NewTheme.TextSecondary,
                modifier = Modifier.size(20.dp),
            )
        }
        TonalIconButton(onClick = onDelete, enabled = !busy) {
            Icon(TablerIcons.Outline.Trash, contentDescription = "Delete prompt", tint = NewTheme.Danger, modifier = Modifier.size(20.dp))
        }
    }
}

@Composable
private fun PromptEditorForm(
    serverId: String?,
    prompt: PromptEntry?,
    onDone: () -> Unit,
    modifier: Modifier = Modifier,
) {
    var name by remember(prompt?.id) { mutableStateOf(prompt?.name.orEmpty()) }
    var content by remember(prompt?.id) { mutableStateOf(prompt?.content.orEmpty()) }
    var isGlobal by remember(prompt?.id) { mutableStateOf(prompt?.project_id.isNullOrBlank() != false) }
    var projectId by remember(prompt?.id) { mutableStateOf(prompt?.project_id?.takeIf { it.isNotBlank() }.orEmpty()) }
    var projectSheetOpen by remember(prompt?.id) { mutableStateOf(false) }
    var saving by remember { mutableStateOf(false) }
    var formError by remember { mutableStateOf<String?>(null) }
    val scope = rememberCoroutineScope()
    val projects by AppContainer.projectStateHolder.state.collectAsStateWithLifecycle()
    val options = serverId?.let { projects.projectsOf(it) }.orEmpty()

    fun save() {
        if (name.isBlank() || content.isBlank()) {
            formError = "Name and prompt are both required"
            return
        }
        val owner = serverId ?: return
        if (!isGlobal && options.isEmpty()) {
            formError = "No projects on this server"
            return
        }
        val selectedProject = if (isGlobal) null else projectId.ifBlank { options.firstOrNull()?.id.orEmpty() }
        saving = true
        formError = null
        scope.launch {
            val ok =
                AppContainer.promptsRepository.savePrompt(
                    serverId = owner,
                    name = name.trim(),
                    content = content.trim(),
                    projectId = selectedProject,
                    id = prompt?.id,
                )
            saving = false
            if (!ok) formError = "Could not save prompt" else onDone()
        }
    }

    Column(modifier = modifier.imePadding()) {
        TextInput("Name", name, { name = it }, "Release notes")
        TextInput("Prompt", content, { content = it }, "What should the agent do?", singleLine = false)
        ChoiceGroup(
            label = "Scope",
            options = listOf(true to "Global", false to "Project"),
            selected = isGlobal,
            onSelect = {
                isGlobal = it
                if (it) projectSheetOpen = false
            },
        )
        if (!isGlobal) {
            val effectiveProjectId = projectId.ifBlank { options.firstOrNull()?.id.orEmpty() }
            val selectedProject = options.firstOrNull { it.id == effectiveProjectId }
            SectionCard(modifier = Modifier.padding(top = 16.dp)) {
                OptionRow(
                    title =
                        selectedProject?.name?.ifBlank { selectedProject.path }
                            ?: "Choose project",
                    subtitle = "Project · tap to change",
                    onClick = { projectSheetOpen = true },
                )
            }
        }
        formError?.let { Banner(it, modifier = Modifier.padding(top = 16.dp)) }
        Row(
            modifier = Modifier.fillMaxWidth().padding(top = 24.dp),
            horizontalArrangement =
                androidx.compose.foundation.layout.Arrangement
                    .spacedBy(12.dp),
        ) {
            ActionButton("Cancel", onDone, modifier = Modifier.weight(1f), enabled = !saving)
            ActionButton(
                text = if (saving) "Saving…" else "Save prompt",
                onClick = ::save,
                kind = ActionButtonKind.Primary,
                enabled = !saving,
                loading = saving,
                modifier = Modifier.weight(1f),
            )
        }
    }

    if (projectSheetOpen) {
        BaseSheet(
            onDismiss = { projectSheetOpen = false },
            title = "Choose project",
            skipPartiallyExpanded = true,
        ) {
            SectionCard {
                if (options.isEmpty()) {
                    Text("No projects on this server", color = NewTheme.TextMuted, fontSize = 13.sp, modifier = Modifier.padding(16.dp))
                } else {
                    options.forEachIndexed { index, project ->
                        OptionRow(
                            title = project.name.ifBlank { project.path },
                            subtitle = project.path.takeIf { it != project.name },
                            selected = project.id == projectId.ifBlank { options.first().id },
                            onClick = {
                                projectId = project.id
                                projectSheetOpen = false
                            },
                        )
                        if (index < options.lastIndex) SectionDivider()
                    }
                }
            }
        }
    }
}
