package com.console.mobile.feature.settings

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Icon
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.console.mobile.AppContainer
import com.console.mobile.data.api.ApiException
import com.console.mobile.data.repo.ProjectRepository
import com.console.mobile.ui.components.common.new.ActionButton
import com.console.mobile.ui.components.common.new.ActionButtonKind
import com.console.mobile.ui.components.common.new.Banner
import com.console.mobile.ui.components.common.new.PageHeader
import com.console.mobile.ui.components.common.new.PageHeaderHeight
import com.console.mobile.ui.components.common.new.Section
import com.console.mobile.ui.components.common.new.TextInput
import com.console.mobile.ui.components.confirmAlert
import com.console.mobile.ui.theme.ConsoleMonoFamily
import com.console.mobile.ui.theme.NewTheme
import io.github.lyxnx.compose.ui.tablericons.TablerIcons
import io.github.lyxnx.compose.ui.tablericons.outline.ChevronRight
import io.github.lyxnx.compose.ui.tablericons.outline.Folder
import io.github.lyxnx.compose.ui.tablericons.outline.FolderPlus
import io.github.lyxnx.compose.ui.tablericons.outline.GitBranch
import io.github.lyxnx.compose.ui.tablericons.outline.Plus
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** Create a project from scratch: a blank git folder, or a clone of a GitHub repo. */
@Composable
fun NewProjectScreen(
    serverId: String?,
    onBack: () -> Unit,
    onCreated: () -> Unit,
    onConnectGithub: () -> Unit,
) {
    val scope = rememberCoroutineScope()
    val targetServerId = serverId ?: AppContainer.settingsServers.defaultId()
    val envState by AppContainer.environmentsStateHolder.state.collectAsStateWithLifecycle()
    val clones by AppContainer.projectRepository.clones.collectAsStateWithLifecycle()
    val cloning = targetServerId?.let { clones[it] }

    var cloneMode by rememberSaveable { mutableStateOf(false) }
    var name by rememberSaveable { mutableStateOf("") }
    var url by rememberSaveable { mutableStateOf("") }
    var folderName by rememberSaveable { mutableStateOf("") }
    var blankParent by rememberSaveable { mutableStateOf<String?>(null) }
    // Null leaves the choice to the server's projects root.
    var cloneParent by rememberSaveable { mutableStateOf<String?>(null) }
    var picking by rememberSaveable { mutableStateOf(false) }
    var creating by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    var notConnected by remember { mutableStateOf(false) }

    LaunchedEffect(targetServerId) {
        val id = targetServerId ?: return@LaunchedEffect
        if (blankParent != null) return@LaunchedEffect
        try {
            blankParent =
                withContext(Dispatchers.IO) { AppContainer.fsRepository.browseDirectory(id, null, false) }.current_path
        } catch (e: Exception) {
            if (e is kotlinx.coroutines.CancellationException) throw e
        }
    }

    if (picking) {
        BackHandler { picking = false }
        FolderPickerScreen(
            serverId = targetServerId,
            title = "Choose Location",
            startPath = if (cloneMode) cloneParent else blankParent,
            onBack = { picking = false },
            onPick = { path ->
                if (cloneMode) cloneParent = path else blankParent = path
                picking = false
            },
        )
        return
    }

    fun clearError() {
        error = null
        notConnected = false
    }

    fun create() {
        clearError()
        val target = targetServerId ?: return
        val parent = blankParent ?: return
        creating = true
        AppContainer.actionScope.launch {
            try {
                AppContainer.projectRepository.initProject(target, name.trim(), parent)
                if (scope.isActive) onCreated()
            } catch (e: Exception) {
                val reason = e.message ?: "Couldn't create the project."
                if (scope.isActive) error = reason else confirmAlert("Couldn't create the project", reason)
            } finally {
                creating = false
            }
        }
    }

    fun clone() {
        clearError()
        val target = targetServerId ?: return
        val link = url.trim()
        val folder = folderName.trim().ifBlank { null }
        val label = folder ?: link.trimEnd('/').substringAfterLast('/').removeSuffix(".git")
        AppContainer.projectRepository.startClone(target, label, link, cloneParent.orEmpty(), folder) { result ->
            result
                .onSuccess { if (scope.isActive) onCreated() }
                .onFailure {
                    val reason = it.message ?: "Clone failed"
                    if (!scope.isActive) {
                        confirmAlert("Couldn't clone $label", reason)
                    } else if ((it as? ApiException)?.code == "409") {
                        notConnected = true
                    } else {
                        error = reason
                    }
                }
        }
    }

    val busy = creating || cloning != null
    val showClone = cloneMode || cloning != null

    Box(modifier = Modifier.fillMaxSize().background(NewTheme.Background)) {
        Column(modifier = Modifier.fillMaxSize().padding(top = PageHeaderHeight).navigationBarsPadding().imePadding()) {
            Column(
                modifier =
                    Modifier
                        .weight(1f)
                        .fillMaxWidth()
                        .verticalScroll(rememberScrollState())
                        .padding(horizontal = 16.dp),
            ) {
                ModeSwitch(
                    cloneMode = showClone,
                    onSelect = {
                        if (!busy) {
                            cloneMode = it
                            clearError()
                        }
                    },
                )
                if (showClone) {
                    TextInput(
                        label = "Repository URL",
                        value = url,
                        onValueChange = { if (!busy) url = it },
                        placeholder = "https://github.com/org/repo",
                        keyboardType = KeyboardType.Uri,
                    )
                    TextInput(
                        label = "Folder name (optional)",
                        value = folderName,
                        onValueChange = { if (!busy) folderName = it },
                        placeholder = "Same as repository",
                    )
                } else {
                    TextInput(
                        label = "Name",
                        value = name,
                        onValueChange = { if (!busy) name = it },
                        placeholder = "my-project",
                    )
                }
                val location = if (showClone) cloneParent else blankParent
                LocationRow(
                    title =
                        location?.trimEnd('/')?.substringAfterLast('/')?.ifBlank { "/" }
                            ?: if (showClone) "Server projects folder" else "Loading…",
                    path = location ?: if (showClone) "Default" else "",
                    onClick = { if (!busy) picking = true },
                )
                if (!showClone && blankParent != null && name.isNotBlank()) {
                    Text(
                        "Creates ${blankParent.orEmpty().trimEnd('/')}/${name.trim()} and starts a git repository.",
                        color = NewTheme.TextMuted,
                        fontSize = 13.sp,
                        lineHeight = 19.sp,
                        modifier = Modifier.padding(start = 12.dp, end = 12.dp, top = 10.dp),
                    )
                }
                error?.let { Banner(text = it, modifier = Modifier.padding(top = 20.dp)) }
                if (notConnected) {
                    Banner(
                        text = "GitHub isn't connected on this server. Connect it to clone private repositories.",
                        modifier = Modifier.padding(top = 20.dp),
                    )
                    ActionButton(
                        text = "Open GitHub settings",
                        onClick = onConnectGithub,
                        modifier = Modifier.fillMaxWidth().padding(top = 12.dp),
                    )
                }
                Spacer(Modifier.height(16.dp))
            }
            Column(modifier = Modifier.fillMaxWidth().padding(start = 16.dp, end = 16.dp, top = 12.dp, bottom = 16.dp)) {
                if (cloning != null) {
                    CloneProgress(cloning)
                    ActionButton(text = "Run in background", onClick = onBack, modifier = Modifier.fillMaxWidth())
                } else {
                    ActionButton(
                        text = if (cloneMode) "Clone repository" else "Create project",
                        onClick = { if (cloneMode) clone() else create() },
                        kind = ActionButtonKind.Primary,
                        enabled = if (cloneMode) url.isNotBlank() else name.isNotBlank() && blankParent != null,
                        loading = creating,
                        icon = if (cloneMode) null else TablerIcons.Outline.Plus,
                        modifier = Modifier.fillMaxWidth(),
                    )
                }
            }
        }
        PageHeader(
            title = "New Project",
            subtitle = envState.environments.firstOrNull { it.id == targetServerId }?.name,
            onBack = onBack,
            modifier = Modifier.align(Alignment.TopCenter),
        )
    }
}

