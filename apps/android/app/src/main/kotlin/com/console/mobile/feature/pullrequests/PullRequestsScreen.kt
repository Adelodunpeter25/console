package com.console.mobile.feature.pullrequests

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
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.material3.pulltorefresh.PullToRefreshBox
import androidx.compose.material3.pulltorefresh.PullToRefreshDefaults
import androidx.compose.material3.pulltorefresh.rememberPullToRefreshState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.console.mobile.AppContainer
import com.console.mobile.data.api.ConsoleJson
import com.console.mobile.data.repo.PullRequestRepository
import com.console.mobile.ui.components.common.new.ActionButton
import com.console.mobile.ui.components.common.new.BlurredHeaderScrim
import com.console.mobile.ui.components.common.new.EmptyView
import com.console.mobile.ui.components.common.new.ExpandingSearchHeader
import com.console.mobile.ui.components.common.new.FilterDropdown
import com.console.mobile.ui.components.common.new.HeaderIconButton
import com.console.mobile.ui.components.common.new.PageBottomPadding
import com.console.mobile.ui.components.common.new.PageHeader
import com.console.mobile.ui.components.common.new.PageHeaderHeight
import com.console.mobile.ui.components.common.new.ProvideHazeState
import com.console.mobile.ui.components.common.new.SkeletonBlock
import com.console.mobile.ui.components.common.new.TintPill
import com.console.mobile.ui.theme.NewTheme
import console.v1.PullRequestSummary
import dev.chrisbanes.haze.hazeSource
import io.github.lyxnx.compose.ui.tablericons.TablerIcons
import io.github.lyxnx.compose.ui.tablericons.outline.GitPullRequest
import io.github.lyxnx.compose.ui.tablericons.outline.Search
import kotlinx.coroutines.launch
import kotlinx.serialization.decodeFromString
import kotlinx.serialization.encodeToString

private enum class Scope(
    val wire: String,
    val label: String,
) {
    Mine("mine", "Mine"),
    Review("review", "Review requested"),
    Repo("repo", "Project"),
}

@kotlinx.serialization.Serializable
private data class SavedFilters(
    val scope: Scope = Scope.Mine,
    val state: StateFilter = StateFilter.Open,
    val draft: DraftFilter = DraftFilter.All,
    val checks: ChecksFilter = ChecksFilter.Any,
    val review: ReviewFilter = ReviewFilter.Any,
    val projectId: String? = null,
)

private fun loadSavedFilters(): SavedFilters =
    runCatching {
        AppContainer.preferencesStore.pullRequestFiltersJson
            ?.let { ConsoleJson.decodeFromString<SavedFilters>(it) }
    }.getOrNull() ?: SavedFilters()

private enum class StateFilter(
    val wire: String,
    val label: String,
) {
    Open("open", "Open"),
    Closed("closed", "Closed"),
    Merged("merged", "Merged"),
}

private enum class DraftFilter(
    val wire: Boolean?,
    val label: String,
) {
    All(null, "All PRs"),
    Drafts(true, "Drafts"),
    Ready(false, "Ready"),
}

private enum class ChecksFilter(
    val wire: String?,
    val label: String,
) {
    Any(null, "Any checks"),
    Passing("passing", "Checks passing"),
    Failing("failing", "Checks failing"),
    Pending("pending", "Checks running"),
}

private enum class ReviewFilter(
    val wire: String?,
    val label: String,
) {
    Any(null, "Any review"),
    Approved("APPROVED", "Approved"),
    Changes("CHANGES_REQUESTED", "Changes requested"),
    Required("REVIEW_REQUIRED", "Review required"),
}

