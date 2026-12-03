package com.console.mobile

import android.content.Context
import com.console.mobile.core.forward.LocalForwardManager
import com.console.mobile.core.notification.LocalNotificationPresenter
import com.console.mobile.core.notification.NotificationCoordinator
import com.console.mobile.data.api.ConsoleApi
import com.console.mobile.data.api.ConsoleApiClient
import com.console.mobile.data.api.HttpTransport
import com.console.mobile.data.api.OkHttpConsoleApi
import com.console.mobile.data.api.ServerConnections
import com.console.mobile.data.repo.ChatServerRouter
import com.console.mobile.data.repo.SettingsServers
import com.console.mobile.data.local.PreferencesStore
import com.console.mobile.data.local.TokenStore
import com.console.mobile.data.repo.AuthRepository
import com.console.mobile.data.repo.AutomationsRepository
import com.console.mobile.data.repo.SetupRepository
import com.console.mobile.data.repo.ChatRepository
import com.console.mobile.data.repo.EnvironmentsRepository
import com.console.mobile.data.repo.AssistRepository
import com.console.mobile.data.repo.FsRepository
import com.console.mobile.data.repo.GitRepository
import com.console.mobile.data.repo.IntegrationsRepository
import com.console.mobile.data.repo.McpRepository
import com.console.mobile.data.repo.NotificationRepository
import com.console.mobile.data.repo.ProjectRepository
import com.console.mobile.data.repo.PortsRepository
import com.console.mobile.data.repo.ProviderRepository
import com.console.mobile.data.repo.ScriptsRepository
import com.console.mobile.data.repo.SessionRepository
import com.console.mobile.data.repo.TerminalRepository
import com.console.mobile.data.repo.UsageRepository
import com.console.mobile.data.store.AppStateHolder
import com.console.mobile.data.store.AuthStateHolder
import com.console.mobile.data.store.SetupStateHolder
import com.console.mobile.data.store.ChatStateHolder
import com.console.mobile.data.store.EnvironmentsStateHolder
import com.console.mobile.data.store.FsStateHolder
import com.console.mobile.data.store.IntegrationsStateHolder
import com.console.mobile.data.store.McpStateHolder
import com.console.mobile.data.store.MobileTab
import com.console.mobile.data.store.ProjectStateHolder
import com.console.mobile.data.store.ProviderStateHolder
import com.console.mobile.data.store.SessionStateHolder
import com.console.mobile.data.store.TerminalStateHolder
import com.console.mobile.data.store.UsageStateHolder
import com.console.mobile.data.stream.ChatStreamClient
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.getAndUpdate
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import okhttp3.ConnectionPool
import okhttp3.OkHttpClient

object AppContainer {
    // Session a tapped notification wants opened. Observable (not a one-shot
    // read at startup) so a tap while the app is already running — delivered
    // via onNewIntent — is picked up by the nav graph, not just cold starts.
    private val _pendingOpenFromNotification = MutableStateFlow<String?>(null)
    val pendingOpenFromNotification: StateFlow<String?> = _pendingOpenFromNotification.asStateFlow()

    fun setPendingOpenFromNotification(id: String?) {
        val v = id?.trim()?.takeIf { it.isNotEmpty() } ?: return
        _pendingOpenFromNotification.value = v
    }

    fun consumePendingOpenFromNotification(): String? =
        _pendingOpenFromNotification.getAndUpdate { null }

    lateinit var appContext: Context
        private set

    lateinit var httpCallClient: OkHttpClient
        private set

    lateinit var httpClient: OkHttpClient
        private set

    lateinit var preferencesStore: PreferencesStore
        private set

    lateinit var tokenStore: TokenStore
        private set

    /** One client per saved server, so a chat's server is reached by id, not through the active one. */
    lateinit var serverConnections: ServerConnections
        private set

    lateinit var chatServerRouter: ChatServerRouter
        private set

    /** The server of the chat opened last, remembered so a new chat's dropdown can start on it. */
    @Volatile private var lastChatServerId: String? = null

