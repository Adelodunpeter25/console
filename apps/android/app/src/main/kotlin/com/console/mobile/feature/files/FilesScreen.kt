package com.console.mobile.feature.files

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.pulltorefresh.PullToRefreshBox
import androidx.compose.material3.pulltorefresh.PullToRefreshDefaults
import androidx.compose.material3.pulltorefresh.rememberPullToRefreshState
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
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.console.mobile.AppContainer
import com.console.mobile.SharedNative.GitBadgeInfo
import com.console.mobile.core.util.SEARCH_DEBOUNCE_MS
import com.console.mobile.core.util.closestMatch
import com.console.mobile.core.util.downloadToDevice
import com.console.mobile.core.util.isBareFileName
import com.console.mobile.core.util.openInBrowser
import com.console.mobile.core.util.parseLineSuffix
import com.console.mobile.core.util.stripLineSuffix
import com.console.mobile.data.model.FilePreviewKind
import com.console.mobile.data.model.filePreviewKind
import com.console.mobile.feature.chat.html.HtmlPreviewWebView
import com.console.mobile.ui.components.ConfirmButton
import com.console.mobile.ui.components.common.new.EmptyView
import com.console.mobile.ui.components.common.new.ExpandingSearchHeader
import com.console.mobile.ui.components.common.new.HeaderIconButton
import com.console.mobile.ui.components.common.new.LoadingState
import com.console.mobile.ui.components.common.new.OverflowMenu
import com.console.mobile.ui.components.common.new.OverflowMenuItem
import com.console.mobile.ui.components.common.new.PageBottomPadding
import com.console.mobile.ui.components.common.new.PageHeader
import com.console.mobile.ui.components.common.new.PageHeaderHeight
import com.console.mobile.ui.components.common.new.ProvideHazeState
import com.console.mobile.ui.components.confirmAlert
import com.console.mobile.ui.theme.NewTheme
import console.v1.FsTreeEntry
import dev.chrisbanes.haze.hazeSource
import io.github.lyxnx.compose.ui.tablericons.TablerIcons
import io.github.lyxnx.compose.ui.tablericons.outline.AlertTriangle
import io.github.lyxnx.compose.ui.tablericons.outline.Code
import io.github.lyxnx.compose.ui.tablericons.outline.DotsVertical
import io.github.lyxnx.compose.ui.tablericons.outline.FolderOpen
import io.github.lyxnx.compose.ui.tablericons.outline.Search
import io.github.lyxnx.compose.ui.tablericons.outline.World
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import com.console.mobile.core.util.gitBadges as computeGitBadges

/**
 * Port of screens/files/files-screen.tsx + FileTreeBrowser + FileTreeRows.
 * Project-scoped lazy tree, server FFF search (350ms debounce), preview pane
 * (markdown → CustomMarkdown, text → mono scroll, gate → block card).
 */
