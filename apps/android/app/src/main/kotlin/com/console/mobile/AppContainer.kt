package com.console.mobile

import android.content.Context
import com.console.mobile.core.notification.LocalNotificationPresenter
import com.console.mobile.core.notification.NotificationCoordinator
import com.console.mobile.core.util.LaunchOptions
import com.console.mobile.data.api.ServerConnections
import com.console.mobile.data.local.PreferencesStore
import com.console.mobile.data.local.TokenStore
import com.console.mobile.data.repo.AssistRepository
import com.console.mobile.data.repo.AuthRepository
import com.console.mobile.data.repo.AutomationsRepository
import com.console.mobile.data.repo.ChatMoveRepository
import com.console.mobile.data.repo.ChatRepository
import com.console.mobile.data.repo.ChatServerRouter
import com.console.mobile.data.repo.DictationRepository
import com.console.mobile.data.repo.EnvironmentsRepository
import com.console.mobile.data.repo.FsRepository
import com.console.mobile.data.repo.GitRepository
import com.console.mobile.data.repo.IntegrationsRepository
import com.console.mobile.data.repo.McpRepository
import com.console.mobile.data.repo.PortsRepository
import com.console.mobile.data.repo.ProjectRepository
import com.console.mobile.data.repo.PromptsRepository
import com.console.mobile.data.repo.ProviderRepository
import com.console.mobile.data.repo.PullRequestRepository
import com.console.mobile.data.repo.ScriptsRepository
import com.console.mobile.data.repo.SessionRepository
import com.console.mobile.data.repo.SettingsServers
import com.console.mobile.data.repo.TerminalRepository
import com.console.mobile.data.repo.UsageRepository
import com.console.mobile.data.store.AppStateHolder
import com.console.mobile.data.store.AuthStateHolder
import com.console.mobile.data.store.ChatStateHolder
import com.console.mobile.data.store.EnvironmentsStateHolder
import com.console.mobile.data.store.FsStateHolder
import com.console.mobile.data.store.IntegrationsStateHolder
import com.console.mobile.data.store.McpStateHolder
import com.console.mobile.data.store.NewChatDraftStore
import com.console.mobile.data.store.ProjectState
import com.console.mobile.data.store.ProjectStateHolder
import com.console.mobile.data.store.PromptsStateHolder
import com.console.mobile.data.store.ProviderStateHolder
import com.console.mobile.data.store.SessionStateHolder
import com.console.mobile.data.store.TerminalStateHolder
import com.console.mobile.data.store.UsageStateHolder
import com.console.mobile.data.stream.ChatStreamClient
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.drop
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.getAndUpdate
import kotlinx.coroutines.launch
import okhttp3.ConnectionPool
import okhttp3.Dispatcher
import okhttp3.OkHttpClient
import java.util.concurrent.TimeUnit

object AppContainer {
    // Launch-time adb extras (demo/route), consumed by the nav graph so a
    // harness launch can jump straight to a screen without backend setup.
    private val _launchOptions = MutableStateFlow(LaunchOptions())
    val launchOptions: StateFlow<LaunchOptions> = _launchOptions.asStateFlow()

    fun setLaunchOptions(options: LaunchOptions) {
        _launchOptions.value = options
    }

    fun consumeLaunchOptions(): LaunchOptions = _launchOptions.getAndUpdate { LaunchOptions() }

    // Session a tapped notification wants opened. Observable (not a one-shot
    // read at startup) so a tap while the app is already running — delivered
    // via onNewIntent — is picked up by the nav graph, not just cold starts.
    private val _pendingOpenFromNotification = MutableStateFlow<String?>(null)
    val pendingOpenFromNotification: StateFlow<String?> = _pendingOpenFromNotification.asStateFlow()

    fun setPendingOpenFromNotification(id: String?) {
        val v = id?.trim()?.takeIf { it.isNotEmpty() } ?: return
        _pendingOpenFromNotification.value = v
    }

    fun consumePendingOpenFromNotification(): String? = _pendingOpenFromNotification.getAndUpdate { null }

