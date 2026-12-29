//! Which internet connection a server's browsers use.

use crate::utils::HttpTransport;
use anyhow::{Context, Result, anyhow};
use reqwest::{Method, RequestBuilder};
use serde::Deserialize;
use serde::de::DeserializeOwned;

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
pub struct EgressPeer {
    pub id: String,
    pub name: String,
    pub share: bool,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
pub struct EgressStatus {
    pub share: bool,
    /// Server the agent's browser goes through; empty is direct.
    pub via: String,
    /// The same for the browser panel of a desktop app on that machine.
    #[serde(default)]
    pub panel: String,
    /// Go direct while the chosen server is offline. None from a server too
    /// old to do it.
    pub fallback: Option<bool>,
    /// True while that is happening.
    #[serde(default)]
    pub offline: bool,
    pub peers: Vec<EgressPeer>,
}

#[derive(Deserialize)]
struct Address {
    ip: String,
}

#[derive(Deserialize)]
struct Proxy {
    url: String,
}

#[derive(Deserialize)]
struct Failure {
    error: String,
}

/// None when the server does not have this route.
pub(super) async fn send_if_known<T: DeserializeOwned + Send + 'static>(
    transport: &HttpTransport,
    method: Method,
    path: &str,
    build: impl FnOnce(RequestBuilder) -> RequestBuilder,
) -> Result<Option<T>> {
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
    if response.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }
    if !response.status().is_success() {
        let status = response.status();
        return Err(match transport.decode_json::<Failure>(response).await {
            Ok(failure) => anyhow!(failure.error),
            Err(_) => anyhow!("The server answered with {status}."),
        });
    }
    transport.decode_json(response).await.map(Some)
}

async fn send<T: DeserializeOwned + Send + 'static>(
    transport: &HttpTransport,
    method: Method,
    path: &str,
    build: impl FnOnce(RequestBuilder) -> RequestBuilder,
) -> Result<T> {
    send_if_known(transport, method, path, build)
        .await?
        .ok_or_else(|| anyhow!("Update this server to change its internet settings."))
}

pub async fn egress_status(transport: &HttpTransport) -> Result<EgressStatus> {
    send(transport, Method::GET, "/api/egress", |r| r).await
}

/// `change` holds only the settings to replace: share, via, panel or fallback.
pub async fn update_egress(
    transport: &HttpTransport,
    change: serde_json::Value,
) -> Result<EgressStatus> {
    send(transport, Method::PUT, "/api/egress", |r| r.json(&change)).await
}

/// The address websites see from the agent's browser.
pub async fn test_egress(transport: &HttpTransport) -> Result<String> {
    let address: Address = send(transport, Method::POST, "/api/egress/test", |r| r).await?;
    Ok(address.ip)
}

pub async fn panel_proxy(transport: &HttpTransport) -> Result<String> {
    let proxy: Proxy = send(transport, Method::POST, "/api/egress/panel-proxy", |r| r).await?;
    Ok(proxy.url)
}