/** Pull requests across the repos the connected GitHub token can see, filtered like github.com. */
@Composable
fun PullRequestsScreen(
    onOpen: (serverId: String, pr: PullRequestSummary) -> Unit,
    modifier: Modifier = Modifier,
) {
    val repo = AppContainer.pullRequestRepository
    val environments by AppContainer.environmentsStateHolder.state.collectAsStateWithLifecycle()
    val servers = environments.environments
    // The server the list is for. It is remembered between launches, and falls back to the last chat's
    // server when nothing was picked or the pick was removed.
    var pickedServer by remember { mutableStateOf(AppContainer.pullRequestsServerId()) }
    val serverId = pickedServer?.takeIf { id -> servers.any { it.id == id } } ?: servers.firstOrNull()?.id
    val projects by AppContainer.projectStateHolder.state.collectAsStateWithLifecycle()

    val saved = remember { loadSavedFilters() }
    var scopeFilter by remember { mutableStateOf(saved.scope) }
    var stateFilter by remember { mutableStateOf(saved.state) }
    var draftFilter by remember { mutableStateOf(saved.draft) }
    var checksFilter by remember { mutableStateOf(saved.checks) }
    var reviewFilter by remember { mutableStateOf(saved.review) }
    var query by remember { mutableStateOf("") }
    var projectId by remember { mutableStateOf(saved.projectId) }
    LaunchedEffect(scopeFilter, stateFilter, draftFilter, checksFilter, reviewFilter, projectId) {
        AppContainer.preferencesStore.pullRequestFiltersJson =
            ConsoleJson.encodeToString(
                SavedFilters(scopeFilter, stateFilter, draftFilter, checksFilter, reviewFilter, projectId),
            )
    }

    // The last list for these filters paints at once; the fetch below refreshes it.
    val listKey =
        PullRequestRepository.ListKey(
            serverId.orEmpty(),
            scopeFilter.wire,
            stateFilter.wire,
            projectId.takeIf {
                scopeFilter ==
                    Scope.Repo
            },
            draftFilter.wire,
        )
    var rows by remember { mutableStateOf<List<PullRequestSummary>?>(repo.cachedList(listKey)?.rows) }
    // Where the next page starts; null when the list has no more.
    var nextCursor by remember { mutableStateOf(repo.cachedList(listKey)?.cursor) }
    var loadingMore by remember { mutableStateOf(false) }
    var moreError by remember { mutableStateOf<String?>(null) }
    var rowsKey by remember { mutableStateOf(listKey) }
    var error by remember { mutableStateOf<String?>(null) }
    var loading by remember { mutableStateOf(false) }
    var reload by remember { mutableStateOf(0) }
    // True when the reload was asked for (pull down, Retry): that starts over from page one instead of keeping loaded pages.
    var hardRefresh by remember { mutableStateOf(false) }

    // Only the chosen server's projects: a project on another server cannot be resolved by this one.
    val allProjects = remember(projects.projectsByServer, serverId) { projects.projectsOf(serverId) }
    LaunchedEffect(scopeFilter, allProjects, serverId) {
        if (scopeFilter == Scope.Repo && allProjects.isNotEmpty() && allProjects.none { it.id == projectId }) projectId = allProjects.firstOrNull()?.id
    }

    LaunchedEffect(serverId, scopeFilter, stateFilter, draftFilter, projectId, reload) {
        val id = serverId ?: return@LaunchedEffect
        if (scopeFilter == Scope.Repo && projectId == null) {
            rows = emptyList()
            return@LaunchedEffect
        }
        // A different filter set starts from its own cached list, or from nothing. A
        // plain refresh of the same filters keeps what is on screen.
        if (rowsKey != listKey) {
            val cached = repo.cachedList(listKey)
            rows = cached?.rows
            nextCursor = cached?.cursor
            rowsKey = listKey
        }
        loadingMore = false
        moreError = null
        loading = true
        error = null
        val replace = hardRefresh
        hardRefresh = false
        repo
            .list(listKey.copy(serverId = id), replace = replace)
            .onSuccess {
                rows = it.rows
                nextCursor = it.cursor
            }.onFailure { error = it.message ?: "Could not load pull requests" }
        loading = false
    }

    // Page in more rows. Keyed on the cursor so a filter change cancels a request meant for the old list.
    suspend fun loadMore() {
        val cursor = nextCursor ?: return
        val id = serverId ?: return
        if (loadingMore || rows == null) return
        loadingMore = true
        moreError = null
        repo
            .list(listKey.copy(serverId = id), cursor)
            .onSuccess {
                rows = it.rows
                nextCursor = it.cursor
            }.onFailure { moreError = it.message ?: "Could not load more pull requests" }
        loadingMore = false
    }
    val scope = rememberCoroutineScope()

    // Lower-cased once per fetched list, not once per row per keystroke.
    val searchable =
        remember(rows) {
            rows.orEmpty().map { pr ->
                pr to
                    "${pr.title}\n${pr.author}\n${pr.head_ref_name}\n${pr.repo_name}".lowercase()
            }
        }
    val visible by remember(searchable, checksFilter, reviewFilter) {
        derivedStateOf {
            val q = query.trim().lowercase()
            searchable
                .asSequence()
                .filter { (pr, haystack) ->
                    (checksFilter.wire == null || pr.checks_state == checksFilter.wire) &&
                        (reviewFilter.wire == null || pr.review_decision == reviewFilter.wire) &&
                        (q.isEmpty() || haystack.contains(q))
                }.map { it.first }
                .toList()
        }
    }

    val listState = rememberLazyListState()
    // Ask for the next page while the reader is still a few rows from the end, so it is there when they arrive.
    val nearEnd by remember(listState) {
        derivedStateOf {
            val last =
                listState.layoutInfo.visibleItemsInfo
                    .lastOrNull()
                    ?.index ?: -1
            val total = listState.layoutInfo.totalItemsCount
            total > 0 && last >= total - PREFETCH_ROWS
        }
    }
    LaunchedEffect(nearEnd, nextCursor, rows?.size) { if (nearEnd && nextCursor != null) loadMore() }

    var searchOpen by remember { mutableStateOf(false) }

    val pullState = rememberPullToRefreshState()
    val density = LocalDensity.current
    var measuredTop by remember { mutableStateOf(0.dp) }
    // The header and filters overlay the list, so it is inset by their height.
    val topHeight = measuredTop.takeIf { it > 0.dp } ?: PageHeaderHeight
    ProvideHazeState { hazeState ->
        Box(modifier = modifier.fillMaxSize().background(NewTheme.Background)) {
            PullToRefreshBox(
                isRefreshing = loading && rows != null,
                onRefresh = {
                    hardRefresh = true
                    reload++
                },
                state = pullState,
                indicator = {
                    PullToRefreshDefaults.Indicator(
                        state = pullState,
                        isRefreshing = loading && rows != null,
                        modifier = Modifier.align(Alignment.TopCenter).padding(top = topHeight),
                    )
                },
                modifier = Modifier.fillMaxSize().hazeSource(state = hazeState),
            ) {
                when {
                    serverId == null -> {
                        Scrollable(topHeight) {
                            EmptyView(
                                "No server",
                                description = "Add a server to see its pull requests.",
                                icon = TablerIcons.Outline.GitPullRequest,
                            )
                        }
                    }

                    loading && rows == null -> {
                        Box(Modifier.padding(top = topHeight)) { PullRequestsSkeleton() }
                    }

                    error != null -> {
                        Scrollable(topHeight) {
                            val notConnected = error.orEmpty().contains("not connected", ignoreCase = true)
                            EmptyView(
                                title = if (notConnected) "GitHub isn't connected on this server" else "Could not load pull requests",
                                description = if (notConnected) "Add a personal access token in Settings, then pull to refresh." else error,
                                icon = TablerIcons.Outline.GitPullRequest,
                                iconTint = NewTheme.Danger,
                                action = {
                                    ActionButton("Retry", {
                                        hardRefresh = true
                                        reload++
                                    })
                                },
                            )
                        }
                    }

                    visible.isEmpty() -> {
                        Scrollable(topHeight) {
                            EmptyView(
                                title = "No pull requests",
                                description = "Nothing matches these filters.",
                                icon = TablerIcons.Outline.GitPullRequest,
                            )
                        }
                    }

                    else -> {
                        LazyColumn(
                            state = listState,
                            modifier = Modifier.fillMaxSize(),
                            contentPadding = PaddingValues(top = topHeight, bottom = PageBottomPadding),
                        ) {
                            itemsIndexed(visible, key = {
                                _,
                                it,
                                ->
                                "${it.repo_owner}/${it.repo_name}#${it.number}"
                            }, contentType = {
                                _,
                                _,
                                ->
                                "pull-request-row"
                            }) { index, pr ->
                                if (index > 0) Box(Modifier.fillMaxWidth().height(1.dp).background(NewTheme.Divider))
                                PullRequestRow(pr, showRepo = scopeFilter != Scope.Repo, onClick = { onOpen(serverId, pr) })
                            }
                            if (moreError != null) {
                                item(key = "more-error") {
                                    Row(
                                        Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 12.dp),
                                        verticalAlignment = Alignment.CenterVertically,
                                        horizontalArrangement = Arrangement.SpaceBetween,
                                    ) {
                                        Text(moreError.orEmpty(), color = NewTheme.Danger, fontSize = 13.sp, modifier = Modifier.weight(1f))
                                        ActionButton("Retry", {
                                            scope.launch {
                                                moreError = null
                                                loadMore()
                                            }
                                        }, compact = true)
                                    }
                                }
                            } else if (loadingMore || nextCursor != null) {
                                item(key = "more-loading", contentType = "pull-request-skeleton") { PullRequestRowSkeleton() }
                            }
                        }
                    }
                }
            }
            Box(Modifier.align(Alignment.TopCenter).onSizeChanged { measuredTop = with(density) { it.height.toDp() } }) {
                BlurredHeaderScrim(height = topHeight)
                Column {
                    ExpandingSearchHeader(
                        open = searchOpen,
                        query = query,
                        onQueryChange = { query = it },
                        onClose = {
                            searchOpen = false
                            query = ""
                        },
                        placeholder = "Search pull requests…",
                        backgroundColor = Color.Transparent,
                        blurred = false,
                    ) {
                        PageHeader(
                            title = "Pull requests",
                            actions = {
                                HeaderIconButton(
                                    icon = TablerIcons.Outline.Search,
                                    contentDescription = "Search pull requests",
                                    onClick = { searchOpen = true },
                                )
                            },
                        )
                    }
                    Column(
                        modifier = Modifier.padding(horizontal = 16.dp).padding(bottom = 10.dp),
                        verticalArrangement = Arrangement.spacedBy(10.dp),
                    ) {
                        Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            // A picker with one choice is noise, so it only appears once a second server is saved.
                            if (servers.size > 1 && serverId != null) {
                                FilterDropdown(
                                    label = servers.firstOrNull { it.id == serverId }?.name ?: "Server",
                                    title = "Show pull requests from",
                                    options = servers.map { it.id },
                                    selected = serverId,
                                    optionLabel = { id -> servers.firstOrNull { it.id == id }?.name ?: id },
                                    onSelect = { id ->
                                        pickedServer = id
                                        AppContainer.preferencesStore.pullRequestsServerId = id
                                        projectId = null
                                    },
                                )
                            }
                            FilterDropdown("${scopeFilter.label}", "Show pull requests", Scope.entries, scopeFilter, { it.label }) { scopeFilter = it }
                            if (scopeFilter == Scope.Repo) {
                                FilterDropdown(
                                    label = allProjects.firstOrNull { it.id == projectId }?.name ?: "Project",
                                    title = "Filter by project",
                                    options = allProjects.map { it.id },
                                    selected = projectId.orEmpty(),
                                    optionLabel = { id -> allProjects.firstOrNull { it.id == id }?.name ?: id },
                                    onSelect = { id -> projectId = id },
                                )
                            }
                            FilterDropdown(stateFilter.label, "Filter by state", StateFilter.entries, stateFilter, { it.label }) { stateFilter = it }
                            FilterDropdown(draftFilter.label, "Filter by draft", DraftFilter.entries, draftFilter, { it.label }) { draftFilter = it }
                            FilterDropdown(
                                checksFilter.label,
                                "Filter by checks",
                                ChecksFilter.entries,
                                checksFilter,
                                { it.label },
                            ) { checksFilter = it }
                            FilterDropdown(
                                reviewFilter.label,
                                "Filter by review",
                                ReviewFilter.entries,
                                reviewFilter,
                                { it.label },
                            ) { reviewFilter = it }
                        }
                    }
                }
            }
        }
    }
}

