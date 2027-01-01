//! The Console account service: sign-in, the server list, enrollment approvals
//! and the short-lived tokens servers accept.
//!
//! The app talks to the control plane directly, so a fresh install can sign in
//! before it knows any server.

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const DEFAULT_URL: &str = "https://control-plane.adelodunpeter.workers.dev";

/// The control plane address. CONSOLE_CONTROL_PLANE points the app at another
/// deployment, such as the preview Worker.
pub fn control_plane_url() -> String {
    std::env::var("CONSOLE_CONTROL_PLANE")
        .ok()
        .map(|url| url.trim().trim_end_matches('/').to_string())
        .filter(|url| !url.is_empty())
        .unwrap_or_else(|| DEFAULT_URL.to_string())
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct AccountProfile {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub email: String,
    #[serde(default)]
    pub display_name: String,
}

/// The stored sign-in.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct AccountSession {
    pub token: String,
    #[serde(default)]
    pub device_id: String,
    pub expires_at: i64,
    pub profile: AccountProfile,
}

impl AccountSession {
    /// The id the servers know this sign-in by; it rides in every token.
    pub fn device_id(&self) -> String {
        let session = self.token.split('.').nth(1).unwrap_or_default();
        format!("acct:{session}")
    }
}

/// A server on the account, with the addresses a client can reach it at.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct AccountServer {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub platform: String,
    #[serde(default)]
    pub version: String,
    /// What to connect to: iroh when the server has a node id, else its relay.
    #[serde(default)]
    pub base_url: String,
    #[serde(default)]
    pub iroh_url: String,
    #[serde(default)]
    pub relay_url: String,
    #[serde(default)]
    pub last_heartbeat_at: Option<i64>,
}

impl AccountServer {
    /// Addresses to try in order: iroh first, the relay as the fallback.
    pub fn addresses(&self) -> Vec<String> {
        [&self.iroh_url, &self.relay_url]
            .into_iter()
            .filter(|address| !address.is_empty())
            .cloned()
            .collect()
    }
}

/// Startup view of a server: only what token minting needs to match an address.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct ServerAddress {
    pub id: String,
    #[serde(default)]
    pub base_url: String,
    #[serde(default)]
    pub iroh_url: String,
    #[serde(default)]
    pub relay_url: String,
    /// Present only from a control plane that mints with `?tokens=1`.
    #[serde(default)]
    pub token: Option<String>,
    #[serde(default)]
    pub token_expires_at: Option<i64>,
}

impl ServerAddress {
    pub fn addresses(&self) -> Vec<String> {
        [&self.iroh_url, &self.relay_url]
            .into_iter()
            .filter(|address| !address.is_empty())
            .cloned()
            .collect()
    }
}

/// One signed-in device on the account.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct AccountDevice {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub platform: String,
    #[serde(default)]
    pub user_agent: String,
    #[serde(default)]
    pub created_at: i64,
    #[serde(default)]
    pub last_used_at: i64,
    #[serde(default)]
    pub expires_at: i64,
    #[serde(default)]
    pub current: bool,
}

/// One personal skill on the account.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct AccountSkill {
    pub key: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub content: String,
    #[serde(default)]
    pub version: i64,
    #[serde(default)]
    pub updated_at: i64,
    #[serde(default)]
    pub updated_by: String,
    /// How many of the account's servers have this version.
    #[serde(default)]
    pub servers_synced: usize,
}

/// What a server found on its own disk when it first joined the account.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct SkillImport {
    #[serde(default)]
    pub added: Vec<String>,
    #[serde(default)]
    pub conflicts: Vec<SkillConflict>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct SkillConflict {
    pub name: String,
    #[serde(default)]
    pub from: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct AccountSkills {
    #[serde(default)]
    pub skills: Vec<AccountSkill>,
    #[serde(default)]
    pub servers_total: usize,
    #[serde(default, rename = "import")]
    pub import: Option<SkillImport>,
}

/// One global prompt on the account.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct AccountPrompt {
    pub key: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub content: String,
    #[serde(default)]
    pub updated_at: i64,
    #[serde(default)]
    pub updated_by: String,
    /// How many of the account's servers have this version.
    #[serde(default)]
    pub servers_synced: usize,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct AccountPrompts {
    #[serde(default)]
    pub prompts: Vec<AccountPrompt>,
    #[serde(default)]
    pub servers_total: usize,
}

/// Everything the Account page shows. A list is None when the fallback could not load it.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct AccountOverview {
    #[serde(default)]
    pub servers: Vec<AccountServer>,
    pub devices: Option<Vec<AccountDevice>>,
    pub enrollments: Option<Vec<PendingEnrollment>>,
    pub skills: Option<AccountSkills>,
    pub prompts: Option<AccountPrompts>,
}

