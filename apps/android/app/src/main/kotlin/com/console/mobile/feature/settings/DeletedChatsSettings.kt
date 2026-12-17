package com.console.mobile.feature.settings

import androidx.compose.foundation.background
import androidx.compose.ui.draw.clip
import androidx.compose.material3.MaterialTheme
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.LoadingIndicator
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
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.console.mobile.AppContainer
import com.console.mobile.core.util.folderName
import com.console.mobile.core.util.formatRelativeTime
import com.console.mobile.ui.components.ConfirmButton
import com.console.mobile.ui.components.common.new.EmptyView
import com.console.mobile.ui.components.common.new.TonalIconButton
import com.console.mobile.ui.components.common.new.LoadingState
import com.console.mobile.ui.components.common.new.PageBottomPadding
import com.console.mobile.ui.components.common.new.PageHeader
import com.console.mobile.ui.components.common.new.PageHeaderHeight
import com.console.mobile.ui.components.common.new.ProvideHazeState
import com.console.mobile.ui.components.common.new.Section
import com.console.mobile.ui.components.common.new.SectionDivider
import com.console.mobile.ui.components.confirmAlert
import com.console.mobile.ui.theme.ConsoleMonoFamily
import com.console.mobile.ui.theme.NewTheme
import console.v1.SessionListItem
import dev.chrisbanes.haze.hazeSource
import io.github.lyxnx.compose.ui.tablericons.TablerIcons
import io.github.lyxnx.compose.ui.tablericons.outline.AlertTriangle
import io.github.lyxnx.compose.ui.tablericons.outline.Message
import io.github.lyxnx.compose.ui.tablericons.outline.Restore
import io.github.lyxnx.compose.ui.tablericons.outline.Trash
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** Port of screens/settings/deleted-chats-settings.tsx. */
@Composable
fun DeletedChatsSettings(onBack: () -> Unit) {
    val projectState by AppContainer.projectStateHolder.state.collectAsStateWithLifecycle()
    val envState by AppContainer.environmentsStateHolder.state.collectAsStateWithLifecycle()
    val serverId =
        com.console.mobile.data.store
            .settingsServerId(AppContainer.settingsSelection, envState)
    val serverName = envState.environments.firstOrNull { it.id == serverId }?.name
    var busyId by remember { mutableStateOf<String?>(null) }
    val scope = rememberCoroutineScope()
    val deleted = projectState.deletedSessions

    LaunchedEffect(serverId) { AppContainer.sessionRepository.loadDeletedSessions(serverId) }

    fun restore(id: String) {
        val targetServer = serverId ?: return
        busyId = id
        scope.launch {
            try {
                withContext(Dispatchers.IO) { AppContainer.sessionRepository.restoreSession(id, targetServer) }
            } catch (e: Exception) {
                confirmAlert("Failed", e.message ?: "Unable to restore chat.")
            } finally {
                busyId = null
            }
        }
    }

    ProvideHazeState { hazeState ->
        Box(modifier = Modifier.fillMaxSize().background(NewTheme.Background)) {
            Box(modifier = Modifier.fillMaxSize().hazeSource(state = hazeState)) {
                if (projectState.deletedLoading && deleted.isEmpty()) {
                    LoadingState("Loading deleted chats…", Modifier.fillMaxSize().padding(top = PageHeaderHeight))
                } else if (projectState.error != null && deleted.isEmpty()) {
                    EmptyView(
                        title = "Couldn't load deleted chats",
                        description = projectState.error ?: "Failed to load deleted chats.",
                        icon = TablerIcons.Outline.AlertTriangle,
                        iconTint = NewTheme.Danger,
                        modifier = Modifier.fillMaxSize().padding(top = PageHeaderHeight),
                    )
                } else if (deleted.isEmpty()) {
                    EmptyView(
                        title = "No deleted chats",
                        description = "Chats you delete will appear here until permanently purged.",
                        icon = TablerIcons.Outline.Message,
                        iconTint = NewTheme.TextMuted,
                        modifier = Modifier.fillMaxSize().padding(top = PageHeaderHeight),
                    )
                } else {
                    val cardColor = MaterialTheme.colorScheme.surfaceContainer
                    val radius = NewTheme.CardRadius
                    LazyColumn(
                        modifier = Modifier.fillMaxSize(),
                        contentPadding = PaddingValues(start = 16.dp, end = 16.dp, top = PageHeaderHeight, bottom = PageBottomPadding),
                    ) {
                        item(key = "heading") {
                            Text(
                                "${deleted.size} deleted chat${if (deleted.size == 1) "" else "s"}",
                                color = MaterialTheme.colorScheme.secondary,
                                style = MaterialTheme.typography.titleSmall,
                                fontWeight = FontWeight.SemiBold,
                                modifier = Modifier.padding(start = 12.dp, top = 22.dp, bottom = 8.dp),
                            )
                        }
                        itemsIndexed(deleted, key = { _, it -> it.id }) { index, item ->
                            val shape =
                                RoundedCornerShape(
                                    topStart = if (index == 0) radius else 0.dp,
                                    topEnd = if (index == 0) radius else 0.dp,
                                    bottomStart = if (index == deleted.lastIndex) radius else 0.dp,
                                    bottomEnd = if (index == deleted.lastIndex) radius else 0.dp,
                                )
                            Column(modifier = Modifier.fillMaxWidth().clip(shape).background(cardColor)) {
                                DeletedRow(item = item, busy = busyId == item.id || busyId == "all", onRestore = {
                                        restore(
                                            item.id,
                                        )
                                    }, onDelete = {
                                        val title = item.title
                                        confirmAlert(
                                            "Delete Chat Permanently",
                                            "\"$title\" and its message history will be permanently deleted. This cannot be undone.",
                                            listOf(
                                                ConfirmButton("Cancel", cancel = true),
                                                ConfirmButton("Delete", destructive = true, onPress = {
                                                    busyId = item.id
                                                    scope.launch {
                                                        try {
                                                            val targetServer = serverId ?: return@launch
                                                            withContext(
                                                                Dispatchers.IO,
                                                            ) { AppContainer.sessionRepository.permanentlyDeleteSession(item.id, targetServer) }
                                                        } catch (e: Exception) {
                                                            confirmAlert("Failed", e.message ?: "Unable to delete chat.")
                                                        } finally {
                                                            busyId = null
                                                        }
                                                    }
                                                }),
                                            ),
                                        )
                                    })
                                if (index < deleted.lastIndex) SectionDivider()
                            }
                        }
                    }
                }
            }
            PageHeader(
                title = "Deleted Chats",
                subtitle = serverName,
                groupActions = false,
                blurred = true,
                onBack = onBack,
                actions =
                    if (deleted.isNotEmpty()) {
                        {
                            TonalIconButton(onClick = {
                                confirmAlert(
                                    "Restore All Chats",
                                    "Restore all ${deleted.size} deleted chats back to your workspace?",
                                    listOf(
                                        ConfirmButton("Cancel", cancel = true),
                                        ConfirmButton("Restore All", onPress = {
                                            busyId = "all"
                                            scope.launch {
                                                try {
                                                    val targetServer = serverId ?: return@launch
                                                    withContext(Dispatchers.IO) {
                                                        for (s in AppContainer.projectStateHolder.state.value.deletedSessions) {
                                                            AppContainer.sessionRepository
                                                                .restoreSession(
                                                                    s.id,
                                                                    targetServer,
                                                                )
                                                        }
                                                    }
                                                } catch (e: Exception) {
                                                    confirmAlert("Failed", e.message ?: "Unable to restore all chats.")
                                                } finally {
                                                    busyId = null
                                                }
                                            }
                                        }),
                                    ),
                                )
                            }, modifier = Modifier.size(36.dp)) {
                                Icon(
                                    TablerIcons.Outline.Restore,
                                    contentDescription = "Restore all",
                                    tint = NewTheme.TextPrimary,
                                    modifier = Modifier.size(17.dp),
                                )
                            }
                            TonalIconButton(onClick = {
                                confirmAlert(
                                    "Delete All Chats Permanently",
                                    "All ${deleted.size} deleted chats and their entire message history will be permanently removed. This cannot be undone.",
                                    listOf(
                                        ConfirmButton("Cancel", cancel = true),
                                        ConfirmButton("Delete All", destructive = true, onPress = {
                                            busyId = "all"
                                            scope.launch {
                                                try {
                                                    val targetServer = serverId ?: return@launch
                                                    withContext(Dispatchers.IO) {
                                                        for (s in AppContainer.projectStateHolder.state.value.deletedSessions) {
                                                            AppContainer.sessionRepository
                                                                .permanentlyDeleteSession(
                                                                    s.id,
                                                                    targetServer,
                                                                )
                                                        }
                                                    }
                                                } catch (e: Exception) {
                                                    confirmAlert("Failed", e.message ?: "Unable to delete all chats.")
                                                } finally {
                                                    busyId = null
                                                }
                                            }
                                        }),
                                    ),
                                )
                            }, enabled = busyId == null, modifier = Modifier.size(36.dp)) {
                                Icon(
                                    TablerIcons.Outline.Trash,
                                    contentDescription = "Delete all",
                                    tint = NewTheme.Danger,
                                    modifier = Modifier.size(17.dp),
                                )
                            }
                        }
                    } else {
                        null
                    },
                modifier = Modifier.align(Alignment.TopCenter),
            )
        }
    }
}

