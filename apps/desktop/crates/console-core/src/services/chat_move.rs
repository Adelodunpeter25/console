//! Moving a chat to another of the account's servers. The work happens on the
//! server the chat is on; the app only starts, follows and cancels it.

use crate::utils::HttpTransport;
use anyhow::{Context, Result};
use reqwest::{Method, RequestBuilder, StatusCode};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer};

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum MoveState {
    Preparing,
    Sending,
    Unpacking,
    Finishing,
    Moved,
    Failed,
    Cancelled,
    /// A state this version does not know: still under way, as far as it can tell.
    #[default]
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct ChatMove {
    pub server_id: String,
    pub server_name: String,
    pub state: MoveState,
    pub sent_bytes: u64,
    /// 0 while it is not known.
    pub total_bytes: u64,
    /// Set in `Finishing` when the other server does not answer.
    pub waiting: String,
    pub error: String,
    pub code: String,
    /// What would be sent, when `code` is "large".
    pub size: u64,
}

impl ChatMove {
    pub fn is_running(&self) -> bool {
        !matches!(
            self.state,
            MoveState::Moved | MoveState::Failed | MoveState::Cancelled
        )
    }
}

/// Where a chat went; kept on the old one.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct MovedChat {
    /// The old chat.
    pub session_id: String,
    pub server_id: String,
    pub server_name: String,
    /// The new chat, on that server.
    pub chat_id: String,
    /// The move is still finishing.
    pub pending: bool,
    /// What could not go along, such as "1 webhook".
    #[serde(deserialize_with = "or_empty")]
    pub left: Vec<String>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct MoveServer {
    pub id: String,
    pub name: String,
    pub allows: bool,
    pub online: bool,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct MoveStatus {
    pub can_move: bool,
    pub reason: String,
    #[serde(deserialize_with = "or_empty")]
    pub servers: Vec<MoveServer>,
    #[serde(rename = "move")]
    pub current: Option<ChatMove>,
    pub moved: Option<MovedChat>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct MoveModel {
    pub id: String,
    pub provider: String,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct MoveProvider {
    pub name: String,
    pub display_name: String,
    #[serde(deserialize_with = "or_empty")]
    pub models: Vec<MoveModel>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct MoveOptions {
    pub model_available: bool,
    #[serde(deserialize_with = "or_empty")]
    pub providers: Vec<MoveProvider>,
}

/// The server answered with a refusal; `code` says which one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MoveRefused {
    pub status: u16,
    pub code: String,
    pub message: String,
}

impl std::fmt::Display for MoveRefused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for MoveRefused {}

/// The code of a refusal, or "" when the request failed in another way.
pub fn refusal_code(error: &anyhow::Error) -> &str {
    error
        .downcast_ref::<MoveRefused>()
        .map_or("", |refused| refused.code.as_str())
}

/// The text of a send the server refused because the chat moved or is moving.
/// Such an error carries the server's whole reply in its message.
pub fn chat_lock_text(error: &anyhow::Error) -> Option<String> {
    let message = error.to_string();
    let reply: Failure = serde_json::from_str(&message[message.find('{')?..]).ok()?;
    matches!(reply.code.as_str(), "chat_moved" | "chat_moving").then_some(reply.error)
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Failure {
    error: String,
    code: String,
}

#[derive(Deserialize)]
struct Data<T> {
    data: Option<T>,
}

/// A list the server left empty can arrive as null.
fn or_empty<'de, D, T>(from: D) -> std::result::Result<Vec<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Ok(Option::deserialize(from)?.unwrap_or_default())
}

async fn send<T: DeserializeOwned + Default + Send + 'static>(
    transport: &HttpTransport,
    method: Method,
    path: &str,
    build: impl FnOnce(RequestBuilder) -> RequestBuilder,
) -> Result<T> {
    let url = transport.url(path).await;
    let request = transport
        .client()
        .request(method, &url)
        .headers(transport.build_headers().await)
        .timeout(std::time::Duration::from_secs(45));
    let response = build(request)
        .send()
        .await
        .context("Could not reach the server.")?;
    let status = response.status();
    if !status.is_success() {
        let failure = transport
            .decode_json::<Failure>(response)
            .await
            .unwrap_or_default();
        return Err(anyhow::Error::new(MoveRefused {
            status: status.as_u16(),
            code: failure.code,
            message: if failure.error.is_empty() {
                format!("The server answered with {status}.")
            } else {
                failure.error
            },
        }));
    }
    transport
        .decode_json::<Data<T>>(response)
        .await
        .map(|reply| reply.data.unwrap_or_default())
}

/// None when the server does not have the route, or not the chat.
fn known<T>(answer: Result<T>) -> Result<Option<T>> {
    match answer {
        Err(error)
            if error
                .downcast_ref::<MoveRefused>()
                .is_some_and(|refused| refused.status == StatusCode::NOT_FOUND.as_u16()) =>
        {
            Ok(None)
        }
        answer => answer.map(Some),
    }
}

fn path(chat_id: &str) -> String {
    format!("/api/sessions/{}/move", urlencoding::encode(chat_id))
}

pub async fn move_status(transport: &HttpTransport, chat_id: &str) -> Result<Option<MoveStatus>> {
    known(send(transport, Method::GET, &path(chat_id), |r| r).await)
}

pub async fn move_options(
    transport: &HttpTransport,
    chat_id: &str,
    server_id: &str,
) -> Result<MoveOptions> {
    let path = format!(
        "{}/options?serverId={}",
        path(chat_id),
        urlencoding::encode(server_id)
    );
    send(transport, Method::GET, &path, |r| r).await
}

/// `model` only when the user picked another one for the new server.
pub async fn start_move(
    transport: &HttpTransport,
    chat_id: &str,
    server_id: &str,
    model: Option<&MoveModel>,
    confirm_large: bool,
) -> Result<ChatMove> {
    let mut body = serde_json::json!({ "serverId": server_id, "confirmLarge": confirm_large });
    if let Some(model) = model {
        body["provider"] = model.provider.clone().into();
        body["modelId"] = model.id.clone().into();
    }
    send(transport, Method::POST, &path(chat_id), |r| r.json(&body)).await
}

/// Cancel a move, or clear a failed one. The answer says "moved" when it had
/// already happened.
pub async fn cancel_move(transport: &HttpTransport, chat_id: &str) -> Result<Option<ChatMove>> {
    send(transport, Method::DELETE, &path(chat_id), |r| r).await
}

/// Make an old, moved chat usable again. `force` skips asking the other server.
pub async fn unlock_moved_chat(
    transport: &HttpTransport,
    chat_id: &str,
    force: bool,
) -> Result<()> {
    let path = format!("{}/unlock", path(chat_id));
    let _: serde_json::Value = send(transport, Method::POST, &path, |r| {
        r.json(&serde_json::json!({ "force": force }))
    })
    .await?;
    Ok(())
}

/// The old chats of this server that moved, deleted ones included. None when
/// the server is too old to move any.
pub async fn moved_chats(transport: &HttpTransport) -> Result<Option<Vec<MovedChat>>> {
    known(send(transport, Method::GET, "/api/sessions/moved", |r| r).await)
}
