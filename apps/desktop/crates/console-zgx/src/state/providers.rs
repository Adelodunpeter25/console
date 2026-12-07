use std::collections::HashMap;

use console_core::{Model, ProviderCatalogEntry};

use super::sessions::client;
use crate::server_config::ServerConfig;

pub async fn load_catalog(server: &ServerConfig) -> Result<Vec<ProviderCatalogEntry>, String> {
    client(server)
        .providers
        .list()
        .await
        .map_err(|error| error.to_string())
}

pub async fn load_models(server: &ServerConfig, provider: &str) -> Result<Vec<Model>, String> {
    client(server)
        .providers
        .get_models(provider)
        .await
        .map_err(|error| error.to_string())
}

pub fn display_name(catalog: &[ProviderCatalogEntry], name: &str) -> String {
    catalog
        .iter()
        .find(|entry| entry.name == name)
        .map(|entry| {
            if entry.display_name.is_empty() {
                entry.name.clone()
            } else {
                entry.display_name.clone()
            }
        })
        .unwrap_or_else(|| name.to_owned())
}

pub fn merge_live(
    catalog: &[ProviderCatalogEntry],
    live: &HashMap<String, Vec<Model>>,
) -> HashMap<String, Vec<Model>> {
    let mut merged = HashMap::new();
    for entry in catalog {
        let models = live
            .get(&entry.name)
            .cloned()
            .unwrap_or_else(|| entry.models.clone());
        merged.insert(entry.name.clone(), models);
    }
    merged
}