/// A machine waiting for this account to approve it.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct PendingEnrollment {
    pub id: String,
    #[serde(default)]
    pub machine_name: String,
    #[serde(default)]
    pub platform: String,
    #[serde(default)]
    pub ip: String,
    #[serde(default)]
    pub check_code: String,
    #[serde(default)]
    pub expires_at: i64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct EnrollCode {
    pub code: String,
    pub expires_at: i64,
}

/// A control plane error with its stable code, e.g. `invalid_credentials`.
#[derive(Debug)]
pub struct AccountError {
    pub status: u16,
    pub code: String,
    pub message: String,
}

impl std::fmt::Display for AccountError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for AccountError {}

/// True when the control plane rejected the saved sign-in.
pub fn is_unauthorized(error: &anyhow::Error) -> bool {
    error
        .downcast_ref::<AccountError>()
        .is_some_and(|e| e.status == 401 && e.code == "unauthorized")
}

/// A message safe to show: the control plane's own wording, or a plain
/// network sentence.
pub fn user_message(error: &anyhow::Error) -> String {
    if let Some(account) = error.downcast_ref::<AccountError>() {
        return account.message.clone();
    }
    "Could not reach Console. Check your connection and try again.".to_string()
}

#[derive(Clone)]
pub struct AccountApi {
    http: reqwest::Client,
    base: String,
}

impl Default for AccountApi {
    fn default() -> Self {
        Self::new(control_plane_url())
    }
}

impl AccountApi {
    pub fn new(base: String) -> Self {
        // One client for the process, so calls reuse the open connection
        // instead of each paying for a new TLS handshake.
        static HTTP: std::sync::OnceLock<reqwest::Client> = std::sync::OnceLock::new();
        let http = HTTP
            .get_or_init(|| {
                reqwest::Client::builder()
                    .timeout(Duration::from_secs(20))
                    .http2_keep_alive_interval(Duration::from_secs(20))
                    .http2_keep_alive_timeout(Duration::from_secs(20))
                    .build()
                    .unwrap_or_default()
            })
            .clone();
        Self { http, base }
    }

    async fn call<T: DeserializeOwned>(
        &self,
        method: reqwest::Method,
        path: &str,
        token: Option<&str>,
        body: Option<Value>,
    ) -> Result<T> {
        let mut request = self
            .http
            .request(method, format!("{}{path}", self.base))
            .header("User-Agent", "console-desktop");
        if let Some(token) = token {
            request = request.bearer_auth(token);
        }
        if let Some(body) = body {
            request = request.json(&body);
        }
        let response = request.send().await.context("Could not reach Console")?;
        let status = response.status();
        let text = response.text().await.unwrap_or_default();
        if !status.is_success() {
            let parsed: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
            let code = parsed["error"]["code"].as_str().unwrap_or_default();
            let message = parsed["error"]["message"]
                .as_str()
                .filter(|m| !m.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| format!("Request failed ({})", status.as_u16()));
            return Err(AccountError {
                status: status.as_u16(),
                code: code.to_string(),
                message,
            }
            .into());
        }
        serde_json::from_str(&text).context("Unexpected reply from Console")
    }

    pub async fn sign_up(&self, email: &str, password: &str, display_name: &str) -> Result<()> {
        let _: Value = self
            .call(
                reqwest::Method::POST,
                "/v1/auth/signup",
                None,
                Some(json!({ "email": email, "password": password, "display_name": display_name })),
            )
            .await?;
        Ok(())
    }

