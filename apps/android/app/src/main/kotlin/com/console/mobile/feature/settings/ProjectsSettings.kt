package com.console.mobile.feature.settings

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Icon
import androidx.compose.material3.LoadingIndicator
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.console.mobile.AppContainer
import com.console.mobile.ui.components.ConfirmButton
import com.console.mobile.ui.components.common.new.AddButton
import com.console.mobile.ui.components.common.new.EmptyView
import com.console.mobile.ui.components.common.new.LoadingState
import com.console.mobile.ui.components.common.new.PageBottomPadding
import com.console.mobile.ui.components.common.new.PageHeader
import com.console.mobile.ui.components.common.new.PageHeaderHeight
import com.console.mobile.ui.components.common.new.ProvideHazeState
import com.console.mobile.ui.components.common.new.Section
import com.console.mobile.ui.components.common.new.SectionDivider
import com.console.mobile.ui.components.common.new.TonalIconButton
import com.console.mobile.ui.components.confirmAlert
import com.console.mobile.ui.components.picker.AddProjectSheet
import com.console.mobile.ui.theme.NewTheme
import console.v1.ProjectInfo
import dev.chrisbanes.haze.hazeSource
import io.github.lyxnx.compose.ui.tablericons.TablerIcons
import io.github.lyxnx.compose.ui.tablericons.outline.AlertTriangle
import io.github.lyxnx.compose.ui.tablericons.outline.Folder
import io.github.lyxnx.compose.ui.tablericons.outline.FolderOpen
import io.github.lyxnx.compose.ui.tablericons.outline.Trash
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/**
 * Port of screens/settings/projects-settings.tsx + screens/projects/add-project-screen.tsx.
 * List with remove; "Add Folder" opens the full-screen folder picker.
 */
@Composable
fun ProjectsSettings(
    onBack: () -> Unit,
    onAddProject: (serverId: String?, fromScratch: Boolean) -> Unit,
) {
    val projectState by AppContainer.projectStateHolder.state.collectAsStateWithLifecycle()
    val envState by AppContainer.environmentsStateHolder.state.collectAsStateWithLifecycle()
    val shownServerId =
        com.console.mobile.data.store
            .settingsServerId(AppContainer.settingsSelection, envState)
    var busyId by remember { mutableStateOf<String?>(null) }
    val shownName = envState.environments.firstOrNull { it.id == shownServerId }?.name
    val projects = projectState.projectsOf(shownServerId)
    val loading = shownServerId in projectState.loadingServers
    val error = projectState.errorsByServer[shownServerId]

    var addSheet by remember { mutableStateOf(false) }

    LaunchedEffect(Unit) { AppContainer.projectRepository.loadProjects() }

    if (addSheet) {
        AddProjectSheet(
            onDismiss = { addSheet = false },
            onNewProject = {
                addSheet = false
                onAddProject(shownServerId, true)
            },
            onOpenFolder = {
                addSheet = false
                onAddProject(shownServerId, false)
            },
        )
    }

    ProvideHazeState { hazeState ->
        Box(modifier = Modifier.fillMaxSize().background(NewTheme.Background)) {
            Box(modifier = Modifier.fillMaxSize().hazeSource(state = hazeState)) {
                if (loading && projects.isEmpty()) {
                    LoadingState("Loading projects…", Modifier.fillMaxSize().padding(top = PageHeaderHeight))
                } else if (error != null && projects.isEmpty()) {
                    EmptyView(
                        title = "Couldn't load projects",
                        description = error,
                        icon = TablerIcons.Outline.AlertTriangle,
                        iconTint = NewTheme.Danger,
                        modifier = Modifier.fillMaxSize().padding(top = PageHeaderHeight),
                    )
                } else if (projects.isEmpty()) {
                    EmptyView(
                        title = "No project folders",
                        description = "Create a new project or add a folder from your server to start chatting.",
                        icon = TablerIcons.Outline.FolderOpen,
                        iconTint = NewTheme.TextMuted,
                        modifier = Modifier.fillMaxSize().padding(top = PageHeaderHeight),
                    )
                } else {
                    Column(
                        modifier =
                            Modifier
                                .fillMaxSize()
                                .verticalScroll(rememberScrollState())
                                .padding(horizontal = 16.dp)
                                .padding(top = PageHeaderHeight, bottom = PageBottomPadding),
                    ) {
                        val n = projects.size
                        Section("$n project folder${if (n == 1) "" else "s"}") {
                            projects.forEachIndexed { index, proj ->
                                ProjectRow(proj = proj, busy = busyId == proj.id, onDelete = {
                                    confirmAlert(
                                        "Remove Project",
                                        "Are you sure you want to remove \"${proj.name}\" from your project workspace list? The folder on disk will not be deleted.",
                                        listOf(
                                            ConfirmButton("Cancel", cancel = true),
                                            ConfirmButton("Remove", destructive = true, onPress = {
                                                busyId = proj.id
                                                AppContainer.actionScope.launch {
                                                    try {
                                                        withContext(
                                                            Dispatchers.IO,
                                                        ) { AppContainer.projectRepository.deleteProject(proj.id) }
                                                    } catch (e: Exception) {
                                                        confirmAlert("Failed", e.message ?: "Unable to remove project.")
                                                    } finally {
                                                        busyId = null
                                                    }
                                                }
                                            }),
                                        ),
                                    )
                                })
                                if (index < projects.lastIndex) SectionDivider(startInset = 58.dp)
                            }
                        }
                    }
                }
            }
            PageHeader(
                title = "Projects",
                subtitle = shownName,
                blurred = true,
                onBack = onBack,
                actions = { AddButton("Add project") { addSheet = true } },
                modifier = Modifier.align(Alignment.TopCenter),
            )
        }
    }
}

@Composable
private fun ProjectRow(
    proj: ProjectInfo,
    busy: Boolean,
    onDelete: () -> Unit,
) {
    Row(
        modifier = Modifier.fillMaxWidth().padding(start = 18.dp, end = 8.dp, top = 12.dp, bottom = 12.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Icon(TablerIcons.Outline.Folder, contentDescription = null, tint = NewTheme.TextPrimary, modifier = Modifier.size(24.dp))
        Column(modifier = Modifier.weight(1f).padding(start = 16.dp, end = 8.dp)) {
            Text(proj.name, color = NewTheme.TextPrimary, fontSize = 17.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
            Text(
                proj.path,
                color = NewTheme.TextMuted,
                fontSize = 13.sp,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.padding(top = 1.dp),
            )
        }
        TonalIconButton(onClick = onDelete, enabled = !busy, modifier = Modifier.size(40.dp)) {
            if (busy) {
                LoadingIndicator(color = NewTheme.Danger, modifier = Modifier.size(16.dp))
            } else {
                Icon(TablerIcons.Outline.Trash, contentDescription = "Remove", tint = NewTheme.Danger, modifier = Modifier.size(20.dp))
            }
        }
    }
}