@Composable
private fun DeletedRow(
    item: SessionListItem,
    busy: Boolean,
    onRestore: () -> Unit,
    onDelete: () -> Unit,
) {
    val ts = item.deleted_at ?: item.updated_at
    Row(
        modifier = Modifier.fillMaxWidth().padding(start = 18.dp, end = 8.dp, top = 12.dp, bottom = 12.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(modifier = Modifier.weight(1f).padding(end = 8.dp)) {
            Text(
                item.title,
                color = NewTheme.TextPrimary,
                fontSize = 16.sp,
                fontWeight = FontWeight.SemiBold,
                maxLines = 2,
                overflow = TextOverflow.Ellipsis,
            )
            Text(
                "${folderName(item.cwd)} · ${formatRelativeTime(ts).ifBlank { "recently" }}",
                color = NewTheme.TextMuted,
                fontSize = 12.sp,
                fontFamily = ConsoleMonoFamily,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.padding(top = 3.dp),
            )
        }
        if (busy) {
            Box(modifier = Modifier.size(80.dp), contentAlignment = Alignment.Center) {
                LoadingIndicator(color = NewTheme.TextSecondary, modifier = Modifier.size(18.dp))
            }
        } else {
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                TonalIconButton(onClick = onRestore) {
                Icon(
                    TablerIcons.Outline.Restore,
                    contentDescription = "Restore",
                    tint = NewTheme.TextPrimary,
                    modifier = Modifier.size(20.dp),
                )
                }
                TonalIconButton(onClick = onDelete) {
                Icon(
                    TablerIcons.Outline.Trash,
                    contentDescription = "Delete permanently",
                    tint = NewTheme.Danger,
                    modifier = Modifier.size(20.dp),
                )
                }
            }
        }
    }
}