    pub async fn sign_in(
        &self,
        email: &str,
        password: &str,
        device_name: &str,
        platform: &str,
        device_id: &str,
    ) -> Result<AccountSession> {
        #[derive(Deserialize)]
        struct Reply {
            token: String,
            #[serde(default)]
            device_id: String,
            expires_at: i64,
            account: AccountProfile,
        }
        let mut body = json!({ "email": email, "password": password });
        if !device_name.trim().is_empty() {
            body["device_name"] = json!(device_name);
        }
        if !platform.trim().is_empty() {
            body["platform"] = json!(platform);
        }
        if !device_id.is_empty() {
            body["device_id"] = json!(device_id);
        }
        let reply: Reply = self
            .call(reqwest::Method::POST, "/v1/auth/login", None, Some(body))
            .await?;
        Ok(AccountSession {
            token: reply.token,
            device_id: reply.device_id,
            expires_at: reply.expires_at,
            profile: reply.account,
        })
    }

    pub async fn sign_out(&self, token: &str) -> Result<()> {
        let _: Value = self
            .call(
                reqwest::Method::POST,
                "/v1/auth/logout",
                Some(token),
                Some(json!({})),
            )
            .await?;
        Ok(())
    }

    pub async fn devices(&self, token: &str) -> Result<Vec<AccountDevice>> {
        #[derive(Deserialize)]
        struct Reply {
            #[serde(default)]
            devices: Vec<AccountDevice>,
        }
        let reply: Reply = self
            .call(reqwest::Method::GET, "/v1/app/devices", Some(token), None)
            .await?;
        Ok(reply.devices)
    }

    pub async fn revoke_device(&self, token: &str, device_id: &str) -> Result<()> {
        let _: Value = self
            .call(
                reqwest::Method::POST,
                &format!("/v1/app/devices/{device_id}/revoke"),
                Some(token),
                Some(json!({})),
            )
            .await?;
        Ok(())
    }

    pub async fn rename_device(&self, token: &str, device_id: &str, name: &str) -> Result<()> {
        let _: Value = self
            .call(
                reqwest::Method::POST,
                &format!("/v1/app/devices/{device_id}/rename"),
                Some(token),
                Some(json!({ "name": name })),
            )
            .await?;
        Ok(())
    }

    pub async fn skills(&self, token: &str) -> Result<AccountSkills> {
        self.call(reqwest::Method::GET, "/v1/app/skills", Some(token), None)
            .await
    }

    pub async fn prompts(&self, token: &str) -> Result<AccountPrompts> {
        self.call(reqwest::Method::GET, "/v1/app/prompts", Some(token), None)
            .await
    }

    pub async fn delete_skill(&self, token: &str, key: &str) -> Result<()> {
        let _: Value = self
            .call(
                reqwest::Method::POST,
                &format!("/v1/app/skills/{key}/delete"),
                Some(token),
                Some(json!({})),
            )
            .await?;
        Ok(())
    }

    pub async fn dismiss_skill_import(&self, token: &str) -> Result<()> {
        let _: Value = self
            .call(
                reqwest::Method::POST,
                "/v1/app/skills/import/dismiss",
                Some(token),
                Some(json!({})),
            )
            .await?;
        Ok(())
    }

    pub async fn revoke_other_devices(&self, token: &str) -> Result<()> {
        let _: Value = self
            .call(
                reqwest::Method::POST,
                "/v1/app/devices/revoke-others",
                Some(token),
                Some(json!({})),
            )
            .await?;
        Ok(())
    }

    /// The Account page in one request. A control plane without the combined
    /// route answers 404; then the separate lists are fetched side by side.
    pub async fn overview(&self, token: &str) -> Result<AccountOverview> {
        match self
            .call(reqwest::Method::GET, "/v1/app/overview", Some(token), None)
            .await
        {
            Err(e) if e.downcast_ref::<AccountError>().is_some_and(|e| e.status == 404) => {
                let (servers, devices, enrollments, skills, prompts) = tokio::join!(
                    self.servers(token),
                    self.devices(token),
                    self.pending(token),
                    self.skills(token),
                    self.prompts(token)
                );
                Ok(AccountOverview {
                    servers: servers?,
                    devices: devices.ok(),
                    enrollments: enrollments.ok(),
                    skills: skills.ok(),
                    prompts: prompts.ok(),
                })
            }
            other => other,
        }
    }