/** How many rows from the end of the list the next page is requested. */
private const val PREFETCH_ROWS = 6

/** Loading placeholder shaped like [PullRequestRow]: one row, which also stands in for the next page. */
@Composable
private fun PullRequestRowSkeleton() {
    Column(
        modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 14.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Row(horizontalArrangement = Arrangement.spacedBy(10.dp), verticalAlignment = Alignment.CenterVertically) {
            SkeletonBlock(width = 18.dp, height = 18.dp, radius = 9.dp)
            SkeletonBlock(modifier = Modifier.weight(1f).padding(end = 24.dp), width = null, height = 16.dp, radius = 5.dp)
        }
        SkeletonBlock(modifier = Modifier.padding(start = 28.dp).fillMaxWidth(0.55f), height = 11.dp, radius = 4.dp)
        Row(Modifier.padding(start = 28.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            SkeletonBlock(width = 64.dp, height = 20.dp, radius = 10.dp)
            SkeletonBlock(width = 96.dp, height = 20.dp, radius = 10.dp)
        }
    }
}

/** Placeholder rows shown while the first page of a never-seen list loads. */
@Composable
private fun PullRequestsSkeleton() {
    Column(Modifier.fillMaxWidth()) { repeat(5) { PullRequestRowSkeleton() } }
}

/** Empty and error states scroll so a pull down still reaches the refresh box. */
@Composable
private fun Scrollable(
    topPadding: Dp,
    content: @Composable () -> Unit,
) {
    Box(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(top = topPadding)) { content() }
}

@Composable
private fun PullRequestRow(
    pr: PullRequestSummary,
    showRepo: Boolean,
    onClick: () -> Unit,
) {
    Column(
        modifier = Modifier.fillMaxWidth().clickable(onClick = onClick).padding(horizontal = 16.dp, vertical = 14.dp),
        verticalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        Row(verticalAlignment = Alignment.Top, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            Icon(
                TablerIcons.Outline.GitPullRequest,
                contentDescription = pr.state,
                tint = prStateTint(pr),
                modifier = Modifier.padding(top = 2.dp).size(18.dp),
            )
            Text(
                pr.title,
                color = NewTheme.TextPrimary,
                fontSize = 16.sp,
                fontWeight = FontWeight.SemiBold,
                maxLines = 2,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.weight(1f),
            )
        }
        Text(
            buildString {
                if (showRepo) append(prRepoName(pr)).append(" · ")
                append("#${pr.number} · ${pr.author} · ${prTimeAgo(pr.updated_at)}")
            },
            color = NewTheme.TextMuted,
            fontSize = 12.sp,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.padding(start = 28.dp),
        )
        Row(
            modifier = Modifier.padding(start = 28.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            if (pr.status_label.isNotBlank()) TintPill(pr.status_label, statusTint(pr), verticalPadding = 2.dp)
            checksLabel(
                pr.checks_state,
            )?.takeIf { it != pr.status_label }?.let { TintPill(it, checksTint(pr.checks_state), verticalPadding = 2.dp) }
            Box(Modifier.weight(1f))
            pr.additions?.let { Text("+$it", color = NewTheme.Success, fontSize = 12.sp) }
            pr.deletions?.let { Text("-$it", color = NewTheme.Danger, fontSize = 12.sp) }
        }
    }
}

private fun statusTint(pr: PullRequestSummary) =
    when {
        pr.review_decision == "CHANGES_REQUESTED" -> NewTheme.Danger
        pr.review_decision == "APPROVED" -> NewTheme.Success
        else -> prStateTint(pr)
    }
