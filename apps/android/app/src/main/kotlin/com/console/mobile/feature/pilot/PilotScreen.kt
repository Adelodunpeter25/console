package com.console.mobile.feature.pilot

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.console.mobile.AppContainer
import com.console.mobile.data.model.SessionRowStatus
import com.console.mobile.feature.home.FilterPickerRow
import com.console.mobile.feature.home.HomeFilterChipsRow
import com.console.mobile.ui.components.common.new.ActionButton
import com.console.mobile.ui.components.common.new.BaseSheet
import com.console.mobile.ui.components.common.new.SectionCard
import com.console.mobile.ui.components.common.new.SectionDivider
import com.console.mobile.data.repo.mergeServerLists
import com.console.mobile.data.store.PilotAvailability
import com.console.mobile.ui.components.common.new.EmptyView
import com.console.mobile.ui.components.common.new.PageBottomPadding
import com.console.mobile.ui.components.common.new.PageHeader
import com.console.mobile.ui.components.common.new.PageHeaderHeight
import com.console.mobile.ui.components.common.new.PilotIconVector
import com.console.mobile.ui.components.common.new.RollingDotSpinner
import com.console.mobile.ui.components.common.new.ServerIconVector
import com.console.mobile.ui.theme.NewTheme
import console.v1.SessionListItem
import io.github.lyxnx.compose.ui.tablericons.TablerIcons
import io.github.lyxnx.compose.ui.tablericons.outline.AlertTriangle
import io.github.lyxnx.compose.ui.tablericons.outline.Check
import io.github.lyxnx.compose.ui.tablericons.outline.ChevronDown
import io.github.lyxnx.compose.ui.tablericons.outline.ChevronRight

private fun working(s: SessionListItem) = s.status == "working" || SessionRowStatus.fromValue(s.row_status) == SessionRowStatus.Running

private fun needsYou(s: SessionListItem) = SessionRowStatus.fromValue(s.row_status) == SessionRowStatus.NeedsAttention

