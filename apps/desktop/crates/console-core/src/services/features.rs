//! The experimental features a server lets its apps turn on and off.

use super::egress::send_if_known;
use crate::utils::HttpTransport;
use anyhow::Result;
use reqwest::Method;
use serde::Deserialize;

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct ExperimentalFeature {
    pub id: String,
    pub name: String,
    pub description: String,
    pub enabled: bool,
}

#[derive(Deserialize)]
struct FeatureList {
    features: Option<Vec<ExperimentalFeature>>,
}

const PATH: &str = "/api/features";

/// None when the server is too old to list them.
pub async fn experimental_features(
    transport: &HttpTransport,
) -> Result<Option<Vec<ExperimentalFeature>>> {
    let list: Option<FeatureList> = send_if_known(transport, Method::GET, PATH, |r| r).await?;
    Ok(list.and_then(|list| list.features))
}

pub async fn set_experimental_feature(
    transport: &HttpTransport,
    id: &str,
    enabled: bool,
) -> Result<Option<Vec<ExperimentalFeature>>> {
    let list: Option<FeatureList> = send_if_known(transport, Method::PUT, PATH, |r| {
        r.json(&serde_json::json!({ "id": id, "enabled": enabled }))
    })
    .await?;
    Ok(list.and_then(|list| list.features))
}
