package com.console.mobile.feature.chat

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.repeatOnLifecycle
import com.console.mobile.AppContainer
import com.console.mobile.core.chat.ChatSessionState
import com.console.mobile.core.chat.PromptChip
import com.console.mobile.core.chat.createChatSessionState
import com.console.mobile.core.chat.projectForSession
import com.console.mobile.core.chat.runningBackgroundShells
import com.console.mobile.core.net.NetworkMonitor
import com.console.mobile.core.util.fileChangeTotals
import com.console.mobile.data.model.SessionStatus
import com.console.mobile.data.repo.PullRequestRepository
import com.console.mobile.data.store.MobileTab
import com.console.mobile.data.store.collectFor
import com.console.mobile.feature.browser.AgentBrowserCard
import com.console.mobile.feature.browser.AgentBrowserSheet
import com.console.mobile.feature.browser.BrowserCardMode
import com.console.mobile.feature.browser.BrowserCards
import com.console.mobile.feature.browser.shownBrowserTab
import com.console.mobile.feature.files.FilePreviewSheet
import com.console.mobile.feature.home.ChatMoveBar
import com.console.mobile.feature.scripts.ScriptsSheet
import com.console.mobile.feature.subagents.SubagentDetailsSheet
import com.console.mobile.ui.components.common.new.ActionButton
import com.console.mobile.ui.components.common.new.ChatLoadingSkeleton
import com.console.mobile.ui.components.common.new.EmptyView
import com.console.mobile.ui.components.common.new.PageHeader
import com.console.mobile.ui.components.common.new.PageHeaderHeight
import com.console.mobile.ui.components.common.new.ProvideHazeState
import com.console.mobile.ui.components.common.new.ScrollThumb
import com.console.mobile.ui.components.confirmAlert
import com.console.mobile.ui.theme.NewTheme
import console.v1.GitFileEntry
import console.v1.SessionFileChange
import dev.chrisbanes.haze.hazeSource
import io.github.lyxnx.compose.ui.tablericons.TablerIcons
import io.github.lyxnx.compose.ui.tablericons.outline.AlertTriangle
import io.github.lyxnx.compose.ui.tablericons.outline.Message
import kotlinx.coroutines.async
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch

// Seeds the first frame of the next chat opened: starting from zero lays the list out with
// almost no bottom padding, then shifts it once the composer has been measured.
private var lastBottomChromeHeight = 0.dp

/**
 * Port of screens/chat/chat-screen.tsx.
 * Header (title + files/changes/terminal shortcuts) → message list with run
 * activity + streaming footer → interaction panel or composer.
 */