/** Pilots: the chats that split work over sessions they start. */
@Composable
fun PilotScreen(onOpenChat: (String) -> Unit = {}) {
    val projectState by AppContainer.projectStateHolder.state.collectAsStateWithLifecycle()
    val environmentsState by AppContainer.environmentsStateHolder.state.collectAsStateWithLifecycle()
    val pilotServers by PilotAvailability.servers.collectAsStateWithLifecycle()
    val sessionStatuses by AppContainer.sessionStateHolder.statuses.collectAsStateWithLifecycle()
    val merged =
        remember(environmentsState.environments, projectState.sessionsByServer, projectState.projectsByServer) {
            mergeServerLists(
                environmentsState.environments,
                projectState.sessionsByServer,
                projectState.projectsByServer,
                null,
                emptySet(),
            )
        }
    val onServers = pilotServers.filterValues { it }.keys
    val onEnvironments = environmentsState.environments.filter { it.id in onServers }
    val showServer = onServers.size > 1
    var serverFilter by remember { mutableStateOf(AppContainer.preferencesStore.pilotServerFilter?.takeIf { it in onServers }) }
    var projectFilter by remember { mutableStateOf(AppContainer.preferencesStore.pilotProjectFilters) }
    var serverPickerOpen by remember { mutableStateOf(false) }
    var projectPickerOpen by remember { mutableStateOf(false) }
    val allSections =
        remember(merged, sessionStatuses, pilotServers, serverFilter) {
            buildPilotSections(
                merged.sessions.filter { s -> merged.serverOf[s.id]?.id.let { it in onServers && (serverFilter == null || it == serverFilter) } },
                merged.projects,
                serverNameOf = { if (showServer) merged.serverOf[it.id]?.name else null },
                isWorking = {
                    sessionStatuses[it.id] == com.console.mobile.data.model.SessionStatus.Working || working(it)
                },
                needsYou = {
                    sessionStatuses[it.id] == com.console.mobile.data.model.SessionStatus.NeedsAttention || needsYou(it)
                },
            )
        }
    val sections =
        remember(allSections, projectFilter) {
            if (projectFilter.isEmpty()) allSections else allSections.filter { it.key in projectFilter }
        }
    var collapsed by remember { mutableStateOf(AppContainer.preferencesStore.loadCollapsedPilots()) }
    fun toggle(key: String) {
        collapsed = if (key in collapsed) collapsed - key else collapsed + key
        AppContainer.preferencesStore.saveCollapsedPilots(collapsed)
    }

    Box(modifier = Modifier.fillMaxSize().background(NewTheme.Background)) {
        val filtering = serverFilter != null || projectFilter.isNotEmpty()
        if (allSections.isEmpty()) {
            EmptyView(
                title = "No pilots yet",
                description = "A pilot splits a request over sessions and tells you what came of them.",
                icon = PilotIconVector,
                modifier = Modifier.align(Alignment.Center).padding(top = PageHeaderHeight),
            )
        } else {
            LazyColumn(
                contentPadding = PaddingValues(top = PageHeaderHeight + 4.dp, bottom = PageBottomPadding),
                modifier = Modifier.fillMaxSize().padding(horizontal = 16.dp),
            ) {
                if (onEnvironments.size > 1 || allSections.isNotEmpty()) {
                    item(key = "pilot-filters") {
                        HomeFilterChipsRow(
                            multiEnv = onEnvironments.size > 1,
                            envLabel = serverFilter?.let { id -> onEnvironments.firstOrNull { it.id == id }?.name } ?: "All environments",
                            envActive = serverFilter != null,
                            onEnvClick = { serverPickerOpen = true },
                            showProjects = true,
                            projectLabel = pilotFilterLabel(projectFilter, allSections),
                            projectActive = projectFilter.isNotEmpty(),
                            onProjectClick = { projectPickerOpen = true },
                        )
                    }
                }
                if (sections.isEmpty() && filtering) {
                    item(key = "pilot-filtered-empty") {
                        EmptyView(
                            title = "No pilots match",
                            description = "Change or clear the filters above.",
                            icon = PilotIconVector,
                        )
                    }
                }
                sections.forEachIndexed { index, section ->
                    item(key = "header-${section.key}") {
                        PilotSectionHeader(section, isFirst = index == 0)
                    }
                    items(section.pilots, key = { "pilot-${section.key}-${it.pilot.id}" }) { card ->
                        val open = card.pilot.id !in collapsed
                        PilotRow(
                            card = card,
                            expanded = open,
                            onClick = { onOpenChat(card.pilot.id) },
                            onToggle = { toggle(card.pilot.id) },
                        )
                        if (open) {
                            card.below.forEach { node ->
                                NestedSessionRow(node, isWorking = working(node.session), onClick = { onOpenChat(node.session.id) })
                            }
                        }
                    }
                }
            }
        }
        PageHeader(title = "Pilot", blurred = true, modifier = Modifier.align(Alignment.TopCenter))
    }

    if (serverPickerOpen) {
        BaseSheet(onDismiss = { serverPickerOpen = false }, title = "Environments") {
            SectionCard {
                FilterPickerRow(label = "All environments", selected = serverFilter == null, onClick = {
                    serverFilter = null
                    AppContainer.preferencesStore.pilotServerFilter = null
                    serverPickerOpen = false
                })
                onEnvironments.forEach { env ->
                    SectionDivider()
                    FilterPickerRow(label = env.name, selected = serverFilter == env.id, onClick = {
                        serverFilter = env.id
                        AppContainer.preferencesStore.pilotServerFilter = env.id
                        serverPickerOpen = false
                    })
                }
            }
        }
    }
    if (projectPickerOpen) {
        BaseSheet(onDismiss = { projectPickerOpen = false }, title = "Projects") {
            SectionCard {
                FilterPickerRow(label = "All projects", selected = projectFilter.isEmpty(), onClick = {
                    projectFilter = emptySet()
                    AppContainer.preferencesStore.pilotProjectFilters = emptySet()
                })
                allSections.forEach { section ->
                    SectionDivider()
                    FilterPickerRow(
                        label = if (section.key == ALL_PROJECTS_KEY) "Several projects" else section.title,
                        selected = section.key in projectFilter,
                        onClick = {
                            projectFilter = if (section.key in projectFilter) projectFilter - section.key else projectFilter + section.key
                            AppContainer.preferencesStore.pilotProjectFilters = projectFilter
                        },
                    )
                }
            }
            ActionButton(text = "Done", onClick = { projectPickerOpen = false }, modifier = Modifier.fillMaxWidth().padding(top = 12.dp))
        }
    }
}

