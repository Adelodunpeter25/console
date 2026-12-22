//! A server's own build: whether a newer one is published, and asking it to
//! install it.

use crate::utils::HttpTransport;
use anyhow::{Context, Result, anyhow};
use serde::Deserialize;

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
pub struct ServerUpdate {
    /// disabled, unknown, up_to_date, available, updating or failed.
    pub state: String,
    #[serde(default)]
    pub latest: String,
}

/// `apply` asks the server to update; otherwise it only reports.
pub async fn server_update(transport: &HttpTransport, apply: bool) -> Result<ServerUpdate> {
    let url = transport.url("/api/update").await;
    let request = if apply {
        transport.client().post(&url)
    } else {
        transport.client().get(&url)
    };
    let response = request
        .headers(transport.build_headers().await)
        .send()
        .await
        .context("Could not reach the server.")?;
    if response.status() == reqwest::StatusCode::NOT_FOUND {
        return Err(anyhow!(
            "Run console upgrade on this server once to update it from here."
        ));
    }
    if !response.status().is_success() {
        return Err(anyhow::Error::new(crate::http_transport::HttpStatusError(
            response.status(),
        )));
    }
    transport.decode_json(response).await
}