@Composable
fun ChatScreen(
    onBackToHome: () -> Unit,
    onOpenTab: (MobileTab) -> Unit,
    onAddProject: (serverId: String?, fromScratch: Boolean) -> Unit,
    onConnectGithub: () -> Unit = {},
    onOpenPorts: () -> Unit,
    onOpenUrl: (String) -> Unit,
    onOpenHtmlPreview: (com.console.mobile.data.model.HtmlArtifact) -> Unit = {},
    onOpenPullRequest: (String, String, String, Int) -> Unit = { _, _, _, _ -> },
    onOpenAgentBrowser: (String) -> Unit = {},
) {
    val scope = rememberCoroutineScope()
    val appState by AppContainer.appStateHolder.state.collectAsStateWithLifecycle()
    val sessionId = appState.selectedSessionId
    val chatSessions by AppContainer.chatStateHolder.sessions.collectAsStateWithLifecycle()
    val sessionStatuses by AppContainer.sessionStateHolder.statuses.collectAsStateWithLifecycle()
    val sessionViews by AppContainer.sessionStateHolder.views.collectAsStateWithLifecycle()
    val projectState by AppContainer.projectStateHolder.state.collectAsStateWithLifecycle()
    val sessionChangesMap by AppContainer.sessionStateHolder.sessionChanges.collectAsStateWithLifecycle()
    val sessionChanges = sessionId?.let { sessionChangesMap[it] }.orEmpty()

    var inspectingChange by remember { mutableStateOf<SessionFileChange?>(null) }
    // The composer overlays the transcript instead of sharing a layout with it,
    // so the list reserves its live height as scroll padding: a fixed pad left
    // the newest row sitting under the expanded composer once the keyboard
    // opened and the bubble grew.
    var bottomChromeHeight by remember { mutableStateOf(lastBottomChromeHeight) }

    val isNewChat =
        com.console.mobile.core.chat
            .isNewChatId(sessionId)
    var sending by remember { mutableStateOf(false) }

    fun leave() {
        // The new chat's picks stay: the store (and the synced floating draft)
        // bring them back on the next new chat. Only a sent chat clears them.
        AppContainer.appStateHolder.setActiveTab(MobileTab.Home)
        onBackToHome()
    }

    BackHandler { leave() }

    // The chat opened last is where the next new chat's server dropdown starts.
    LaunchedEffect(sessionId) { sessionId?.let { AppContainer.noteChatOpened(it) } }

    if (sessionId == null) {
        Column(modifier = Modifier.fillMaxSize().background(NewTheme.Background)) {
            PageHeader(title = "Chat", onBack = { onBackToHome() })
            EmptyView(
                title = "No session selected",
                description = "Pick a chat from Home to get started.",
                icon = TablerIcons.Outline.Message,
                modifier = Modifier.fillMaxSize(),
            )
        }
        return
    }

    val chat: ChatSessionState = chatSessions[sessionId] ?: createChatSessionState()
    // The instant box/worktree launch's live state rides on the header.
    val launchHeader =
        com.console.mobile.data.repo
            .findSessionHeader(sessionId, projectState.sessionsByServer)
    val launchState = launchHeader?.launch_state
    val launchKind = launchHeader?.launch_kind
    // The chat's launch error only lives on the full detail header; the list
    // row carries launch_state alone.
    val launchError = sessionViews[sessionId]?.launchError
    // The session-detail request owns the initial transcript load. Auxiliary
    // requests may update the surrounding UI, but must not decide when the
    // initial skeleton is replaced.
    var sessionDetailLoaded by remember(sessionId) { mutableStateOf(false) }
    var loadingMessages by remember(sessionId) { mutableStateOf(true) }
    var loadFailed by remember(sessionId) { mutableStateOf(false) }
    var loadAttempt by remember(sessionId) { mutableStateOf(0) }
    var subagentPanelOpen by remember(sessionId) { mutableStateOf(false) }
    var selectedSubagentId by remember(sessionId) { mutableStateOf<String?>(null) }
    var shellSheet by remember { mutableStateOf(false) }
    var automationsSheet by remember { mutableStateOf(false) }
    var agentBrowserSheet by remember { mutableStateOf(false) }
    val allAutomations by AppContainer.automationsRepository.automations.collectAsStateWithLifecycle()
    val allWebhooks by AppContainer.automationsRepository.webhooks.collectAsStateWithLifecycle()
    val sessionAutomations =
        remember(allAutomations, sessionId) {
            allAutomations.filter { it.sessionId == sessionId && it.status != "done" }
        }
    val sessionWebhooks =
        remember(allWebhooks, sessionId) {
            allWebhooks.filter { it.sessionId == sessionId && it.status != "done" && it.status != "expired" }
        }

    // PRs linked to this session. The repository stays current from the
    // event bus, so links made mid-run appear without reopening the chat.
    val chatServerId = AppContainer.chatServerRouter.serverOrDefault(sessionId)
    val sessionPullRequestRows by AppContainer.pullRequestRepository.sessionPullRequests.collectAsStateWithLifecycle()
    val linkedPullRequests =
        remember(sessionPullRequestRows, chatServerId, sessionId) {
            val serverId = chatServerId
            val currentSessionId = sessionId
            if (serverId == null || currentSessionId == null) {
                emptyList()
            } else {
                sessionPullRequestRows[PullRequestRepository.SessionKey(serverId, currentSessionId)] ?: emptyList()
            }
        }
    LaunchedEffect(sessionId) {
        if (sessionId == null ||
            com.console.mobile.core.chat
                .isNewChatId(sessionId)
        ) {
            return@LaunchedEffect
        }
        val serverId = AppContainer.chatServerRouter.serverOrDefault(sessionId) ?: return@LaunchedEffect
        AppContainer.pullRequestRepository.sessionPullRequests(serverId, sessionId)
    }
    // Agent browser tabs on the server: its presence shows the Watch
    // Browser pill. Fetched once when the chat opens; the server pushes a
    // browser_tabs signal whenever the tab set changes.
    var agentBrowserTabs by remember(sessionId) { mutableStateOf<List<com.console.mobile.data.model.AgentBrowserTab>>(emptyList()) }
    val browserTabsTick by AppContainer.chatStateHolder.agentBrowserTabsTick.collectAsStateWithLifecycle()
    LaunchedEffect(sessionId, browserTabsTick) {
        if (sessionId == null ||
            com.console.mobile.core.chat
                .isNewChatId(sessionId)
        ) {
            return@LaunchedEffect
        }
        val tabs =
            runCatching {
                AppContainer.chatServerRouter.awaitApiFor(sessionId)?.getAgentBrowserTabs(sessionId)
            }.getOrNull()
        if (tabs != null) agentBrowserTabs = tabs
    }
    // The card appears by itself once the agent browses during a run. Tabs left
    // over from an earlier run only show the pill.
    LaunchedEffect(sessionId, agentBrowserTabs.isNotEmpty(), chat.running) {
        if (agentBrowserTabs.isNotEmpty() && chat.running && sessionId !in BrowserCards.modes) {
            BrowserCards.modes[sessionId] = BrowserCardMode.Open
        }
    }
    // Leaving the chat pushes the draft right away instead of waiting out the debounce.
    DisposableEffect(sessionId) {
        onDispose { AppContainer.chatRepository.flushDraft(sessionId) }
    }
    val titleFallback = "Generating title…"

    // Opening a chat is seeing it: clear its unread dot (and a seen needs-attention)
    // on every device. Skipped for a chat already read, so reopening costs nothing.
    LaunchedEffect(sessionId) {
        if (isNewChat) return@LaunchedEffect
        AppContainer.sessionRepository.markSessionRead(sessionId)
    }

    // A run that finishes while the chat is on screen is seen as it finishes, so it
    // must not light up unread. The server marks the chat unread when the run ends,
    // so report the read after a beat: a read that lands before that is overwritten
    // by the run's own activity time and would leave the chat unread.
    var wasRunning by remember(sessionId) { mutableStateOf(false) }
    LaunchedEffect(sessionId, chat.running) {
        if (isNewChat) return@LaunchedEffect
        if (chat.running) {
            wasRunning = true
        } else if (wasRunning) {
            wasRunning = false
            delay(600)
            // The run's stream carries neither of these.
            AppContainer.sessionRepository.loadSessionChanges(sessionId)
            AppContainer.chatRepository.loadBackgroundWork(sessionId)
            AppContainer.sessionRepository.markSessionRead(sessionId, force = true)
            val serverId = AppContainer.chatServerRouter.serverOrDefault(sessionId)
            if (serverId != null) {
                AppContainer.pullRequestRepository.sessionPullRequests(serverId, sessionId)
            }
        }
    }

    // Load detail + hydrate subagents/changes on entry; attach to server run if working.
    LaunchedEffect(sessionId, loadAttempt) {
        // Loaded at launch and kept current by the event stream; only a miss is made up for.
        AppContainer.chatServerRouter.serverOrDefault(sessionId)?.let {
            if (AppContainer.promptsStateHolder
                    .stateOf(it)
                    .prompts
                    .isEmpty()
            ) {
                AppContainer.promptsRepository.loadPrompts(it)
            }
        }
        loadingMessages = true
        loadFailed = false
        if (isNewChat) {
            sessionDetailLoaded = true
            loadingMessages = false
            return@LaunchedEffect
        }
        // The copy from last time shows at once; what follows replaces it.
        if (AppContainer.preferencesStore.showSavedCopies && AppContainer.sessionRepository.showSavedChat(sessionId)) sessionDetailLoaded = true
        val header =
            coroutineScope {
                // The ones still running stay; the server's list settles them.
                AppContainer.chatRepository.clearEndedSubagents(sessionId)
                AppContainer.sessionRepository.loadBootstrap(sessionId) ?: run {
                    // Older server without the endpoint, or a failed fetch: the per-panel calls.
                    val detail = async { AppContainer.sessionRepository.loadDetail(sessionId) }
                    launch { AppContainer.chatRepository.loadDraft(sessionId) }
                    launch { AppContainer.chatRepository.loadSuggestions(sessionId) }
                    launch { AppContainer.chatRepository.loadBackgroundWork(sessionId) }
                    launch { AppContainer.sessionRepository.loadSessionChanges(sessionId) }
                    detail.await()
                }
            }
        // Do not infer completion from the shared chat state: loadDetail owns
        // applying the initial page, while the other requests can update it in
        // any order.
        sessionDetailLoaded = true
        loadingMessages = false
        loadFailed = header == null
        if (header?.status == "working") {
            // A stream kept from an earlier visit may have died silently.
            if (AppContainer.chatRepository.isRunning(sessionId)) {
                AppContainer.chatRepository.reattachRun(sessionId)
            } else {
                AppContainer.chatRepository.attachServerRun(sessionId)
            }
        }
        // A saved copy leaves no "Retry" on screen, so keep trying behind it.
        if (header == null &&
            AppContainer.chatStateHolder
                .get(sessionId)
                .turns
                .isNotEmpty()
        ) {
            NetworkMonitor.waitForRetry((5_000L shl loadAttempt.coerceAtMost(3)).coerceAtMost(30_000L))
            loadAttempt++
        }
    }

    // A run can also start after entry — the desktop app, another device, or a
    // queued prompt — and the chat screen is where its output belongs.
    LaunchedEffect(sessionId) {
        if (isNewChat) return@LaunchedEffect
        AppContainer.sessionStateHolder.statuses
            .map { it[sessionId] }
            .distinctUntilChanged()
            .collect { status ->
                if (status == SessionStatus.Working) {
                    AppContainer.chatRepository.attachServerRun(sessionId)
                }
            }
    }

    val turns = chat.turns
    val onReply =
        remember(sessionId) {
            { quote: String -> AppContainer.chatRepository.appendQuote(sessionId, quote) }
        }
    val turnChanges =
        remember(turns, sessionChanges) {
            buildTurnChangesMap(turns, sessionChanges)
        }
    val isStreaming =
        chat.running && (chat.streamingText.isNotEmpty() || chat.streamingThinking.isNotEmpty() || chat.activeToolCalls.isNotEmpty())
    val hasPending = chat.pendingQuestions.isNotEmpty()
    val chatMoves by AppContainer.chatMoves.state.collectAsStateWithLifecycle()
    val moving = chatMoves.running[sessionId]
    val moved = chatMoves.movedFrom(AppContainer.chatServerRouter.serverIdFor(sessionId), sessionId)
    val hasMessages = turns.isNotEmpty()

    val subagents = chat.subagents
    val liveShells = remember(chat.backgroundWork) { runningBackgroundShells(chat.backgroundWork) }
    val hasLiveShells = liveShells.isNotEmpty()

    // A detached shell outlives its run, so no SSE stream is attached while it
    // keeps running. Poll only while shells are live and the app is on screen.
    val lifecycleOwner = LocalLifecycleOwner.current
    LaunchedEffect(sessionId, hasLiveShells, lifecycleOwner) {
        if (!hasLiveShells || isNewChat) return@LaunchedEffect
        lifecycleOwner.repeatOnLifecycle(Lifecycle.State.STARTED) {
            while (isActive) {
                delay(5_000)
                AppContainer.chatRepository.loadBackgroundWork(sessionId)
            }
        }
    }

    val chatTitle =
        remember(sessionId, turns, projectState.sessionsByServer) {
            val header =
                com.console.mobile.data.repo
                    .findSessionHeader(sessionId, projectState.sessionsByServer)
            when {
                isNewChat -> "New chat"
                header != null && header.title_pending -> titleFallback
                else -> header?.title?.ifBlank { "Chat" } ?: "Chat"
            }
        }
    val keyboardController = LocalSoftwareKeyboardController.current
    val density = LocalDensity.current
    val imeInset =
        with(density) {
            WindowInsets.ime.getBottom(this).toDp()
        }
    val focusManager = androidx.compose.ui.platform.LocalFocusManager.current
    val view = sessionViews[sessionId]
    val cwd = view?.sessionCwd
    val savedPromptState by AppContainer.promptsStateHolder.slices.collectFor(chatServerId)

    // The pill shows whatever this chat's Changes view is showing, so it reads
    // the same selection the Changes screen does. The working tree and a commit
    // are one idea — the selected list of files — so neither is special-cased.
    val changesSelection by AppContainer.sessionStateHolder.changesSelection.collectAsStateWithLifecycle()
    val selectedCommit = sessionId?.let { changesSelection[it] }
    var selectedFiles by remember(cwd, selectedCommit) {
        mutableStateOf<List<GitFileEntry>>(emptyList())
    }
    var changeSummary by remember(cwd, selectedCommit) { mutableStateOf<console.v1.GitStatusSummary?>(null) }
    val changeTotals =
        remember(selectedFiles, changeSummary) {
            if (selectedCommit == null && changeSummary != null) fileChangeTotals(changeSummary) else fileChangeTotals(selectedFiles)
        }

    // Track the selected list. The working tree is watched (the server pushes a
    // snapshot on subscribe and on every change); a commit is fixed, so it is
    // fetched once. Same selection, same code path, no special case.
    //
    // A new chat has no changes of its own. Its cwd is the project folder, so
    // without this it would show the project's uncommitted work as though the
    // chat had made it — a pill sitting under "Start the conversation".
    LaunchedEffect(cwd, selectedCommit, sessionId, isNewChat) {
        if (isNewChat) {
            selectedFiles = emptyList()
            return@LaunchedEffect
        }
        val repo = cwd ?: return@LaunchedEffect
        val serverId = AppContainer.chatServerRouter.serverOrDefault(sessionId)
        if (selectedCommit == null) {
            AppContainer.gitRepository.watchStatus(repo, sessionId, serverId).collect { status ->
                selectedFiles = status.files
                changeSummary = status
            }
        } else {
            changeSummary = null
            selectedFiles =
                AppContainer.gitRepository
                    .getCommitFiles(repo, selectedCommit, sessionId, serverId)
                    ?.files
                    .orEmpty()
        }
    }

    // Run scripts: the chat's project (worktree chats keep their own checkout
    // via cwd).
    var scriptsSheet by remember { mutableStateOf(false) }
    val chatProjects = projectState.projectsForChat(sessionId, AppContainer.chatServerRouter.serverOrDefault(sessionId))
    val scriptProject = projectForSession(chatProjects, view?.projectId, cwd)
    val chatServer =
        com.console.mobile.ui.components.common.new
            .rememberChatServer()
    // The header subtitle stays project + server like every other chat; the
    // box lives in the chat details screen instead.
    val headerSubtitle =
        listOfNotNull(scriptProject?.name, chatServer.name)
            .filter { it.isNotBlank() }
            .joinToString(" · ")
            .ifEmpty { null }

    val isPilotChat = com.console.mobile.data.repo.findSessionHeader(sessionId, projectState.sessionsByServer)?.pilot == true
    var pilotSheet by remember(sessionId) { mutableStateOf(false) }
    val pilotChildren =
        com.console.mobile.feature.pilot.rememberPilotChildren(
            sessionId = sessionId,
            isPilot = isPilotChat,
            refreshKey = chat.running,
        )

    // Prompt list for the pill's sheet: the server's full list, cached per chat
    // and refetched only when a new prompt changes the newest user message.
    var promptsSheet by remember { mutableStateOf(false) }
    val promptList =
        AppContainer.sessionRepository.promptLists
            .collectAsStateWithLifecycle()
            .value[sessionId]
    val latestUserId = turns.lastOrNull { it.userMessage != null }?.userMessage?.id
    var promptsFailed by remember(sessionId) { mutableStateOf(false) }
    var promptsAttempt by remember { mutableIntStateOf(0) }
    LaunchedEffect(promptsSheet, sessionId, latestUserId, promptsAttempt) {
        if (promptsSheet) {
            promptsFailed = false
            promptsFailed = !AppContainer.sessionRepository.ensurePrompts(sessionId, latestUserId)
        }
    }
    val userRows = remember { mutableListOf<Int>() }

    fun jumpToProjectTab(tab: MobileTab) {
        if (cwd != null) {
            val match =
                projectForSession(chatProjects, view.projectId, cwd)
                    ?: chatProjects.firstOrNull { p -> p.path.endsWith(cwd) }
            if (match != null) AppContainer.appStateHolder.setSelectedProjectId(match.id)
        }
        AppContainer.appStateHolder.setActiveTab(tab)
        onOpenTab(tab)
    }

    val displaySize = turns.size
    val transcriptScroll =
        rememberChatTranscriptScroll(
            sessionId = sessionId,
            turns = turns,
            messagesLoaded = sessionDetailLoaded && chat.turns.isNotEmpty(),
            displaySize = displaySize,
            hasMoreMessages = chat.hasMoreMessages,
            loadingOlder = chat.loadingOlder,
            loadOlder = { AppContainer.sessionRepository.loadOlder(sessionId) },
            running = chat.running,
            isStreaming = isStreaming,
            onDragStarted = {
                keyboardController?.hide()
                focusManager.clearFocus()
            },
        )

    // The composer is measured after the list's first layout; keep the newest row clear of it.
    LaunchedEffect(bottomChromeHeight, transcriptScroll) {
        if (transcriptScroll.following && !transcriptScroll.listState.isScrollInProgress) {
            try {
                transcriptScroll.listState.scrollToBottom()
            } catch (_: Exception) {
            }
        }
    }

    // Scroll to the prompt that is `fromEnd` user messages back from the newest
    // (0 = newest), paging older history in first when it is not loaded. Counting
    // from the end needs no message id, which this session's own prompts lack.
    fun jumpToPrompt(fromEnd: Int) {
        scope.launch {
            // Pause follow and older-page auto-loading so neither fights the jump.
            transcriptScroll.stopFollowing()
            transcriptScroll.blockAutoLoad()
            if (!AppContainer.sessionRepository.loadUntilUserMessages(sessionId, fromEnd + 1)) return@launch
            // The loaded messages reach the list a frame or two later.
            repeat(10) { _ ->
                val index = userRows.getOrNull(userRows.size - 1 - fromEnd)
                if (index != null) {
                    try {
                        transcriptScroll.listState.scrollToItem(index)
                    } catch (_: Exception) {
                    }
                    return@launch
                }
                withFrameNanos { }
            }
        }
    }

    androidx.compose.runtime.CompositionLocalProvider(
        com.console.mobile.feature.chat.visual.LocalChatSessionId provides sessionId,
    ) {
        ProvideHazeState { hazeState ->
            Box(modifier = Modifier.fillMaxSize().background(NewTheme.Background)) {
                // The transcript shrinks with the keyboard instead of hiding behind the
                // composer, so the newest message stays visible while typing.
                Box(modifier = Modifier.fillMaxSize().imePadding().hazeSource(state = hazeState)) {
                    when {
                        loadingMessages && !hasMessages -> {
                            ChatLoadingSkeleton(modifier = Modifier.padding(top = PageHeaderHeight))
                        }

                        loadFailed && !hasMessages -> {
                            EmptyView(
                                title = "Couldn't load this chat",
                                description = "Check the connection and try again.",
                                icon = TablerIcons.Outline.AlertTriangle,
                                iconTint = NewTheme.Danger,
                                modifier = Modifier.fillMaxSize().padding(top = PageHeaderHeight, bottom = 80.dp),
                                action = {
                                    ActionButton(text = "Retry", onClick = { loadAttempt++ })
                                },
                            )
                        }

                        !hasMessages && !isStreaming -> {
                            EmptyView(
                                title = "Start the conversation",
                                description = "Ask anything about your project.",
                                icon = TablerIcons.Outline.Message,
                                modifier = Modifier.fillMaxSize().padding(top = PageHeaderHeight, bottom = 80.dp),
                            )
                        }

                        else -> {
                            // Stay invisible until the restored position is in place, so the
                            // list never shows a frame at the wrong scroll offset.
                            Box(modifier = Modifier.fillMaxSize().graphicsLayer { alpha = if (transcriptScroll.settledInitialPage || displaySize == 0) 1f else 0f }) {
                                ChatTranscript(
                                    sessionId = sessionId,
                                    turns = turns,
                                    listState = transcriptScroll.listState,
                                    turnChanges = turnChanges,
                                    sessionChanges = sessionChanges,
                                    running = chat.running,
                                    awaitingAnswer = chat.pendingQuestions.isNotEmpty(),
                                    sendingMessageId = chat.sendingMessageId,
                                    reconnecting = chat.reconnecting,
                                    isStreaming = isStreaming,
                                    streamingText = chat.streamingText,
                                    streamingThinking = chat.streamingThinking,
                                    cwd = cwd,
                                    onOpenChange = { inspectingChange = it },
                                    onFork = { messageId ->
                                        AppContainer.actionScope.launch {
                                            try {
                                                val forked = AppContainer.sessionRepository.forkSession(sessionId, messageId)
                                                if (scope.isActive) AppContainer.appStateHolder.setSelectedSessionId(forked.id)
                                            } catch (e: Exception) {
                                                confirmAlert("Couldn't fork the chat", e.message ?: "Try again.")
                                            }
                                        }
                                    },
                                    onReply = onReply,
                                    onOpenHtmlPreview = onOpenHtmlPreview,
                                    // The measured chrome already includes the keyboard inset it
                                    // lifts itself by, and the transcript is padded by that same
                                    // inset, so only the chrome's own height is added back.
                                    onUserRows = { rows ->
                                        userRows.clear()
                                        userRows.addAll(rows)
                                    },
                                    bottomClearance = (bottomChromeHeight - imeInset).coerceAtLeast(1.dp) + 16.dp,
                                    topExtra = if (isPilotChat) com.console.mobile.feature.pilot.PILOT_STRIP_HEIGHT else 0.dp,
                                    onExpandToolCall = { messageId, callId ->
                                        AppContainer.chatRepository.fetchToolResult(sessionId, messageId, callId)
                                    },
                                )
                            }
                            ScrollThumb(
                                state = transcriptScroll.listState,
                                modifier = Modifier.align(Alignment.CenterEnd).padding(end = 2.dp, top = PageHeaderHeight, bottom = 80.dp),
                            )
                        }
                    }
                }

                ChatHeader(
                    sessionId = sessionId,
                    title = chatTitle,
                    subtitle = headerSubtitle,
                    onBack = { leave() },
                    onOpenFiles = { jumpToProjectTab(MobileTab.Files) },
                    onOpenChanges = { jumpToProjectTab(MobileTab.Changes) },
                    onOpenPorts = onOpenPorts,
                    onOpenScripts = { scriptsSheet = true },
                    scriptsAvailable = scriptProject != null,
                    onOpenDevices = { jumpToProjectTab(MobileTab.Devices) },
                    onOpenComputer = { jumpToProjectTab(MobileTab.Computer) },
                    onOpenTerminal = { jumpToProjectTab(MobileTab.Terminal) },
                    modifier = Modifier.align(Alignment.TopCenter),
                )

                if (isPilotChat) {
                    com.console.mobile.feature.pilot.PilotSessionsStrip(
                        children = pilotChildren,
                        onClick = { pilotSheet = true },
                        modifier = Modifier.align(Alignment.TopCenter).padding(top = PageHeaderHeight),
                    )
                }

                val cardTab = shownBrowserTab(agentBrowserTabs)
                val cardMode = BrowserCards.modes[sessionId]
                if (cardTab != null && cardMode != null) {
                    AgentBrowserCard(
                        sessionId = sessionId,
                        tab = cardTab,
                        working = chat.running,
                        topInset = PageHeaderHeight + 8.dp,
                        bottomInset = bottomChromeHeight + 8.dp,
                        // The sheet shows the same stream, so the card steps aside for it.
                        hidden = cardMode == BrowserCardMode.Closed || agentBrowserSheet,
                        onOpen = { agentBrowserSheet = true },
                    )
                }

                Box(
                    modifier =
                        Modifier
                            .align(Alignment.BottomCenter)
                            .fillMaxWidth()
                            .onSizeChanged {
                                bottomChromeHeight = with(density) { it.height.toDp() }
                                lastBottomChromeHeight = bottomChromeHeight
                            },
                ) {
                    Column {
                        if (subagentPanelOpen && subagents.isNotEmpty()) {
                            SubagentFloatingPanel(
                                subagents = subagents,
                                onStop = { id -> AppContainer.chatRepository.stopSubagent(sessionId, id) },
                                onOpenDetails = { id ->
                                    subagentPanelOpen = false
                                    selectedSubagentId = id
                                },
                            )
                        }
                        val savedChips =
                            remember(savedPromptState.prompts, view?.projectId) {
                                savedPromptState.prompts
                                    .filter { it.enabled && (it.project_id.isBlank() || it.project_id == view?.projectId) }
                                    .map { PromptChip(it.name, it.content) }
                            }
                        val promptChips =
                            if (isNewChat || chat.running || chat.queuedPrompts.isNotEmpty()) {
                                emptyList()
                            } else {
                                (savedChips + chat.suggestions.map { PromptChip(it, it) }).distinctBy { it.prompt }
                            }
                        ComposerPills(
                            subagents = subagents,
                            shellCount = liveShells.size,
                            automationCount = sessionAutomations.size,
                            webhookCount = sessionWebhooks.size,
                            hasActiveAutomationOrWebhook =
                                sessionAutomations.any { it.status == "active" } || sessionWebhooks.any { it.status == "active" },
                            changes = changeTotals,
                            pullRequests = linkedPullRequests,
                            hasAgentBrowser = agentBrowserTabs.isNotEmpty() && !agentBrowserSheet && cardMode != BrowserCardMode.Open,
                            // The pill brings a hidden card back. While the card is
                            // open there is nothing for it to do, so it stays hidden.
                            onWatchLive = { BrowserCards.modes[sessionId] = BrowserCardMode.Open },
                            onOpenPullRequest = { pr ->
                                onOpenPullRequest(AppContainer.chatServerRouter.serverOrDefault(sessionId).orEmpty(), pr.repo_owner, pr.repo_name, pr.number)
                            },
                            onSubagents = { subagentPanelOpen = !subagentPanelOpen },
                            onShells = { shellSheet = true },
                            onAutomations = { automationsSheet = true },
                            onChanges = { jumpToProjectTab(MobileTab.Changes) },
                            // Saved prompts and generated follow-ups share the row.
                            suggestions = promptChips,
                            onSuggestion = { AppContainer.chatRepository.sendSuggestion(sessionId, it) },
                            onEditSuggestion = { AppContainer.chatRepository.editSuggestion(sessionId, it) },
                            // The arrow half only shows while the reader is scrolled away
                            // from the latest message.
                            trailing =
                                if (hasMessages) {
                                    {
                                        ChatScrollPill(
                                            showScrollToBottom = transcriptScroll.showScrollToBottom,
                                            onOpenPrompts = { promptsSheet = true },
                                            onScrollToBottom = { transcriptScroll.scrollToBottom(scope) },
                                        )
                                    }
                                } else {
                                    null
                                },
                        )
                        chat.queuedPrompts.forEach { queued ->
                            QueuedPromptCard(
                                queued = queued,
                                onSendNow = { AppContainer.chatRepository.steerQueuedPrompt(sessionId, queued.id) },
                                onEdit = { AppContainer.chatRepository.editQueuedPrompt(sessionId, queued.id) },
                                onDelete = { AppContainer.chatRepository.deleteQueuedPrompt(sessionId, queued.id) },
                            )
                        }
                        if (moving != null || moved != null) ChatMoveBar(sessionId, moving, moved)
                        if (hasPending) {
                            InteractionPanel(sessionId = sessionId, questions = chat.pendingQuestions)
                        } else if ((moving == null && moved == null) || chat.input.isNotBlank()) {
                            // A chat that moved takes no prompts, but text already typed can still be copied.
                            Composer(
                                sessionId = sessionId,
                                value = chat.input,
                                onChange = { AppContainer.chatRepository.setInput(sessionId, it) },
                                running = chat.running,
                                projectLocked = hasMessages,
                                onAddProject = onAddProject,
                                onConnectGithub = onConnectGithub,
                                topBanner =
                                    launchState?.let { state ->
                                        {
                                            SessionLaunchBanner(
                                                state = state,
                                                kind = launchKind,
                                                error = launchError,
                                                onRetry = {
                                                    if (launchKind == "box") {
                                                        AppContainer.sessionRepository.retryBoxLaunch(sessionId)
                                                    } else {
                                                        AppContainer.sessionRepository.retryWorktreeLaunch(sessionId)
                                                    }
                                                },
                                                onDiscard = {
                                                    AppContainer.actionScope.launch {
                                                        try {
                                                            AppContainer.sessionRepository.deleteSession(sessionId)
                                                            if (scope.isActive) leave()
                                                        } catch (e: Exception) {
                                                            confirmAlert("Couldn't discard the chat", e.message ?: "Try again.")
                                                        }
                                                    }
                                                },
                                            )
                                        }
                                    },
                                onSend = {
                                    subagentPanelOpen = false
                                    keyboardController?.hide()
                                    if (isNewChat) {
                                        if (!sending) {
                                            sending = true
                                            // The app's scope: leaving right after Send must
                                            // not stop between creating the chat and its prompt.
                                            AppContainer.actionScope.launch {
                                                try {
                                                    val result = AppContainer.sessionRepository.commitNewChat(sessionId)
                                                    if (scope.isActive) AppContainer.appStateHolder.setSelectedSessionId(result.sessionId)
                                                    // A box/worktree launch runs the prompt
                                                    // server-side once its folder exists; only
                                                    // a plain chat sends its message from here.
                                                    if (!result.serverLaunched && result.prompt.isNotBlank()) {
                                                        AppContainer.chatRepository.sendMessage(result.sessionId, promptOverride = result.prompt)
                                                    }
                                                } catch (e: Exception) {
                                                    confirmAlert(
                                                        "Unable to start chat",
                                                        e.message?.takeIf { it.isNotBlank() }
                                                            ?: "Check the backend connection and try again.",
                                                    )
                                                } finally {
                                                    sending = false
                                                }
                                            }
                                        }
                                    } else {
                                        AppContainer.chatRepository.sendMessage(sessionId)
                                        transcriptScroll.scrollToBottom(scope)
                                    }
                                },
                                onSteer = { AppContainer.chatRepository.steerComposerPrompt(sessionId) },
                                onStop = { AppContainer.chatRepository.abort(sessionId) },
                            )
                        }
                    }
                }
            }

            if (pilotSheet) {
                com.console.mobile.feature.pilot.PilotSessionsSheet(
                    children = pilotChildren,
                    pilotId = sessionId,
                    onDismiss = { pilotSheet = false },
                    onOpen = { id ->
                        pilotSheet = false
                        AppContainer.appStateHolder.openChatSession(id)
                    },
                )
            }

            if (promptsSheet) {
                PromptsSheet(
                    prompts = promptList?.prompts,
                    failed = promptsFailed,
                    onRetry = { promptsAttempt++ },
                    onSelect = { fromEnd ->
                        promptsSheet = false
                        jumpToPrompt(fromEnd)
                    },
                    onDismiss = { promptsSheet = false },
                )
            }
            val sheetSubagent = subagents.firstOrNull { it.subagent_id == selectedSubagentId }
            if (sheetSubagent != null) {
                SubagentDetailsSheet(
                    subagent = sheetSubagent,
                    onStop = { AppContainer.chatRepository.stopSubagent(sessionId, sheetSubagent.subagent_id) },
                    onDismiss = { selectedSubagentId = null },
                )
            }
            if (shellSheet) {
                BackgroundShellSheet(
                    sessionId = sessionId,
                    works = liveShells,
                    onCancel = { workId -> AppContainer.chatRepository.cancelBackgroundWork(sessionId, workId) },
                    onDismiss = { shellSheet = false },
                )
            }
            if (agentBrowserSheet) {
                AgentBrowserSheet(
                    sessionId = sessionId,
                    tabs = agentBrowserTabs,
                    onDismiss = { agentBrowserSheet = false },
                )
            }
            if (automationsSheet) {
                AutomationsBottomSheet(
                    automations = sessionAutomations,
                    webhooks = sessionWebhooks,
                    onPauseAutomation = { id -> AppContainer.automationsRepository.pauseAutomation(id) },
                    onResumeAutomation = { id -> AppContainer.automationsRepository.resumeAutomation(id) },
                    onDeleteAutomation = { id -> AppContainer.automationsRepository.deleteAutomation(id) },
                    onDeleteWebhook = { id -> AppContainer.automationsRepository.deleteWebhook(id) },
                    onDismiss = { automationsSheet = false },
                )
            }

            ChatDiffSheet(
                change = inspectingChange,
                sessionId = sessionId,
                cwd = cwd,
                onDismiss = { inspectingChange = null },
            )

            val scriptServerId = AppContainer.chatServerRouter.serverOrDefault(sessionId)
            if (scriptsSheet && scriptProject != null && scriptServerId != null) {
                ScriptsSheet(
                    serverId = scriptServerId,
                    projectId = scriptProject.id,
                    cwd = cwd,
                    onOpenUrl = onOpenUrl,
                    onDismiss = { scriptsSheet = false },
                )
            }

            val file = appState.sheetFile
            if (file != null) {
                FilePreviewSheet(
                    file = file,
                    onDismiss = { AppContainer.appStateHolder.consumeSheetFile() },
                    onOpenFiles = { path, forceEditor ->
                        AppContainer.appStateHolder.consumeSheetFile()
                        AppContainer.appStateHolder.openFile(path, forceEditor = forceEditor, line = file.line)
                        jumpToProjectTab(MobileTab.Files)
                    },
                    onOpenHtmlPreview = { path ->
                        AppContainer.appStateHolder.consumeSheetFile()
                        onOpenHtmlPreview(
                            com.console.mobile.data.model.HtmlArtifact(
                                path = path,
                                title = path.substringAfterLast('/'),
                            ),
                        )
                    },
                )
            }
        }
    }

    @Suppress("UNUSED_EXPRESSION")
    LaunchedEffect(sessionStatuses[sessionId]) { }
}