private fun pilotFilterLabel(
    filter: Set<String>,
    sections: List<PilotSection>,
): String {
    val names = filter.mapNotNull { key -> sections.firstOrNull { it.key == key }?.let { if (it.key == ALL_PROJECTS_KEY) "Several projects" else it.title } }
    return when (names.size) {
        0 -> "All projects"
        1 -> names.single()
        else -> "${names.size} projects"
    }
}

@Composable
private fun PilotSectionHeader(
    section: PilotSection,
    isFirst: Boolean,
) {
    Row(
        modifier = Modifier.fillMaxWidth().padding(top = if (isFirst) 4.dp else 14.dp).padding(horizontal = 12.dp, vertical = 8.dp),
        verticalAlignment = Alignment.Bottom,
    ) {
        Text(
            section.title,
            color = NewTheme.Accent,
            fontSize = 14.sp,
            fontWeight = FontWeight.SemiBold,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.alignByBaseline().weight(1f, fill = false),
        )
        Text(
            section.pilots.size.toString(),
            color = NewTheme.TextMuted,
            fontSize = 12.sp,
            modifier = Modifier.alignByBaseline().padding(start = 8.dp),
        )
    }
}

@Composable
private fun PilotRow(
    card: PilotCard,
    expanded: Boolean,
    onClick: () -> Unit,
    onToggle: () -> Unit,
) {
    Row(
        modifier =
            Modifier
                .fillMaxWidth()
                .clip(RoundedCornerShape(16.dp))
                .clickable(onClick = onClick)
                .padding(horizontal = 12.dp, vertical = 10.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Box(modifier = Modifier.padding(end = 14.dp).size(20.dp), contentAlignment = Alignment.Center) {
            if (card.needsYou > 0) {
                Icon(TablerIcons.Outline.AlertTriangle, contentDescription = "Needs you", tint = NewTheme.Warning, modifier = Modifier.size(20.dp))
            } else {
                Icon(PilotIconVector, contentDescription = "Pilot", tint = NewTheme.Accent, modifier = Modifier.size(20.dp))
            }
        }
        Column(modifier = Modifier.weight(1f).padding(end = 10.dp), verticalArrangement = Arrangement.spacedBy(3.dp)) {
            Text(
                card.pilot.title,
                color = NewTheme.TextPrimary,
                fontSize = 16.sp,
                fontWeight = FontWeight.SemiBold,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                if (card.serverName != null) {
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(3.dp)) {
                        Icon(ServerIconVector, contentDescription = card.serverName, tint = NewTheme.TextSecondary, modifier = Modifier.size(12.dp))
                        Text(card.serverName, color = NewTheme.TextSecondary, fontSize = 12.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    }
                }
                Text(
                    pilotSummary(card),
                    color = if (card.needsYou > 0) NewTheme.Warning else NewTheme.TextMuted,
                    fontSize = 12.sp,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
        if (card.below.isNotEmpty()) {
            Box(
                modifier = Modifier.size(32.dp).clip(CircleShape).clickable(onClick = onToggle),
                contentAlignment = Alignment.Center,
            ) {
                Icon(
                    if (expanded) TablerIcons.Outline.ChevronDown else TablerIcons.Outline.ChevronRight,
                    contentDescription = if (expanded) "Hide sessions" else "Show sessions",
                    tint = NewTheme.TextMuted,
                    modifier = Modifier.size(18.dp),
                )
            }
        }
    }
}

@Composable
private fun NestedSessionRow(
    node: PilotNode,
    isWorking: Boolean,
    onClick: () -> Unit,
) {
    val session = node.session
    val asks = needsYou(session)
    Row(
        modifier =
            Modifier
                .fillMaxWidth()
                .padding(start = (22 * node.depth).dp)
                .clip(RoundedCornerShape(14.dp))
                .clickable(onClick = onClick)
                .padding(horizontal = 12.dp, vertical = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Box(modifier = Modifier.padding(end = 12.dp).size(18.dp), contentAlignment = Alignment.Center) {
            when {
                asks -> Icon(TablerIcons.Outline.AlertTriangle, contentDescription = "Needs you", tint = NewTheme.Warning, modifier = Modifier.size(17.dp))
                isWorking -> RollingDotSpinner(color = NewTheme.Accent, modifier = Modifier.size(16.dp))
                else -> Icon(TablerIcons.Outline.Check, contentDescription = "Done", tint = NewTheme.TextMuted, modifier = Modifier.size(17.dp))
            }
        }
        Text(
            session.title,
            color = NewTheme.TextPrimary,
            fontSize = 14.sp,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.weight(1f),
        )
    }
}