@Composable
private fun ModeSwitch(
    cloneMode: Boolean,
    onSelect: (Boolean) -> Unit,
) {
    Row(
        modifier =
            Modifier
                .fillMaxWidth()
                .padding(top = 8.dp)
                .clip(RoundedCornerShape(22.dp))
                .background(NewTheme.Card)
                .padding(8.dp),
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        ModeOption("Blank", TablerIcons.Outline.FolderPlus, !cloneMode, Modifier.weight(1f)) { onSelect(false) }
        ModeOption("Clone from GitHub", TablerIcons.Outline.GitBranch, cloneMode, Modifier.weight(1.4f)) { onSelect(true) }
    }
}

@Composable
private fun ModeOption(
    text: String,
    icon: ImageVector,
    selected: Boolean,
    modifier: Modifier,
    onClick: () -> Unit,
) {
    val tint = if (selected) NewTheme.Accent else NewTheme.TextSecondary
    Row(
        modifier =
            modifier
                .clip(RoundedCornerShape(14.dp))
                .background(if (selected) NewTheme.Accent.copy(alpha = 0.18f) else Color.Transparent)
                .clickable(onClick = onClick)
                .padding(vertical = 12.dp),
        horizontalArrangement = Arrangement.Center,
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Icon(icon, contentDescription = null, tint = tint, modifier = Modifier.size(18.dp))
        Text(
            text,
            color = tint,
            fontSize = 14.sp,
            fontWeight = if (selected) FontWeight.SemiBold else FontWeight.Normal,
            maxLines = 1,
            modifier = Modifier.padding(start = 8.dp),
        )
    }
}

