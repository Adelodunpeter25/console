package com.console.mobile.feature.settings

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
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
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.text.style.TextOverflow
import com.console.mobile.core.util.urlHostPort
import com.console.mobile.data.store.Environment
import com.console.mobile.ui.components.common.new.BaseSheet
import com.console.mobile.ui.components.common.new.SectionCard
import com.console.mobile.ui.components.common.new.SectionDivider
import io.github.lyxnx.compose.ui.tablericons.outline.Check
import io.github.lyxnx.compose.ui.tablericons.outline.ChevronDown
import io.github.lyxnx.compose.ui.tablericons.outline.Server
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import io.github.lyxnx.compose.ui.tablericons.TablerIcons
import io.github.lyxnx.compose.ui.tablericons.outline.BrandGithubCopilot
import io.github.lyxnx.compose.ui.tablericons.outline.ChevronRight
import io.github.lyxnx.compose.ui.tablericons.outline.Folder
import io.github.lyxnx.compose.ui.tablericons.outline.Package
import io.github.lyxnx.compose.ui.tablericons.outline.PlugConnected
import io.github.lyxnx.compose.ui.tablericons.outline.Trash
import io.github.lyxnx.compose.ui.tablericons.outline.UserCircle
import io.github.lyxnx.compose.ui.tablericons.outline.Wifi
import com.console.mobile.AppContainer
import com.console.mobile.ui.components.common.new.ProvideHazeState
import com.console.mobile.ui.theme.NewTheme
import dev.chrisbanes.haze.hazeSource
import com.console.mobile.ui.components.common.new.NavRow
import com.console.mobile.ui.components.common.new.Section
import com.console.mobile.ui.components.common.new.PageHeader
import com.console.mobile.ui.components.common.new.PageHeaderHeight
import com.console.mobile.ui.components.common.new.PageBottomPadding

enum class SettingsSection { Servers, Providers, Models, Integrations, Projects, DeletedChats, Mcp }

/**
 * Port of screens/settings/settings-screen.tsx.
 * Landing list → sub-screen. Back returns to list, then to home via onBackToHome.
 *
 * [startSection] and [openedFromSetup] exist because setup is a *caller*, not
 * just another destination. Arriving from the first-run panel means back should
 * return to that panel; arriving from Settings' own entry point means back
 * returns to the landing list. Without the distinction, back out of Providers
 * landed on the Settings landing with no route back to the panel that sent you
 * there — Settings' internal section stack swallowed the press.
 */
@Composable
fun SettingsScreen(
    onBackToHome: () -> Unit,
    onAddProject: () -> Unit,
    startSection: SettingsSection? = null,
    openedFromSetup: Boolean = false,
) {
    var section by rememberSaveable { mutableStateOf<SettingsSection?>(startSection) }
    // From setup there is no landing list to fall back to, so back leaves
    // Settings entirely rather than unwinding an internal section.
    BackHandler(enabled = section != null && !openedFromSetup) { section = null }
    val appState by AppContainer.appStateHolder.state.collectAsStateWithLifecycle()

    // Env switcher "Add" flow jumps straight into Servers.
    LaunchedEffect(appState.pendingServersSection) {
        if (appState.pendingServersSection) {
            section = SettingsSection.Servers
            AppContainer.appStateHolder.setPendingServersSection(false)
        }
    }

    Column(modifier = Modifier.fillMaxSize().background(NewTheme.Background)) {
        when (val s = section) {
            null -> SettingsLanding(onBack = onBackToHome, onOpen = { section = it })
            SettingsSection.Servers -> ServersSettings(onBack = { section = null })
            SettingsSection.Providers -> ProvidersSettings(onBack = {
                // Leaving Providers from setup goes back to setup; elsewhere it
                // returns to the Settings landing list.
                if (openedFromSetup) onBackToHome() else section = null
            })
            SettingsSection.Models -> ModelsSettings(onBack = { section = null })
            SettingsSection.Integrations -> IntegrationsSettings(onBack = { section = null })
            SettingsSection.Projects -> ProjectsSettings(onBack = { section = null }, onAddProject = onAddProject)
            SettingsSection.Mcp -> McpSettings(onBack = { section = null })
            SettingsSection.DeletedChats -> DeletedChatsSettings(onBack = { section = null })
        }
    }
}

