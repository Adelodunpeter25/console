package com.console.mobile.feature.settings

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Icon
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
import androidx.compose.ui.draw.clip
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.console.mobile.AppContainer
import com.console.mobile.ui.components.common.new.ActionButton
import com.console.mobile.ui.components.common.new.ActionButtonKind
import com.console.mobile.ui.components.common.new.EmptyView
import com.console.mobile.ui.components.common.new.LoadingState
import com.console.mobile.ui.components.common.new.PageHeader
import com.console.mobile.ui.components.common.new.PageHeaderHeight
import com.console.mobile.ui.components.common.new.ProvideHazeState
import com.console.mobile.ui.components.common.new.Section
import com.console.mobile.ui.components.common.new.SectionDivider
import com.console.mobile.ui.components.common.new.TonalIconButton
import com.console.mobile.ui.components.confirmAlert
import com.console.mobile.ui.theme.ConsoleMonoFamily
import com.console.mobile.ui.theme.NewTheme
import dev.chrisbanes.haze.hazeSource
import io.github.lyxnx.compose.ui.tablericons.TablerIcons
import io.github.lyxnx.compose.ui.tablericons.outline.AlertTriangle
import io.github.lyxnx.compose.ui.tablericons.outline.Check
import io.github.lyxnx.compose.ui.tablericons.outline.ChevronRight
import io.github.lyxnx.compose.ui.tablericons.outline.ChevronUp
import io.github.lyxnx.compose.ui.tablericons.outline.Eye
import io.github.lyxnx.compose.ui.tablericons.outline.EyeOff
import io.github.lyxnx.compose.ui.tablericons.outline.Folder
import io.github.lyxnx.compose.ui.tablericons.outline.FolderOpen
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

@Composable
fun AddProjectScreen(
    serverId: String?,
    onBack: () -> Unit,
    onAdded: () -> Unit,
) {
    val scope = rememberCoroutineScope()
    val targetServerId = serverId ?: AppContainer.settingsServers.defaultId()
    var adding by remember { mutableStateOf(false) }

    FolderPickerScreen(
        serverId = targetServerId,
        title = "Add Project",
        busy = adding,
        onBack = onBack,
        onPick = { target ->
            adding = true
            AppContainer.actionScope.launch {
                try {
                    withContext(
                        Dispatchers.IO,
                    ) { AppContainer.projectRepository.addProject(targetServerId ?: error("No server is saved"), target) }
                    if (scope.isActive) onAdded()
                } catch (e: Exception) {
                    confirmAlert("Failed", e.message ?: "Unable to add project.")
                } finally {
                    adding = false
                }
            }
        },
    )
}

/**
 * Full-screen picker for a folder on the server. Starts at [startPath], or the
 * server's home, and lets the user drill in by tapping — no path typing.
 * The footer pins "Use this folder" for whatever is currently open.
 */