@Composable
fun FilesScreen(onBack: () -> Unit) {
    val scope = rememberCoroutineScope()
    val context = rememberFilePreviewContext()
    val preview = rememberFilePreviewState()
    val serverId = context.serverId
    val projectRoot = context.projectRoot
    val androidContext = LocalContext.current
    val appState by AppContainer.appStateHolder.state.collectAsStateWithLifecycle()

    var searchQuery by remember { mutableStateOf("") }
    var searchOpen by remember { mutableStateOf(false) }
    var debounced by remember { mutableStateOf("") }
    var searchResults by remember { mutableStateOf<List<FsTreeEntry>?>(null) }
    val resultsListState = rememberLazyListState()
    val treeListState = rememberLazyListState()
    var revealedPath by remember { mutableStateOf<String?>(null) }
    var highlightedPath by remember { mutableStateOf<String?>(null) }
    var searching by remember { mutableStateOf(false) }
    var entries by remember { mutableStateOf<List<FsTreeEntry>>(emptyList()) }
    var entriesLoading by remember { mutableStateOf(false) }
    var loadedRoot by remember { mutableStateOf<String?>(null) }
    var entriesError by remember { mutableStateOf<String?>(null) }
    var expanded by remember { mutableStateOf(setOf<String>()) }
    var childrenByPath by remember { mutableStateOf<Map<String, List<FsTreeEntry>>>(emptyMap()) }
    var loadingDirs by remember { mutableStateOf(setOf<String>()) }
    // The git badge of every changed path, and of every folder above one.
    var gitBadges by remember { mutableStateOf<Map<String, GitBadgeInfo>>(emptyMap()) }
    var pendingHtmlChoice by remember { mutableStateOf<Triple<String, Boolean, Int?>?>(null) }
    var searchJob by remember { mutableStateOf<Job?>(null) }
    val selected = preview.selection
    val selectedPath = selected?.path
    // System back follows where you came from; the header arrow always shows the tree.
    BackHandler(enabled = selectedPath != null) {
        when (previewBackAction(selected?.openedFromLink == true)) {
            PreviewBack.ToPreviousScreen -> onBack()
            PreviewBack.ToFileTree -> preview.clearSelection()
        }
    }

    LaunchedEffect(projectRoot, serverId) {
        if (projectRoot == null || serverId == null) return@LaunchedEffect
        entriesLoading = true
        entriesError = null
        childrenByPath = emptyMap()
        try {
            val res = withContext(Dispatchers.IO) { AppContainer.fsRepository.browseDirectory(serverId, projectRoot, true) }
            entries = res.entries
            loadedRoot = projectRoot
        } catch (e: Exception) {
            entriesError = e.message ?: "Failed to load directory."
        } finally {
            entriesLoading = false
        }
        gitBadges = loadGitBadges(context.api, projectRoot)
    }

    LaunchedEffect(projectRoot, context.sessionId) {
        if (projectRoot == null) return@LaunchedEffect
        AppContainer.gitRepository.watchStatus(projectRoot, context.sessionId, serverId).collect { status ->
            val files = status.files
            gitBadges = computeGitBadges(files.map { it.path }, files.map { it.status })
        }
    }

    LaunchedEffect(searchQuery, projectRoot, serverId) {
        searchJob?.cancel()
        val q = searchQuery.trim()
        if (projectRoot == null || serverId == null || q.isEmpty()) {
            searchResults = null
            searching = false
            return@LaunchedEffect
        }
        searching = true
        val job =
            scope.launch {
                delay(SEARCH_DEBOUNCE_MS)
                try {
                    val res = withContext(Dispatchers.IO) { AppContainer.fsRepository.searchFiles(serverId, projectRoot, q, 20, false) }
                    searchResults =
                        res
                            .map {
                                FsTreeEntry(
                                    name =
                                        it.relative_path.substringAfterLast('/').ifBlank {
                                            it.absolute_path
                                                .split("/")
                                                .lastOrNull()
                                                .orEmpty()
                                        },
                                    path = it.absolute_path,
                                    is_dir = it.is_dir,
                                    icon_key = it.icon_key,
                                )
                            }
                } catch (_: Exception) {
                    searchResults = emptyList()
                } finally {
                    searching = false
                }
            }
        searchJob = job
    }
    @Suppress("UNUSED_EXPRESSION")
    debounced

    fun toggleDir(path: String) {
        if (expanded.contains(path)) {
            expanded = expanded - path
            return
        }
        expanded = expanded + path
        if (childrenByPath.containsKey(path) || loadingDirs.contains(path)) return
        loadingDirs = loadingDirs + path
        scope.launch {
            try {
                val kids = withContext(Dispatchers.IO) { (context.api ?: error("No server is saved")).getFsEntries(path, 1, true) }
                childrenByPath = childrenByPath + (path to kids)
            } catch (_: Exception) {
            } finally {
                loadingDirs = loadingDirs - path
            }
        }
    }

    fun selectFile(
        path: String,
        size: Long?,
        fromLink: Boolean = false,
        line: Int? = null,
        forceEditor: Boolean = false,
        previewKind: String? = null,
    ) {
        preview.select(
            path = path,
            context = context,
            size = size,
            previewKind = previewKind,
            line = line,
            forceEditor = forceEditor,
            openedFromLink = fromLink,
        )
    }

    fun refreshTree() {
        scope.launch {
            entriesLoading = true
            childrenByPath = emptyMap()
            try {
                val res =
                    withContext(
                        Dispatchers.IO,
                    ) { AppContainer.fsRepository.browseDirectory(serverId ?: error("No server is saved"), projectRoot, true) }
                entries = res.entries
                loadedRoot = projectRoot
                entriesError = null
            } catch (e: Exception) {
                entriesError = e.message
            } finally {
                entriesLoading = false
            }
            gitBadges = loadGitBadges(context.api, projectRoot)
        }
    }

    // Keep the tree live: the server debounces fs events, so any change (an
    // agent edit, a delete, a file pulled in from another device) relists here
    // without the user having to pull to refresh.
    LaunchedEffect(projectRoot, serverId) {
        if (projectRoot == null || serverId == null) return@LaunchedEffect
        runCatching {
            AppContainer.fsRepository.watch(serverId, projectRoot).collect {
                refreshTree()
            }
        }
    }

    fun downloadFile(entry: FsTreeEntry) {
        val server = serverId ?: return
        AppContainer.actionScope.launch {
            try {
                val saved =
                    withContext(Dispatchers.IO) {
                        downloadToDevice(androidContext, entry.name) {
                            AppContainer.fsRepository.downloadFile(server, entry.path, it)
                        }
                    }
                confirmAlert("Downloaded ${saved.displayName}", "Saved to Downloads.")
            } catch (e: Exception) {
                confirmAlert("Couldn't download ${entry.name}", e.message ?: "Try again.")
            }
        }
    }

    fun deleteEntry(entry: FsTreeEntry) {
        val server = serverId ?: return
        val message =
            if (entry.is_dir) {
                "Delete \"${entry.name}\" and everything in it? This can't be undone."
            } else {
                "Delete \"${entry.name}\"? This can't be undone."
            }
        confirmAlert(
            title = "Delete",
            message = message,
            buttons =
                listOf(
                    ConfirmButton("Cancel", cancel = true),
                    ConfirmButton("Delete", destructive = true, onPress = {
                        AppContainer.actionScope.launch {
                            try {
                                withContext(Dispatchers.IO) {
                                    if (entry.is_dir) {
                                        AppContainer.fsRepository.deleteDirectory(server, entry.path)
                                    } else {
                                        AppContainer.fsRepository.deleteFile(server, entry.path)
                                    }
                                }
                                refreshTree()
                            } catch (e: Exception) {
                                confirmAlert("Couldn't delete ${entry.name}", e.message ?: "Try again.")
                            }
                        }
                    }),
                ),
        )
    }

    val rowActions =
        FileTreeRowActions(
            onDownload = ::downloadFile,
            onDelete = ::deleteEntry,
            onOpenHtmlBrowser = { e -> selectFile(e.path, e.size) },
            onOpenHtmlEditor = { e -> selectFile(e.path, e.size, forceEditor = true) },
        )

    // A link in chat asked for this file: open it once the project is known.
    val pendingFile = context.pendingFilePath
    val pendingFileLine = context.pendingFileLine
    LaunchedEffect(pendingFile, pendingFileLine, projectRoot) {
        if (pendingFile == null || projectRoot == null) return@LaunchedEffect
        val forceEditor = context.pendingFileForceEditor
        // Relative paths are the agent's, so they resolve from where it ran (a
        // worktree chat's cwd is not the project folder), like desktop.
        val cwd = context.sessionCwd
        val line = context.pendingFileLine ?: parseLineSuffix(pendingFile)
        var target = context.resolve(pendingFile)
        // A bare name only resolves when the file sits in the project root, so look it up.
        if (isBareFileName(pendingFile) && !pendingFile.startsWith("~")) {
            val name = stripLineSuffix(pendingFile.trim())
            val found =
                runCatching {
                    AppContainer.fsRepository.searchFiles(serverId ?: error("No server is saved"), projectRoot, name, 20, false)
                }.getOrDefault(emptyList())
                    .filter { !it.is_dir && it.absolute_path.substringAfterLast('/').equals(name, ignoreCase = true) }
                    .map { it.absolute_path }
            if (target !in found) closestMatch(cwd ?: projectRoot, found)?.let { target = it }
        }
        AppContainer.appStateHolder.consumePendingFile()
        if (filePreviewKind(target.substringAfterLast('/')) == FilePreviewKind.HTML && !forceEditor) {
            pendingHtmlChoice = Triple(target, true, line)
        } else {
            selectFile(target, null, fromLink = true, line = line, forceEditor = forceEditor)
        }
    }

    // "Reveal in file tree" from a transcript link: switch to Files (already
    // done by the app state), expand the ancestors, and select the row.
    val pendingReveal = appState.pendingRevealPath
    LaunchedEffect(pendingReveal, projectRoot) {
        if (pendingReveal == null || projectRoot == null) return@LaunchedEffect
        preview.clearSelection()
        searchOpen = false
        searchQuery = ""
        val cwd = context.sessionCwd
        var target = context.resolve(pendingReveal)
        if (isBareFileName(pendingReveal)) {
            val name = stripLineSuffix(pendingReveal.trim())
            val found =
                runCatching {
                    AppContainer.fsRepository.searchFiles(serverId ?: error("No server is saved"), projectRoot, name, 20, false)
                }.getOrDefault(emptyList())
                    .filter { !it.is_dir && it.absolute_path.substringAfterLast('/').equals(name, ignoreCase = true) }
                    .map { it.absolute_path }
            if (target !in found) closestMatch(cwd ?: projectRoot, found)?.let { target = it }
        }
        // Expand every ancestor of the target so the row is visible.
        val ancestors = mutableSetOf<String>()
        var parent = java.io.File(target).parent
        while (parent != null && parent.startsWith(projectRoot)) {
            ancestors += parent
            parent = java.io.File(parent).parent
        }
        expanded = expanded + ancestors
        revealedPath = target
        highlightedPath = target
        // Load each expanded folder so the tree can show the path.
        ancestors.forEach { dir ->
            if (!childrenByPath.containsKey(dir) && !loadingDirs.contains(dir)) {
                loadingDirs = loadingDirs + dir
                scope.launch {
                    try {
                        val kids = withContext(Dispatchers.IO) { (context.api ?: error("No server is saved")).getFsEntries(dir, 1, true) }
                        childrenByPath = childrenByPath + (dir to kids)
                    } catch (_: Exception) {
                    } finally {
                        loadingDirs = loadingDirs - dir
                    }
                }
            }
        }
        // Last, because clearing it restarts this effect and cancels the lookup above.
        AppContainer.appStateHolder.consumePendingReveal()
    }

    // Bring the revealed row into view once all of its ancestors have loaded.
    LaunchedEffect(revealedPath, entries, expanded, childrenByPath) {
        val path = revealedPath ?: return@LaunchedEffect
        val rows = flattenTree(entries, expanded, childrenByPath, loadingDirs)
        val index = rows.indexOfFirst { it.entry?.path == path }
        if (index >= 0) {
            treeListState.animateScrollToItem(index, -80)
            revealedPath = null
        }
    }
    val sel = selectedPath
    if (sel != null && selected != null) {
        val fileName = sel.substringAfterLast('/')
        val kind = filePreviewKind(fileName, selected.previewKind)
        val subtitle = listOfNotNull(context.project?.name?.takeIf { it.isNotBlank() }, context.relativePath(sel)).joinToString(" · ")
        ProvideHazeState { hazeState ->
            Box(modifier = Modifier.fillMaxSize().background(NewTheme.Black)) {
                Box(
                    modifier =
                        Modifier
                            .fillMaxSize()
                            .hazeSource(state = hazeState)
                            .padding(horizontal = 16.dp)
                            .padding(bottom = 16.dp),
                ) {
                    if (kind == FilePreviewKind.HTML && !preview.state.htmlAsEditor) {
                        val context = LocalContext.current
                        HtmlPreviewWebView(
                            path = sel,
                            modifier = Modifier.fillMaxSize().padding(top = PageHeaderHeight),
                            onExternalUrl = { openInBrowser(context, it) },
                        )
                    } else {
                        FilePreviewBody(
                            fileName = fileName,
                            path = sel,
                            kind = kind,
                            state = preview.state,
                            scope = scope,
                            topPadding = PageHeaderHeight,
                            size = selected.size,
                            line = selected.line,
                            serverId = serverId,
                            api = context.api,
                            onZoomImage = { preview.setZoomImage(it) },
                        )
                    }
                }
                var htmlMenuOpen by remember { mutableStateOf(false) }
                PageHeader(
                    title = fileName,
                    subtitle = subtitle,
                    groupActions = false,
                    blurred = true,
                    backgroundColor = NewTheme.Black,
                    onBack = { preview.clearSelection() },
                    modifier = Modifier.align(Alignment.TopCenter),
                    actions =
                        if (kind == FilePreviewKind.HTML) {
                            {
                                Box {
                                    HeaderIconButton(TablerIcons.Outline.DotsVertical, "HTML options", onClick = { htmlMenuOpen = true })
                                    OverflowMenu(expanded = htmlMenuOpen, onDismissRequest = { htmlMenuOpen = false }) {
                                        if (preview.state.htmlAsEditor) {
                                            OverflowMenuItem(
                                                label = "Open in browser",
                                                icon = TablerIcons.Outline.World,
                                                onClick = {
                                                    htmlMenuOpen = false
                                                    preview.setHtmlAsEditor(false)
                                                },
                                            )
                                        } else {
                                            OverflowMenuItem(
                                                label = "Open in editor",
                                                icon = TablerIcons.Outline.Code,
                                                onClick = {
                                                    htmlMenuOpen = false
                                                    preview.setHtmlAsEditor(true)
                                                    if (preview.state.content == null) preview.loadTextContent(sel, context)
                                                },
                                            )
                                        }
                                    }
                                }
                            }
                        } else {
                            null
                        },
                )
            }
        }
        return
    }

    // A link to an HTML file asks how to open it before anything else shows, so
    // the tree never flashes behind the chooser.
    pendingHtmlChoice?.let { (choicePath, fromLink, choiceLine) ->
        Box(modifier = Modifier.fillMaxSize().background(NewTheme.Black))
        HtmlOpenChoiceDialog(
            fileName = choicePath.substringAfterLast('/'),
            onBrowser = {
                pendingHtmlChoice = null
                selectFile(choicePath, null, fromLink = fromLink, line = choiceLine, forceEditor = false)
            },
            onEditor = {
                pendingHtmlChoice = null
                selectFile(choicePath, null, fromLink = fromLink, line = choiceLine, forceEditor = true)
            },
            onDismiss = {
                pendingHtmlChoice = null
                onBack()
            },
        )
        return
    }

    ProvideHazeState { hazeState ->
        val pullState = rememberPullToRefreshState()
        val loaded = loadedRoot == projectRoot
        val refreshing = entriesLoading && (entries.isNotEmpty() || loaded)
        Box(modifier = Modifier.fillMaxSize().background(NewTheme.Black)) {
            PullToRefreshBox(
                isRefreshing = refreshing,
                onRefresh = { refreshTree() },
                state = pullState,
                indicator = {
                    PullToRefreshDefaults.Indicator(
                        state = pullState,
                        isRefreshing = refreshing,
                        modifier = Modifier.align(Alignment.TopCenter).padding(top = PageHeaderHeight),
                    )
                },
                modifier = Modifier.fillMaxSize().hazeSource(state = hazeState),
            ) {
                // Scrolling the results means the user has seen enough to act on
                // one of them, so get the keyboard out of the way.
                val keyboard = LocalSoftwareKeyboardController.current
                LaunchedEffect(resultsListState) {
                    snapshotFlow { resultsListState.isScrollInProgress }
                        .collect { scrolling -> if (scrolling) keyboard?.hide() }
                }
                when {
                    projectRoot == null -> {
                        EmptyView(
                            title = "No project selected",
                            description = "Add a project folder in Settings → Projects.",
                            icon = TablerIcons.Outline.FolderOpen,
                            modifier = Modifier.fillMaxSize().padding(top = PageHeaderHeight),
                        )
                    }

                    entriesLoading && entries.isEmpty() && !loaded -> {
                        LoadingState(modifier = Modifier.fillMaxSize().padding(top = PageHeaderHeight))
                    }

                    entriesError != null && entries.isEmpty() -> {
                        EmptyView(
                            title = "Couldn't load directory",
                            description = entriesError,
                            icon = TablerIcons.Outline.AlertTriangle,
                            iconTint = NewTheme.Danger,
                            modifier = Modifier.fillMaxSize().padding(top = PageHeaderHeight),
                        )
                    }

                    searchResults != null -> {
                        val results = searchResults ?: emptyList()
                        if (searching && results.isEmpty()) {
                            LoadingState(modifier = Modifier.fillMaxSize().padding(top = PageHeaderHeight))
                        } else if (results.isEmpty()) {
                            EmptyView(
                                title = "No results",
                                description = "No files match \"$searchQuery\".",
                                icon = TablerIcons.Outline.Search,
                                modifier = Modifier.fillMaxSize().padding(top = PageHeaderHeight),
                            )
                        } else {
                            LazyColumn(
                                state = resultsListState,
                                contentPadding = PaddingValues(top = PageHeaderHeight, bottom = PageBottomPadding),
                                modifier = Modifier.fillMaxSize(),
                            ) {
                                items(results, key = { it.path }) { r ->
                                    TreeRowEntry(
                                        entry = r,
                                        depth = 0,
                                        selected = false,
                                        expanded = false,
                                        badge = gitBadges[r.path],
                                        actions = rowActions,
                                        onPressDir = { toggleDir(r.path) },
                                        onPressFile = { selectFile(r.path, null) },
                                        subtitle = searchSubtitle(context.relativePath(r.path)),
                                    )
                                }
                            }
                        }
                    }

                    entries.isEmpty() && loaded -> {
                        // Pull-to-refresh only sees drags from a scrollable child.
                        Box(modifier = Modifier.fillMaxSize().verticalScroll(rememberScrollState())) {
                            EmptyView(
                                title = "No files yet",
                                description = "This project folder is empty.",
                                icon = TablerIcons.Outline.FolderOpen,
                                modifier = Modifier.padding(top = PageHeaderHeight),
                            )
                        }
                    }

                    else -> {
                        LazyColumn(
                            state = treeListState,
                            contentPadding = PaddingValues(top = PageHeaderHeight, bottom = PageBottomPadding),
                            modifier = Modifier.fillMaxSize(),
                        ) {
                            items(flattenTree(entries, expanded, childrenByPath, loadingDirs), key = { it.key }) { row ->
                                val e = row.entry
                                FlatTreeRow(
                                    row = row,
                                    selected = e?.let { (selectedPath ?: highlightedPath) == it.path } ?: false,
                                    expanded = e?.let { expanded.contains(it.path) } ?: false,
                                    badge = e?.let { gitBadges[it.path] },
                                    actions = rowActions,
                                    onPressDir = { e?.let { toggleDir(it.path) } },
                                    onPressFile = {
                                        highlightedPath = null
                                        e?.let { selectFile(it.path, it.size, previewKind = it.preview_kind) }
                                    },
                                )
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
                placeholder = "Search files",
                backgroundColor = NewTheme.Black,
                modifier = Modifier.align(Alignment.TopCenter),
            ) {
                PageHeader(
                    title = "Files",
                    subtitle = context.project?.name,
                    groupActions = false,
                    blurred = true,
                    backgroundColor = NewTheme.Black,
                    onBack = onBack,
                    actions = {
                        HeaderIconButton(TablerIcons.Outline.Search, "Search files", onClick = { searchOpen = true })
                    },
                )
            }
        }
    }
}

@Composable
private fun HtmlOpenChoiceDialog(
    fileName: String,
    onBrowser: () -> Unit,
    onEditor: () -> Unit,
    onDismiss: () -> Unit,
) {
    AlertDialog(
        onDismissRequest = onDismiss,
        containerColor = NewTheme.Raised,
        title = {
            Text(fileName, color = NewTheme.TextPrimary, fontSize = 16.sp, fontWeight = FontWeight.SemiBold)
        },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                OverflowMenuItem(label = "Open in editor", icon = TablerIcons.Outline.Code, onClick = onEditor)
                OverflowMenuItem(label = "Open in browser", icon = TablerIcons.Outline.World, onClick = onBrowser)
            }
        },
        confirmButton = {
            TextButton(onClick = onDismiss) { Text("Cancel", color = NewTheme.TextSecondary) }
        },
    )
}

/** Folder containing a search result, shown muted after its name; null at the project root. */
internal fun searchSubtitle(relativePath: String): String? = relativePath.substringBeforeLast('/', missingDelimiterValue = "").takeIf { it.isNotEmpty() }

/** What system back does from a file preview. */
enum class PreviewBack { ToPreviousScreen, ToFileTree }

/** A file opened from a chat link returns to that chat; one opened from the tree returns to the tree. */
fun previewBackAction(openedFromLink: Boolean): PreviewBack = if (openedFromLink) PreviewBack.ToPreviousScreen else PreviewBack.ToFileTree
