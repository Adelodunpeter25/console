use crate::types::*;
use crate::utils::bootstrap_delta::{known_query, merge};
use crate::utils::http_transport::HttpStatusError;
use crate::services::run::{RunEventStream, RunStreamItem};
use crate::utils::sse_reader::{PING_HEADER, WANTED_PING_SECS};
use crate::utils::step_text::TEXT_ONCE_HEADER;
use crate::utils::{HttpTransport, SseStreamReader, decode_json_bytes, reply_was_lost};
use futures_util::StreamExt;
use anyhow::{Context, Result, anyhow};
use prost::Message;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::time::Duration;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SessionLayout {
    pub session_id: String,
    pub version: u32,
    pub layout_json: String,
    pub updated_at: i64,
}

#[derive(Deserialize)]
struct SessionLayoutData {
    layout: Option<SessionLayout>,
}

const PROTO_CONTENT_TYPE: &str = "application/x-protobuf";

fn is_proto(resp: &reqwest::Response) -> bool {
    resp.headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.starts_with(PROTO_CONTENT_TYPE))
}

async fn read_bootstrap(resp: reqwest::Response) -> Result<Vec<u8>> {
    Ok(resp
        .bytes()
        .await
        .context("Failed to read session bootstrap")?
        .to_vec())
}

type DecodedBootstrap = Result<(SessionBootstrapResponse, Option<Vec<u8>>)>;

