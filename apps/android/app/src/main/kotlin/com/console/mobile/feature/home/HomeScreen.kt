package com.console.mobile.feature.home

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.Snackbar
import androidx.compose.material3.SnackbarDuration
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.SnackbarResult
import androidx.compose.material3.SwipeToDismissBox
import androidx.compose.material3.Text
import androidx.compose.material3.pulltorefresh.PullToRefreshBox
import androidx.compose.material3.rememberSwipeToDismissBoxState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.repeatOnLifecycle
import com.console.mobile.AppContainer
import com.console.mobile.core.chat.GroupedProjectSection
import com.console.mobile.core.chat.buildGroupedProjectSections
import com.console.mobile.core.chat.formatProjectTitle
import com.console.mobile.core.chat.sessionBranch
import com.console.mobile.core.util.ScrollMemory
import com.console.mobile.core.util.folderName
import com.console.mobile.data.model.SessionRowStatus
import com.console.mobile.data.model.SessionStatus
import com.console.mobile.data.repo.mergeServerLists
import com.console.mobile.data.store.NO_PROJECT_FILTER_ID
import com.console.mobile.data.store.ServerHealth
import com.console.mobile.ui.components.common.new.ActionButton
import com.console.mobile.ui.components.common.new.BaseSheet
import com.console.mobile.ui.components.common.new.EmptyView
import com.console.mobile.ui.components.common.new.ExpandingSearchHeader
import com.console.mobile.ui.components.common.new.ExpressivePill
import com.console.mobile.ui.components.common.new.HeaderIconButton
import com.console.mobile.ui.components.common.new.PageBottomPadding
import com.console.mobile.ui.components.common.new.PageHeader
import com.console.mobile.ui.components.common.new.PageHeaderHeight
import com.console.mobile.ui.components.common.new.ProvideHazeState
import com.console.mobile.ui.components.common.new.ProvideStillScroll
import com.console.mobile.ui.components.common.new.SectionCard
import com.console.mobile.ui.components.common.new.SectionDivider
import com.console.mobile.ui.components.common.new.ServerIconVector
import com.console.mobile.ui.components.common.new.hideKeyboardOnScroll
import com.console.mobile.ui.components.common.new.roundedClickable
import com.console.mobile.ui.components.confirmAlert
import com.console.mobile.ui.theme.NewTheme
import console.v1.SessionListItem
import dev.chrisbanes.haze.hazeSource
import io.github.lyxnx.compose.ui.tablericons.TablerIcons
import io.github.lyxnx.compose.ui.tablericons.outline.AlertTriangle
import io.github.lyxnx.compose.ui.tablericons.outline.Check
import io.github.lyxnx.compose.ui.tablericons.outline.Folder
import io.github.lyxnx.compose.ui.tablericons.outline.Message
import io.github.lyxnx.compose.ui.tablericons.outline.Search
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.drop
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.joinAll
import kotlinx.coroutines.launch

