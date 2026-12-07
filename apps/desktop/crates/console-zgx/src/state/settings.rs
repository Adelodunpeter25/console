use console_core::ConsoleSettings;

use super::sessions::client;
use crate::server_config::ServerConfig;

pub async fn load(server: &ServerConfig) -> Result<ConsoleSettings, String> {
    client(server)
        .settings
        .get()
        .await
        .map_err(|error| error.to_string())
}