/// Build a body and decode it away from the caller, which is usually the UI
/// thread. The outer error means `build` had no body to give.
async fn decode_off_thread(
    build: impl FnOnce() -> Option<Vec<u8>> + Send + 'static,
) -> Result<DecodedBootstrap> {
    let (done, decoded) = tokio::sync::oneshot::channel();
    std::thread::spawn(move || {
        let _ = done.send(build().map(|body| {
            SessionService::decode_bootstrap(&body).map(|bootstrap| (bootstrap, Some(body)))
        }));
    });
    decoded
        .await
        .context("Session bootstrap decoder stopped")?
        .ok_or_else(|| anyhow!("No session bootstrap to decode"))
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AgentBrowserTab {
    pub id: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub active: bool,
}

/// A chat the server created with its first prompt running. `stream` is that
/// run from its first frame, when the server sent it along.
pub struct LaunchedChat {
    pub header: SessionHeader,
    pub stream: Option<RunEventStream>,
}

/// Tries at launching one chat before its prompt goes back to the composer.
const LAUNCH_ATTEMPTS: u32 = 4;

fn random_id() -> String {
    use std::hash::{BuildHasher, RandomState};
    let part = || RandomState::new().hash_one(std::time::SystemTime::now());
    format!("{:016x}{:016x}", part(), part())
}

#[derive(Clone)]
pub struct SessionService {
    pub(super) transport: HttpTransport,
}

/// The most chats a server that does not say `hasMore` puts in one list.
const OLD_SERVER_LIST_LIMIT: usize = 100;

/// One server's chat list, with the bus cursor it was read at.
pub struct SessionList {
    pub sessions: Vec<SessionListItem>,
    pub seq: Option<i64>,
    /// The server has more chats than it sent, so one that is missing here may
    /// still exist.
    pub has_more: bool,
}

impl SessionService {
    pub fn new(transport: HttpTransport) -> Self {
        Self { transport }
    }

    pub async fn list(
        &self,
        cwd: Option<&str>,
        project_id: Option<&str>,
    ) -> Result<Vec<SessionListItem>> {
        self.list_filtered(cwd, project_id, None).await
    }

    pub async fn search_by_title(&self, query: &str) -> Result<Vec<SessionListItem>> {
        self.list_filtered(None, None, Some(query)).await
    }

    pub async fn list_filtered(
        &self,
        cwd: Option<&str>,
        project_id: Option<&str>,
        query: Option<&str>,
    ) -> Result<Vec<SessionListItem>> {
        Ok(self
            .list_with_cursor(cwd, project_id, query)
            .await?
            .sessions)
    }

    /// List sessions and the bus cursor the server read before building the
    /// list. Opening `/api/events?since=<cursor>` then replays anything that
    /// landed between that read and the stream, so nothing is missed.
    pub async fn list_with_cursor(
        &self,
        cwd: Option<&str>,
        project_id: Option<&str>,
        query: Option<&str>,
    ) -> Result<SessionList> {
        let mut url = self.transport.url("/api/sessions").await;
        let mut params = Vec::new();
        if let Some(c) = cwd {
            params.push(format!("cwd={}", urlencoding::encode(c)));
        }
        if let Some(p) = project_id {
            params.push(format!("projectId={}", urlencoding::encode(p)));
        }
        if let Some(q) = query {
            params.push(format!("query={}", urlencoding::encode(q)));
        }
        if !params.is_empty() {
            url.push('?');
            url.push_str(&params.join("&"));
        }

        let resp = self
            .transport
            .client()
            .get(&url)
            .headers(self.transport.build_headers().await)
            .send()
            .await
            .context("Failed to list sessions")?;

        let body: ApiResponse<Vec<SessionListItem>> = self
            .transport
            .decode_json(resp)
            .await
            .context("Failed to parse sessions response")?;
        if body.success {
            let sessions = body.data.unwrap_or_default();
            Ok(SessionList {
                has_more: body
                    .has_more
                    .unwrap_or(sessions.len() >= OLD_SERVER_LIST_LIMIT),
                seq: body.seq,
                sessions,
            })
        } else {
            Err(anyhow!(
                body.error
                    .unwrap_or_else(|| "Failed to list sessions".into())
            ))
        }
    }

    /// The agent browser tabs open on the server for one chat.
    pub async fn browser_tabs(&self, id: &str) -> Result<Vec<AgentBrowserTab>> {
        let url = self
            .transport
            .url(&format!(
                "/api/sessions/{}/browser/tabs",
                urlencoding::encode(id)
            ))
            .await;
        let resp = self
            .transport
            .client()
            .get(&url)
            .headers(self.transport.build_headers().await)
            .send()
            .await
            .context("Failed to get agent browser tabs")?;
        let body: ApiResponse<Vec<AgentBrowserTab>> = self
            .transport
            .decode_json(resp)
            .await
            .context("Failed to parse agent browser tabs response")?;
        if body.success {
            Ok(body.data.unwrap_or_default())
        } else {
            Err(anyhow!(body.error.unwrap_or_else(|| {
                "Failed to get agent browser tabs".into()
            })))
        }
    }

    /// Fetch one session's header without its transcript. Event subscribers
    /// use this to adopt a change a bus event announced by id.
    pub async fn header(&self, id: &str) -> Result<SessionHeader> {
        let url = self
            .transport
            .url(&format!("/api/sessions/{}/header", urlencoding::encode(id)))
            .await;
        let resp = self
            .transport
            .client()
            .get(&url)
            .headers(self.transport.build_headers().await)
            .send()
            .await
            .context("Failed to get session header")?;
        let body: ApiResponse<SessionHeader> = self
            .transport
            .decode_json(resp)
            .await
            .context("Failed to parse session header response")?;
        if body.success {
            body.data
                .ok_or_else(|| anyhow!("Session header is missing"))
        } else {
            Err(anyhow!(
                body.error
                    .unwrap_or_else(|| "Failed to get session header".into())
            ))
        }
    }

    /// Fetch a session header plus a page of message history.
    ///
    /// `options.limit` defaults to 50; `options.before` paginates older
    /// batches. The returned `next_cursor` is the rowid to pass as `before`
    /// to fetch the next older page; `has_more` is false when the start of
    /// the session's history has been reached.
    pub async fn get(
        &self,
        id: &str,
        options: Option<SessionPageOptions>,
    ) -> Result<SessionDetailResponse> {
        let url = self.transport.url(&format!("/api/sessions/{}", id)).await;
        let mut req = self
            .transport
            .client()
            .get(&url)
            .headers(self.transport.build_headers().await)
            .header(reqwest::header::ACCEPT, PROTO_CONTENT_TYPE)
            .query(&[("lazy", "scripts")]);
        if let Some(opts) = options {
            if let Some(limit) = opts.limit {
                req = req.query(&[("limit", limit)]);
            }
            if let Some(before) = opts.before {
                req = req.query(&[("before", before)]);
            }
        }
        let resp = req.send().await.context("Failed to get session")?;

        let binary = resp
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.starts_with(PROTO_CONTENT_TYPE));
        if binary {
            let bytes = resp.bytes().await.context("Failed to read session page")?;
            let page = console_proto::SessionMessagesPage::decode(&bytes[..])
                .context("Failed to decode session page protobuf")?;
            return Ok(SessionDetailResponse::from_proto_page(page));
        }

        let body: ApiResponse<SessionDetailResponse> = self
            .transport
            .decode_json(resp)
            .await
            .context("Failed to parse session response")?;
        if body.success {
            body.data.ok_or_else(|| anyhow!("Session data is missing"))
        } else {
            Err(anyhow!(
                body.error.unwrap_or_else(|| "Failed to get session".into())
            ))
        }
    }

    /// `GET /api/sessions/:id/bootstrap` — header, first page of messages and
    /// the rest of a freshly opened chat's state in a single round-trip. With
    /// the body `saved` from last time, only the turns that changed since are
    /// downloaded. The full protobuf body comes along so the caller can keep a
    /// copy; it is `None` from a server that still answers in JSON.
    pub async fn get_bootstrap(
        &self,
        id: &str,
        saved: Option<Arc<Vec<u8>>>,
    ) -> Result<(SessionBootstrapResponse, Option<Vec<u8>>)> {
        let known = saved.as_deref().and_then(|body| known_query(body));
        let resp = self.request_bootstrap(id, known.as_deref()).await?;
        if !is_proto(&resp) {
            let body: ApiResponse<SessionBootstrapResponse> = self
                .transport
                .decode_json(resp)
                .await
                .context("Failed to parse session bootstrap response")?;
            return if body.success {
                body.data
                    .map(|data| (data, None))
                    .ok_or_else(|| anyhow!("Session bootstrap data is missing"))
            } else {
                Err(anyhow!(body.error.unwrap_or_else(|| {
                    "Failed to get session bootstrap".into()
                })))
            };
        }
        let reply = read_bootstrap(resp).await?;
        let Some(saved) = saved.filter(|_| known.is_some()) else {
            return decode_off_thread(move || Some(reply)).await?;
        };
        match decode_off_thread(move || merge(&saved, &reply)).await {
            Ok(merged) => merged,
            Err(_) => {
                log::warn!("The saved copy of {id} did not fit the reply; fetching it whole");
                let reply = read_bootstrap(self.request_bootstrap(id, None).await?).await?;
                decode_off_thread(move || Some(reply)).await?
            }
        }
    }

    async fn request_bootstrap(&self, id: &str, known: Option<&str>) -> Result<reqwest::Response> {
        let path = match known {
            Some(known) => format!("/api/sessions/{id}/bootstrap?lazy=scripts,changes&{known}"),
            None => format!("/api/sessions/{id}/bootstrap?lazy=scripts,changes"),
        };
        self.transport
            .client()
            .get(self.transport.url(&path).await)
            .headers(self.transport.build_headers().await)
            .header(reqwest::header::ACCEPT, PROTO_CONTENT_TYPE)
            .send()
            .await
            .context("Failed to get session bootstrap")
    }

    /// Decode a protobuf bootstrap body, fresh or saved earlier.
    pub fn decode_bootstrap(bytes: &[u8]) -> Result<SessionBootstrapResponse> {
        let proto = console_proto::SessionBootstrapResponse::decode(bytes)
            .context("Failed to decode session bootstrap protobuf")?;
        Ok(SessionBootstrapResponse::from_proto(proto))
    }

    pub async fn get_paginated(
        &self,
        id: &str,
        limit: Option<usize>,
        before: Option<i64>,
    ) -> Result<SessionDetailResponse> {
        self.get(
            id,
            Some(SessionPageOptions {
                limit: limit.and_then(|l| u32::try_from(l).ok()),
                before,
            }),
        )
        .await
    }

    /// `GET /api/sessions/:id/images/:ref` — attachment bytes kept out of the
    /// transcript response and stored in the session image store.
    pub async fn get_image(&self, session_id: &str, ref_id: &str) -> Result<Vec<u8>> {
        let url = self
            .transport
            .url(&format!("/api/sessions/{session_id}/images/{ref_id}"))
            .await;
        let resp = self
            .transport
            .client()
            .get(&url)
            .headers(self.transport.build_headers().await)
            .send()
            .await
            .context("Failed to get session image")?;
        let status = resp.status();
        let bytes = resp.bytes().await.context("Failed to read session image")?;
        if !status.is_success() {
            return Err(anyhow!("Failed to get session image: HTTP {status}"));
        }
        Ok(bytes.to_vec())
    }

    /// `GET /api/sessions/:id/prompts` — every user prompt of the chat,
    /// oldest first, including ones not yet paged into the transcript.
    pub async fn prompts(&self, id: &str) -> Result<Vec<SessionPrompt>> {
        let url = self
            .transport
            .url(&format!("/api/sessions/{}/prompts", id))
            .await;
        let resp = self
            .transport
            .client()
            .get(&url)
            .headers(self.transport.build_headers().await)
            .send()
            .await
            .context("Failed to list session prompts")?;

        let body: ApiResponse<Vec<SessionPrompt>> = self
            .transport
            .decode_json(resp)
            .await
            .context("Failed to parse session prompts response")?;
        if body.success {
            Ok(body.data.unwrap_or_default())
        } else {
            Err(anyhow!(
                body.error
                    .unwrap_or_else(|| "Failed to list session prompts".into())
            ))
        }
    }

    /// `GET /api/sessions/:id/context` — estimated context-window
    /// occupancy for the footer ring. Served from the server's per-session
    /// cache; use the `contextUpdate` stream frames for live movement.
    pub async fn get_context(&self, id: &str) -> Result<ContextSnapshot> {
        let url = self
            .transport
            .url(&format!("/api/sessions/{}/context", id))
            .await;
        let resp = self
            .transport
            .client()
            .get(&url)
            .headers(self.transport.build_headers().await)
            .send()
            .await
            .context("Failed to get session context usage")?;

        let body: ApiResponse<ContextSnapshot> = self
            .transport
            .decode_json(resp)
            .await
            .context("Failed to parse session context response")?;
        if body.success {
            body.data
                .ok_or_else(|| anyhow!("Session context data is missing"))
        } else {
            Err(anyhow!(
                body.error
                    .unwrap_or_else(|| "Failed to get session context".into())
            ))
        }
    }

    /// `GET /api/sessions/:id/changes` — session file changes. When
    /// `turn_index` is `None`, returns all turns aggregated; otherwise
    /// scopes to that single turn.
    pub async fn get_changes(
        &self,
        id: &str,
        turn_index: Option<u64>,
    ) -> Result<Vec<SessionFileChange>> {
        self.fetch_changes(id, turn_index, true).await
    }

    /// Same as `get_changes` but rows carry no `diff_text`; fetch a file's
    /// diff on demand with `get_change_diff`.
    /// `GET /api/sessions/:id/changes/diff` — server-parsed diff for one
    /// file change, scoped to `(path, turn_index)`.
    pub async fn get_change_diff_parsed(
        &self,
        id: &str,
        path: &str,
        turn_index: u64,
    ) -> Result<console_proto::ParsedDiff> {
        let url = self
            .transport
            .url(&format!(
                "/api/sessions/{}/changes/diff?path={}&turnIndex={}",
                id,
                urlencoding::encode(path),
                turn_index
            ))
            .await;
        let resp = self
            .transport
            .client()
            .get(&url)
            .headers(self.transport.build_headers().await)
            .send()
            .await
            .context("Failed to get session change diff")?;
        let body: ApiResponse<SessionFileChangeDiff> = self
            .transport
            .decode_json(resp)
            .await
            .context("Failed to parse session change diff response")?;
        if body.success {
            let data = body
                .data
                .ok_or_else(|| anyhow!("Session change diff data is missing"))?;
            Ok(data.parsed_diff.unwrap_or_default())
        } else {
            Err(anyhow!(body.error.unwrap_or_else(|| {
                "Failed to load session change diff".into()
            })))
        }
    }

    pub async fn get_changes_without_diff(&self, id: &str) -> Result<Vec<SessionFileChange>> {
        self.fetch_changes(id, None, false).await
    }

    async fn fetch_changes(
        &self,
        id: &str,
        turn_index: Option<u64>,
        include_diff: bool,
    ) -> Result<Vec<SessionFileChange>> {
        let mut url = self
            .transport
            .url(&format!("/api/sessions/{}/changes", id))
            .await;
        let mut params = Vec::new();
        if let Some(turn) = turn_index {
            params.push(format!("turnIndex={}", turn));
        }
        if !include_diff {
            params.push("includeDiff=false".to_string());
        }
        if !params.is_empty() {
            url.push('?');
            url.push_str(&params.join("&"));
        }
        let resp = self
            .transport
            .client()
            .get(&url)
            .headers(self.transport.build_headers().await)
            .send()
            .await
            .context("Failed to get session changes")?;

        let body: ApiResponse<Vec<SessionFileChange>> = self
            .transport
            .decode_json(resp)
            .await
            .context("Failed to parse session changes response")?;
        if body.success {
            body.data
                .ok_or_else(|| anyhow!("Session changes data is missing"))
        } else {
            Err(anyhow!(
                body.error
                    .unwrap_or_else(|| "Failed to load session changes".into())
            ))
        }
    }

    /// `GET /api/sessions/:id/messages/:messageId/results/:callId` — the full
    /// body of a tool result that history pages leave out.
    pub async fn get_tool_result(
        &self,
        id: &str,
        message_id: &str,
        call_id: &str,
    ) -> Result<ToolResult> {
        let url = self
            .transport
            .url(&format!(
                "/api/sessions/{}/messages/{}/results/{}",
                id,
                urlencoding::encode(message_id),
                urlencoding::encode(call_id)
            ))
            .await;
        let resp = self
            .transport
            .client()
            .get(&url)
            .headers(self.transport.build_headers().await)
            .send()
            .await
            .context("Failed to get tool result")?;
        let body: ApiResponse<console_proto::ToolResult> =
            self.transport
                .decode_json(resp)
                .await
                .context("Failed to parse tool result response")?;
        match (body.success, body.data) {
            (true, Some(data)) => Ok(ToolResult::from_proto(&data)),
            (_, _) => Err(anyhow!(
                body.error
                    .unwrap_or_else(|| "Failed to load tool result".into())
            )),
        }
    }

    /// `GET /api/sessions/:id/messages/:messageId/calls/:callId` — a tool call
    /// with the script that history pages leave out.
    pub async fn get_tool_call(
        &self,
        id: &str,
        message_id: &str,
        call_id: &str,
    ) -> Result<ToolCall> {
        let url = self
            .transport
            .url(&format!(
                "/api/sessions/{}/messages/{}/calls/{}",
                id,
                urlencoding::encode(message_id),
                urlencoding::encode(call_id)
            ))
            .await;
        let resp = self
            .transport
            .client()
            .get(&url)
            .headers(self.transport.build_headers().await)
            .send()
            .await
            .context("Failed to get tool call")?;
        let body: ApiResponse<console_proto::ToolCall> = self
            .transport
            .decode_json(resp)
            .await
            .context("Failed to parse tool call response")?;
        match (body.success, body.data) {
            (true, Some(data)) => Ok(ToolCall::from_proto(&data)),
            (_, _) => Err(anyhow!(
                body.error
                    .unwrap_or_else(|| "Failed to load tool call".into())
            )),
        }
    }

    /// Load what a history page left out of one tool call. A part that was not
    /// left out, or could not be loaded, comes back as `None`.
    pub async fn get_omitted_bodies(
        &self,
        id: &str,
        omitted: &OmittedBodies,
    ) -> (Option<ToolCall>, Option<ToolResult>) {
        let call = async {
            let message_id = omitted.arguments_message_id.as_ref()?;
            self.get_tool_call(id, message_id, &omitted.call_id)
                .await
                .ok()
        };
        let result = async {
            let message_id = omitted.result_message_id.as_ref()?;
            self.get_tool_result(id, message_id, &omitted.call_id)
                .await
                .ok()
        };
        futures_util::future::join(call, result).await
    }

    /// `GET /api/sessions/:id/suggestions` — follow-up prompts kept for a
    /// session until its next run starts.
    pub async fn get_suggestions(&self, id: &str) -> Result<Vec<String>> {
        let url = self
            .transport
            .url(&format!("/api/sessions/{}/suggestions", id))
            .await;
        let resp = self
            .transport
            .client()
            .get(&url)
            .headers(self.transport.build_headers().await)
            .send()
            .await
            .context("Failed to get session suggestions")?;

        let body: ApiResponse<Vec<String>> = self
            .transport
            .decode_json(resp)
            .await
            .context("Failed to parse session suggestions response")?;
        if body.success {
            Ok(body.data.unwrap_or_default())
        } else {
            Err(anyhow!(body.error.unwrap_or_else(|| {
                "Failed to load session suggestions".into()
            })))
        }
    }

    /// The newest `limit` turns once the backend has finished persisting a
    /// run. While it is still writing, only the small header is polled, with a
    /// growing delay, and a request the network drops is tried again. Returns
    /// a still-working session after [`MAX_WAIT`].
    pub async fn wait_until_settled(&self, id: &str, limit: u32) -> Result<SessionDetailResponse> {
        const MAX_WAIT: Duration = Duration::from_secs(180);
        const MAX_DELAY: Duration = Duration::from_secs(8);
        // The final status is written just after the stream's end event.
        tokio::time::sleep(Duration::from_millis(300)).await;

        let started = std::time::Instant::now();
        let mut delay = Duration::from_millis(500);
        loop {
            let detail = self.get_paginated(id, Some(limit as usize), None).await;
            let expired = started.elapsed() >= MAX_WAIT;
            match detail {
                Ok(detail) if expired || detail.header.status != "working" => return Ok(detail),
                Err(error) if expired => return Err(error),
                _ => {}
            }
            while started.elapsed() < MAX_WAIT {
                tokio::time::sleep(delay).await;
                delay = (delay * 2).min(MAX_DELAY);
                if let Ok(header) = self.header(id).await
                    && header.status != "working"
                {
                    break;
                }
            }
        }
    }

    pub async fn create(&self, payload: CreateSessionDto) -> Result<SessionHeader> {
        let url = self.transport.url("/api/sessions").await;
        let resp = self
            .transport
            .slow_client()
            .post(&url)
            .headers(self.transport.build_headers().await)
            .json(&payload)
            .send()
            .await
            .context("Failed to create session")?;

        let body: ApiResponse<SessionHeader> = self
            .transport
            .decode_json(resp)
            .await
            .context("Failed to parse create session response")?;
        if body.success {
            body.data
                .ok_or_else(|| anyhow!("Created session data is missing"))
        } else {
            Err(anyhow!(
                body.error
                    .unwrap_or_else(|| "Failed to create session".into())
            ))
        }
    }

    /// `POST /api/sessions/with-prompt` — create a chat and start its first
    /// run in one request. `None` when the server predates the endpoint. A
    /// server that can answers with the run's stream too, saving the attach.
    pub async fn launch_with_prompt(
        &self,
        session: CreateSessionDto,
        prompt: LaunchPromptDto,
    ) -> Result<Option<LaunchedChat>> {
        // Chosen here so a launch whose reply was lost can be found, and sent
        // again without starting a second chat.
        let id = random_id();
        let slow_upload = !prompt.attachments.is_empty();
        let mut payload = serde_json::to_value(session)?;
        payload["id"] = serde_json::json!(id);
        payload["prompt"] = serde_json::to_value(prompt)?;
        payload["prompt"]["clientMessageId"] = serde_json::json!(id);
        let mut attempt = 0;
        loop {
            let error = match self.send_launch(&payload, slow_upload).await {
                Err(error) if reply_was_lost(&error) => error,
                answered => return answered,
            };
            if let Ok(header) = self.header(&id).await {
                return Ok(Some(LaunchedChat {
                    header,
                    stream: None,
                }));
            }
            attempt += 1;
            if attempt >= LAUNCH_ATTEMPTS {
                return Err(error);
            }
            tokio::time::sleep(std::time::Duration::from_secs(1 << attempt)).await;
        }
    }

    async fn send_launch(
        &self,
        payload: &serde_json::Value,
        slow_upload: bool,
    ) -> Result<Option<LaunchedChat>> {
        let url = self.transport.url("/api/sessions/with-prompt?stream=1").await;
        let client = if slow_upload {
            self.transport.slow_client()
        } else {
            self.transport.client()
        };
        let resp = client
            .post(&url)
            .headers(self.transport.build_headers().await)
            .header(PING_HEADER, WANTED_PING_SECS)
            .header(TEXT_ONCE_HEADER, "1")
            .json(payload)
            .send()
            .await
            .context("Failed to start the chat")?;
        if matches!(resp.status().as_u16(), 502..=504) {
            return Err(anyhow::Error::new(HttpStatusError(resp.status())));
        }
        if matches!(
            resp.status(),
            reqwest::StatusCode::NOT_FOUND | reqwest::StatusCode::METHOD_NOT_ALLOWED
        ) {
            return Ok(None);
        }
        // An older server ignores ?stream=1 and answers with the header alone.
        let streamed = resp
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.starts_with("text/event-stream"));
        if resp.status().is_success() && streamed {
            let opened = async {
                let (header, frames) = SseStreamReader::parse_launch_stream(resp).await?;
                let header: SessionHeader = decode_json_bytes(header.into_bytes())
                    .await
                    .context("Failed to parse chat launch response")?;
                anyhow::Ok((header, frames))
            };
            return match opened.await {
                Ok((header, frames)) => Ok(Some(LaunchedChat {
                    header,
                    stream: Some(Box::pin(frames.map(|item| {
                        item.map(|(seq, event)| RunStreamItem { seq, event })
                    }))),
                })),
                // The chat exists once the stream opens; the caller attaches to
                // its run the usual way.
                Err(error) => match payload["id"].as_str() {
                    Some(id) => self
                        .header(id)
                        .await
                        .map(|header| Some(LaunchedChat { header, stream: None }))
                        .map_err(|_| error),
                    None => Err(error),
                },
            };
        }

        let body: ApiResponse<SessionHeader> = self
            .transport
            .decode_json(resp)
            .await
            .context("Failed to parse chat launch response")?;
        if body.success {
            body.data
                .map(|header| {
                    Some(LaunchedChat {
                        header,
                        stream: None,
                    })
                })
                .ok_or_else(|| anyhow!("Launched session data is missing"))
        } else {
            Err(anyhow!(
                body.error
                    .unwrap_or_else(|| "Failed to start the chat".into())
            ))
        }
    }

    /// `POST /api/sessions/with-worktree` — instant worktree launch: the
    /// server creates the session immediately and provisions the worktree +
    /// runs the prompt in the background. The returned header carries
    /// launchState until the prompt is running.
    pub async fn launch_with_worktree(&self, payload: LaunchWorktreeDto) -> Result<SessionHeader> {
        let url = self.transport.url("/api/sessions/with-worktree").await;
        let resp = self
            .transport
            .slow_client()
            .post(&url)
            .headers(self.transport.build_headers().await)
            .json(&payload)
            .send()
            .await
            .context("Failed to launch worktree session")?;

        let body: ApiResponse<SessionHeader> = self
            .transport
            .decode_json(resp)
            .await
            .context("Failed to parse worktree launch response")?;
        if body.success {
            body.data
                .ok_or_else(|| anyhow!("Launched session data is missing"))
        } else {
            Err(anyhow!(body.error.unwrap_or_else(|| {
                "Failed to launch worktree session".into()
            })))
        }
    }

    /// `POST /api/sessions/:id/with-worktree/retry` — re-run a failed
    /// worktree launch from the payload the server stored.
    pub async fn retry_worktree_launch(&self, id: &str) -> Result<()> {
        let url = self
            .transport
            .url(&format!("/api/sessions/{}/with-worktree/retry", id))
            .await;
        let resp = self
            .transport
            .slow_client()
            .post(&url)
            .headers(self.transport.build_headers().await)
            .send()
            .await
            .context("Failed to retry worktree launch")?;

        let body: ApiResponse<Option<serde_json::Value>> =
            self.transport
                .decode_json(resp)
                .await
                .context("Failed to parse worktree retry response")?;
        if body.success {
            Ok(())
        } else {
            Err(anyhow!(body.error.unwrap_or_else(|| {
                "Failed to retry worktree launch".into()
            })))
        }
    }

    /// `POST /api/sessions/with-box` — instant box launch: the server creates
    /// the session immediately, copies the source folder into a private box
    /// and runs the prompt in the background. No worktree spec is sent.
    pub async fn launch_with_box(&self, payload: LaunchBoxDto) -> Result<SessionHeader> {
        let url = self.transport.url("/api/sessions/with-box").await;
        let resp = self
            .transport
            .slow_client()
            .post(&url)
            .headers(self.transport.build_headers().await)
            .json(&payload)
            .send()
            .await
            .context("Failed to launch box session")?;

        let body: ApiResponse<SessionHeader> = self
            .transport
            .decode_json(resp)
            .await
            .context("Failed to parse box launch response")?;
        if body.success {
            body.data
                .ok_or_else(|| anyhow!("Launched box session data is missing"))
        } else {
            Err(anyhow!(
                body.error
                    .unwrap_or_else(|| "Failed to launch box session".into())
            ))
        }
    }

    /// `POST /api/sessions/:id/with-box/retry` — re-run a failed box launch
    /// from the payload the server stored.
    pub async fn retry_box_launch(&self, id: &str) -> Result<()> {
        let url = self
            .transport
            .url(&format!("/api/sessions/{}/with-box/retry", id))
            .await;
        let resp = self
            .transport
            .slow_client()
            .post(&url)
            .headers(self.transport.build_headers().await)
            .send()
            .await
            .context("Failed to retry box launch")?;

        let body: ApiResponse<Option<serde_json::Value>> =
            self.transport
                .decode_json(resp)
                .await
                .context("Failed to parse box retry response")?;
        if body.success {
            Ok(())
        } else {
            Err(anyhow!(
                body.error
                    .unwrap_or_else(|| "Failed to retry box launch".into())
            ))
        }
    }

    /// `POST /api/sessions/:id/worktree` — convert an existing, message-less
    /// session in place into a worktree session (branch off its current cwd,
    /// re-point cwd at the new worktree). The session id never changes;
    /// unlike `create` with a worktree spec, this never creates a new row.
    pub async fn attach_worktree(
        &self,
        id: &str,
        spec: CreateWorktreeSpec,
    ) -> Result<SessionHeader> {
        let url = self
            .transport
            .url(&format!("/api/sessions/{}/worktree", id))
            .await;
        let resp = self
            .transport
            .slow_client()
            .post(&url)
            .headers(self.transport.build_headers().await)
            .json(&spec)
            .send()
            .await
            .context("Failed to attach worktree")?;

        let body: ApiResponse<SessionHeader> = self
            .transport
            .decode_json(resp)
            .await
            .context("Failed to parse attach worktree response")?;
        if body.success {
            body.data
                .ok_or_else(|| anyhow!("Attached worktree session data is missing"))
        } else {
            Err(anyhow!(
                body.error
                    .unwrap_or_else(|| "Failed to attach worktree".into())
            ))
        }
    }

    pub async fn update(&self, id: &str, payload: UpdateSessionDto) -> Result<SessionHeader> {
        let url = self.transport.url(&format!("/api/sessions/{}", id)).await;
        let resp = self
            .transport
            .client()
            .patch(&url)
            .headers(self.transport.build_headers().await)
            .json(&payload)
            .send()
            .await
            .context("Failed to update session")?;

        let body: ApiResponse<SessionHeader> = self
            .transport
            .decode_json(resp)
            .await
            .context("Failed to parse update session response")?;
        if body.success {
            body.data
                .ok_or_else(|| anyhow!("Updated session data is missing"))
        } else {
            Err(anyhow!(
                body.error
                    .unwrap_or_else(|| "Failed to update session".into())
            ))
        }
    }

    /// `POST /api/sessions/:id/fork` — duplicate history through
    /// `message_id` (inclusive) into a new idle session sharing cwd/worktree.
    pub async fn fork(&self, id: &str, message_id: &str) -> Result<SessionHeader> {
        let url = self
            .transport
            .url(&format!("/api/sessions/{}/fork", id))
            .await;
        let resp = self
            .transport
            .slow_client()
            .post(&url)
            .headers(self.transport.build_headers().await)
            .json(&ForkSessionDto {
                message_id: message_id.to_owned(),
            })
            .send()
            .await
            .context("Failed to fork session")?;

        let body: ApiResponse<SessionHeader> = self
            .transport
            .decode_json(resp)
            .await
            .context("Failed to parse fork session response")?;
        if body.success {
            body.data
                .ok_or_else(|| anyhow!("Forked session data is missing"))
        } else {
            Err(anyhow!(
                body.error
                    .unwrap_or_else(|| "Failed to fork session".into())
            ))
        }
    }

    pub async fn delete(&self, id: &str) -> Result<()> {
        let url = self.transport.url(&format!("/api/sessions/{}", id)).await;
        let resp = self
            .transport
            .client()
            .delete(&url)
            .headers(self.transport.build_headers().await)
            .send()
            .await
            .context("Failed to delete session")?;

        let body: ApiResponse<serde_json::Value> = self
            .transport
            .decode_json(resp)
            .await
            .context("Failed to parse delete session response")?;
        if body.success {
            Ok(())
        } else {
            Err(anyhow!(
                body.error
                    .unwrap_or_else(|| "Failed to delete session".into())
            ))
        }
    }

    /// `GET /api/sessions?onlyDeleted=true` — soft-deleted sessions (trash).
    pub async fn list_deleted(&self, project_id: Option<&str>) -> Result<Vec<SessionListItem>> {
        let mut url = self.transport.url("/api/sessions").await;
        let mut query = vec!["onlyDeleted=true".to_string()];
        if let Some(p) = project_id {
            query.push(format!("projectId={}", urlencoding::encode(p)));
        }
        url.push('?');
        url.push_str(&query.join("&"));

        let resp = self
            .transport
            .client()
            .get(&url)
            .headers(self.transport.build_headers().await)
            .send()
            .await
            .context("Failed to list deleted sessions")?;

        let body: ApiResponse<Vec<SessionListItem>> = self
            .transport
            .decode_json(resp)
            .await
            .context("Failed to parse deleted sessions response")?;
        if body.success {
            Ok(body.data.unwrap_or_default().into_iter().collect())
        } else {
            Err(anyhow!(body.error.unwrap_or_else(|| {
                "Failed to list deleted sessions".into()
            })))
        }
    }

    /// `POST /api/sessions/:id/restore` — bring a soft-deleted chat back.
    pub async fn restore(&self, id: &str) -> Result<()> {
        let url = self
            .transport
            .url(&format!("/api/sessions/{}/restore", id))
            .await;
        let resp = self
            .transport
            .client()
            .post(&url)
            .headers(self.transport.build_headers().await)
            .send()
            .await
            .context("Failed to restore session")?;

        let body: ApiResponse<serde_json::Value> = self
            .transport
            .decode_json(resp)
            .await
            .context("Failed to parse restore session response")?;
        if body.success {
            Ok(())
        } else {
            Err(anyhow!(
                body.error
                    .unwrap_or_else(|| "Failed to restore session".into())
            ))
        }
    }

    /// `POST /api/sessions/trash/restore-all` — restore these deleted chats.
    /// The server works through the list even if this window closes.
    pub async fn restore_all(&self, ids: &[String]) -> Result<()> {
        self.apply_to_trash("restore-all", ids, "Failed to restore chats")
            .await
    }

    /// `POST /api/sessions/trash/delete-all` — irreversibly delete these
    /// deleted chats, like [`Self::restore_all`].
    pub async fn permanent_delete_all(&self, ids: &[String]) -> Result<()> {
        self.apply_to_trash("delete-all", ids, "Failed to delete chats")
            .await
    }

    async fn apply_to_trash(
        &self,
        action: &str,
        ids: &[String],
        failure: &'static str,
    ) -> Result<()> {
        let url = self
            .transport
            .url(&format!("/api/sessions/trash/{action}?async=1"))
            .await;
        let resp = self
            .transport
            .client()
            .post(&url)
            .headers(self.transport.build_headers().await)
            .json(&serde_json::json!({ "ids": ids }))
            .send()
            .await
            .context(failure)?;
        let (_, body): (_, ApiResponse<serde_json::Value>) =
            self.transport.job_reply(resp, |_| {}).await?;
        if body.success {
            Ok(())
        } else {
            Err(anyhow!(body.error.unwrap_or_else(|| failure.into())))
        }
    }

    /// `POST /api/sessions/:id/settle` — mark a finished chat settled. The
    /// server refuses with an error while a run is in flight or a prompt is
    /// queued; the caller surfaces that as a message, not a crash.
    pub async fn settle(&self, id: &str) -> Result<()> {
        let url = self
            .transport
            .url(&format!("/api/sessions/{}/settle", id))
            .await;
        let resp = self
            .transport
            .client()
            .post(&url)
            .headers(self.transport.build_headers().await)
            .send()
            .await
            .context("Failed to settle session")?;

        let body: ApiResponse<serde_json::Value> = self
            .transport
            .decode_json(resp)
            .await
            .context("Failed to parse settle session response")?;
        if body.success {
            Ok(())
        } else {
            Err(anyhow!(
                body.error
                    .unwrap_or_else(|| "Failed to settle session".into())
            ))
        }
    }

    /// `POST /api/sessions/:id/unsettle` — bring a settled chat back to
    /// active. Succeeds for any known id.
    pub async fn unsettle(&self, id: &str) -> Result<()> {
        let url = self
            .transport
            .url(&format!("/api/sessions/{}/unsettle", id))
            .await;
        let resp = self
            .transport
            .client()
            .post(&url)
            .headers(self.transport.build_headers().await)
            .send()
            .await
            .context("Failed to unsettle session")?;

        let body: ApiResponse<serde_json::Value> = self
            .transport
            .decode_json(resp)
            .await
            .context("Failed to parse unsettle session response")?;
        if body.success {
            Ok(())
        } else {
            Err(anyhow!(
                body.error
                    .unwrap_or_else(|| "Failed to unsettle session".into())
            ))
        }
    }

    /// `POST /api/sessions/:id/snooze` with an absolute deadline in epoch
    /// millis. The server refuses a running, queued, or settled chat.
    pub async fn snooze(&self, id: &str, until_ms: i64) -> Result<()> {
        let url = self
            .transport
            .url(&format!("/api/sessions/{}/snooze", id))
            .await;
        let body = serde_json::json!({ "until": until_ms });
        let resp = self
            .transport
            .client()
            .post(&url)
            .headers(self.transport.build_headers().await)
            .json(&body)
            .send()
            .await
            .context("Failed to snooze session")?;
        let parsed: ApiResponse<serde_json::Value> = self
            .transport
            .decode_json(resp)
            .await
            .context("Failed to parse snooze session response")?;
        if parsed.success {
            Ok(())
        } else {
            Err(anyhow!(
                parsed
                    .error
                    .unwrap_or_else(|| "Failed to snooze session".into())
            ))
        }
    }

    /// `POST /api/sessions/:id/unsnooze` — bring a snoozed chat back now.
    pub async fn unsnooze(&self, id: &str) -> Result<()> {
        let url = self
            .transport
            .url(&format!("/api/sessions/{}/unsnooze", id))
            .await;
        let resp = self
            .transport
            .client()
            .post(&url)
            .headers(self.transport.build_headers().await)
            .send()
            .await
            .context("Failed to unsnooze session")?;
        let parsed: ApiResponse<serde_json::Value> = self
            .transport
            .decode_json(resp)
            .await
            .context("Failed to parse unsnooze session response")?;
        if parsed.success {
            Ok(())
        } else {
            Err(anyhow!(
                parsed
                    .error
                    .unwrap_or_else(|| "Failed to unsnooze session".into())
            ))
        }
    }

    /// `POST /api/sessions/:id/read` — a client showed this chat. Idempotent;
    /// also clears a lingering "needs attention" the user has now seen.
    /// Returns the chat's fresh header when the server sent it along.
    pub async fn mark_read(&self, id: &str) -> Result<Option<SessionHeader>> {
        self.post_read_state(id, "read").await
    }

    /// `POST /api/sessions/:id/unread` — make a read chat unread again. The
    /// server refuses a running or settled chat; the caller shows the message.
    pub async fn mark_unread(&self, id: &str) -> Result<()> {
        self.post_read_state(id, "unread").await.map(|_| ())
    }

    async fn post_read_state(&self, id: &str, action: &str) -> Result<Option<SessionHeader>> {
        let url = self
            .transport
            .url(&format!("/api/sessions/{id}/{action}"))
            .await;
        let resp = self
            .transport
            .client()
            .post(&url)
            .headers(self.transport.build_headers().await)
            .send()
            .await
            .with_context(|| format!("Failed to mark session {action}"))?;
        let body: ApiResponse<serde_json::Value> = self
            .transport
            .decode_json(resp)
            .await
            .with_context(|| format!("Failed to parse mark {action} response"))?;
        if body.success {
            Ok(body
                .data
                .and_then(|data| serde_json::from_value::<SessionHeader>(data).ok())
                .filter(|header| header.id == id))
        } else {
            Err(anyhow!(body.error.unwrap_or_else(|| format!(
                "Failed to mark session {action}"
            ))))
        }
    }

    /// `DELETE /api/sessions/:id/permanent` — irreversibly delete a
    /// soft-deleted chat and its messages.
    pub async fn permanent_delete(&self, id: &str) -> Result<()> {
        let url = self
            .transport
            .url(&format!("/api/sessions/{}/permanent", id))
            .await;
        let resp = self
            .transport
            .client()
            .delete(&url)
            .headers(self.transport.build_headers().await)
            .send()
            .await
            .context("Failed to permanently delete session")?;

        let body: ApiResponse<serde_json::Value> = self
            .transport
            .decode_json(resp)
            .await
            .context("Failed to parse permanent delete response")?;
        if body.success {
            Ok(())
        } else {
            Err(anyhow!(body.error.unwrap_or_else(|| {
                "Failed to permanently delete session".into()
            })))
        }
    }

    pub async fn get_layout(&self, id: &str) -> Result<Option<SessionLayout>> {
        let url = self
            .transport
            .url(&format!("/api/sessions/{}/layout", urlencoding::encode(id)))
            .await;
        let resp = self
            .transport
            .client()
            .get(&url)
            .headers(self.transport.build_headers().await)
            .send()
            .await
            .context("Failed to get session layout")?;

        let body: ApiResponse<SessionLayoutData> = self
            .transport
            .decode_json(resp)
            .await
            .context("Failed to parse session layout response")?;
        if body.success {
            Ok(body.data.and_then(|d| d.layout))
        } else {
            Err(anyhow!(body.error.unwrap_or_else(|| {
                "Failed to load session layout".into()
            })))
        }
    }

    pub async fn put_layout(
        &self,
        id: &str,
        version: u32,
        layout_json: &str,
    ) -> Result<SessionLayout> {
        let url = self
            .transport
            .url(&format!("/api/sessions/{}/layout", urlencoding::encode(id)))
            .await;
        let resp = self
            .transport
            .client()
            .put(&url)
            .headers(self.transport.build_headers().await)
            .json(&serde_json::json!({
                "version": version,
                "layoutJson": layout_json,
            }))
            .send()
            .await
            .context("Failed to save session layout")?;

        let body: ApiResponse<SessionLayoutData> = self
            .transport
            .decode_json(resp)
            .await
            .context("Failed to parse save session layout response")?;
        match (body.success, body.data.and_then(|d| d.layout)) {
            (true, Some(layout)) => Ok(layout),
            _ => {
                Err(anyhow!(body.error.unwrap_or_else(|| {
                    "Failed to save session layout".into()
                })))
            }
        }
    }
}