/**
 * Port of screens/home/home-screen.tsx + components/home/session-list.tsx + hooks/useHomeSessions.
 * Grouped project sections (pinned, projects), search, pull-refresh, compose.
 *
 * The row, section header, and long-press sheet live in [SessionRow],
 * [SessionSectionHeader], and [SessionActionsSheet].
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun HomeScreen(
    onOpenSettings: () -> Unit,
    onOpenChat: (String) -> Unit,
) {
    val scope = rememberCoroutineScope()
    val snackbarHost = remember { SnackbarHostState() }
    val projectState by AppContainer.projectStateHolder.state.collectAsStateWithLifecycle()
    val environmentsState by AppContainer.environmentsStateHolder.state.collectAsStateWithLifecycle()
    // Only the drafts matter to this list. Collecting the whole chat map made
    // the list regroup every chat on each streamed token of any running chat.
    val chatStates = AppContainer.chatStateHolder.sessions
    val listDrafts by remember {
        chatStates
            .map {
                com.console.mobile.core.chat
                    .draftChatsForList(it)
            }.distinctUntilChanged()
    }.collectAsStateWithLifecycle(
        initialValue =
            com.console.mobile.core.chat
                .draftChatsForList(chatStates.value),
    )
    val draftIds by remember {
        chatStates
            .map {
                com.console.mobile.core.chat
                    .draftChatIds(it)
            }.distinctUntilChanged()
    }.collectAsStateWithLifecycle(
        initialValue =
            com.console.mobile.core.chat
                .draftChatIds(chatStates.value),
    )
    val sessionStatuses by AppContainer.sessionStateHolder.statuses.collectAsStateWithLifecycle()
    val allAutomations by AppContainer.automationsRepository.automations.collectAsStateWithLifecycle()
    val allWebhooks by AppContainer.automationsRepository.webhooks.collectAsStateWithLifecycle()
    val automationSessionIds =
        remember(allAutomations) {
            allAutomations.filter { it.status == "active" || it.status == "paused" }.map { it.sessionId }.toSet()
        }
    val webhookSessionIds =
        remember(allWebhooks) {
            allWebhooks.filter { it.status == "active" }.map { it.sessionId }.toSet()
        }
    var searchOpen by remember { mutableStateOf(false) }
    var searchQuery by remember { mutableStateOf("") }
    var refreshing by remember { mutableStateOf(false) }
    var activeSession by remember { mutableStateOf<SessionListItem?>(null) }
    var envPickerOpen by remember { mutableStateOf(false) }
    var projectPickerOpen by remember { mutableStateOf(false) }
    val branches by AppContainer.gitRepository.projectBranches.collectAsStateWithLifecycle()
    // Section keys whose sessions are hidden (Pinned/Settled/project ids),
    // persisted across app restarts.
    var collapsedSections by remember { mutableStateOf(AppContainer.preferencesStore.loadCollapsedSections()) }
    val toggleSection: (String) -> Unit = { key ->
        collapsedSections = if (key in collapsedSections) collapsedSections - key else collapsedSections + key
        AppContainer.preferencesStore.saveCollapsedSections(collapsedSections)
    }

    LaunchedEffect(environmentsState.environments) {
        AppContainer.sessionRepository.loadMissingServers()
    }
    LaunchedEffect(searchQuery) {
        val trimmed = searchQuery.trim()
        if (trimmed.isEmpty()) return@LaunchedEffect
        kotlinx.coroutines.delay(150)
        AppContainer.sessionRepository.searchSessions(trimmed)
    }
    // A newer server puts each project's branch in the list. One that names none
    // at all predates that, and is watched, one stream per project, while Home shows.
    val watchedProjects =
        remember(projectState.projectsByServer) {
            projectState.projectsByServer.filterValues { list -> list.isNotEmpty() && list.all { it.branch.isEmpty() } }
        }
    val lifecycleOwner = LocalLifecycleOwner.current
    LaunchedEffect(watchedProjects, lifecycleOwner) {
        if (watchedProjects.isEmpty()) return@LaunchedEffect
        lifecycleOwner.repeatOnLifecycle(Lifecycle.State.STARTED) {
            AppContainer.gitRepository.watchProjectBranches(watchedProjects)
        }
    }

    val multiEnv = environmentsState.environments.size > 1
    val merged =
        remember(
            environmentsState.environments,
            projectState.sessionsByServer,
            projectState.projectsByServer,
            projectState.envFilter,
            projectState.projectFilter,
        ) {
            mergeServerLists(
                environmentsState.environments,
                projectState.sessionsByServer,
                projectState.projectsByServer,
                projectState.envFilter,
                projectState.projectFilter,
            )
        }
    val pilotServers by com.console.mobile.data.store.PilotAvailability.servers.collectAsStateWithLifecycle()
    val mergedSessions =
        remember(merged, pilotServers) {
            com.console.mobile.feature.pilot.withoutPilotFamilies(merged.sessions) { pilotServers[merged.serverOf[it.id]?.id] == true }
        }
    val mergedProjects = merged.projects
    val sessionEnvMap = merged.serverOf
    // The project picker lists every project of the servers in view, ignoring the project filter.
    val allUnfiltered =
        remember(
            environmentsState.environments,
            projectState.sessionsByServer,
            projectState.projectsByServer,
            projectState.envFilter,
        ) {
            mergeServerLists(
                environmentsState.environments,
                projectState.sessionsByServer,
                projectState.projectsByServer,
                projectState.envFilter,
                emptySet(),
            )
        }
    val allAvailableProjects = allUnfiltered.projects
    // Chats with no project at all, shown in the picker as "General".
    val hasGeneralChats = allUnfiltered.sessions.any { it.project_id == null }

    var filter by remember { mutableStateOf(HomeFilter.All) }
    val allSections: List<GroupedProjectSection> =
        remember(mergedSessions, mergedProjects, listDrafts, searchQuery) {
            buildGroupedProjectSections(mergedSessions, mergedProjects, listDrafts, searchQuery)
        }
    val sections: List<GroupedProjectSection> =
        remember(allSections, filter, sessionStatuses) {
            if (filter == HomeFilter.All) {
                allSections
            } else {
                allSections.mapNotNull { section ->
                    val kept = section.data.filter { filter.matches(sessionStatuses[it.id] ?: SessionStatus.fromValue(it.status)) }
                    if (kept.isEmpty()) null else section.copy(data = kept)
                }
            }
        }
    // A server counts as loading until it has answered once. The loading flag alone
    // is off for the first frames, before the fetch starts, and an empty list with a
    // saved filter then flashes "Clear filters".
    val awaitingFirstLoad =
        environmentsState.environments.any { env ->
            env.id !in projectState.sessionsByServer && env.id !in projectState.errorsByServer
        }
    val isLoading = (projectState.loadingServers.isNotEmpty() || awaitingFirstLoad) && allSections.isEmpty()

    val projectIndex = remember(mergedProjects) { ProjectIndex(mergedProjects) }
    val projectIndexByServer = remember(projectState.projectsByServer) { mutableMapOf<String, ProjectIndex>() }

    fun projectNameFor(s: SessionListItem): String {
        val proj = projectIndex.find(s.cwd, s.project_id)
        return proj?.name ?: folderName(s.cwd).ifBlank { "General" }.let { formatProjectTitle(it) }
    }

    fun branchFor(s: SessionListItem): String? {
        val serverId = sessionEnvMap[s.id]?.id ?: return s.worktree?.branch?.takeIf { it.isNotBlank() }
        val own =
            projectIndexByServer
                .getOrPut(serverId) { ProjectIndex(projectState.projectsOf(serverId)) }
                .find(s.cwd, s.project_id)
        val watched = own?.let { branches[AppContainer.gitRepository.projectBranchKey(serverId, it.id)] }
        return sessionBranch(s.worktree?.branch, own?.branch?.ifBlank { null } ?: watched)
    }

    fun onRefresh() {
        refreshing = true
        scope.launch {
            try {
                AppContainer.sessionRepository.loadAllServers().joinAll()
            } finally {
                refreshing = false
            }
        }
    }

    fun startChat(projectId: String?) {
        // A project belongs to one server, so choosing it also chooses the server.
        val owner =
            projectId?.let { id ->
                projectState.projectsByServer.entries
                    .firstOrNull { (_, l) -> l.any { it.id == id } }
                    ?.key
            }
        val id = AppContainer.startNewChat(owner, projectId)
        AppContainer.appStateHolder.openChatSession(id)
        onOpenChat(id)
    }

    ProvideHazeState { hazeState ->
        Column(modifier = Modifier.fillMaxSize().background(NewTheme.Background)) {
            Box(modifier = Modifier.weight(1f).fillMaxWidth()) {
                PullToRefreshBox(
                    isRefreshing = refreshing,
                    onRefresh = ::onRefresh,
                    modifier = Modifier.fillMaxSize().hazeSource(state = hazeState),
                ) {
                    if (isLoading) {
                        Column(modifier = Modifier.fillMaxSize().padding(horizontal = 16.dp).padding(top = PageHeaderHeight)) {
                            HomeSkeleton()
                        }
                    } else if (allSections.isEmpty() &&
                        projectState.error != null &&
                        projectState.errorsByServer.size >= environmentsState.environments.size
                    ) {
                        LazyColumn(
                            contentPadding = PaddingValues(top = PageHeaderHeight + 8.dp, bottom = PageBottomPadding),
                            modifier = Modifier.fillMaxSize().padding(horizontal = 16.dp),
                        ) {
                            item {
                                EmptyView(
                                    title = "Couldn't load chats",
                                    description = projectState.error ?: "Failed to load chat sessions.",
                                    icon = TablerIcons.Outline.AlertTriangle,
                                    iconTint = NewTheme.Danger,
                                )
                            }
                        }
                    } else if (allSections.isEmpty() && (projectState.projectFilter.isNotEmpty() || projectState.envFilter != null) && searchQuery.isBlank()) {
                        val filteredLabel = projectFilterLabel(projectState.projectFilter, allAvailableProjects)
                        val filteredEnv = projectState.envFilter?.let { id -> environmentsState.environments.firstOrNull { it.id == id } }
                        LazyColumn(
                            contentPadding = PaddingValues(top = PageHeaderHeight + 8.dp, bottom = PageBottomPadding),
                            modifier = Modifier.fillMaxSize().padding(horizontal = 16.dp),
                        ) {
                            item(key = "multihost-filters") {
                                HomeFilterChipsRow(
                                    multiEnv = multiEnv,
                                    envLabel = filteredEnv?.name ?: "All environments",
                                    envActive = projectState.envFilter != null,
                                    onEnvClick = { envPickerOpen = true },
                                    showProjects = allAvailableProjects.isNotEmpty() || hasGeneralChats,
                                    projectLabel = filteredLabel,
                                    projectActive = projectState.projectFilter.isNotEmpty(),
                                    onProjectClick = { projectPickerOpen = true },
                                )
                            }
                            item {
                                EmptyView(
                                    title = "No chats in ${filteredEnv?.name ?: filteredLabel}",
                                    description = "No sessions here yet. Start a new chat in this project, or clear the filter to see every chat.",
                                    icon = TablerIcons.Outline.Folder,
                                    action = {
                                        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                            ActionButton(
                                                text = "New chat",
                                                onClick = { startChat(projectState.projectFilter.singleOrNull() ?: AppContainer.lastChatProject()?.id) },
                                            )
                                        }
                                    },
                                )
                            }
                            item {
                                ActionButton(
                                    text = "Clear filters",
                                    onClick = {
                                        AppContainer.projectStateHolder.setProjectFilter(emptySet())
                                        AppContainer.projectStateHolder.setEnvFilter(null)
                                    },
                                    modifier = Modifier.fillMaxWidth(),
                                )
                            }
                        }
                    } else if (allSections.isEmpty()) {
                        LazyColumn(
                            contentPadding = PaddingValues(top = PageHeaderHeight + 8.dp, bottom = PageBottomPadding),
                            modifier = Modifier.fillMaxSize().padding(horizontal = 16.dp),
                        ) {
                            item {
                                EmptyView(
                                    title = if (searchQuery.isNotBlank()) "No matching sessions" else "No chat sessions",
                                    description = if (searchQuery.isNotBlank()) "No chats found matching \"$searchQuery\"." else "Start a new chat or select a project folder to get started.",
                                    icon = if (searchQuery.isNotBlank()) TablerIcons.Outline.Search else TablerIcons.Outline.Message,
                                    action =
                                        if (searchQuery.isBlank()) {
                                            { ActionButton(text = "New chat", onClick = { startChat(AppContainer.lastChatProject()?.id) }) }
                                        } else {
                                            null
                                        },
                                )
                            }
                        }
                    } else {
                        val restored = remember { ScrollMemory.get(HOME_SESSIONS_SCROLL_KEY) }
                        val listState =
                            rememberLazyListState(
                                initialFirstVisibleItemIndex = restored?.index ?: 0,
                                initialFirstVisibleItemScrollOffset = restored?.offset ?: 0,
                            )
                        // Home is rebuilt whenever the chat screen is closed, so
                        // keep its place continuously rather than on dispose.
                        LaunchedEffect(listState) {
                            snapshotFlow {
                                listState.firstVisibleItemIndex to listState.firstVisibleItemScrollOffset
                            }.collect { (index, offset) ->
                                ScrollMemory.save(HOME_SESSIONS_SCROLL_KEY, index, offset)
                            }
                        }
                        // A new query is a different list of rows, so the old offset
                        // lands somewhere arbitrary (or out of bounds once results
                        // shrink). Jump to the top as the user types — but not on
                        // entry, where the remembered position is being restored.
                        LaunchedEffect(listState) {
                            snapshotFlow { searchQuery }
                                .drop(1)
                                .collect { listState.scrollToItem(0) }
                        }
                        // Tapping a row must not finish scrolling it into view:
                        // rows under the finger stay where they are.
                        ProvideStillScroll {
                            LazyColumn(
                                state = listState,
                                contentPadding = PaddingValues(top = PageHeaderHeight, bottom = PageBottomPadding),
                                modifier = Modifier.fillMaxSize().padding(horizontal = 16.dp).hideKeyboardOnScroll(),
                            ) {
                                if (multiEnv || allAvailableProjects.isNotEmpty() || hasGeneralChats) {
                                    item(key = "multihost-filters") {
                                        HomeFilterChipsRow(
                                            multiEnv = multiEnv,
                                            envLabel = projectState.envFilter?.let { id -> environmentsState.environments.firstOrNull { it.id == id }?.name } ?: "All environments",
                                            envActive = projectState.envFilter != null,
                                            onEnvClick = { envPickerOpen = true },
                                            showProjects = allAvailableProjects.isNotEmpty() || hasGeneralChats,
                                            projectLabel = projectFilterLabel(projectState.projectFilter, allAvailableProjects),
                                            projectActive = projectState.projectFilter.isNotEmpty(),
                                            onProjectClick = { projectPickerOpen = true },
                                        )
                                    }
                                }
                                val offline =
                                    environmentsState.environments.filter {
                                        projectState.serverHealth[it.id] == ServerHealth.Offline
                                    }
                                if (offline.isNotEmpty()) {
                                    item(key = "env-errors") {
                                        Row(
                                            modifier = Modifier.fillMaxWidth().padding(bottom = 8.dp),
                                            verticalAlignment = Alignment.CenterVertically,
                                        ) {
                                            Text(
                                                if (offline.size == 1) {
                                                    "Can't reach ${offline.single().name}"
                                                } else if (offline.size == environmentsState.environments.size) {
                                                    "Can't reach your servers"
                                                } else {
                                                    "${offline.size} servers offline"
                                                },
                                                color = NewTheme.Warning,
                                                fontSize = 13.sp,
                                                modifier = Modifier.weight(1f),
                                            )
                                            if (offline.isNotEmpty()) {
                                                Text(
                                                    if (offline.size == 1) "Retry" else "Retry all",
                                                    color = NewTheme.Warning,
                                                    fontSize = 13.sp,
                                                    fontWeight = FontWeight.Medium,
                                                    modifier =
                                                        Modifier
                                                            .clip(RoundedCornerShape(6.dp))
                                                            .clickable(onClickLabel = "Retry servers") {
                                                                AppContainer.eventBusCoordinator
                                                                    .retry(offline.map { it.id })
                                                            }.padding(horizontal = 8.dp, vertical = 6.dp),
                                                )
                                            }
                                        }
                                    }
                                }
                                if (sections.isEmpty()) {
                                    item(key = "filter-empty") {
                                        EmptyView(
                                            title = "No ${filter.label.lowercase()} sessions",
                                            description = "Nothing here right now.",
                                            icon = TablerIcons.Outline.Message,
                                        )
                                    }
                                }
                                run {
                                    sections.forEachIndexed { sIdx, section ->
                                        val isSearchSection = section.projectId == "search"
                                        val sectionKey = sectionCollapseKey(section)
                                        val collapsed = !isSearchSection && sectionKey in collapsedSections
                                        item(key = "header-${section.projectId ?: section.projectName}-$sIdx") {
                                            SessionSectionHeader(
                                                section = section,
                                                isFirst = sIdx == 0,
                                                collapsed = collapsed,
                                                onToggle = { if (!isSearchSection) toggleSection(sectionKey) },
                                            )
                                        }
                                        if (!collapsed) {
                                            items(
                                                items = section.data,
                                                key = { session -> "row-${section.projectId ?: section.projectName}-${session.id}" },
                                            ) { session ->
                                                val isDraft = session.id in draftIds
                                                // Server presentation is authoritative; the
                                                // live map only front-runs a run start or an
                                                // open prompt before the next header lands.
                                                val snoozedNow = (session.snoozed_until ?: 0L) > System.currentTimeMillis()
                                                val rowStatus =
                                                    if (snoozedNow) {
                                                        SessionRowStatus.Snoozed
                                                    } else {
                                                        when (sessionStatuses[session.id]) {
                                                            SessionStatus.Working -> SessionRowStatus.Running
                                                            SessionStatus.NeedsAttention -> SessionRowStatus.NeedsAttention
                                                            else -> SessionRowStatus.fromValue(session.row_status)
                                                        }
                                                    }
                                                val hostEnv = sessionEnvMap[session.id]
                                                SessionRow(
                                                    session = session,
                                                    projectName = projectNameFor(session),
                                                    branch = branchFor(session),
                                                    rowStatus = rowStatus,
                                                    isDraft = isDraft,
                                                    hasAutomation = session.id in automationSessionIds,
                                                    hasWebhook = session.id in webhookSessionIds,
                                                    hostLabel = if (multiEnv) hostEnv?.name else null,
                                                    onClick = {
                                                        // The chat's calls go to its own server, so there is
                                                        // nothing to switch, and ChatScreen loads it on entry.
                                                        AppContainer.appStateHolder.openChatSession(session.id)
                                                        onOpenChat(session.id)
                                                    },
                                                    onLongPress = { activeSession = session },
                                                    onSettled = { target, nowSettled ->
                                                        scope.launch {
                                                            snackbarHost.currentSnackbarData?.dismiss()
                                                            val result =
                                                                snackbarHost.showSnackbar(
                                                                    message = if (nowSettled) "Chat settled" else "Chat moved to Active",
                                                                    actionLabel = "Undo",
                                                                    duration = SnackbarDuration.Short,
                                                                )
                                                            if (result == SnackbarResult.ActionPerformed) {
                                                                AppContainer.actionScope.launch {
                                                                    try {
                                                                        AppContainer.sessionRepository.settleSession(target.id, !nowSettled)
                                                                    } catch (e: Exception) {
                                                                        confirmAlert("Failed", e.message ?: "Unable to undo.")
                                                                    }
                                                                }
                                                            }
                                                        }
                                                    },
                                                )
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                SnackbarHost(
                    hostState = snackbarHost,
                    modifier = Modifier.align(Alignment.BottomCenter).padding(bottom = PageBottomPadding),
                ) { data ->
                    SwipeToDismissBox(
                        state = rememberSwipeToDismissBoxState(),
                        backgroundContent = {},
                        onDismiss = { data.dismiss() },
                    ) {
                        Snackbar(
                            snackbarData = data,
                            shape = RoundedCornerShape(NewTheme.FieldRadius),
                            containerColor = NewTheme.Raised,
                            contentColor = NewTheme.TextPrimary,
                            actionColor = NewTheme.Accent,
                        )
                    }
                }
                ExpandingSearchHeader(
                    open = searchOpen,
                    query = searchQuery,
                    onQueryChange = { searchQuery = it },
                    onClose = {
                        searchOpen = false
                        searchQuery = ""
                    },
                    placeholder = "Search threads…",
                    modifier = Modifier.align(Alignment.TopCenter),
                ) {
                    PageHeader(
                        title = "Console",
                        blurred = true,
                        showSettings = false,
                        actions = {
                            HeaderIconButton(
                                icon = TablerIcons.Outline.Search,
                                contentDescription = "Search threads",
                                onClick = { searchOpen = true },
                            )
                        },
                    )
                }
            }
        }
    }

    val sheetSession = activeSession
    if (sheetSession != null) {
        SessionActionsSheet(session = sheetSession, onDismiss = { activeSession = null })
    }

    if (envPickerOpen) {
        BaseSheet(
            onDismiss = { envPickerOpen = false },
            title = "Environments",
        ) {
            SectionCard {
                FilterPickerRow(
                    label = "All environments",
                    selected = projectState.envFilter == null,
                    onClick = {
                        AppContainer.projectStateHolder.setEnvFilter(null)
                        envPickerOpen = false
                    },
                )
                environmentsState.environments.forEach { env ->
                    SectionDivider()
                    FilterPickerRow(
                        label = env.name,
                        selected = projectState.envFilter == env.id,
                        onClick = {
                            AppContainer.projectStateHolder.setEnvFilter(env.id)
                            envPickerOpen = false
                        },
                    )
                }
            }
        }
    }

    if (projectPickerOpen) {
        BaseSheet(
            onDismiss = { projectPickerOpen = false },
            title = "Projects",
            scrollable = false,
        ) {
            Column(
                modifier =
                    Modifier
                        .weight(1f, fill = false)
                        .verticalScroll(rememberScrollState()),
            ) {
                SectionCard {
                    FilterPickerRow(
                        label = "All projects",
                        selected = projectState.projectFilter.isEmpty(),
                        onClick = {
                            AppContainer.projectStateHolder.setProjectFilter(emptySet())
                        },
                    )
                    if (hasGeneralChats) {
                        SectionDivider()
                        FilterPickerRow(
                            label = "General",
                            selected = NO_PROJECT_FILTER_ID in projectState.projectFilter,
                            onClick = {
                                AppContainer.projectStateHolder.toggleProjectFilter(NO_PROJECT_FILTER_ID)
                            },
                        )
                    }
                    allAvailableProjects.forEach { proj ->
                        SectionDivider()
                        FilterPickerRow(
                            label = proj.name,
                            selected = proj.id in projectState.projectFilter,
                            onClick = {
                                AppContainer.projectStateHolder.toggleProjectFilter(proj.id)
                            },
                        )
                    }
                }
            }
            ActionButton(
                text = "Done",
                onClick = { projectPickerOpen = false },
                modifier = Modifier.fillMaxWidth().padding(top = 12.dp),
            )
        }
    }
}

private fun projectFilterLabel(
    filter: Set<String>,
    projects: List<console.v1.ProjectInfo>,
): String {
    val names =
        filter.map { id ->
            if (id == NO_PROJECT_FILTER_ID) {
                "General"
            } else {
                projects.firstOrNull { it.id == id }?.name ?: id
            }
        }
    return when (names.size) {
        0 -> "All projects"
        1 -> names.single()
        else -> "${names.size} projects"
    }
}

@Composable
private fun HomeFilterChipsRow(
    multiEnv: Boolean,
    envLabel: String,
    envActive: Boolean,
    onEnvClick: () -> Unit,
    showProjects: Boolean,
    projectLabel: String,
    projectActive: Boolean,
    onProjectClick: () -> Unit,
) {
    Row(
        modifier =
            Modifier
                .fillMaxWidth()
                .horizontalScroll(rememberScrollState())
                .padding(top = 6.dp, bottom = 8.dp),
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        if (multiEnv) {
            FilterDropdownChip(
                icon = ServerIconVector,
                label = envLabel,
                active = envActive,
                onClick = onEnvClick,
            )
        }
        if (showProjects) {
            FilterDropdownChip(
                icon = TablerIcons.Outline.Folder,
                label = projectLabel,
                active = projectActive,
                onClick = onProjectClick,
            )
        }
    }
}

@Composable
private fun FilterDropdownChip(
    icon: androidx.compose.ui.graphics.vector.ImageVector,
    label: String,
    active: Boolean,
    onClick: () -> Unit,
) {
    ExpressivePill(
        label = label,
        selected = active,
        onClick = onClick,
        icon = icon,
    )
}

@Composable
private fun FilterPickerRow(
    label: String,
    selected: Boolean,
    onClick: () -> Unit,
) {
    Row(
        modifier =
            Modifier
                .fillMaxWidth()
                .heightIn(min = 54.dp)
                .roundedClickable(onClick)
                .padding(horizontal = 12.dp, vertical = 15.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(
            label,
            color = NewTheme.TextPrimary,
            fontSize = 16.sp,
            modifier = Modifier.weight(1f),
        )
        if (selected) {
            Icon(TablerIcons.Outline.Check, contentDescription = "Selected", tint = NewTheme.Success, modifier = Modifier.size(20.dp))
        }
    }
}

/** One scroll position for the session list; it is the only scrolling list on Home. */
private const val HOME_SESSIONS_SCROLL_KEY = "home:sessions"

