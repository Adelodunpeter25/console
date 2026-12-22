package com.console.mobile.feature.changes

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.console.mobile.AppContainer
import com.console.mobile.core.chat.projectForSession
import com.console.mobile.core.util.ChangesRow
import com.console.mobile.core.util.gitChangeRows
import com.console.mobile.ui.components.common.new.EmptyView
import com.console.mobile.ui.components.common.new.ExpandingSearchHeader
import com.console.mobile.ui.components.common.new.HeaderIconButton
import com.console.mobile.ui.components.common.new.PageHeader
import com.console.mobile.ui.components.common.new.PageHeaderHeight
import com.console.mobile.ui.components.common.new.ProvideHazeState
import com.console.mobile.ui.theme.NewTheme
import console.v1.GitCommit
import dev.chrisbanes.haze.hazeSource
import io.github.lyxnx.compose.ui.tablericons.TablerIcons
import io.github.lyxnx.compose.ui.tablericons.outline.AlertTriangle
import io.github.lyxnx.compose.ui.tablericons.outline.GitBranch
import io.github.lyxnx.compose.ui.tablericons.outline.Search
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.drop
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/**
 * The Changes screen: every file the working tree or a chosen commit changed,
 * where tapping a file opens its full unified diff right under the row.
 *
 * Git is the only source. The recorded per-session diff is gone: with code-mode
 * active the agent writes through the JavaScript REPL, so that diff no longer
 * reflects what actually changed, and keeping both invited the wrong one.
 *
 * History arrives over SSE and pages load as the list is scrolled, so nothing
 * here needs a manual refresh.
 */