    fun noteChatOpened(sessionId: String) {
        if (com.console.mobile.core.chat.isNewChatId(sessionId)) return
        chatServerRouter.serverIdFor(sessionId)?.let { lastChatServerId = it }
    }

    /** Where a new chat's dropdown starts: Home's filter, else the last chat's server, else the first. */
    fun startingServerId(): String? = com.console.mobile.data.repo.startingServerFor(
        filterServer = projectStateHolder.state.value.envFilter,
        lastChatServer = lastChatServerId,
        saved = environmentsStateHolder.state.value.environments.map { it.id },
    )

    /** Open a new chat on [serverId] (the starting server when null), in that server's first project. */
    fun startNewChat(serverId: String? = null, projectId: String? = null): String {
        val server = serverId ?: startingServerId()
        val projects = projectStateHolder.state.value.projectsOf(server)
        val proj = projectId?.let { id -> projects.firstOrNull { it.id == id } } ?: projects.firstOrNull()
        return sessionRepository.startNewChat(server, proj?.id, proj?.path)
    }

    /** What a server's chats and pages read at once: providers, usage, auth and speech-to-text status. */
    fun loadServerSettings(serverId: String) {
        providerRepository.loadProviders(serverId)
        providerRepository.loadApprovalModes(serverId)
        usageRepository.loadAllUsage(serverId)
        authRepository.loadStatus(serverId)
        backgroundScope.launch { authRepository.loadSttStatus(serverId) }
    }

    /** Which server the Settings pages are showing (a picker's choice, nothing more). */
    lateinit var settingsSelection: com.console.mobile.data.store.SettingsSelectionHolder
        private set

    /** Resolves a server id to its api for the settings-like repositories. */
    lateinit var settingsServers: SettingsServers
        private set

    lateinit var consoleApiClient: ConsoleApiClient
        private set

    lateinit var consoleApi: ConsoleApi
        private set

    lateinit var appStateHolder: AppStateHolder
        private set

    lateinit var chatStateHolder: ChatStateHolder
        private set

    lateinit var sessionStateHolder: SessionStateHolder
        private set

    lateinit var projectStateHolder: ProjectStateHolder
        private set

    lateinit var providerStateHolder: ProviderStateHolder
        private set

    lateinit var authStateHolder: AuthStateHolder
        private set

    lateinit var setupStateHolder: SetupStateHolder
        private set

    lateinit var fsStateHolder: FsStateHolder
        private set

    lateinit var usageStateHolder: UsageStateHolder
        private set

    lateinit var mcpStateHolder: McpStateHolder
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

    lateinit var gitRepository: GitRepository
        private set

    lateinit var integrationsRepository: IntegrationsRepository
        private set

    lateinit var terminalRepository: TerminalRepository
        private set

    lateinit var notificationRepository: NotificationRepository
        private set

    lateinit var notificationCoordinator: NotificationCoordinator
        private set

    lateinit var setupRepository: SetupRepository
        private set

    lateinit var authRepository: AuthRepository
        private set

    lateinit var environmentsRepository: EnvironmentsRepository
        private set

    lateinit var deviceRepository: com.console.mobile.data.repo.DeviceRepository
        private set

    lateinit var localForwardManager: LocalForwardManager
        private set

    lateinit var portsRepository: PortsRepository
        private set

    lateinit var scriptsRepository: ScriptsRepository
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

        httpCallClient = OkHttpClient.Builder()
            // REST, SSE, terminal WS and port tunnels share this pool; the
            // default 5 idle connections churn when a run fans out requests.
            .connectionPool(ConnectionPool(16, 5, TimeUnit.MINUTES))
            .connectTimeout(10, TimeUnit.SECONDS)
            .readTimeout(20, TimeUnit.SECONDS)
            .writeTimeout(20, TimeUnit.SECONDS)
            .callTimeout(30, TimeUnit.SECONDS)
            .retryOnConnectionFailure(false)
            .build()

