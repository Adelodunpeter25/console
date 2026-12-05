use crate::services::*;
use crate::utils::HttpTransport;

#[derive(Clone)]
pub struct ConsoleClient {
    transport: HttpTransport,
    pub sessions: SessionService,
    pub runs: RunService,
    pub chrome: ChromeService,
    pub providers: ProviderService,
    pub assist: AssistService,
    pub devices: DeviceService,
    pub fs: FsService,
    pub projects: ProjectService,
    pub git: GitService,
    pub integrations: IntegrationService,
    pub auth: AuthService,
    pub server_auth: ServerAuthService,
    pub drafts: DraftService,
    pub events: EventBusService,
    pub file_comments: FileCommentService,
    pub model_favorites: ModelFavoriteService,
    pub notifications: NotificationService,
    pub usage: UsageService,
    pub settings: SettingsService,
    pub stt: SttService,
    pub ports: PortService,
    pub local_forwards: LocalForwardManager,
    pub scripts: ProjectScriptsService,
    pub mcp: McpService,
    pub automations: AutomationService,
    pub webhooks: WebhookService,
}

impl ConsoleClient {
    pub fn new(base_url: Option<String>) -> Self {
        Self::new_with_auth(base_url, None)
    }

    /// Build a client that already carries a stored device token, so every
    /// service is authenticated from the first request. Callers that pair at
    /// runtime use [`Self::set_auth_token`].
    pub fn new_with_auth(base_url: Option<String>, auth_token: Option<String>) -> Self {
        Self::from_transport(HttpTransport::new_with_auth(base_url, auth_token))
    }

    /// A client that sends through a shared HTTP client (one connection pool
    /// for many servers).
    pub fn with_http(
        base_url: Option<String>,
        auth_token: Option<String>,
        http: reqwest::Client,
    ) -> Self {
        Self::from_transport(HttpTransport::with_http(base_url, auth_token, http))
    }

    fn from_transport(transport: HttpTransport) -> Self {
        Self {
            sessions: SessionService::new(transport.clone()),
            runs: RunService::new(transport.clone()),
            chrome: ChromeService::new(transport.clone()),
            providers: ProviderService::new(transport.clone()),
            assist: AssistService::new(transport.clone()),
            devices: DeviceService::new(transport.clone()),
            fs: FsService::new(transport.clone()),
            projects: ProjectService::new(transport.clone()),
            git: GitService::new(transport.clone()),
            integrations: IntegrationService::new(transport.clone()),
            auth: AuthService::new(transport.clone()),
            server_auth: ServerAuthService::new(transport.clone()),
            drafts: DraftService::new(transport.clone()),
            events: EventBusService::new(transport.clone()),
            file_comments: FileCommentService::new(transport.clone()),
            model_favorites: ModelFavoriteService::new(transport.clone()),
            notifications: NotificationService::new(transport.clone()),
            usage: UsageService::new(transport.clone()),
            settings: SettingsService::new(transport.clone()),
            stt: SttService::new(transport.clone()),
            ports: PortService::new(transport.clone()),
            local_forwards: LocalForwardManager::new(transport.clone()),
            scripts: ProjectScriptsService::new(transport.clone()),
            mcp: McpService::new(transport.clone()),
            automations: AutomationService::new(transport.clone()),
            webhooks: WebhookService::new(transport.clone()),
            transport,
        }
    }

    pub fn terminal_service(&self) -> TerminalService {
        TerminalService::new(self.transport.clone())
    }

    /// The shared HTTP transport, for services that need it without owning
    /// the client.
    pub fn transport(&self) -> &HttpTransport {
        &self.transport
    }

    pub async fn set_base_url(&self, url: impl Into<String>) {
        self.transport.set_base_url(url).await;
    }

    pub async fn base_url(&self) -> String {
        self.transport.base_url().await
    }

    pub async fn set_auth_token(&self, token: Option<String>) {
        self.transport.set_auth_token(token).await;
    }
}