private enum class HomeFilter(
    val label: String,
) {
    All("All"),
    Running("Running"),
    NeedsYou("Needs you"),
    Done("Done"),
    ;

    fun matches(status: SessionStatus?): Boolean =
        when (this) {
            All -> true
            Running -> status == SessionStatus.Working
            NeedsYou -> status == SessionStatus.NeedsAttention
            Done -> status == SessionStatus.Done
        }
}

// Not rendered for now; kept for when the filters come back.
@Suppress("unused")
@Composable
private fun HomeFilterRow(
    selected: HomeFilter,
    onSelect: (HomeFilter) -> Unit,
) {
    Row(
        modifier = Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(top = 4.dp, bottom = 6.dp),
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        HomeFilter.entries.forEach { f ->
            val active = f == selected
            Box(
                modifier =
                    Modifier
                        .clip(CircleShape)
                        .background(if (active) NewTheme.Primary else NewTheme.Card)
                        .clickable { onSelect(f) }
                        .padding(horizontal = 16.dp, vertical = 9.dp),
            ) {
                Text(
                    f.label,
                    color = if (active) NewTheme.OnPrimary else NewTheme.TextSecondary,
                    fontSize = 14.sp,
                    fontWeight = if (active) FontWeight.SemiBold else FontWeight.Medium,
                    maxLines = 1,
                )
            }
        }
    }
}

/** Matches a session to its project by id or by the project path containing its cwd. */
private class ProjectIndex(
    projects: List<console.v1.ProjectInfo>,
) {
    private val byId = HashMap<String, console.v1.ProjectInfo>()
    private val byPath = HashMap<String, console.v1.ProjectInfo>()

    init {
        for (p in projects) {
            if (p.id.isNotEmpty()) byId.putIfAbsent(p.id, p)
            if (p.path.isNotEmpty()) byPath.putIfAbsent(p.path, p)
        }
    }

    fun find(
        cwd: String,
        projectId: String?,
    ): console.v1.ProjectInfo? {
        var dir = cwd
        while (dir.isNotEmpty()) {
            byPath[dir]?.let { return it }
            val slash = dir.lastIndexOf('/')
            if (slash <= 0) break
            dir = dir.substring(0, slash)
        }
        return projectId?.let { byId[it] }
    }
}
