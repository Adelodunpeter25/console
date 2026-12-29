//! Whether the account's other servers may work on a server.

use super::egress::send_if_known;
use crate::utils::HttpTransport;
use anyhow::Result;
use reqwest::Method;
use serde::Deserialize;

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct RemoteAccessStatus {
    pub allow: bool,
    /// Whether commands from other servers are kept out of its login files.
    pub protected: bool,
}

const PATH: &str = "/api/remote-servers";

/// None while the server has the feature off, or is too old for it.
pub async fn remote_access(transport: &HttpTransport) -> Result<Option<RemoteAccessStatus>> {
    send_if_known(transport, Method::GET, PATH, |r| r).await
}

pub async fn set_remote_access(
    transport: &HttpTransport,
    allow: bool,
) -> Result<Option<RemoteAccessStatus>> {
    send_if_known(transport, Method::PUT, PATH, |r| {
        r.json(&serde_json::json!({ "allow": allow }))
    })
    .await
}