    pub async fn servers(&self, token: &str) -> Result<Vec<AccountServer>> {
        #[derive(Deserialize)]
        struct Reply {
            #[serde(default)]
            servers: Vec<AccountServer>,
        }
        let reply: Reply = self
            .call(reqwest::Method::GET, "/v1/app/servers", Some(token), None)
            .await?;
        Ok(reply.servers)
    }

    /// Startup only: id and addresses, plus each server's token when the
    /// control plane supports it; an older one ignores the query and the
    /// tokens are minted per server instead.
    pub async fn server_addresses(&self, token: &str) -> Result<Vec<ServerAddress>> {
        #[derive(Deserialize)]
        struct Reply {
            #[serde(default)]
            servers: Vec<ServerAddress>,
        }
        let reply: Reply = self
            .call(
                reqwest::Method::GET,
                "/v1/app/server-addresses?tokens=1",
                Some(token),
                None,
            )
            .await?;
        Ok(reply.servers)
    }

    pub async fn pending(&self, token: &str) -> Result<Vec<PendingEnrollment>> {
        #[derive(Deserialize)]
        struct Reply {
            #[serde(default)]
            enrollments: Vec<PendingEnrollment>,
        }
        let reply: Reply = self
            .call(
                reqwest::Method::GET,
                "/v1/app/enrollments",
                Some(token),
                None,
            )
            .await?;
        Ok(reply.enrollments)
    }

    pub async fn resolve_enrollment(&self, token: &str, id: &str, approve: bool) -> Result<()> {
        let action = if approve { "approve" } else { "reject" };
        let _: Value = self
            .call(
                reqwest::Method::POST,
                &format!("/v1/app/enrollments/{id}/{action}"),
                Some(token),
                Some(json!({})),
            )
            .await?;
        Ok(())
    }

    pub async fn create_enroll_code(&self, token: &str) -> Result<EnrollCode> {
        self.call(
            reqwest::Method::POST,
            "/v1/app/enroll-codes",
            Some(token),
            Some(json!({})),
        )
        .await
    }

    pub async fn rename_server(&self, token: &str, server_id: &str, name: &str) -> Result<()> {
        let _: Value = self
            .call(
                reqwest::Method::POST,
                &format!("/v1/app/servers/{server_id}/rename"),
                Some(token),
                Some(json!({ "name": name })),
            )
            .await?;
        Ok(())
    }

    pub async fn revoke_server(&self, token: &str, server_id: &str) -> Result<()> {
        let _: Value = self
            .call(
                reqwest::Method::POST,
                &format!("/v1/app/servers/{server_id}/revoke"),
                Some(token),
                Some(json!({})),
            )
            .await?;
        Ok(())
    }

    /// A 15 minute token one server accepts as this account, and when it ends.
    pub async fn server_token(&self, token: &str, server_id: &str) -> Result<(String, i64)> {
        #[derive(Deserialize)]
        struct Reply {
            token: String,
            expires_at: i64,
        }
        let reply: Reply = self
            .call(
                reqwest::Method::POST,
                "/v1/app/token",
                Some(token),
                Some(json!({ "server_id": server_id })),
            )
            .await?;
        Ok((reply.token, reply.expires_at))
    }
}

/// How long iroh gets to answer a check. A cold start has to find the server
/// through the relay first, which takes well over a few seconds.
pub const IROH_PROBE: Duration = Duration::from_secs(15);
const WEB_PROBE: Duration = Duration::from_secs(5);

/// True when something answers at `address` within `limit`. The control plane
/// only knows the last check-in, so the app asks the server itself.
pub async fn is_online(address: &str, limit: Duration) -> bool {
    let probe = async {
        let trimmed = address.trim_end_matches('/');
        let tunnel;
        let base = if let Some(node_id) = console_shared::pairing::iroh_node_id(trimmed) {
            tunnel = crate::utils::http_transport::get_or_create_tunnel(node_id)
                .await
                .ok()?;
            tunnel.base_url()
        } else {
            trimmed.to_string()
        };
        let response = crate::utils::http_transport::shared_http_client()
            .get(format!("{base}/health"))
            .send()
            .await
            .ok()?;
        Some(response.status().is_success())
    };
    tokio::time::timeout(limit, probe)
        .await
        .ok()
        .flatten()
        .unwrap_or(false)
}