    lateinit var appContext: Context
        private set

    lateinit var httpCallClient: OkHttpClient
        private set

    lateinit var httpClient: OkHttpClient
        private set

    lateinit var preferencesStore: PreferencesStore
        private set

    lateinit var accountRepository: com.console.mobile.data.repo.AccountRepository
        private set
    val accountSync by lazy {
        com.console.mobile.data.repo
            .AccountSync(
                accountRepository,
                environmentsRepository,
                environmentsStateHolder,
                onSynced = { pushRegistration.register() },
                prefs = startupPrefs,
                isOnline = { id -> awaitServerHealth(id) == com.console.mobile.data.store.ServerHealth.Online },
            )
    }

    /** What launches remember to skip work: which servers batch, what push registered, when the account last synced. */
    private lateinit var startupPrefs: android.content.SharedPreferences

    /** The first verdict on a server's connection this launch, or null when none came in time. */
    private suspend fun awaitServerHealth(id: String): com.console.mobile.data.store.ServerHealth? =
        kotlinx.coroutines.withTimeoutOrNull(15_000L) {
            projectStateHolder.state
                .map { it.serverHealth[id] }
                .first { it != null && it != com.console.mobile.data.store.ServerHealth.Unknown }
        }

    private lateinit var accountStore: com.console.mobile.data.local.AccountStore
    val pushRegistration by lazy {
        com.console.mobile.data.repo
            .PushRegistration(accountRepository, accountStore, settingsServers, environmentsStateHolder, startupPrefs)
    }

    /** Saved lists, chats and unsynced drafts, shown before the network answers. */
    lateinit var savedCopies: com.console.mobile.data.local.SavedCopies
        private set

    lateinit var sessionImageCache: com.console.mobile.data.local.SessionImageCache
        private set

    lateinit var tokenStore: TokenStore
        private set

    /** One client per saved server, so a chat's server is reached by id, not through the active one. */
    lateinit var serverConnections: ServerConnections
        private set

    lateinit var chatServerRouter: ChatServerRouter
        private set

    /** The server of the chat opened last, remembered so a new chat's dropdown can start on it. */
    @Volatile var lastChatServerId: String? = null

    fun noteChatOpened(sessionId: String) {
        if (com.console.mobile.core.chat
                .isNewChatId(sessionId)
        ) {
            return
        }
        chatServerRouter.serverIdFor(sessionId)?.let { lastChatServerId = it }
    }

    /** The project of the last chat launched, if that project still exists. */
    fun lastChatProject(): console.v1.ProjectInfo? {
        val id = preferencesStore.lastChatProjectId ?: return null
        return projectStateHolder.state.value.allProjects
            .firstOrNull { it.id == id }
    }

    /** Where a new chat's dropdown starts: Home's filter, else the last chat's server, else the first. */
    fun startingServerId(): String? =
        com.console.mobile.data.repo.startingServerFor(
            filterServer = projectStateHolder.state.value.envFilter,
            lastChatServer = lastChatServerId,
            saved =
                environmentsStateHolder.state.value.environments
                    .map { it.id },
        )

    /**
     * The server the pull requests list starts on: the one picked there last time, else the server
     * of the chat opened last, else the first saved. A choice that is no longer saved is skipped.
     */
    fun pullRequestsServerId(): String? =
        com.console.mobile.data.repo.startingServerFor(
            filterServer = preferencesStore.pullRequestsServerId,
            lastChatServer = lastChatServerId,
            saved =
                environmentsStateHolder.state.value.environments
                    .map { it.id },
        )

