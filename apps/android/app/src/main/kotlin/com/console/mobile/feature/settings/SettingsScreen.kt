package com.console.mobile.feature.settings

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.console.mobile.AppContainer
import com.console.mobile.ui.components.common.new.HeaderIconButton
import com.console.mobile.ui.components.common.new.NavRow
import com.console.mobile.ui.components.common.new.PageBottomPadding
import com.console.mobile.ui.components.common.new.PageHeader
import com.console.mobile.ui.components.common.new.PageHeaderHeight
import com.console.mobile.ui.components.common.new.ProvideHazeState
import com.console.mobile.ui.components.common.new.Section
import com.console.mobile.ui.components.picker.ServerPickerSheet
import com.console.mobile.ui.theme.NewTheme
import dev.chrisbanes.haze.hazeSource
import io.github.lyxnx.compose.ui.tablericons.TablerIcons
import io.github.lyxnx.compose.ui.tablericons.outline.Adjustments
import io.github.lyxnx.compose.ui.tablericons.outline.Bolt
import io.github.lyxnx.compose.ui.tablericons.outline.BrandGithubCopilot
import io.github.lyxnx.compose.ui.tablericons.outline.Folder
import io.github.lyxnx.compose.ui.tablericons.outline.MessageChatbot
import io.github.lyxnx.compose.ui.tablericons.outline.Package
import io.github.lyxnx.compose.ui.tablericons.outline.PlugConnected
import io.github.lyxnx.compose.ui.tablericons.outline.Trash
import io.github.lyxnx.compose.ui.tablericons.outline.User
import io.github.lyxnx.compose.ui.tablericons.outline.UserCircle

enum class SettingsSection { Account, Providers, Models, Integrations, Projects, DeletedChats, Mcp, Prompts, Experimental }

/**
 * Port of screens/settings/settings-screen.tsx.
 * Landing list → sub-screen. Back returns to list, then to home via onBackToHome.
 *
 * [startSection] exists because some flows land straight on a section.
 */
@Composable
fun SettingsScreen(
    onBackToHome: () -> Unit,
    onAddProject: (serverId: String?, fromScratch: Boolean) -> Unit,
    startSection: SettingsSection? = null,
) {
    var section by rememberSaveable { mutableStateOf<SettingsSection?>(startSection) }
    BackHandler(enabled = section != null) { section = null }
    val appState by AppContainer.appStateHolder.state.collectAsStateWithLifecycle()

    Column(modifier = Modifier.fillMaxSize().background(NewTheme.Background)) {
        when (val s = section) {
            null -> {
                SettingsLanding(onBack = onBackToHome, onOpen = { section = it })
            }

            SettingsSection.Account -> {
                AccountSettings(onBack = { section = null }, onOpenPrompts = { section = SettingsSection.Prompts })
            }

            SettingsSection.Providers -> {
                ProvidersSettings(onBack = {
                    section = null
                })
            }

            SettingsSection.Models -> {
                ModelsSettings(onBack = { section = null })
            }

            SettingsSection.Integrations -> {
                IntegrationsSettings(onBack = { section = null })
            }

            SettingsSection.Projects -> {
                ProjectsSettings(onBack = { section = null }, onAddProject = onAddProject)
            }

            SettingsSection.Mcp -> {
                McpSettings(onBack = { section = null })
            }

            SettingsSection.Prompts -> {
                PromptsSettings(onBack = { section = null })
            }

            SettingsSection.Experimental -> {
                ExperimentalSettings(onBack = { section = null })
            }

            SettingsSection.DeletedChats -> {
                DeletedChatsSettings(onBack = { section = null })
            }
        }
    }
}

@Composable
private fun SettingsLanding(
    onBack: () -> Unit,
    onOpen: (SettingsSection) -> Unit,
) {
    val envState by AppContainer.environmentsStateHolder.state.collectAsStateWithLifecycle()
    val shownServerId =
        com.console.mobile.data.store
            .settingsServerId(AppContainer.settingsSelection, envState)
    val shownEnv = envState.environments.firstOrNull { it.id == shownServerId }
    var serverPickerOpen by remember { mutableStateOf(false) }
    val scope = rememberCoroutineScope()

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
                Section("Account") {
                    NavRow(icon = TablerIcons.Outline.User, title = "Account") { onOpen(SettingsSection.Account) }
                }
                Section("Connections") {
                    NavRow(icon = TablerIcons.Outline.UserCircle, title = "Providers") { onOpen(SettingsSection.Providers) }
                }
                Section("AI & tools") {
                    NavRow(icon = TablerIcons.Outline.BrandGithubCopilot, title = "Models") { onOpen(SettingsSection.Models) }
                    NavRow(icon = TablerIcons.Outline.Package, title = "Integrations") { onOpen(SettingsSection.Integrations) }
                    NavRow(icon = TablerIcons.Outline.PlugConnected, title = "MCP Servers") { onOpen(SettingsSection.Mcp) }
                    NavRow(icon = TablerIcons.Outline.MessageChatbot, title = "Prompts") { onOpen(SettingsSection.Prompts) }
                    NavRow(icon = TablerIcons.Outline.Bolt, title = "Experimental") { onOpen(SettingsSection.Experimental) }
                }
                Section("Projects & chats") {
                    NavRow(icon = TablerIcons.Outline.Folder, title = "Projects") { onOpen(SettingsSection.Projects) }
                    NavRow(icon = TablerIcons.Outline.Trash, title = "Deleted Chats") { onOpen(SettingsSection.DeletedChats) }
                }
                AppUpdateSection()
            }
            PageHeader(
                title = "Settings",
                subtitle = shownEnv?.name,
                blurred = true,
                onBack = { onBack() },
                actions = {
                    if (envState.environments.size > 1) {
                        HeaderIconButton(
                            icon = TablerIcons.Outline.Adjustments,
                            contentDescription = "Switch server",
                            onClick = { serverPickerOpen = true },
                        )
                    }
                },
                modifier = Modifier.align(Alignment.TopCenter),
            )
        }
    }

    if (serverPickerOpen) {
        ServerPickerSheet(
            servers = envState.environments,
            selectedId = shownServerId,
            onDismiss = { serverPickerOpen = false },
            onSelect = { env ->
                AppContainer.settingsSelection.select(env.id)
                serverPickerOpen = false
            },
        )
    }
}