@Composable
fun FolderPickerScreen(
    serverId: String?,
    title: String,
    onBack: () -> Unit,
    onPick: (String) -> Unit,
    startPath: String? = null,
    busy: Boolean = false,
) {
    val scope = rememberCoroutineScope()
    var currentPath by remember { mutableStateOf<String?>(null) }
    var parentPath by remember { mutableStateOf<String?>(null) }
    var dirs by remember { mutableStateOf<List<console.v1.FsTreeEntry>>(emptyList()) }
    var loading by remember { mutableStateOf(true) }
    var error by remember { mutableStateOf<String?>(null) }
    var showHidden by remember { mutableStateOf(false) }
    var footerHeightPx by remember { mutableStateOf(0) }
    val footerHeightDp = with(LocalDensity.current) { footerHeightPx.toDp() }

    fun browse(
        path: String?,
        hidden: Boolean = showHidden,
    ) {
        loading = true
        error = null
        scope.launch {
            try {
                val res =
                    withContext(
                        Dispatchers.IO,
                    ) { AppContainer.fsRepository.browseDirectory(serverId ?: error("No server is saved"), path, hidden) }
                currentPath = res.current_path
                parentPath = res.parent_path
                dirs = res.entries.filter { it.is_dir }
            } catch (e: Exception) {
                error = e.message ?: "Couldn't list that folder."
            } finally {
                loading = false
            }
        }
    }

    LaunchedEffect(Unit) { browse(startPath) }

    ProvideHazeState { hazeState ->
        Box(modifier = Modifier.fillMaxSize().background(NewTheme.Background)) {
            // Content scrolls under the blurred header; the footer and header are
            // overlaid on top, so this fills the whole screen and pads its top by
            // the header height instead of the header sitting in a column above.
            Box(modifier = Modifier.fillMaxSize().hazeSource(state = hazeState)) {
                when {
                    loading -> {
                        LoadingState("Browsing…", Modifier.fillMaxSize().padding(top = PageHeaderHeight))
                    }

                    error != null -> {
                        EmptyView(
                            title = "Couldn't list that folder",
                            description = error ?: "Browse failed.",
                            icon = TablerIcons.Outline.AlertTriangle,
                            iconTint = NewTheme.Danger,
                            action = { ActionButton(text = "Retry", onClick = { browse(currentPath) }) },
                            modifier = Modifier.fillMaxSize().padding(top = PageHeaderHeight),
                        )
                    }

                    else -> {
                        Column(
                            modifier =
                                Modifier
                                    .fillMaxSize()
                                    .verticalScroll(rememberScrollState())
                                    .padding(horizontal = 16.dp)
                                    .padding(top = PageHeaderHeight, bottom = footerHeightDp + 16.dp),
                        ) {
                            // "Up one level" must stay reachable when there is nothing
                            // else to tap: in a folder with no subfolders it is the only
                            // way back out, since the header back button leaves the screen.
                            if (parentPath != null) {
                                Spacer(Modifier.height(8.dp))
                                Column(
                                    modifier =
                                        Modifier
                                            .fillMaxWidth()
                                            .clip(
                                                RoundedCornerShape(NewTheme.CardRadius),
                                            ).background(NewTheme.Card),
                                ) {
                                    UpOneLevelRow(onClick = { browse(parentPath) })
                                }
                            }
                            if (dirs.isEmpty()) {
                                EmptyView(
                                    title = "No subfolders",
                                    description = "This folder has no subfolders. You can still use it below.",
                                    icon = TablerIcons.Outline.FolderOpen,
                                    iconTint = NewTheme.TextMuted,
                                )
                            } else {
                                Section("Folders") {
                                    dirs.forEachIndexed { index, d ->
                                        Row(
                                            modifier =
                                                Modifier
                                                    .fillMaxWidth()
                                                    .clickable {
                                                        browse(d.path)
                                                    }.padding(horizontal = 18.dp, vertical = 14.dp),
                                            verticalAlignment = Alignment.CenterVertically,
                                        ) {
                                            Icon(
                                                TablerIcons.Outline.Folder,
                                                contentDescription = null,
                                                tint = NewTheme.TextPrimary,
                                                modifier = Modifier.size(24.dp),
                                            )
                                            Text(
                                                d.name,
                                                color = NewTheme.TextPrimary,
                                                fontSize = 17.sp,
                                                maxLines = 1,
                                                overflow = TextOverflow.Ellipsis,
                                                modifier = Modifier.weight(1f).padding(start = 16.dp),
                                            )
                                            Icon(
                                                TablerIcons.Outline.ChevronRight,
                                                contentDescription = null,
                                                tint = NewTheme.TextMuted,
                                                modifier = Modifier.size(20.dp),
                                            )
                                        }
                                        if (index < dirs.lastIndex) SectionDivider(startInset = 58.dp)
                                    }
                                }
                            }
                        }
                    }
                }
            }
            // Footer: current folder + use-it button. No typing anywhere.
            Column(
                modifier =
                    Modifier
                        .align(Alignment.BottomCenter)
                        .fillMaxWidth()
                        .onSizeChanged { footerHeightPx = it.height }
                        .clip(RoundedCornerShape(topStart = NewTheme.CardRadius, topEnd = NewTheme.CardRadius))
                        .background(NewTheme.Card)
                        .padding(horizontal = 20.dp)
                        .padding(top = 16.dp, bottom = 24.dp),
            ) {
                Text("Selected folder", color = NewTheme.Accent, fontSize = 13.sp, fontWeight = FontWeight.Medium)
                Text(
                    currentPath ?: "…",
                    color = NewTheme.TextPrimary,
                    fontSize = 13.sp,
                    fontFamily = ConsoleMonoFamily,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.padding(top = 4.dp, bottom = 14.dp),
                )
                ActionButton(
                    text = "Use this folder",
                    onClick = { currentPath?.let(onPick) },
                    kind = ActionButtonKind.Primary,
                    enabled = currentPath != null && !busy,
                    loading = busy,
                    icon = TablerIcons.Outline.Check,
                    modifier = Modifier.fillMaxWidth(),
                )
            }
            PageHeader(
                title = title,
                subtitle = currentPath,
                onBack = onBack,
                blurred = true,
                actions = {
                    TonalIconButton(
                        onClick = {
                            val next = !showHidden
                            showHidden = next
                            browse(currentPath, next)
                        },
                    ) {
                        Icon(
                            imageVector = if (showHidden) TablerIcons.Outline.Eye else TablerIcons.Outline.EyeOff,
                            contentDescription = if (showHidden) "Hide hidden files" else "Show hidden files",
                            tint = if (showHidden) NewTheme.TextPrimary else NewTheme.TextMuted,
                            modifier = Modifier.size(20.dp),
                        )
                    }
                },
                modifier = Modifier.align(Alignment.TopCenter),
            )
        }
    }
}

/** Navigate to the parent directory. Rendered outside the folder list so it
 * survives in folders that have no subfolders to list. */
@Composable
private fun UpOneLevelRow(onClick: () -> Unit) {
    Row(
        modifier = Modifier.fillMaxWidth().clickable(onClick = onClick).padding(horizontal = 18.dp, vertical = 14.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Icon(TablerIcons.Outline.ChevronUp, contentDescription = null, tint = NewTheme.TextSecondary, modifier = Modifier.size(22.dp))
        Text("Up one level", color = NewTheme.TextSecondary, fontSize = 16.sp, modifier = Modifier.padding(start = 16.dp))
    }
}