    /** Open a new chat on [serverId] (the starting server when null), in that server's first project. */
    fun startNewChat(
        serverId: String? = null,
        projectId: String? = null,
    ): String {
        // A new chat already has picks (kept from the last one, "No project"
        // included): they stand unless the caller names a project explicitly.
        // Re-resolving a project here would override them.
        if (projectId == null && serverId == null && newChatDraftStore.current != null) {
            return sessionRepository.startNewChat(startingServerId(), null, null)
        }
        val last = if (projectId == null) lastChatProject() else null
        val server =
            serverId
                ?: last?.let { id ->
                    projectStateHolder.state.value.projectsByServer.entries
                        .firstOrNull { (_, list) -> list.any { it.id == id.id } }
                        ?.key
                }
                ?: startingServerId()
        val projects = projectStateHolder.state.value.projectsOf(server)
        val proj =
            projectId?.let { id -> projects.firstOrNull { it.id == id } }
                ?: last?.let { id -> projects.firstOrNull { it.id == id.id } }
                ?: projects.firstOrNull()
        return sessionRepository.startNewChat(server, proj?.id, proj?.path)
    }

    /**
     * What a server's chats and pages read at once: providers, usage, auth and speech-to-text status.
     * Waits until requests can carry a token; without one they would all be refused and sent again.
     */
    fun loadServerSettings(serverId: String) {
        actionScope.launch {
            accountRepository.awaitServersReady()
            prefetchStartupReads(serverId)
            providerRepository.loadProviders(serverId)
            providerRepository.loadApprovalModes(serverId)
            usageRepository.loadAllUsage(serverId)
            promptsRepository.loadPrompts(serverId)
            authRepository.loadStatus(serverId)
            // Usage reads a key provider (OpenCode Go) as connected from
            // whether a key is stored, so warm it with the rest at startup;
            // otherwise it only becomes known after visiting Providers.
            backgroundScope.launch { authRepository.loadProviderCredentials(serverId) }
            backgroundScope.launch { authRepository.loadSttStatus(serverId) }
        }
    }

    // Started undispatched so the batch is registered before any loader's own
    // GET could go out; those GETs then take their reply from it.
    private fun prefetchStartupReads(serverId: String) {
        val key = "nobatch:$serverId"
        if (System.currentTimeMillis() - startupPrefs.getLong(key, 0L) in 0..NO_BATCH_RECHECK_MS) return
        val api = settingsServers.api(serverId) ?: return
        actionScope.launch(start = kotlinx.coroutines.CoroutineStart.UNDISPATCHED) {
            if (!api.prefetch(STARTUP_READS)) startupPrefs.edit().putLong(key, System.currentTimeMillis()).apply()
        }
    }

    private const val NO_BATCH_RECHECK_MS = 24 * 60 * 60 * 1000L

    private val STARTUP_READS =
        listOf(
            "/api/providers",
            "/api/config/approval-modes",
            "/api/usage",
            "/api/prompts",
            "/api/auth/status",
            "/api/providers/credentials",
            "/api/stt/status",
            "/api/version",
            "/api/sessions/moved",
            "/api/remote-servers",
            "/api/automations",
            "/api/webhooks",
        )

    /** Which server the Settings pages are showing (a picker's choice, nothing more). */
    lateinit var settingsSelection: com.console.mobile.data.store.SettingsSelectionHolder
        private set

    /** Resolves a server id to its api for the settings-like repositories. */
    lateinit var settingsServers: SettingsServers
        private set

    lateinit var appStateHolder: AppStateHolder
        private set

    lateinit var chatStateHolder: ChatStateHolder
        private set

    lateinit var sessionStateHolder: SessionStateHolder
        private set

    lateinit var newChatDraftStore: NewChatDraftStore
        private set

    lateinit var projectStateHolder: ProjectStateHolder
        private set

    lateinit var providerStateHolder: ProviderStateHolder
        private set

    lateinit var authStateHolder: AuthStateHolder
        private set

    lateinit var fsStateHolder: FsStateHolder
        private set

    lateinit var usageStateHolder: UsageStateHolder
        private set

    lateinit var mcpStateHolder: McpStateHolder
        private set

    lateinit var promptsStateHolder: PromptsStateHolder
        private set

    lateinit var integrationsStateHolder: IntegrationsStateHolder
        private set

    lateinit var terminalStateHolder: TerminalStateHolder
        private set

    lateinit var environmentsStateHolder: EnvironmentsStateHolder
        private set

    lateinit var chatRepository: ChatRepository
        private set

    lateinit var sessionRepository: SessionRepository
        private set