@Composable
fun ChangesScreen(onBack: () -> Unit) {
    val scope = rememberCoroutineScope()
    val appState by AppContainer.appStateHolder.state.collectAsStateWithLifecycle()
    val projectState by AppContainer.projectStateHolder.state.collectAsStateWithLifecycle()
    val sessionViews by AppContainer.sessionStateHolder.views.collectAsStateWithLifecycle()

    val sessionId = appState.selectedSessionId
    val sessionCwd = sessionId?.let { sessionViews[it]?.sessionCwd }
    val serverProjects = projectState.projectsForChat(sessionId, AppContainer.chatServerRouter.serverOrDefault(sessionId))
    val project =
        projectForSession(serverProjects, sessionId?.let { sessionViews[it]?.projectId }, sessionCwd)
            ?: serverProjects.firstOrNull { it.id == appState.selectedProjectId } ?: serverProjects.firstOrNull()
    val repoPath = sessionCwd ?: project?.path
    val serverId = AppContainer.chatServerRouter.serverOrDefault(sessionId)

    // null means the working tree. Read from the shared store rather than held
    // here, so leaving this screen keeps the selection: a commit SHA from another
    // checkout would be meaningless, so it is keyed by chat.
    val changesSelection by AppContainer.sessionStateHolder.changesSelection.collectAsStateWithLifecycle()
    val selectedSha = sessionId?.let { changesSelection[it] }

    fun selectSha(sha: String?) {
        sessionId?.let { AppContainer.sessionStateHolder.setChangesSelection(it, sha) }
    }
    var pickerOpen by remember { mutableStateOf(false) }
    var searchOpen by remember { mutableStateOf(false) }
    var searchQuery by remember { mutableStateOf("") }

    var loading by remember(sessionId, selectedSha) { mutableStateOf(true) }
    var error by remember(sessionId, selectedSha) { mutableStateOf<String?>(null) }
    // Every file starts closed; this holds the paths the user has opened.
    var expanded by remember(sessionId, selectedSha) { mutableStateOf(setOf<String>()) }
    // Patches already fetched for an expanded row. Cleared whenever the file list
    // is refreshed, so an open row cannot keep showing a patch that describes an
    // older version of the file. Keyed apart from the row so a refresh does not
    // need to know which rows are open.
    val diffCache = remember(sessionId, selectedSha) { mutableMapOf<String, console.v1.ParsedDiff?>() }
    // Bumped on every refresh of the list. It is part of a row's patch key, so a
    // new file list re-runs the fetch for whatever is still expanded.
    var listVersion by remember(sessionId, selectedSha) { mutableIntStateOf(0) }
    var rows by remember(selectedSha) { mutableStateOf<List<ChangesRow>>(emptyList()) }

    // The picker's own list: page 1 from the stream, later pages from /log.
    var commits by remember(repoPath) { mutableStateOf<List<GitCommit>>(emptyList()) }
    var nextCursor by remember(repoPath) { mutableStateOf<String?>(null) }
    var hasMore by remember(repoPath) { mutableStateOf(false) }
    var loadingMore by remember(repoPath) { mutableStateOf(false) }
    var searchResults by remember(repoPath) { mutableStateOf<List<GitCommit>>(emptyList()) }
    var searching by remember(repoPath) { mutableStateOf(false) }

    fun reload() {
        val repo =
            repoPath ?: run {
                loading = false
                return
            }
        val sha = selectedSha
        loading = true
        error = null
        scope.launch {
            try {
                if (sha == null) {
                    val status =
                        withContext(Dispatchers.IO) {
                            AppContainer.gitRepository.getStatus(repo, sessionId, serverId)
                        }
                    if (status != null && !status.is_git_repository) {
                        error = "This folder is not a git repository."
                        rows = emptyList()
                        return@launch
                    }
                    rows = gitChangeRows(status?.files.orEmpty(), repo)
                } else {
                    val files =
                        withContext(Dispatchers.IO) {
                            AppContainer.gitRepository
                                .getCommitFiles(repo, sha, sessionId, serverId)
                                ?.files
                                .orEmpty()
                        }
                    rows = gitChangeRows(files, repo)
                }
            } catch (e: Exception) {
                error = e.message ?: "Failed to load changes."
            } finally {
                loading = false
            }
        }
    }

    fun loadMoreCommits() {
        val repo = repoPath ?: return
        val cursor = nextCursor
        loadingMore = true
        scope.launch {
            try {
                val page =
                    withContext(Dispatchers.IO) {
                        AppContainer.gitRepository.getCommits(repo, sessionId, serverId, before = cursor, query = searchQuery)
                    }
                if (page != null) {
                    // The list being paged is whichever one is on screen: a
                    // search has its own rows and its own cursor, and appending
                    // matches to the unfiltered history would mix two lists and
                    // show rows the search never returned.
                    val current = if (searchQuery.isBlank()) commits else searchResults
                    // Merge by sha: the stream only ever sends the head, so a
                    // page can overlap what we already hold.
                    val seen = current.mapTo(HashSet()) { it.sha }
                    val merged = current + page.commits.filter { seen.add(it.sha) }
                    if (searchQuery.isBlank()) commits = merged else searchResults = merged
                    nextCursor = page.next_cursor
                    hasMore = page.has_more
                }
            } catch (_: Exception) {
            } finally {
                loadingMore = false
            }
        }
    }

    fun runSearch(query: String) {
        val repo = repoPath ?: return
        searchQuery = query
        searching = true
        scope.launch {
            try {
                val page =
                    withContext(Dispatchers.IO) {
                        AppContainer.gitRepository.getCommits(repo, sessionId, serverId, before = null, query = query)
                    }
                searchResults = page?.commits.orEmpty()
                nextCursor = page?.next_cursor
                hasMore = page?.has_more ?: false
            } catch (_: Exception) {
                searchResults = emptyList()
            } finally {
                searching = false
            }
        }
    }

    LaunchedEffect(sessionId, selectedSha, repoPath) { reload() }

    // The working tree, live. The server pushes a status snapshot on subscribe
    // and another whenever the repo changes, so an edit the agent makes mid-turn
    // — or a commit, checkout, or stage from anywhere — lands here without the
    // user asking. `drop(1)` because the snapshot on subscribe duplicates the
    // reload above, and re-fetching every file's diff on entry would be wasted
    // work. Only the working tree follows the repo: a commit is immutable, so
    // its file list never needs re-reading.
    LaunchedEffect(repoPath, serverId, selectedSha) {
        val repo = repoPath ?: return@LaunchedEffect
        if (selectedSha != null) return@LaunchedEffect
        AppContainer.gitRepository.watchStatus(repo, sessionId, serverId).drop(1).collect { status ->
            if (!status.is_git_repository) {
                error = "This folder is not a git repository."
                rows = emptyList()
                return@collect
            }
            error = null
            rows = gitChangeRows(status.files, repo)
            // A patch already on screen describes the old file. Dropping it and
            // bumping the version makes the open row ask again, instead of the
            // reader having to leave the screen and come back.
            diffCache.clear()
            listVersion++
        }
    }

    // The live head of history. Reconnects through the flow's own retry on
    // recomposition; a frame simply replaces page 1 and keeps loaded tails.
    LaunchedEffect(repoPath, serverId) {
        val repo = repoPath ?: return@LaunchedEffect
        commits = emptyList()
        nextCursor = null
        hasMore = false
        AppContainer.gitRepository.commits(repo, sessionId, serverId).collect { frame ->
            val seen = commits.mapTo(HashSet()) { it.sha }
            val head = frame.commits
            if (head.isNotEmpty() && commits.isEmpty()) {
                commits = head
                nextCursor = frame.next_cursor
                hasMore = frame.has_more
            } else {
                // New commits appear at the top; keep everything already loaded
                // and only prepend what we do not have. A rebase replaces the
                // history outright, which shows up as no overlap at all.
                val overlaps = head.any { it.sha in seen }
                commits =
                    if (overlaps) {
                        head.filter { it.sha !in seen } + commits
                    } else if (commits.isEmpty() || head.size >= commits.size) {
                        head
                    } else {
                        commits
                    }
            }
        }
    }

    // A search is a different list; debounce so typing does not spawn a git
    // process per keystroke.
    LaunchedEffect(searchQuery, repoPath) {
        if (searchQuery.isBlank()) {
            searchResults = emptyList()
            searching = false
            return@LaunchedEffect
        }
        kotlinx.coroutines.delay(250)
        runSearch(searchQuery)
    }

    val pickerCommits = if (searchQuery.isBlank()) commits else searchResults
    val viewingCommit = selectedSha != null
    val listState = rememberLazyListState()
    val nearEnd by remember {
        derivedStateOf {
            val last =
                listState.layoutInfo.visibleItemsInfo
                    .lastOrNull()
                    ?.index ?: 0
            last >= listState.layoutInfo.totalItemsCount - 4
        }
    }

    ProvideHazeState { hazeState ->
        Box(modifier = Modifier.fillMaxSize().background(NewTheme.Background)) {
            Box(modifier = Modifier.fillMaxSize().hazeSource(state = hazeState)) {
                Column(modifier = Modifier.fillMaxSize()) {
                    Spacer(modifier = Modifier.height(PageHeaderHeight))
                    if (sessionId != null) {
                        SourceBar(
                            selectedSha = selectedSha,
                            commit = commits.firstOrNull { it.sha == selectedSha || it.short_sha == selectedSha },
                            fileCount = rows.size,
                            additions = rows.sumOf { it.additions },
                            deletions = rows.sumOf { it.deletions },
                            onOpenPicker = { pickerOpen = true },
                        )
                    }
                    when {
                        sessionId == null -> {
                            EmptyView(
                                title = "No active session",
                                description = "Open a chat to see its file changes.",
                                icon = TablerIcons.Outline.GitBranch,
                                modifier = Modifier.fillMaxSize(),
                            )
                        }

                        loading -> {
                            Column(modifier = Modifier.fillMaxSize().padding(top = 12.dp)) { ChangesRowsSkeleton() }
                        }

                        error != null -> {
                            EmptyView(
                                title = "Couldn't load changes",
                                description = error ?: "Failed to load changes.",
                                icon = TablerIcons.Outline.AlertTriangle,
                                iconTint = NewTheme.Danger,
                                modifier = Modifier.fillMaxSize(),
                            )
                        }

                        rows.isEmpty() -> {
                            EmptyView(
                                title = if (viewingCommit) "Nothing changed in this commit" else "No file changes yet",
                                description = if (viewingCommit) "Pick another commit, or switch to the working tree." else "Files the working tree touches will show up here.",
                                icon = TablerIcons.Outline.GitBranch,
                                modifier = Modifier.fillMaxSize(),
                            )
                        }

                        else -> {
                            LazyColumn(
                                state = listState,
                                modifier = Modifier.fillMaxSize().padding(horizontal = 16.dp),
                                contentPadding =
                                    androidx.compose.foundation.layout
                                        .PaddingValues(top = 12.dp, bottom = 24.dp),
                                verticalArrangement = Arrangement.spacedBy(8.dp),
                            ) {
                                items(rows, key = { it.key }) { row ->
                                    val isOpen = expanded.contains(row.path)
                                    Column(modifier = Modifier.fillMaxWidth()) {
                                        FileChangeRow(
                                            row = row,
                                            open = isOpen,
                                            onToggle = { expanded = if (isOpen) expanded - row.path else expanded + row.path },
                                        )
                                        if (isOpen) {
                                            GitDiffBody(
                                                repoPath = repoPath,
                                                sessionId = sessionId,
                                                serverId = serverId,
                                                row = row,
                                                sha = selectedSha,
                                                cache = diffCache,
                                                version = listVersion,
                                            )
                                        }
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
                placeholder = "Search commits",
                modifier = Modifier.align(Alignment.TopCenter),
            ) {
                PageHeader(
                    title = "Changes",
                    blurred = true,
                    onBack = onBack,
                    actions = {
                        HeaderIconButton(TablerIcons.Outline.Search, "Search commits", onClick = { searchOpen = true })
                    },
                )
            }
        }
    }

    if (pickerOpen) {
        CommitPickerSheet(
            commits = pickerCommits,
            selectedSha = selectedSha,
            loading = searching || (loading && pickerCommits.isEmpty()),
            // A search pages like any other list: the server walks history and
            // returns the next page of matches, so there is nothing to suppress.
            hasMore = hasMore,
            loadingMore = loadingMore,
            query = searchQuery,
            onQueryChange = { searchQuery = it },
            onLoadMore = ::loadMoreCommits,
            onPick = { sha ->
                selectSha(sha)
                pickerOpen = false
            },
            onDismiss = { pickerOpen = false },
        )
    }
}
