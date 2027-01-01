package com.console.mobile.ui.navigation

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.Spring
import androidx.compose.animation.core.spring
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInHorizontally
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutHorizontally
import androidx.compose.animation.slideOutVertically
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Scaffold
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.navigation.NavController
import androidx.navigation.compose.NavHost
import androidx.navigation.compose.composable
import androidx.navigation.compose.currentBackStackEntryAsState
import androidx.navigation.compose.rememberNavController
import androidx.navigation.toRoute
import com.console.mobile.AppContainer
import com.console.mobile.core.notification.NotificationPermissionRequest
import com.console.mobile.core.util.ConsoleUriHandler
import com.console.mobile.core.util.LaunchRoute
import com.console.mobile.core.util.openInBrowser
import com.console.mobile.core.util.parseLineSuffix
import com.console.mobile.feature.browser.AgentBrowserScreen
import com.console.mobile.feature.changes.ChangesScreen
import com.console.mobile.feature.chat.ChatScreen
import com.console.mobile.feature.chat.html.HtmlPreviewScreen
import com.console.mobile.feature.pilot.PilotScreen
import com.console.mobile.feature.computer.ComputerScreen
import com.console.mobile.feature.devices.DevicesScreen
import com.console.mobile.feature.files.FilesScreen
import com.console.mobile.feature.home.HomeScreen
import com.console.mobile.feature.home.MoveChatSheet
import com.console.mobile.feature.onboarding.LoginScreen
import com.console.mobile.feature.onboarding.NoServersScreen
import com.console.mobile.feature.ports.PortsScreen
import com.console.mobile.feature.settings.AddProjectScreen
import com.console.mobile.feature.settings.SettingsScreen
import com.console.mobile.feature.settings.UsageSettings
import com.console.mobile.feature.terminal.TerminalScreen
import com.console.mobile.ui.components.common.new.ConfirmPromptHost
import com.console.mobile.ui.components.common.new.FloatingBarClearance
import com.console.mobile.ui.components.common.new.FloatingNavBar
import com.console.mobile.ui.components.common.new.FloatingNavTab
import com.console.mobile.ui.components.common.new.LocalBottomBarClearance
import com.console.mobile.ui.theme.NewTheme
import dev.chrisbanes.haze.hazeSource
import dev.chrisbanes.haze.rememberHazeState

// Fractions of the screen width: the incoming page travels further than the
// outgoing one, which gives the push its depth.
private const val PAGE_ENTER_SHIFT = 0.28f
private const val PAGE_EXIT_SHIFT = 0.12f
private val PageSlideSpring =
    spring<IntOffset>(
        dampingRatio = Spring.DampingRatioNoBouncy,
        stiffness = Spring.StiffnessMediumLow,
    )
private val PageFadeSpring =
    spring<Float>(
        dampingRatio = Spring.DampingRatioNoBouncy,
        stiffness = Spring.StiffnessMedium,
    )