    val chatMoves by lazy {
        ChatMoveRepository(
            servers = settingsServers,
            router = chatServerRouter,
            sessions = sessionRepository,
            appState = appStateHolder,
            connectionFor = { id ->
                val known = accountRepository.servers.value
                known.ifEmpty { accountRepository.refreshServers() }.firstOrNull { it.id == id }?.let(accountSync::connectionId)
            },
            openChat = ::setPendingOpenFromNotification,
            scope = actionScope,
        )
    }

    lateinit var eventBusCursors: com.console.mobile.core.realtime.EventBusCursors
        private set

    lateinit var projectRepository: ProjectRepository
        private set

    lateinit var providerRepository: ProviderRepository
        private set

    lateinit var fsRepository: FsRepository
    lateinit var assistRepository: AssistRepository
        private set

    lateinit var usageRepository: UsageRepository
        private set

    lateinit var mcpRepository: McpRepository
        private set

    lateinit var promptsRepository: PromptsRepository
        private set

    lateinit var gitRepository: GitRepository
        private set

    lateinit var integrationsRepository: IntegrationsRepository
        private set

    lateinit var terminalRepository: TerminalRepository
        private set

    lateinit var notificationCoordinator: NotificationCoordinator
        private set

    lateinit var eventBusCoordinator: com.console.mobile.core.realtime.EventBusCoordinator
        private set

    /** The coordinator once initialization has reached it. */
    fun eventBus(): com.console.mobile.core.realtime.EventBusCoordinator? = if (::eventBusCoordinator.isInitialized) eventBusCoordinator else null

    lateinit var authRepository: AuthRepository
        private set

    lateinit var environmentsRepository: EnvironmentsRepository
        private set

    lateinit var deviceRepository: com.console.mobile.data.repo.DeviceRepository
        private set

    lateinit var portsRepository: PortsRepository
    lateinit var pullRequestRepository: PullRequestRepository
        private set

    lateinit var scriptsRepository: ScriptsRepository
        private set

    lateinit var dictationRepository: DictationRepository
        private set

    lateinit var automationsRepository: AutomationsRepository
        private set

    /**
     * Teardown that outlives any screen — dropping the port tunnels when the
     * server changes. Screens keep their own scopes for their own work.
     */
    private val backgroundScope = CoroutineScope(SupervisorJob() + Dispatchers.IO)

