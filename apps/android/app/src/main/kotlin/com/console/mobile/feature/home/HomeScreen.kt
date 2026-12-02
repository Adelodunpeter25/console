package com.console.mobile.feature.home

import androidx.activity.compose.BackHandler
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.rememberScrollState
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.exclude
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.material3.pulltorefresh.PullToRefreshBox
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
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.console.mobile.AppContainer
import com.console.mobile.core.chat.GroupedProjectSection
import com.console.mobile.core.chat.buildGroupedProjectSections
import com.console.mobile.core.chat.draftPreview
import com.console.mobile.core.chat.formatProjectTitle
import com.console.mobile.core.chat.isDraftSession
import com.console.mobile.core.chat.sessionBranch
import com.console.mobile.core.util.ScrollMemory
import com.console.mobile.core.util.folderName
import com.console.mobile.core.util.urlHostPort
import com.console.mobile.feature.home.EnvironmentSwitcher
import com.console.mobile.data.model.SessionStatus
import com.console.mobile.ui.components.confirmAlert
import com.console.mobile.ui.components.common.new.BlurredHeaderScrim
import com.console.mobile.ui.components.common.new.ProvideHazeState
import dev.chrisbanes.haze.hazeSource
import com.console.mobile.ui.components.common.new.EmptyView
import com.console.mobile.ui.components.common.new.ExpandingSearchHeader
import com.console.mobile.ui.components.common.new.HeaderIconButton
import com.console.mobile.ui.components.common.new.PageHeader
import com.console.mobile.ui.components.common.new.PageHeaderHeight
import com.console.mobile.ui.components.common.new.PageBottomPadding
import com.console.mobile.ui.components.common.new.PageHeaderRowHeight
import androidx.compose.foundation.lazy.items
import com.console.mobile.ui.components.common.new.hideKeyboardOnScroll
import com.console.mobile.ui.theme.NewTheme
import console.v1.SessionHeader
import io.github.lyxnx.compose.ui.tablericons.TablerIcons
import io.github.lyxnx.compose.ui.tablericons.outline.AlertTriangle
import io.github.lyxnx.compose.ui.tablericons.outline.ArrowLeft
import io.github.lyxnx.compose.ui.tablericons.outline.Message
import androidx.compose.foundation.shape.RoundedCornerShape
import com.console.mobile.data.store.Environment
import com.console.mobile.ui.components.common.new.BaseSheet
import com.console.mobile.ui.components.common.new.SectionCard
import com.console.mobile.ui.components.common.new.SectionDivider
import console.v1.ProjectInfo
import io.github.lyxnx.compose.ui.tablericons.outline.Check
import io.github.lyxnx.compose.ui.tablericons.outline.ChevronDown
import io.github.lyxnx.compose.ui.tablericons.outline.Folder
import io.github.lyxnx.compose.ui.tablericons.outline.Search
import io.github.lyxnx.compose.ui.tablericons.outline.Server
import io.github.lyxnx.compose.ui.tablericons.outline.X
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.drop
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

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
    val projectState by AppContainer.projectStateHolder.state.collectAsStateWithLifecycle()
    val environmentsState by AppContainer.environmentsStateHolder.state.collectAsStateWithLifecycle()
    val chatSessions by AppContainer.chatStateHolder.sessions.collectAsStateWithLifecycle()
    val sessionStatuses by AppContainer.sessionStateHolder.statuses.collectAsStateWithLifecycle()
    val allAutomations by AppContainer.automationsRepository.automations.collectAsStateWithLifecycle()
    val allWebhooks by AppContainer.automationsRepository.webhooks.collectAsStateWithLifecycle()
    val automationSessionIds = remember(allAutomations) {
        allAutomations.filter { it.status == "active" || it.status == "paused" }.map { it.sessionId }.toSet()
    }
    val webhookSessionIds = remember(allWebhooks) {
        allWebhooks.filter { it.status == "active" }.map { it.sessionId }.toSet()
    }
    var searchOpen by remember { mutableStateOf(false) }
    var searchQuery by remember { mutableStateOf("") }
    var refreshing by remember { mutableStateOf(false) }
    var activeSession by remember { mutableStateOf<SessionHeader?>(null) }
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
        AppContainer.projectRepository.loadProjects()
        AppContainer.sessionRepository.loadSessions()
        AppContainer.sessionRepository.loadAllEnvironmentSessions()
    }
    LaunchedEffect(searchQuery) {
        val trimmed = searchQuery.trim()
        if (trimmed.isEmpty()) return@LaunchedEffect
        kotlinx.coroutines.delay(150)
        AppContainer.sessionRepository.searchSessions(trimmed)
    }
    LaunchedEffect(projectState.projects) {
        val projs = projectState.projects
        if (projs.isNotEmpty()) AppContainer.gitRepository.watchProjectBranches(projs)
    }

    val multiEnv = environmentsState.environments.size > 1
    // Two servers can share a display name (the same box on two ports). A badge
    // that reads the same twice cannot be acted on, so colliding names carry
    // the address that tells them apart.
    val envLabels: Map<String, String> = remember(environmentsState.environments) {
        val nameCounts = environmentsState.environments.groupingBy { it.name }.eachCount()
        environmentsState.environments.associate { env ->
            env.id to if ((nameCounts[env.name] ?: 0) > 1) {
                "${env.name} · ${urlHostPort(env.url)}"
            } else {
                env.name
            }
        }
    }
    val (mergedSessions, mergedProjects, sessionEnvMap) = remember(
        environmentsState.environments,
        environmentsState.activeId,
        projectState.sessions,
        projectState.projects,
        projectState.sessionsByEnv,
        projectState.projectsByEnv,
        projectState.envFilter,
        projectState.projectFilter,
    ) {
        if (!multiEnv) {
            val filtered = projectState.projectFilter?.let { pf ->
                projectState.sessions.filter { it.project_id == pf }
            } ?: projectState.sessions
            Triple(filtered, projectState.projects, emptyMap<String, Environment>())
        } else {
            val sessionsOut = mutableListOf<SessionHeader>()
            val projectsOut = mutableListOf<ProjectInfo>()
            val seenSessions = HashSet<String>()
            val seenProjects = HashSet<String>()
            val envMap = HashMap<String, Environment>()
            for (env in environmentsState.environments) {
                if (projectState.envFilter != null && env.id != projectState.envFilter) continue
                val envSessions = if (env.id == environmentsState.activeId) {
                    projectState.sessions
                } else {
                    projectState.sessionsByEnv[env.id].orEmpty()
                }
                for (s in envSessions) {
                    if (projectState.projectFilter != null && s.project_id != projectState.projectFilter) continue
                    if (seenSessions.add(s.id)) {
                        sessionsOut.add(s)
                        envMap[s.id] = env
                    }
                }
                val envProjects = if (env.id == environmentsState.activeId) {
                    projectState.projects
                } else {
                    projectState.projectsByEnv[env.id].orEmpty()
                }
                for (p in envProjects) {
                    if (seenProjects.add(p.id)) {
                        projectsOut.add(p)
                    }
                }
            }
            Triple(sessionsOut, projectsOut, envMap)
        }
    }
    val allAvailableProjects = remember(
        environmentsState.environments,
        environmentsState.activeId,
        projectState.projects,
        projectState.projectsByEnv,
        projectState.envFilter,
    ) {
        if (!multiEnv) projectState.projects
        else {
            val out = mutableListOf<ProjectInfo>()
            val seen = HashSet<String>()
            for (env in environmentsState.environments) {
                if (projectState.envFilter != null && env.id != projectState.envFilter) continue
                val list = if (env.id == environmentsState.activeId) projectState.projects else projectState.projectsByEnv[env.id].orEmpty()
                for (p in list) {
                    if (seen.add(p.id)) out.add(p)
                }
            }
            out
        }
    }

    var filter by remember { mutableStateOf(HomeFilter.All) }
    val allSections: List<GroupedProjectSection> = remember(mergedSessions, mergedProjects, chatSessions, searchQuery) {
        buildGroupedProjectSections(mergedSessions, mergedProjects, chatSessions, searchQuery)
    }
    val sections: List<GroupedProjectSection> = remember(allSections, filter, sessionStatuses) {
        if (filter == HomeFilter.All) allSections
        else allSections.mapNotNull { section ->
            val kept = section.data.filter { filter.matches(sessionStatuses[it.id] ?: SessionStatus.fromValue(it.status)) }
            if (kept.isEmpty()) null else section.copy(data = kept)
        }
    }
    val isLoading = projectState.sessionsLoading && allSections.isEmpty()

    fun projectNameFor(s: SessionHeader): String {
        val proj = mergedProjects.firstOrNull { p ->
            (p.path.isNotEmpty() && s.cwd.isNotEmpty() && (p.path == s.cwd || s.cwd.startsWith(p.path + "/"))) || p.id == s.project_id
        }
        return proj?.name ?: folderName(s.cwd).ifBlank { "General" }.let { formatProjectTitle(it) }
    }
    fun branchFor(s: SessionHeader): String? {
        val proj = mergedProjects.firstOrNull { p ->
            (p.path.isNotEmpty() && s.cwd.isNotEmpty() && (p.path == s.cwd || s.cwd.startsWith(p.path + "/"))) || p.id == s.project_id
        }
        return sessionBranch(s.worktree?.branch, proj?.id ?: s.project_id, branches)
    }

    fun onRefresh() {
        refreshing = true
        scope.launch {
            try {
                withContext(Dispatchers.IO) {
                    AppContainer.projectRepository.loadProjects()
                    AppContainer.sessionRepository.loadSessions()
                }
                AppContainer.sessionRepository.loadAllEnvironmentSessions()
            } finally {
                refreshing = false
            }
        }
    }

    fun startChat(projectId: String?) {
        val proj = projectId?.let { id -> projectState.projects.firstOrNull { it.id == id } }
            ?: projectState.projects.firstOrNull()
        val id = AppContainer.sessionRepository.startNewChat(proj?.id, proj?.path)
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
                } else if (allSections.isEmpty() && projectState.error != null) {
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
                            )
                        }
                    }
                } else {
                    val restored = remember { ScrollMemory.get(HomeSessionsScrollKey) }
                    val listState = rememberLazyListState(
                        initialFirstVisibleItemIndex = restored?.index ?: 0,
                        initialFirstVisibleItemScrollOffset = restored?.offset ?: 0,
                    )
                    // Home is rebuilt whenever the chat screen is closed, so
                    // keep its place continuously rather than on dispose.
                    LaunchedEffect(listState) {
                        snapshotFlow {
                            listState.firstVisibleItemIndex to listState.firstVisibleItemScrollOffset
                        }.collect { (index, offset) ->
                            ScrollMemory.save(HomeSessionsScrollKey, index, offset)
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
                    LazyColumn(
                        state = listState,
                        contentPadding = PaddingValues(top = PageHeaderHeight, bottom = PageBottomPadding),
                        modifier = Modifier.fillMaxSize().padding(horizontal = 16.dp).hideKeyboardOnScroll(),
                    ) {
                        if (multiEnv || allAvailableProjects.isNotEmpty()) {
                            item(key = "multihost-filters") {
                                Row(
                                    modifier = Modifier
                                        .fillMaxWidth()
                                        .horizontalScroll(rememberScrollState())
                                        .padding(top = 6.dp, bottom = 8.dp),
                                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                                ) {
                                    if (multiEnv) {
                                        val envLabel = projectState.envFilter?.let { id ->
                                            envLabels[id]
                                        } ?: "All environments"
                                        FilterDropdownChip(
                                            icon = TablerIcons.Outline.Server,
                                            label = envLabel,
                                            active = projectState.envFilter != null,
                                            onClick = { envPickerOpen = true },
                                        )
                                    }
                                    if (allAvailableProjects.isNotEmpty()) {
                                        val projLabel = projectState.projectFilter?.let { id ->
                                            allAvailableProjects.firstOrNull { it.id == id }?.name
                                        } ?: "All projects"
                                        FilterDropdownChip(
                                            icon = TablerIcons.Outline.Folder,
                                            label = projLabel,
                                            active = projectState.projectFilter != null,
                                            onClick = { projectPickerOpen = true },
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
                                        val draft = chatSessions[session.id]
                                        val isDraft = draft != null && isDraftSession(draft)
                                        val preview = if (isDraft) draftPreview(draft) else null
                                        val status: SessionStatus? = sessionStatuses[session.id]
                                            ?: SessionStatus.fromValue(session.status)
                                        val hostEnv = sessionEnvMap[session.id]
                                        SessionRow(
                                            session = session,
                                            projectName = projectNameFor(session),
                                            branch = branchFor(session),
                                            status = status,
                                            isDraft = isDraft,
                                            draftPreview = preview,
                                            hasAutomation = session.id in automationSessionIds,
                                            hasWebhook = session.id in webhookSessionIds,
                                            hostLabel = if (multiEnv) hostEnv?.let { envLabels[it.id] ?: it.name } else null,
                                            onClick = {
                                                val targetEnvId = hostEnv?.id
                                                if (targetEnvId != null && targetEnvId != environmentsState.activeId) {
                                                    scope.launch {
                                                        withContext(Dispatchers.IO) {
                                                            AppContainer.environmentsRepository.activateEnvironment(targetEnvId)
                                                        }
                                                        AppContainer.sessionRepository.loadDetail(session.id)
                                                        AppContainer.appStateHolder.openChatSession(session.id)
                                                        onOpenChat(session.id)
                                                    }
                                                } else {
                                                    scope.launch { AppContainer.sessionRepository.loadDetail(session.id) }
                                                    AppContainer.appStateHolder.openChatSession(session.id)
                                                    onOpenChat(session.id)
                                                }
                                            },
                                            onLongPress = { activeSession = session },
                                        )
                                    }
                                }
                            }
                        }
                    }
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
                            modifier = Modifier.padding(end = 4.dp),
                        )
                        EnvironmentSwitcher()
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
        BaseSheet(onDismiss = { envPickerOpen = false }, title = "Environments") {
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
                        label = envLabels[env.id] ?: env.name,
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
        BaseSheet(onDismiss = { projectPickerOpen = false }, title = "Projects") {
            SectionCard {
                FilterPickerRow(
                    label = "All projects",
                    selected = projectState.projectFilter == null,
                    onClick = {
                        AppContainer.projectStateHolder.setProjectFilter(null)
                        projectPickerOpen = false
                    },
                )
                allAvailableProjects.forEach { proj ->
                    SectionDivider()
                    FilterPickerRow(
                        label = proj.name,
                        selected = projectState.projectFilter == proj.id,
                        onClick = {
                            AppContainer.projectStateHolder.setProjectFilter(proj.id)
                            projectPickerOpen = false
                        },
                    )
                }
            }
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
    Row(
        modifier = Modifier
            .clip(RoundedCornerShape(NewTheme.ChipRadius))
            .background(if (active) NewTheme.Primary.copy(alpha = 0.16f) else NewTheme.Card)
            .clickable(onClick = onClick)
            .padding(horizontal = 12.dp, vertical = 7.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        Icon(
            icon,
            contentDescription = null,
            tint = if (active) NewTheme.Primary else NewTheme.TextSecondary,
            modifier = Modifier.size(14.dp),
        )
        Text(
            label,
            color = if (active) NewTheme.Primary else NewTheme.TextPrimary,
            fontSize = 13.sp,
            fontWeight = FontWeight.Medium,
            maxLines = 1,
        )
        Icon(
            TablerIcons.Outline.ChevronDown,
            contentDescription = null,
            tint = NewTheme.TextMuted,
            modifier = Modifier.size(14.dp),
        )
    }
}

@Composable
private fun FilterPickerRow(
    label: String,
    selected: Boolean,
    onClick: () -> Unit,
) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .clickable(onClick = onClick)
            .padding(horizontal = 18.dp, vertical = 15.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(
            label,
            color = NewTheme.TextPrimary,
            fontSize = 16.sp,
            modifier = Modifier.weight(1f),
        )
        if (selected) {
            Icon(TablerIcons.Outline.Check, contentDescription = "Selected", tint = NewTheme.Success)
        }
    }
}

/** One scroll position for the session list; it is the only scrolling list on Home. */
private const val HomeSessionsScrollKey = "home:sessions"

private enum class HomeFilter(val label: String) {
    All("All"),
    Running("Running"),
    NeedsYou("Needs you"),
    Done("Done");

    fun matches(status: SessionStatus?): Boolean = when (this) {
        All -> true
        Running -> status == SessionStatus.Working
        NeedsYou -> status == SessionStatus.NeedsAttention
        Done -> status == SessionStatus.Done
    }
}

// Not rendered for now; kept for when the filters come back.
@Suppress("unused")
@Composable
private fun HomeFilterRow(selected: HomeFilter, onSelect: (HomeFilter) -> Unit) {
    Row(
        modifier = Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(top = 4.dp, bottom = 6.dp),
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        HomeFilter.entries.forEach { f ->
            val active = f == selected
            Box(
                modifier = Modifier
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
