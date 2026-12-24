package com.console.mobile.feature.settings

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.console.mobile.AppContainer
import com.console.mobile.data.model.isConnected
import com.console.mobile.data.store.collectFor
import com.console.mobile.feature.settings.mcp.McpEditorForm
import com.console.mobile.feature.settings.mcp.McpOAuthLauncher
import com.console.mobile.feature.settings.mcp.McpServerCard
import com.console.mobile.ui.components.common.new.ActionButton
import com.console.mobile.ui.components.common.new.ActionButtonKind
import com.console.mobile.ui.components.common.new.AddButton
import com.console.mobile.ui.components.common.new.Banner
import com.console.mobile.ui.components.common.new.EmptyView
import com.console.mobile.ui.components.common.new.LoadingState
import com.console.mobile.ui.components.common.new.PageBottomPadding
import com.console.mobile.ui.components.common.new.PageHeader
import com.console.mobile.ui.components.common.new.PageHeaderHeight
import com.console.mobile.ui.components.common.new.ProvideHazeState
import com.console.mobile.ui.components.common.new.SectionCard
import com.console.mobile.ui.components.common.new.SectionDivider
import com.console.mobile.ui.components.common.new.ServerIconVector
import com.console.mobile.ui.components.confirmAlert
import com.console.mobile.ui.theme.NewTheme
import dev.chrisbanes.haze.hazeSource
import kotlinx.coroutines.launch

/**
 * MCP servers settings, mirroring the desktop `mcp_page.rs`: server cards
 * with status badges and tools accordion, add/edit form, connect /
 * disconnect / delete, and browser OAuth via [McpOAuthLauncher].
 */
@Composable
fun McpSettings(onBack: () -> Unit) {
    val envState by AppContainer.environmentsStateHolder.state.collectAsStateWithLifecycle()
    val serverId =
        com.console.mobile.data.store
            .settingsServerId(AppContainer.settingsSelection, envState)
    val mcpState by AppContainer.mcpStateHolder.slices.collectFor(serverId)
    var editing by remember { mutableStateOf<String?>(null) } // null=list, "__create__"=create, else server id
    BackHandler(enabled = editing != null) { editing = null }
    var connectingIds by remember { mutableStateOf<Set<String>>(emptySet()) }
    val context = LocalContext.current

    LaunchedEffect(serverId) { serverId?.let { AppContainer.mcpRepository.loadServers(it) } }

    fun connect(id: String) {
        val owner = serverId ?: return
        if (id in connectingIds) return
        connectingIds = connectingIds + id
        // actionScope survives this screen leaving composition: navigating
        // away while the browser is open must not close the callback listener.
        AppContainer.actionScope.launch {
            try {
                val usesOAuth =
                    mcpState.servers
                        .firstOrNull { it.id == id }
                        ?.auth
                        ?.type == "oauth2"
                if (usesOAuth) {
                    McpOAuthLauncher.connectAndAuthorize(context, AppContainer.mcpRepository, owner, id)
                } else {
                    val settled =
                        AppContainer.mcpRepository.startConnect(owner, id, null)
                            ?: throw IllegalStateException("Could not start the MCP connection.")
                    if (!settled.isConnected) {
                        throw IllegalStateException(settled.error?.takeIf { it.isNotBlank() } ?: "Could not connect to the MCP server.")
                    }
                }
            } catch (e: Exception) {
                if (e is kotlinx.coroutines.CancellationException) throw e
                confirmAlert("Connection failed", e.message ?: "Connection failed.")
            } finally {
                connectingIds = connectingIds - id
                AppContainer.mcpRepository.loadServers(owner)
            }
        }
    }

    Column(modifier = Modifier.fillMaxSize().background(NewTheme.Background)) {
        if (editing != null) {
            val editedId = editing!!.takeIf { it != "__create__" }
            val server = mcpState.servers.firstOrNull { it.id == editedId }
            PageHeader(title = if (editedId != null) "Edit MCP server" else "Add MCP server", onBack = { editing = null })
            McpEditorForm(
                serverId = serverId,
                server = server,
                onDone = {
                    editing = null
                },
                modifier =
                    Modifier
                        .fillMaxWidth()
                        .verticalScroll(
                            rememberScrollState(),
                        ).padding(horizontal = 16.dp)
                        .padding(bottom = PageBottomPadding),
            )
        } else {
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
                            "Connect external tools and services via local stdio or remote HTTP servers.",
                            color = NewTheme.TextSecondary,
                            fontSize = 14.sp,
                            modifier = Modifier.padding(horizontal = 12.dp).padding(top = 8.dp),
                        )
                        mcpState.error?.let { Banner(it, modifier = Modifier.padding(top = 16.dp)) }
                        if (!mcpState.loaded && mcpState.servers.isEmpty() && mcpState.error == null) {
                            LoadingState("Loading MCP servers…")
                        } else if (mcpState.servers.isEmpty()) {
                            McpEmptyState { editing = "__create__" }
                        } else {
                            // No section heading: the page is already called
                            // "MCP Servers", and a second "Servers" under it
                            // says the same thing twice.
                            SectionCard {
                                mcpState.servers.forEachIndexed { index, server ->
                                    McpServerCard(
                                        server = server,
                                        busy = server.id in connectingIds || server.id in mcpState.busyServerIds,
                                        loadTools = { serverId?.let { owner -> AppContainer.mcpRepository.loadTools(owner, server.id) } },
                                        onConnect = { connect(server.id) },
                                        onDisconnect = {
                                            serverId?.let { owner ->
                                                AppContainer.mcpRepository.disconnectServer(owner, server.id)
                                            }
                                        },
                                        onEdit = { editing = server.id },
                                        onDelete = { serverId?.let { owner -> AppContainer.mcpRepository.deleteServer(owner, server.id) } },
                                    )
                                    if (index < mcpState.servers.lastIndex) SectionDivider()
                                }
                            }
                        }
                    }
                    PageHeader(
                        title = "MCP Servers",
                        blurred = true,
                        onBack = onBack,
                        actions = { AddButton("Add MCP server") { editing = "__create__" } },
                        modifier = Modifier.align(Alignment.TopCenter),
                    )
                }
            }
        }
    }
}

@Composable
private fun McpEmptyState(onAdd: () -> Unit) {
    EmptyView(
        title = "No MCP servers configured",
        description = "Add local stdio commands or remote HTTP servers to equip the harness with dynamic tools.",
        icon = ServerIconVector,
        iconTint = NewTheme.TextMuted,
        action = {
            ActionButton(text = "Add your first MCP server", onClick = onAdd, kind = ActionButtonKind.Primary)
        },
    )
}