    /**
     * For actions started from a sheet that closes itself right away (pin,
     * rename, delete): a composable's own scope is cancelled the moment it
     * leaves composition, which would drop the result of the request.
     */
    val actionScope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)

    fun initialize(context: Context) {
        val app = context.applicationContext
        appContext = app
        com.console.mobile.core.net.NetworkMonitor
            .start(app)
        com.console.mobile.core.net.SyncLog
            .start(app)
        savedCopies =
            com.console.mobile.data.local
                .SavedCopies(app, { preferencesStore.showSavedCopies }) { preferencesStore.keepSavedLists }
        sessionImageCache =
            com.console.mobile.data.local
                .SessionImageCache(app)

        // One budget for every server's long-lived SSE streams (notifications,
        // automations, webhooks) plus the run POST itself. OkHttp's default
        // maxRequestsPerHost is 5 and counts by hostname only, so iroh tunnels
        // (all 127.0.0.1) and same-host servers share one bucket; past it an
        // async call queues forever with no timeout and sends hang silently.
        val httpDispatcher =
            Dispatcher().apply {
                maxRequests = 128
                maxRequestsPerHost = 64
            }

        httpCallClient =
            OkHttpClient
                .Builder()
                // REST, SSE, terminal WS and port tunnels share this pool; the
                // default 5 idle connections churn when a run fans out requests.
                .connectionPool(ConnectionPool(16, 5, TimeUnit.MINUTES))
                .dispatcher(httpDispatcher)
                .connectTimeout(15, TimeUnit.SECONDS)
                .readTimeout(30, TimeUnit.SECONDS)
                .writeTimeout(30, TimeUnit.SECONDS)
                // Small calls only: anything whose size depends on the content
                // goes through transferClient.
                .callTimeout(45, TimeUnit.SECONDS)
                // A fresh connection to a stale iroh loopback port fails on
                // first use; let OkHttp retry it instead of surfacing the
                // full connect timeout. Requests already sent are not retried.
                .retryOnConnectionFailure(true)
                .build()

        // Fails when bytes stop moving, never because a slow connection needs longer.
        val transferClient =
            httpCallClient
                .newBuilder()
                .callTimeout(0, TimeUnit.SECONDS)
                .build()

        httpClient =
            httpCallClient
                .newBuilder()
                .pingInterval(30, TimeUnit.SECONDS)
                .readTimeout(0, TimeUnit.SECONDS)
                .callTimeout(0, TimeUnit.SECONDS)
                .retryOnConnectionFailure(true)
                .build()

        preferencesStore = PreferencesStore(app)
        startupPrefs = app.getSharedPreferences("console_startup", Context.MODE_PRIVATE)
        tokenStore = TokenStore(app)
        accountStore =
            com.console.mobile.data.local
                .AccountStore(app)
        accountRepository =
            com.console.mobile.data.repo.AccountRepository(
                api =
                    com.console.mobile.data.account
                        .AccountApi(httpCallClient),
                store = accountStore,
                probeClient = httpCallClient,
                tokenStore = tokenStore,
                prefs = startupPrefs,
                onSignedOut = {
                    savedCopies.clear()
                    backgroundScope.launch { sessionImageCache.clear() }
                },
            )
        settingsSelection =
            com.console.mobile.data.store.SettingsSelectionHolder(
                initial = preferencesStore.settingsServerId,
                persist = { preferencesStore.settingsServerId = it },
            )

        appStateHolder = AppStateHolder()
        chatStateHolder = ChatStateHolder()
        sessionStateHolder = SessionStateHolder()
        projectStateHolder =
            ProjectStateHolder(
                initial =
                    ProjectState(
                        envFilter = preferencesStore.homeEnvFilter,
                        projectFilter = preferencesStore.homeProjectFilters,
                    ),
                persistEnvFilter = { preferencesStore.homeEnvFilter = it },
                persistProjectFilter = { preferencesStore.homeProjectFilters = it },
            )
        providerStateHolder = ProviderStateHolder()
        authStateHolder = AuthStateHolder()
        fsStateHolder = FsStateHolder()
        usageStateHolder = UsageStateHolder()
        mcpStateHolder = McpStateHolder()
        promptsStateHolder = PromptsStateHolder()
        integrationsStateHolder = IntegrationsStateHolder()
        terminalStateHolder = TerminalStateHolder()
        environmentsStateHolder = EnvironmentsStateHolder()

        // Run and shell-output SSE need an idle timeout like the bus: the
        // shared client reads forever, so a silently dead socket would park
        // the run's reader with no error and no reconnect. The server pings
        // every 15s, so the bus idle timeout safely spans quiet stretches.
        val streamClient =
            ChatStreamClient(
                httpClient
                    .newBuilder()
                    .readTimeout(SharedNative.busIdleTimeoutSeconds(), TimeUnit.SECONDS)
                    .build(),
            )

        serverConnections =
            ServerConnections(
                callClient = httpCallClient,
                transferClient = transferClient,
                tokenFor = { url -> accountRepository.requestTokenFor(url) },
            )
        chatServerRouter =
            ChatServerRouter(
                connections = serverConnections,
                environmentsState = environmentsStateHolder,
                projectState = projectStateHolder,
                draftServer = { id -> sessionStateHolder.getView(id).serverId },
            )
        projectRepository =
            ProjectRepository(
                router = chatServerRouter,
                connections = serverConnections,
                environmentsState = environmentsStateHolder,
                projectState = projectStateHolder,
                appState = appStateHolder,
                preferencesStore = preferencesStore,
            )
        settingsServers = SettingsServers(serverConnections, environmentsStateHolder)
        providerRepository =
            ProviderRepository(
                servers = settingsServers,
                providerState = providerStateHolder,
            )
        fsRepository =
            FsRepository(
                servers = settingsServers,
                router = chatServerRouter,
                fsState = fsStateHolder,
                httpClient = httpClient,
            )
        assistRepository = AssistRepository(servers = settingsServers, router = chatServerRouter)
        usageRepository =
            UsageRepository(
                servers = settingsServers,
                usageState = usageStateHolder,
            )
        mcpRepository =
            McpRepository(
                servers = settingsServers,
                mcpState = mcpStateHolder,
            )
        promptsRepository =
            PromptsRepository(
                servers = settingsServers,
                promptsState = promptsStateHolder,
            )
        integrationsRepository =
            IntegrationsRepository(
                servers = settingsServers,
                integrationsState = integrationsStateHolder,
            )
        gitRepository =
            GitRepository(
                servers = settingsServers,
                router = chatServerRouter,
                httpClient = httpClient,
            )
        terminalRepository =
            TerminalRepository(
                servers = settingsServers,
                httpClient = httpClient,
                terminalState = terminalStateHolder,
            )

        eventBusCursors =
            com.console.mobile.core.realtime
                .EventBusCursors()
        newChatDraftStore = NewChatDraftStore()
        chatRepository =
            ChatRepository(
                router = chatServerRouter,
                streamClient = streamClient,
                chats = chatStateHolder,
                sessions = sessionStateHolder,
                projectState = projectStateHolder,
                providerRepo = providerRepository,
                preferencesStore = preferencesStore,
                newChatPicks = newChatDraftStore,
                savedCopies = savedCopies,
            )
        sessionRepository =
            SessionRepository(
                router = chatServerRouter,
                projectState = projectStateHolder,
                sessions = sessionStateHolder,
                appState = appStateHolder,
                chats = chatStateHolder,
                chatRepo = chatRepository,
                preferencesStore = preferencesStore,
                newChatPicks = newChatDraftStore,
                settingsServers = settingsServers,
                environmentsState = environmentsStateHolder,
                connections = serverConnections,
                eventBusCursors = eventBusCursors,
                onSessionGone = {
                    chatRepository.discard(it)
                    savedCopies.forgetChat(it)
                },
                takeOverDeleted = { chatMoves.takeOverDeleted(it) },
                // The bare server list only makes tokens mintable. The wait is
                // bounded, so an unreachable control plane cannot hold the
                // session list hostage.
                awaitTokens = { accountRepository.awaitServersReady() },
                savedCopies = savedCopies,
            )
        authRepository =
            AuthRepository(
                servers = settingsServers,
                authState = authStateHolder,
                onCredentialsChanged = { serverId, provider -> providerRepository.onCredentialsChanged(serverId, provider) },
            )
        dictationRepository = DictationRepository(authRepository, chatRepository, chatStateHolder)
        deviceRepository =
            com.console.mobile.data.repo
                .DeviceRepository(servers = settingsServers)
        // Ports: the server's forwarded dev ports plus this device's loopback
        // tunnels into them, so the built-in browser can open a dev server that
        // only exists on the backend's own localhost.
        portsRepository = PortsRepository(servers = settingsServers)
        pullRequestRepository = PullRequestRepository(servers = settingsServers)
        // Run scripts: console.toml [scripts] for the chat's project, with live
        // run output over the run's SSE stream.
        scriptsRepository = ScriptsRepository(servers = settingsServers, httpClient = httpClient)
        automationsRepository = AutomationsRepository(servers = settingsServers)
        environmentsRepository =
            EnvironmentsRepository(
                preferencesStore = preferencesStore,
                environmentsState = environmentsStateHolder,
                appState = appStateHolder,
                chatState = chatStateHolder,
                sessionState = sessionStateHolder,
                newChatPicks = newChatDraftStore,
                projectState = projectStateHolder,
                providerState = providerStateHolder,
                authState = authStateHolder,
                fsState = fsStateHolder,
                usageState = usageStateHolder,
                mcpState = mcpStateHolder,
                integrationsState = integrationsStateHolder,
                terminalState = terminalStateHolder,
                onChatsGone = { ids -> ids.forEach { chatRepository.discard(it) } },
                onServerGone = { id ->
                    // Ports, terminals and script runs are bound to the server they
                    // were opened against, so they go with it. Other servers' stay.
                    portsRepository.stop(id)
                    terminalRepository.closeServer(id)
                    scriptsRepository.clear(id)
                    promptsStateHolder.remove(id)
                    savedCopies.forgetServer(id)
                    backgroundScope.launch { sessionImageCache.forgetServer(id) }
                },
                // Tunnels run through the old address; everything else still holds.
                onServerMoved = { id -> portsRepository.stop(id) },
                onServersChanged = { ids ->
                    serverConnections.sync(environmentsStateHolder.state.value.environments)
                    // Each saved server's catalog, usage, auth and speech-to-text
                    // status load under its own id, so a chat or page on any of
                    // them has its own server's data ready.
                    for (id in ids) {
                        sessionRepository.loadServer(id)
                        loadServerSettings(id)
                    }
                },
            )

        LocalNotificationPresenter.ensureChannelCreated(app)

        // Diffs, tool labels and file icons come from the shared Rust library.
        // Without it diffs render empty, so say so loudly rather than look like a bug.
        if (!SharedNative.available) {
            android.util.Log.e(
                "ConsoleApp",
                "console-shared unavailable (libconsole_shared_android.so missing or built for a different ABI): " +
                    "diffs, labels and file icons are disabled",
            )
        }

        if (preferencesStore.keepSavedLists) sessionRepository.showSavedLists()
        for (id in settingsServers.ids()) {
            // Side by side: the settings reads are one batched request, so they
            // no longer hold the chat list back.
            sessionRepository.loadServer(id)
            loadServerSettings(id)
        }

        // Signing in is what lets servers that were already saved answer.
        actionScope.launch {
            accountRepository.session.drop(1).collect { session ->
                if (session == null) return@collect
                for (id in settingsServers.ids()) {
                    sessionRepository.loadServer(id, changed = true)
                    loadServerSettings(id)
                }
            }
        }

        // A warm start learns the account's servers in the background. Requests
        // wait for this only when no earlier launch has left them on the phone.
        backgroundScope.launch {
            // Minimal startup fetch first, so the first session load and the
            // event stream can mint tokens. The full sync follows for the
            // Account page, environments and address fallback.
            accountRepository.primeStartupServers()
            // The full list only adds servers and follows renames; the startup
            // one already answered who the servers are.
            if (accountSync.needsFullSync()) runCatching { accountSync.sync() } else pushRegistration.register()
        }

        notificationCoordinator =
            NotificationCoordinator(
                context = app,
                chatRepository = chatRepository,
                sessionRepository = sessionRepository,
                appStateHolder = appStateHolder,
                router = chatServerRouter,
            )

        eventBusCoordinator =
            com.console.mobile.core.realtime
                .EventBusCoordinator(
                    connections = serverConnections,
                    environmentsState = environmentsStateHolder,
                    cursors = eventBusCursors,
                    sessionRepository = sessionRepository,
                    chatRepository = chatRepository,
                    automationsRepository = automationsRepository,
                    promptsRepository = promptsRepository,
                    portsRepository = portsRepository,
                    pullRequestRepository = pullRequestRepository,
                    notificationCoordinator = notificationCoordinator,
                    appStateHolder = appStateHolder,
                    router = chatServerRouter,
                    chatMoves = chatMoves,
                    // Paired servers know this phone by its device id, account
                    // servers by the sign-in.
                    deviceIdFor = { url -> tokenStore.authFor(url)?.deviceId?.takeIf { it.isNotEmpty() } ?: accountRepository.accountDeviceId() },
                    httpClient = httpClient,
                    onForegrounded = { accountRepository.refreshTokensInBackground() },
                ).apply {
                    // First connect waits for the account server list too, for
                    // the same reason the first session load does.
                    holdUntilReady(accountRepository.serversReadyDeferred())
                    start()
                }
    }
}