@Composable
private fun SettingsLanding(onBack: () -> Unit, onOpen: (SettingsSection) -> Unit) {
    val envState by AppContainer.environmentsStateHolder.state.collectAsStateWithLifecycle()
    val activeEnv = envState.environments.firstOrNull { it.id == envState.activeId }
    // Names can collide (one machine reachable on two ports); the picker row
    // then needs the address to say which server it means.
    fun envLabel(env: Environment): String {
        val shared = envState.environments.count { it.name == env.name } > 1
        return if (shared) "${env.name} · ${urlHostPort(env.url)}" else env.name
    }
    var serverPickerOpen by remember { mutableStateOf(false) }
    val scope = rememberCoroutineScope()

    ProvideHazeState { hazeState ->
    Box(modifier = Modifier.fillMaxSize()) {
        Column(
            modifier = Modifier
                .fillMaxSize()
                .hazeSource(state = hazeState)
                .verticalScroll(rememberScrollState())
                .padding(horizontal = 16.dp)
                .padding(top = PageHeaderHeight, bottom = PageBottomPadding),
        ) {
            if (envState.environments.isNotEmpty()) {
                Section("Active server") {
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .clickable { serverPickerOpen = true }
                            .padding(horizontal = 18.dp, vertical = 14.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Icon(
                            TablerIcons.Outline.Server,
                            contentDescription = null,
                            tint = NewTheme.Accent,
                            modifier = Modifier.size(20.dp),
                        )
                        Column(modifier = Modifier.weight(1f).padding(start = 14.dp, end = 8.dp)) {
                            Text(
                                activeEnv?.let { envLabel(it) } ?: "Select server",
                                color = NewTheme.TextPrimary,
                                fontSize = 16.sp,
                                fontWeight = FontWeight.Medium,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                            )
                            if (activeEnv != null) {
                                Text(
                                    urlHostPort(activeEnv.url),
                                    color = NewTheme.TextMuted,
                                    fontSize = 12.sp,
                                    maxLines = 1,
                                    overflow = TextOverflow.Ellipsis,
                                )
                            }
                        }
                        Icon(
                            TablerIcons.Outline.ChevronDown,
                            contentDescription = "Switch server",
                            tint = NewTheme.TextMuted,
                            modifier = Modifier.size(18.dp),
                        )
                    }
                }
            }
            Section("Connections") {
                NavRow(icon = TablerIcons.Outline.Wifi, title = "Servers") { onOpen(SettingsSection.Servers) }
                NavRow(icon = TablerIcons.Outline.UserCircle, title = "Providers") { onOpen(SettingsSection.Providers) }
            }
            Section("AI & tools") {
                NavRow(icon = TablerIcons.Outline.BrandGithubCopilot, title = "Models") { onOpen(SettingsSection.Models) }
                NavRow(icon = TablerIcons.Outline.Package, title = "Integrations") { onOpen(SettingsSection.Integrations) }
                NavRow(icon = TablerIcons.Outline.PlugConnected, title = "MCP Servers") { onOpen(SettingsSection.Mcp) }
            }
            Section("Projects & chats") {
                NavRow(icon = TablerIcons.Outline.Folder, title = "Projects") { onOpen(SettingsSection.Projects) }
                NavRow(icon = TablerIcons.Outline.Trash, title = "Deleted Chats") { onOpen(SettingsSection.DeletedChats) }
            }
            AppUpdateSection()
        }
        PageHeader(
            title = "Settings",
            blurred = true,
            onBack = { onBack() },
            modifier = Modifier.align(Alignment.TopCenter),
        )
    }
    }

    if (serverPickerOpen) {
        BaseSheet(onDismiss = { serverPickerOpen = false }, title = "Active server") {
            SectionCard {
                envState.environments.forEachIndexed { index, env ->
                    val isActive = env.id == envState.activeId
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .clickable {
                                if (!isActive) {
                                    scope.launch {
                                        withContext(Dispatchers.IO) {
                                            AppContainer.environmentsRepository.activateEnvironment(env.id)
                                        }
                                    }
                                }
                                serverPickerOpen = false
                            }
                            .padding(horizontal = 18.dp, vertical = 15.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Column(modifier = Modifier.weight(1f)) {
                            Text(
                                envLabel(env),
                                color = NewTheme.TextPrimary,
                                fontSize = 16.sp,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                            )
                            Text(
                                urlHostPort(env.url),
                                color = NewTheme.TextMuted,
                                fontSize = 12.sp,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                            )
                        }
                        if (isActive) {
                            Icon(TablerIcons.Outline.Check, contentDescription = "Active", tint = NewTheme.Success)
                        }
                    }
                    if (index < envState.environments.lastIndex) SectionDivider()
                }
            }
        }
    }
}