@Composable
private fun LocationRow(
    title: String,
    path: String,
    onClick: () -> Unit,
) {
    Section("Location on server") {
        Row(
            modifier = Modifier.fillMaxWidth().clickable(onClick = onClick).padding(horizontal = 18.dp, vertical = 14.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Icon(TablerIcons.Outline.Folder, contentDescription = null, tint = NewTheme.TextPrimary, modifier = Modifier.size(24.dp))
            Column(modifier = Modifier.weight(1f).padding(horizontal = 16.dp)) {
                Text(title, color = NewTheme.TextPrimary, fontSize = 16.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
                if (path.isNotEmpty()) {
                    Text(
                        path,
                        color = NewTheme.TextMuted,
                        fontSize = 12.sp,
                        fontFamily = ConsoleMonoFamily,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
            }
            Icon(TablerIcons.Outline.ChevronRight, contentDescription = null, tint = NewTheme.TextMuted, modifier = Modifier.size(20.dp))
        }
    }
}

@Composable
private fun CloneProgress(clone: ProjectRepository.RepoClone) {
    val percent = clone.progress?.percent
    Row(modifier = Modifier.fillMaxWidth().padding(bottom = 8.dp)) {
        Text(
            clone.progress?.message?.ifBlank { null } ?: "Cloning ${clone.label}…",
            color = NewTheme.TextPrimary,
            fontSize = 14.sp,
            modifier = Modifier.weight(1f),
        )
        if (percent != null) Text("$percent%", color = NewTheme.TextSecondary, fontSize = 14.sp)
    }
    if (percent != null) {
        LinearProgressIndicator(progress = { percent / 100f }, color = NewTheme.Accent, modifier = Modifier.fillMaxWidth())
    } else {
        LinearProgressIndicator(color = NewTheme.Accent, modifier = Modifier.fillMaxWidth())
    }
    Text(
        "You can leave this screen. Cloning continues on the server.",
        color = NewTheme.TextMuted,
        fontSize = 13.sp,
        modifier = Modifier.padding(top = 12.dp, bottom = 12.dp),
    )
}
