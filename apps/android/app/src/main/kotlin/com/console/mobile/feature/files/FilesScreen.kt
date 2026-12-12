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
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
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
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.console.mobile.AppContainer
import com.console.mobile.SharedNative.GitBadgeInfo
import com.console.mobile.core.util.SEARCH_DEBOUNCE_MS
import com.console.mobile.core.util.closestMatch
import com.console.mobile.core.util.isBareFileName
import com.console.mobile.core.util.parseLineSuffix
import com.console.mobile.core.util.stripLineSuffix
import com.console.mobile.data.model.FilePreviewKind
import com.console.mobile.data.model.filePreviewKind
import com.console.mobile.feature.browser.handOffToSystem
import com.console.mobile.feature.chat.html.HtmlPreviewWebView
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
import com.console.mobile.ui.theme.NewTheme
import console.v1.FsTreeEntry
import dev.chrisbanes.haze.hazeSource
import io.github.lyxnx.compose.ui.tablericons.TablerIcons
import io.github.lyxnx.compose.ui.tablericons.outline.AlertTriangle
import io.github.lyxnx.compose.ui.tablericons.outline.Code
import io.github.lyxnx.compose.ui.tablericons.outline.DotsVertical
import io.github.lyxnx.compose.ui.tablericons.outline.Eye
import io.github.lyxnx.compose.ui.tablericons.outline.EyeOff
import io.github.lyxnx.compose.ui.tablericons.outline.FolderOpen
import io.github.lyxnx.compose.ui.tablericons.outline.Globe
import io.github.lyxnx.compose.ui.tablericons.outline.Search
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

    var searchQuery by remember { mutableStateOf("") }
    var searchOpen by remember { mutableStateOf(false) }
    var debounced by remember { mutableStateOf("") }
    var searchResults by remember { mutableStateOf<List<FsTreeEntry>?>(null) }
    val resultsListState = rememberLazyListState()
    var searching by remember { mutableStateOf(false) }
    var entries by remember { mutableStateOf<List<FsTreeEntry>>(emptyList()) }
    var showHidden by remember { mutableStateOf(false) }
    var entriesLoading by remember { mutableStateOf(false) }
    var entriesError by remember { mutableStateOf<String?>(null) }
    var expanded by remember { mutableStateOf(setOf<String>()) }
    var childrenByPath by remember { mutableStateOf<Map<String, List<FsTreeEntry>>>(emptyMap()) }
    var loadingDirs by remember { mutableStateOf(setOf<String>()) }
    // The git badge of every changed path, and of every folder above one.
    var gitBadges by remember { mutableStateOf<Map<String, GitBadgeInfo>>(emptyMap()) }
    var pendingHtmlChoice by remember { mutableStateOf<Pair<String, Boolean>?>(null) }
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

    LaunchedEffect(projectRoot, serverId, showHidden) {
        if (projectRoot == null || serverId == null) return@LaunchedEffect
        entriesLoading = true
        entriesError = null
        try {
            val res = withContext(Dispatchers.IO) { AppContainer.fsRepository.browseDirectory(serverId, projectRoot, showHidden) }
            entries = res.entries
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

    LaunchedEffect(searchQuery, projectRoot, serverId, showHidden) {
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
                            .filter { showHidden || !it.absolute_path.split("/").any { part -> part.startsWith(".") } }
                            .map {
                                FsTreeEntry(
                                    name = it.absolute_path.split("/").lastOrNull() ?: it.relative_path,
                                    path = it.absolute_path,
                                    is_dir = it.is_dir,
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
                val kids = withContext(Dispatchers.IO) { (context.api ?: error("No server is saved")).getFsEntries(path, 1, showHidden) }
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
            try {
                val res =
                    withContext(
                        Dispatchers.IO,
                    ) { AppContainer.fsRepository.browseDirectory(serverId ?: error("No server is saved"), projectRoot, showHidden) }
                entries = res.entries
                entriesError = null
            } catch (e: Exception) {
                entriesError = e.message
            } finally {
                entriesLoading = false
            }
            gitBadges = loadGitBadges(context.api, projectRoot)
        }
    }

    // A link in chat asked for this file: open it once the project is known.
    val pendingFile = context.pendingFilePath
    LaunchedEffect(pendingFile, projectRoot) {
        if (pendingFile == null || projectRoot == null) return@LaunchedEffect
        val forceEditor = context.pendingFileForceEditor
        AppContainer.appStateHolder.consumePendingFile()
        // Relative paths are the agent's, so they resolve from where it ran (a
        // worktree chat's cwd is not the project folder), like desktop.
        val cwd = context.sessionCwd
        val line = parseLineSuffix(pendingFile)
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
        if (filePreviewKind(target.substringAfterLast('/')) == FilePreviewKind.HTML && !forceEditor) {
            pendingHtmlChoice = target to true
        } else {
            selectFile(target, null, fromLink = true, line = line, forceEditor = forceEditor)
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
                        val uriHandler = LocalUriHandler.current
                        HtmlPreviewWebView(
                            path = sel,
                            modifier = Modifier.fillMaxSize().padding(top = PageHeaderHeight),
                            onExternalUrl = { handOffToSystem(uriHandler, it) },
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
                    blurred = true,
                    backgroundColor = NewTheme.Black,
                    onBack = { preview.clearSelection() },
                    modifier = Modifier.align(Alignment.TopCenter),
                    actions =
                        if (kind == FilePreviewKind.HTML) {
                            {
                                Box {
                                    IconButton(onClick = { htmlMenuOpen = true }) {
                                        Icon(
                                            TablerIcons.Outline.DotsVertical,
                                            contentDescription = "HTML options",
                                            tint = NewTheme.TextPrimary,
                                            modifier = Modifier.size(20.dp),
                                        )
                                    }
                                    OverflowMenu(expanded = htmlMenuOpen, onDismissRequest = { htmlMenuOpen = false }) {
                                        if (preview.state.htmlAsEditor) {
                                            OverflowMenuItem(
                                                label = "Open in browser",
                                                icon = TablerIcons.Outline.Globe,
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
    pendingHtmlChoice?.let { (choicePath, fromLink) ->
        Box(modifier = Modifier.fillMaxSize().background(NewTheme.Black))
        HtmlOpenChoiceDialog(
            fileName = choicePath.substringAfterLast('/'),
            onBrowser = {
                pendingHtmlChoice = null
                selectFile(choicePath, null, fromLink = fromLink, forceEditor = false)
            },
            onEditor = {
                pendingHtmlChoice = null
                selectFile(choicePath, null, fromLink = fromLink, forceEditor = true)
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
        Box(modifier = Modifier.fillMaxSize().background(NewTheme.Black)) {
            PullToRefreshBox(
                isRefreshing = entriesLoading && entries.isNotEmpty(),
                onRefresh = { refreshTree() },
                state = pullState,
                indicator = {
                    PullToRefreshDefaults.Indicator(
                        state = pullState,
                        isRefreshing = entriesLoading && entries.isNotEmpty(),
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
                    projectRoot == null ->
                        EmptyView(
                            title = "No project selected",
                            description = "Add a project folder in Settings → Projects.",
                            icon = TablerIcons.Outline.FolderOpen,
                            modifier = Modifier.fillMaxSize().padding(top = PageHeaderHeight),
                        )
                    entriesLoading && entries.isEmpty() -> LoadingState(modifier = Modifier.fillMaxSize().padding(top = PageHeaderHeight))
                    entriesError != null && entries.isEmpty() ->
                        EmptyView(
                            title = "Couldn't load directory",
                            description = entriesError,
                            icon = TablerIcons.Outline.AlertTriangle,
                            iconTint = NewTheme.Danger,
                            modifier = Modifier.fillMaxSize().padding(top = PageHeaderHeight),
                        )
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
                                        onPressDir = { toggleDir(r.path) },
                                        onPressFile = { selectFile(r.path, null) },
                                        onOpenHtmlEditor = { selectFile(r.path, null, forceEditor = true) },
                                    )
                                }
                            }
                        }
                    }
                    else ->
                        LazyColumn(
                            contentPadding = PaddingValues(top = PageHeaderHeight, bottom = PageBottomPadding),
                            modifier = Modifier.fillMaxSize(),
                        ) {
                            items(flattenTree(entries, expanded, childrenByPath, loadingDirs, showHidden), key = { it.key }) { row ->
                                val e = row.entry
                                FlatTreeRow(
                                    row = row,
                                    selected = e?.let { selectedPath == it.path } ?: false,
                                    expanded = e?.let { expanded.contains(it.path) } ?: false,
                                    badge = e?.let { gitBadges[it.path] },
                                    onPressDir = { e?.let { toggleDir(it.path) } },
                                    onPressFile = { e?.let { selectFile(it.path, it.size, previewKind = it.preview_kind) } },
                                    onOpenHtmlEditor = {
                                        e?.let {
                                            selectFile(
                                                it.path,
                                                it.size,
                                                forceEditor = true,
                                                previewKind = it.preview_kind,
                                            )
                                        }
                                    },
                                )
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
                    blurred = true,
                    backgroundColor = NewTheme.Black,
                    onBack = onBack,
                    actions = {
                        HeaderIconButton(
                            if (showHidden) TablerIcons.Outline.EyeOff else TablerIcons.Outline.Eye,
                            if (showHidden) "Hide hidden files" else "Show hidden files",
                            onClick = { showHidden = !showHidden },
                        )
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
                OverflowMenuItem(label = "Open in browser", icon = TablerIcons.Outline.Globe, onClick = onBrowser)
            }
        },
        confirmButton = {
            TextButton(onClick = onDismiss) { Text("Cancel", color = NewTheme.TextSecondary) }
        },
    )
}

/** What system back does from a file preview. */
enum class PreviewBack { ToPreviousScreen, ToFileTree }

/** A file opened from a chat link returns to that chat; one opened from the tree returns to the tree. */
fun previewBackAction(openedFromLink: Boolean): PreviewBack = if (openedFromLink) PreviewBack.ToPreviousScreen else PreviewBack.ToFileTree