@Composable
fun AppNavGraph() {
    val navController = rememberNavController()
    val appState by AppContainer.appStateHolder.state.collectAsStateWithLifecycle()

    val savedServers by AppContainer.environmentsStateHolder.state.collectAsStateWithLifecycle()
    val pilotServers by com.console.mobile.data.store.PilotAvailability.servers.collectAsStateWithLifecycle()
    val pilotOn = pilotServers.values.any { it }
    var newPilotOpen by remember { androidx.compose.runtime.mutableStateOf(false) }
    // Back from a chat returns to the page it was opened from.
    var chatFromPilot by remember { androidx.compose.runtime.mutableStateOf(false) }
    val account by AppContainer.accountRepository.session.collectAsStateWithLifecycle()
    if (account == null) {
        LoginScreen()
        ConfirmPromptHost()
        return
    }
    if (savedServers.environments.isEmpty()) {
        NoServersScreen()
        ConfirmPromptHost()
        return
    }

    NotificationPermissionRequest()

    val backStackEntry by navController.currentBackStackEntryAsState()
    val pendingOpen by AppContainer.pendingOpenFromNotification.collectAsStateWithLifecycle()

    // Notification tap → open that session. Keyed on the observed value so it
    // fires for taps while the app is already running (onNewIntent), not only
    // on a cold start. ChatScreen loads the session detail on entry itself.
    LaunchedEffect(pendingOpen) {
        val id = AppContainer.consumePendingOpenFromNotification() ?: return@LaunchedEffect
        AppContainer.appStateHolder.openChatSession(id)
        navController.open(RouteChat)
    }

    // Adb launch extras (--es route chat:<id> etc.), consumed once so a harness
    // screenshot can open straight onto a screen. A chat id is opened through
    // the same state path a notification uses, so the transcript loads normally.
    LaunchedEffect(Unit) {
        val options = AppContainer.consumeLaunchOptions()
        val route = options.route ?: return@LaunchedEffect
        when (route) {
            is LaunchRoute.Home -> {
                navController.open(RouteHome)
            }

            is LaunchRoute.Pilot -> {
                navController.openTab(RoutePilot)
            }

            is LaunchRoute.PullRequests -> {
                navController.openTab(RoutePullRequests)
            }

            is LaunchRoute.Usage -> {
                navController.openTab(RouteUsage)
            }

            is LaunchRoute.Settings -> {
                navController.openTab(RouteSettings)
            }

            is LaunchRoute.Files -> {
                navController.open(RouteFiles)
            }

            is LaunchRoute.Terminal -> {
                navController.open(RouteTerminal)
            }

            is LaunchRoute.Changes -> {
                navController.open(RouteChanges)
            }

            is LaunchRoute.Chat -> {
                route.sessionId?.let { AppContainer.appStateHolder.openChatSession(it) }
                navController.open(RouteChat)
            }
        }
    }

    // Keep activeTab in sync with the visible destination (including system Back
    // and notification taps) so foreground notification suppression is accurate.
    LaunchedEffect(backStackEntry) {
        val route = backStackEntry?.destination?.route ?: return@LaunchedEffect
        val tab =
            when {
                route.contains("RouteChat", ignoreCase = true) -> com.console.mobile.data.store.MobileTab.Chat
                route.contains("RouteHome", ignoreCase = true) -> com.console.mobile.data.store.MobileTab.Home
                route.contains("RouteFiles", ignoreCase = true) -> com.console.mobile.data.store.MobileTab.Files
                route.contains("RouteChanges", ignoreCase = true) -> com.console.mobile.data.store.MobileTab.Changes
                route.contains("RouteTerminal", ignoreCase = true) -> com.console.mobile.data.store.MobileTab.Terminal
                route.contains("RouteDevices", ignoreCase = true) -> com.console.mobile.data.store.MobileTab.Devices
                route.contains("RouteComputer", ignoreCase = true) -> com.console.mobile.data.store.MobileTab.Computer
                else -> null
            }
        if (tab != null && appState.activeTab != tab) {
            AppContainer.appStateHolder.setActiveTab(tab)
        }
    }

    // Keep nav in sync when Home opens a chat / subagent details programmatically.
    LaunchedEffect(appState.activeTab, appState.selectedSessionId) {
        if (appState.activeTab == com.console.mobile.data.store.MobileTab.Chat && !appState.selectedSessionId.isNullOrBlank()) {
            val current = backStackEntry?.destination?.route ?: ""
            if (!current.contains("RouteChat", ignoreCase = true)) {
                navController.open(RouteChat)
            }
        }
    }

    LaunchedEffect(appState.pendingRevealPath) {
        if (appState.pendingRevealPath != null) navController.open(RouteFiles)
    }

    // Transcript links open in Chrome, like MCP sign-in links; file paths open
    // in a preview sheet. Overriding LocalUriHandler is the whole hook: Compose's
    // text links read it, so every renderer below comes through here without
    // knowing. Provided above the NavHost so every screen gets it.
    val context = LocalContext.current
    val linkHandler =
        remember(context) {
            ConsoleUriHandler(
                context = context,
                openFile = { path ->
                    AppContainer.appStateHolder.openFileInSheet(path, parseLineSuffix(path))
                },
            )
        }
    CompositionLocalProvider(LocalUriHandler provides linkHandler) {
        val currentRoute = backStackEntry?.destination?.route.orEmpty()
        val activeNavTab =
            when {
                currentRoute.contains("RoutePilot", ignoreCase = true) -> FloatingNavTab.Pilot

                currentRoute.contains("RoutePullRequests", ignoreCase = true) -> FloatingNavTab.PullRequests

                currentRoute.contains("RouteUsage", ignoreCase = true) -> FloatingNavTab.Usage

                currentRoute.contains("RouteSettings", ignoreCase = true) &&
                    !currentRoute.contains("RouteSettingsProviders", ignoreCase = true) -> FloatingNavTab.Settings

                currentRoute.contains("RouteHome", ignoreCase = true) -> FloatingNavTab.Chats

                else -> null
            }
        Scaffold(
            containerColor = NewTheme.Background,
        ) { padding ->
            CompositionLocalProvider(LocalBottomBarClearance provides (if (activeNavTab != null) FloatingBarClearance else 0.dp)) {
                Box(modifier = Modifier.fillMaxSize().padding(bottom = padding.calculateBottomPadding())) {
                    val navHazeState = rememberHazeState()
                    NavHost(
                        navController = navController,
                        startDestination = RouteHome,
                        modifier = Modifier.fillMaxSize().hazeSource(state = navHazeState),
                        // Forward pushes the new screen in from the right while the old
                        // one drifts left; back is the same motion reversed.
                        enterTransition = {
                            slideInHorizontally(PageSlideSpring) { (it * PAGE_ENTER_SHIFT).toInt() } +
                                fadeIn(PageFadeSpring)
                        },
                        exitTransition = {
                            slideOutHorizontally(PageSlideSpring) { -(it * PAGE_EXIT_SHIFT).toInt() } +
                                fadeOut(PageFadeSpring)
                        },
                        popEnterTransition = {
                            slideInHorizontally(PageSlideSpring) { -(it * PAGE_EXIT_SHIFT).toInt() } +
                                fadeIn(PageFadeSpring)
                        },
                        popExitTransition = {
                            slideOutHorizontally(PageSlideSpring) { (it * PAGE_ENTER_SHIFT).toInt() } +
                                fadeOut(PageFadeSpring)
                        },
                    ) {
                        composable<RouteHome> {
                            HomeScreen(
                                onOpenSettings = { navController.openTab(RouteSettings) },
                                onOpenChat = { navController.open(RouteChat) },
                            )
                        }
                        composable<RouteChat> {
                            run {
                                ChatScreen(
                                    onBackToHome = {
                                        if (chatFromPilot) {
                                            chatFromPilot = false
                                            navController.openTab(RoutePilot)
                                        } else {
                                            AppContainer.appStateHolder.setActiveTab(com.console.mobile.data.store.MobileTab.Home)
                                            navController.open(RouteHome)
                                        }
                                    },
                                    onOpenTab = { tab ->
                                        when (tab) {
                                            com.console.mobile.data.store.MobileTab.Files -> {
                                                navController.open(RouteFiles)
                                            }

                                            com.console.mobile.data.store.MobileTab.Changes -> {
                                                navController.open(RouteChanges)
                                            }

                                            com.console.mobile.data.store.MobileTab.Terminal -> {
                                                navController.open(RouteTerminal)
                                            }

                                            com.console.mobile.data.store.MobileTab.Devices -> {
                                                navController.open(RouteDevices)
                                            }

                                            com.console.mobile.data.store.MobileTab.Computer -> {
                                                navController.open(RouteComputer)
                                            }

                                            else -> {}
                                        }
                                    },
                                    onAddProject = { serverId, fromScratch ->
                                        navController.navigate(if (fromScratch) RouteNewProject(serverId) else RouteAddProject(serverId))
                                    },
                                    onConnectGithub = { navController.navigate(RouteSettingsProviders) },
                                    onOpenPorts = { navController.navigate(RoutePorts) { launchSingleTop = true } },
                                    onOpenUrl = { url -> openInBrowser(context, url) },
                                    onOpenHtmlPreview = { artifact ->
                                        navController.navigate(RouteHtmlPreview(artifact.path, artifact.title)) { launchSingleTop = true }
                                    },
                                    onOpenAgentBrowser = { sessionId ->
                                        navController.navigate(RouteAgentBrowser(sessionId)) { launchSingleTop = true }
                                    },
                                    onOpenPullRequest = { serverId, owner, repo, number ->
                                        navController.navigate(RoutePullRequest(serverId, owner, repo, number)) { launchSingleTop = true }
                                    },
                                )
                            }
                        }
                        composable<RouteHtmlPreview> { entry ->
                            val route = entry.toRoute<RouteHtmlPreview>()
                            HtmlPreviewScreen(
                                path = route.path,
                                title = route.title,
                                onBack = { navController.popBackStack() },
                                onOpenExternalUrl = { openInBrowser(context, it) },
                            )
                        }
                        composable<RouteFiles> {
                            FilesScreen(onBack = {
                                val prev = AppContainer.appStateHolder.state.value.previousTab
                                val target =
                                    if (prev != null &&
                                        prev != com.console.mobile.data.store.MobileTab.Files
                                    ) {
                                        prev
                                    } else {
                                        com.console.mobile.data.store.MobileTab.Home
                                    }
                                AppContainer.appStateHolder.setActiveTab(target)
                                when (target) {
                                    com.console.mobile.data.store.MobileTab.Home -> {
                                        navController.open(RouteHome)
                                    }

                                    com.console.mobile.data.store.MobileTab.Chat -> {
                                        navController.open(RouteChat)
                                    }

                                    else -> {
                                        navController.open(RouteHome)
                                    }
                                }
                            })
                        }
                        composable<RouteChanges> {
                            ChangesScreen(onBack = {
                                val prev = AppContainer.appStateHolder.state.value.previousTab
                                val target =
                                    if (prev != null &&
                                        prev != com.console.mobile.data.store.MobileTab.Changes
                                    ) {
                                        prev
                                    } else {
                                        com.console.mobile.data.store.MobileTab.Chat
                                    }
                                AppContainer.appStateHolder.setActiveTab(target)
                                when (target) {
                                    com.console.mobile.data.store.MobileTab.Home -> {
                                        navController.open(RouteHome)
                                    }

                                    com.console.mobile.data.store.MobileTab.Chat -> {
                                        navController.open(RouteChat)
                                    }

                                    else -> {
                                        navController.open(RouteChat)
                                    }
                                }
                            })
                        }
                        composable<RouteTerminal> {
                            TerminalScreen(onBack = {
                                val prev = AppContainer.appStateHolder.state.value.previousTab
                                val target =
                                    if (prev != null &&
                                        prev != com.console.mobile.data.store.MobileTab.Terminal
                                    ) {
                                        prev
                                    } else {
                                        com.console.mobile.data.store.MobileTab.Home
                                    }
                                AppContainer.appStateHolder.setActiveTab(target)
                                when (target) {
                                    com.console.mobile.data.store.MobileTab.Home -> {
                                        navController.open(RouteHome)
                                    }

                                    com.console.mobile.data.store.MobileTab.Chat -> {
                                        navController.open(RouteChat)
                                    }

                                    else -> {
                                        navController.open(RouteHome)
                                    }
                                }
                            })
                        }
                        composable<RouteDevices> {
                            DevicesScreen(onBack = {
                                AppContainer.appStateHolder.setActiveTab(com.console.mobile.data.store.MobileTab.Chat)
                                navController.open(RouteChat)
                            })
                        }
                        composable<RouteComputer> {
                            ComputerScreen(onBack = {
                                AppContainer.appStateHolder.setActiveTab(com.console.mobile.data.store.MobileTab.Chat)
                                navController.open(RouteChat)
                            })
                        }
                        composable<RouteAgentBrowser> { entry ->
                            val route = entry.toRoute<RouteAgentBrowser>()
                            AgentBrowserScreen(
                                sessionId = route.sessionId,
                                onBack = { navController.popBackStack() },
                            )
                        }
                        // Ports is reached from chat's overflow menu rather than the tab
                        // bar, so back is a plain pop to wherever it was pushed from.
                        composable<RoutePorts> {
                            PortsScreen(
                                onBack = { navController.popBackStack() },
                                onOpenPort = { url -> openInBrowser(context, url) },
                            )
                        }
                        composable<RouteSettings> {
                            SettingsScreen(
                                onBackToHome = {
                                    AppContainer.appStateHolder.setActiveTab(com.console.mobile.data.store.MobileTab.Home)
                                    navController.open(RouteHome)
                                },
                                onAddProject = { serverId, fromScratch ->
                                    navController.navigate(if (fromScratch) RouteNewProject(serverId) else RouteAddProject(serverId))
                                },
                            )
                        }
                        composable<RoutePullRequests> {
                            com.console.mobile.feature.pullrequests.PullRequestsScreen(
                                onOpen = { serverId, pr ->
                                    navController.navigate(
                                        RoutePullRequest(serverId, pr.repo_owner, pr.repo_name, pr.number),
                                    ) { launchSingleTop = true }
                                },
                            )
                        }
                        composable<RoutePullRequest> { entry ->
                            val route = entry.toRoute<RoutePullRequest>()
                            com.console.mobile.feature.pullrequests.PullRequestDetailScreen(
                                serverId = route.serverId,
                                owner = route.owner,
                                repo = route.repo,
                                number = route.number,
                                onBack = { navController.popBackStack() },
                                onOpenSession = { sessionId ->
                                    AppContainer.appStateHolder.openChatSession(sessionId)
                                    navController.open(RouteChat)
                                },
                                onOpenFiles = {
                                    navController.navigate(RoutePullRequestFiles(route.serverId, route.owner, route.repo, route.number)) {
                                        launchSingleTop = true
                                    }
                                },
                            )
                        }
                        composable<RoutePullRequestFiles> { entry ->
                            val route = entry.toRoute<RoutePullRequestFiles>()
                            com.console.mobile.feature.pullrequests.PullRequestFilesScreen(
                                serverId = route.serverId,
                                owner = route.owner,
                                repo = route.repo,
                                number = route.number,
                                onBack = { navController.popBackStack() },
                            )
                        }
                        composable<RoutePilot> {
                            PilotScreen(
                                onOpenChat = { id ->
                                    chatFromPilot = true
                                    AppContainer.appStateHolder.openChatSession(id)
                                    navController.open(RouteChat)
                                },
                            )
                        }
                        composable<RouteUsage> {
                            UsageSettings(onBack = null)
                        }
                        composable<RouteSettingsProviders> {
                            SettingsScreen(
                                onBackToHome = { navController.popBackStack() },
                                onAddProject = { serverId, fromScratch ->
                                    navController.navigate(if (fromScratch) RouteNewProject(serverId) else RouteAddProject(serverId))
                                },
                                startSection = com.console.mobile.feature.settings.SettingsSection.Providers,
                            )
                        }
                        composable<RouteNewProject> { entry ->
                            com.console.mobile.feature.settings.NewProjectScreen(
                                serverId = entry.toRoute<RouteNewProject>().serverId,
                                onBack = { navController.popBackStack() },
                                onCreated = { navController.popBackStack() },
                                onConnectGithub = { navController.navigate(RouteSettingsProviders) },
                            )
                        }
                        composable<RouteAddProject> { entry ->
                            AddProjectScreen(
                                serverId = entry.toRoute<RouteAddProject>().serverId,
                                onBack = { navController.popBackStack() },
                                onAdded = { navController.popBackStack() },
                            )
                        }
                    }
                    var lastNavTab by remember { androidx.compose.runtime.mutableStateOf(FloatingNavTab.Chats) }
                    if (activeNavTab != null) lastNavTab = activeNavTab
                    AnimatedVisibility(
                        visible = activeNavTab != null,
                        enter = slideInVertically(PageSlideSpring) { it } + fadeIn(PageFadeSpring),
                        exit = slideOutVertically(PageSlideSpring) { it } + fadeOut(PageFadeSpring),
                        modifier = Modifier.align(Alignment.BottomCenter),
                    ) {
                        FloatingNavBar(
                            activeTab = activeNavTab ?: lastNavTab,
                            hazeState = navHazeState,
                            showPilot = pilotOn,
                            onSelectTab = { tab ->
                                if (tab == activeNavTab) return@FloatingNavBar
                                when (tab) {
                                    FloatingNavTab.Chats -> {
                                        AppContainer.appStateHolder.setActiveTab(com.console.mobile.data.store.MobileTab.Home)
                                        navController.open(RouteHome)
                                    }

                                    FloatingNavTab.Pilot -> {
                                        navController.openTab(RoutePilot)
                                    }

                                    FloatingNavTab.PullRequests -> {
                                        navController.openTab(RoutePullRequests)
                                    }

                                    FloatingNavTab.Usage -> {
                                        navController.openTab(RouteUsage)
                                    }

                                    FloatingNavTab.Settings -> {
                                        navController.openTab(RouteSettings)
                                    }
                                }
                            },
                            onNewChat = {
                                if ((activeNavTab ?: lastNavTab) == FloatingNavTab.Pilot) {
                                    newPilotOpen = true
                                    return@FloatingNavBar
                                }
                                val id = AppContainer.startNewChat()
                                AppContainer.appStateHolder.openChatSession(id)
                                navController.open(RouteChat)
                            },
                        )
                    }
                }
            }
            if (newPilotOpen) {
                val pilotServerIds = pilotServers.entries.filter { it.value }.map { it.key }
                if (pilotServerIds.isNotEmpty()) {
                    com.console.mobile.feature.pilot.NewPilotSheet(
                        serverIds = pilotServerIds,
                        onDismiss = { newPilotOpen = false },
                        onCreated = { id ->
                            newPilotOpen = false
                            chatFromPilot = true
                            AppContainer.appStateHolder.openChatSession(id)
                            navController.open(RouteChat)
                        },
                    )
                } else {
                    newPilotOpen = false
                }
            }
            MoveChatSheet()
            ConfirmPromptHost()
        }
    }
}

// Returns to a screen already in the history instead of stacking another copy: every
// entry adds saved state, and too much of it crashes with TransactionTooLargeException.
private fun <T : Any> NavController.open(route: T) {
    if (!popBackStack(route, inclusive = false)) navigate(route) { launchSingleTop = true }
}

private fun <T : Any> NavController.openTab(route: T) {
    navigate(route) {
        popUpTo(RouteHome)
        launchSingleTop = true
    }
}