/// Which route an address is, for logs and labels.
pub fn route_name(address: &str) -> &'static str {
    if console_shared::pairing::iroh_node_id(address.trim_end_matches('/')).is_some() {
        "iroh"
    } else {
        "web"
    }
}

/// How long a preferred route that is still being probed may hold back one
/// that already answered. Long enough for a warm iroh dial; a cold one that
/// misses it is picked up by the route recheck.
const PREFERRED_GRACE: Duration = Duration::from_secs(5);

/// The address to use: the server's own addresses in order, iroh first, and
/// `current` last. All are probed at once and the most preferred one that
/// answers wins; once any has answered, the better ones still probing get only
/// a short grace instead of their full limit.
/// None when nothing answers.
pub async fn reachable_address(server: &AccountServer, current: &str) -> Option<String> {
    use futures_util::StreamExt;
    let mut candidates = server.addresses();
    candidates.push(current.to_string());
    let mut seen = std::collections::HashSet::new();
    candidates.retain(|address| {
        !address.is_empty() && seen.insert(address.trim_end_matches('/').to_string())
    });
    let mut probes: futures_util::stream::FuturesUnordered<_> = candidates
        .iter()
        .enumerate()
        .map(|(rank, address)| async move {
            let limit = if route_name(address) == "iroh" {
                IROH_PROBE
            } else {
                WEB_PROBE
            };
            (rank, is_online(address, limit).await)
        })
        .collect();
    let mut done = vec![false; candidates.len()];
    let mut best: Option<usize> = None;
    let mut deadline: Option<tokio::time::Instant> = None;
    loop {
        if let Some(best) = best
            && done[..best].iter().all(|finished| *finished)
        {
            break;
        }
        let next = match deadline {
            Some(at) => match tokio::time::timeout_at(at, probes.next()).await {
                Ok(next) => next,
                Err(_) => break,
            },
            None => probes.next().await,
        };
        let Some((rank, up)) = next else { break };
        done[rank] = true;
        if up && best.is_none_or(|best| rank < best) {
            best = Some(rank);
            deadline.get_or_insert_with(|| tokio::time::Instant::now() + PREFERRED_GRACE);
        }
    }
    best.map(|rank| candidates[rank].clone())
}

fn session_file(directory: &Path) -> PathBuf {
    directory.join("account.json")
}

/// The saved sign-in, if any.
pub fn load_session(directory: &Path) -> Option<AccountSession> {
    let bytes = fs::read(session_file(directory)).ok()?;
    let session: AccountSession = serde_json::from_slice(&bytes).ok()?;
    (!session.token.is_empty()).then_some(session)
}

fn device_file(directory: &Path) -> PathBuf {
    directory.join("account-device")
}

/// The id the account knows this install by. It outlives the sign-in.
pub fn load_device_id(directory: &Path) -> String {
    fs::read_to_string(device_file(directory))
        .map(|id| id.trim().to_string())
        .ok()
        .filter(|id| !id.is_empty())
        .or_else(|| load_session(directory).map(|session| session.device_id))
        .unwrap_or_default()
}

/// Save the sign-in. Written 0600 and replaced atomically: it holds a
/// credential.
pub fn save_session(directory: &Path, session: &AccountSession) -> std::io::Result<()> {
    fs::create_dir_all(directory)?;
    let target = session_file(directory);
    let temporary = target.with_extension(format!("json.{}.tmp", std::process::id()));
    fs::write(
        &temporary,
        serde_json::to_vec(session).map_err(std::io::Error::other)?,
    )?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&temporary, fs::Permissions::from_mode(0o600))?;
    }
    fs::rename(temporary, target)
}

pub fn clear_session(directory: &Path) {
    let device_id = load_device_id(directory);
    if !device_id.is_empty() {
        let _ = fs::write(device_file(directory), device_id);
    }
    let _ = fs::remove_file(session_file(directory));
}