        httpClient = httpCallClient.newBuilder()
            .pingInterval(30, TimeUnit.SECONDS)
            .readTimeout(0, TimeUnit.SECONDS)
            .callTimeout(0, TimeUnit.SECONDS)
            .retryOnConnectionFailure(true)
            .build()

        preferencesStore = PreferencesStore(app)
        tokenStore = TokenStore(app)
        settingsSelection = com.console.mobile.data.store.SettingsSelectionHolder(
            initial = preferencesStore.settingsServerId,
            persist = { preferencesStore.settingsServerId = it },
        )

        consoleApiClient = ConsoleApiClient(
            httpCallClient = httpCallClient,
            httpClient = httpClient,
            preferencesStore = preferencesStore,
            tokenStore = tokenStore,
        )

        val transport = HttpTransport(
            callClient = httpCallClient,
            baseUrl = { consoleApiClient.baseUrl },
            authToken = { consoleApiClient.authToken },
        )
        consoleApi = OkHttpConsoleApi(transport)

        appStateHolder = AppStateHolder()
        chatStateHolder = ChatStateHolder()
        sessionStateHolder = SessionStateHolder()
        projectStateHolder = ProjectStateHolder()
        providerStateHolder = ProviderStateHolder()
        authStateHolder = AuthStateHolder()
        setupStateHolder = SetupStateHolder()
        fsStateHolder = FsStateHolder()
        usageStateHolder = UsageStateHolder()
        mcpStateHolder = McpStateHolder()
        integrationsStateHolder = IntegrationsStateHolder()
        terminalStateHolder = TerminalStateHolder()
        environmentsStateHolder = EnvironmentsStateHolder()

        val streamClient = ChatStreamClient(httpClient)

        serverConnections = ServerConnections(
            callClient = httpCallClient,
            tokenFor = { url -> tokenStore.tokenFor(url) },
        )
        chatServerRouter = ChatServerRouter(
            connections = serverConnections,
            environmentsState = environmentsStateHolder,
            projectState = projectStateHolder,
            fallbackApi = consoleApi,
            fallbackClient = consoleApiClient,
            draftServer = { id -> sessionStateHolder.getView(id).serverId },
        )
        projectRepository = ProjectRepository(
            router = chatServerRouter,
            connections = serverConnections,
            environmentsState = environmentsStateHolder,
            projectState = projectStateHolder,
            appState = appStateHolder,
        )
        settingsServers = SettingsServers(serverConnections, environmentsStateHolder)
        providerRepository = ProviderRepository(
            servers = settingsServers,
            providerState = providerStateHolder,
        )
        fsRepository = FsRepository(
            servers = settingsServers,
            router = chatServerRouter,
            fsState = fsStateHolder,
        )
        assistRepository = AssistRepository(servers = settingsServers, router = chatServerRouter)
        usageRepository = UsageRepository(
            servers = settingsServers,
            usageState = usageStateHolder,
        )
        mcpRepository = McpRepository(
            servers = settingsServers,
            mcpState = mcpStateHolder,
        )
        integrationsRepository = IntegrationsRepository(
            servers = settingsServers,
            integrationsState = integrationsStateHolder,
        )
        gitRepository = GitRepository(
            api = consoleApi,
            apiClient = consoleApiClient,
            router = chatServerRouter,
            httpClient = httpClient,
        )
        terminalRepository = TerminalRepository(
            apiClient = consoleApiClient,
            httpClient = httpClient,
            terminalState = terminalStateHolder,
        )
        notificationRepository = NotificationRepository(
            httpClient = httpClient,
        )

