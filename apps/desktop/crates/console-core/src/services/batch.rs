//! `POST /api/batch`: several GETs in one round trip. An older server has no
//! such route, and callers then send the requests one by one.

use crate::types::ApiResponse;
use crate::utils::http_transport::HttpStatusError;
use crate::utils::{HttpTransport, decode_json_bytes};
use anyhow::{Context, Result, anyhow};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::sync::{Mutex, OnceLock};

/// The most requests the server takes in one batch.
pub const MAX_BATCH: usize = 32;

/// One reply of a batch, in the order the paths were given.
#[derive(Clone, Debug, Deserialize)]
pub struct BatchReply {
    pub status: u16,
    #[serde(default)]
    pub body: serde_json::Value,
}

impl BatchReply {
    pub fn is_success(&self) -> bool {
        (200..300).contains(&self.status)
    }

    /// The body as the raw JSON the route answers with.
    pub async fn json<T: DeserializeOwned + Send + 'static>(self) -> Result<T> {
        let bytes = serde_json::to_vec(&self.body)?;
        decode_json_bytes(bytes).await
    }

    /// The `data` of a `{success, data, error}` reply, read the way the
    /// single-request services read it.
    pub async fn data<T: DeserializeOwned + Default + Send + 'static>(self) -> Result<T> {
        let status = self.status;
        if self.body.is_null() {
            return Err(status_error(status));
        }
        let body: ApiResponse<T> = self.json().await?;
        if body.success {
            Ok(body.data.unwrap_or_default())
        } else {
            Err(match body.error {
                Some(error) => anyhow!(error),
                None => status_error(status),
            })
        }
    }
}

impl BatchReply {
    /// [`Self::json`] for a route that answers 404 while its feature is off.
    pub async fn json_if_found<T: DeserializeOwned + Send + 'static>(self) -> Result<Option<T>> {
        match self.found()? {
            Some(reply) => reply.json().await.map(Some),
            None => Ok(None),
        }
    }

    /// [`Self::data`] for a route that answers 404 while its feature is off.
    pub async fn data_if_found<T: DeserializeOwned + Default + Send + 'static>(
        self,
    ) -> Result<Option<T>> {
        match self.found()? {
            Some(reply) => reply.data().await.map(Some),
            None => Ok(None),
        }
    }

    fn found(self) -> Result<Option<Self>> {
        match self.status {
            404 => Ok(None),
            _ if self.is_success() => Ok(Some(self)),
            status => Err(status_error(status)),
        }
    }
}

fn status_error(status: u16) -> anyhow::Error {
    match reqwest::StatusCode::from_u16(status) {
        Ok(code) => anyhow::Error::new(HttpStatusError(code)),
        Err(_) => anyhow!("Server responded with status {status}."),
    }
}

/// Servers found to have no batch route, by address, so each batch after the
/// first does not pay a wasted round trip to learn it again.
fn unsupported() -> &'static Mutex<HashSet<String>> {
    static SERVERS: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    SERVERS.get_or_init(Default::default)
}

#[derive(Serialize)]
struct Request<'a> {
    path: &'a str,
}

#[derive(Deserialize, Default)]
struct Replies {
    #[serde(default)]
    responses: Vec<BatchReply>,
}

/// GET every path in one request. None when the server is too old for it.
/// More than [`MAX_BATCH`] paths go out as several batches at once.
pub async fn batch_get(transport: &HttpTransport, paths: &[String]) -> Result<Option<Vec<BatchReply>>> {
    if paths.is_empty() {
        return Ok(Some(Vec::new()));
    }
    let base = transport.base_url().await;
    if unsupported().lock().is_ok_and(|servers| servers.contains(&base)) {
        return Ok(None);
    }
    let chunks = paths.chunks(MAX_BATCH).map(|chunk| send(transport, &base, chunk));
    let mut replies = Vec::with_capacity(paths.len());
    for chunk in futures_util::future::join_all(chunks).await {
        match chunk? {
            Some(part) => replies.extend(part),
            None => return Ok(None),
        }
    }
    Ok(Some(replies))
}

async fn send(transport: &HttpTransport, base: &str, paths: &[String]) -> Result<Option<Vec<BatchReply>>> {
    let url = transport.url("/api/batch").await;
    let requests: Vec<Request> = paths.iter().map(|path| Request { path }).collect();
    let resp = transport
        .client()
        .post(&url)
        .headers(transport.build_headers().await)
        .json(&serde_json::json!({ "requests": requests }))
        .send()
        .await
        .context("Failed to send batch request")?;
    if matches!(
        resp.status(),
        reqwest::StatusCode::NOT_FOUND | reqwest::StatusCode::METHOD_NOT_ALLOWED
    ) {
        if let Ok(mut servers) = unsupported().lock() {
            servers.insert(base.to_string());
        }
        return Ok(None);
    }
    if !resp.status().is_success() {
        return Err(anyhow::Error::new(HttpStatusError(resp.status())));
    }
    let body: ApiResponse<Replies> = transport
        .decode_json(resp)
        .await
        .context("Failed to parse batch response")?;
    let replies = body.data.unwrap_or_default().responses;
    if !body.success || replies.len() != paths.len() {
        return Err(anyhow!(body.error.unwrap_or_else(|| "Batch request failed".into())));
    }
    Ok(Some(replies))
}