        chatRepository = ChatRepository(
            api = consoleApi,
            apiClient = consoleApiClient,
            router = chatServerRouter,
            streamClient = streamClient,
            chats = chatStateHolder,
            sessions = sessionStateHolder,
            projectState = projectStateHolder,
            providerRepo = providerRepository,
        )
        sessionRepository = SessionRepository(
            api = consoleApi,
            router = chatServerRouter,
            projectState = projectStateHolder,
            sessions = sessionStateHolder,
            appState = appStateHolder,
            chats = chatStateHolder,
            chatRepo = chatRepository,
            environmentsState = environmentsStateHolder,
            connections = serverConnections,
            onSessionGone = { chatRepository.discard(it) },
        )
        authRepository = AuthRepository(
            pairingApi = consoleApi,
            servers = settingsServers,
            authState = authStateHolder,
            tokenStore = tokenStore,
        )
        setupRepository = SetupRepository(
            servers = settingsServers,
            preferencesStore = preferencesStore,
            environmentsState = environmentsStateHolder,
            setupState = setupStateHolder,
        )
        // Seed now rather than waiting for NavGraph's LaunchedEffect: the nav
        // graph picks its start destination from this, so an unseeded holder
        // would compose Home first and flash before switching to setup.
        setupRepository.maybeShow(environmentsStateHolder.state.value.activeId)
        deviceRepository = com.console.mobile.data.repo.DeviceRepository(
            api = consoleApi,
            apiClient = consoleApiClient,
        )
        // Ports: the server's forwarded dev ports plus this device's loopback
        // tunnels into them, so the built-in browser can open a dev server that
        // only exists on the backend's own localhost.
        localForwardManager = LocalForwardManager(
            client = httpClient,
            baseUrl = { consoleApiClient.baseUrl },
            authToken = { consoleApiClient.authToken },
        )
        portsRepository = PortsRepository(
            api = consoleApi,
            forwards = localForwardManager,
        )
        // Run scripts: console.toml [scripts] for the chat's project, with live
        // run output over the run's SSE stream.
        scriptsRepository = ScriptsRepository(
            api = consoleApi,
            apiClient = consoleApiClient,
            httpClient = httpClient,
        )
        automationsRepository = AutomationsRepository(
            api = consoleApi,
            apiClient = consoleApiClient,
            httpClient = httpClient,
        )
        environmentsRepository = EnvironmentsRepository(
            preferencesStore = preferencesStore,
            environmentsState = environmentsStateHolder,
            appState = appStateHolder,
            chatState = chatStateHolder,
            sessionState = sessionStateHolder,
            projectState = projectStateHolder,
            providerState = providerStateHolder,
            authState = authStateHolder,
            fsState = fsStateHolder,
            usageState = usageStateHolder,
            mcpState = mcpStateHolder,
            integrationsState = integrationsStateHolder,
            terminalState = terminalStateHolder,
            onChatsGone = { ids -> ids.forEach { chatRepository.discard(it) } },
            onBackendUrlChanged = {
                // Tunnels are bound to the server they were opened against, so
                // they do not survive a switch; the next refresh rebuilds them
                // for whichever server is active now.
                backgroundScope.launch { portsRepository.stop() }
                scriptsRepository.clear()
                automationsRepository.restart()
                sessionRepository.loadAllServers()
                // Each saved server's catalog, usage, auth and speech-to-text
                // status load under its own id, so a chat or page on any of
                // them has its own server's data ready.
                for (id in settingsServers.ids()) loadServerSettings(id)
            },
        )

        LocalNotificationPresenter.ensureChannelCreated(app)

        // Pairing, diffs, tool labels and file icons come from the shared Rust
        // library. Without it pairing is refused (never parsed leniently) and
        // diffs render empty, so say so loudly rather than look like a bug.
        if (!SharedNative.available) {
            android.util.Log.e(
                "ConsoleApp",
                "console-shared unavailable (libconsole_shared_android.so missing or built for a different ABI): " +
                    "pairing, diffs, labels and file icons are disabled",
            )
        }

        automationsRepository.start()
        for (id in settingsServers.ids()) loadServerSettings(id)

        notificationCoordinator = NotificationCoordinator(
            context = app,
            notificationRepository = notificationRepository,
            chatRepository = chatRepository,
            sessionRepository = sessionRepository,
            appStateHolder = appStateHolder,
            environmentsState = environmentsStateHolder,
            connections = serverConnections,
            router = chatServerRouter,
        ).apply { start() }
    }
}
