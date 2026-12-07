//! Binary integration rows shown on the Integrations settings page.

use console_core::{ConsoleClient, IntegrationStatus};

#[derive(Clone, Debug, Default)]
pub struct IntegrationsState {
    pub rows: Vec<IntegrationStatus>,
    pub loading: bool,
    pub error: Option<String>,
}

impl IntegrationsState {
    /// Detection runs live on the server. A failed refresh keeps the last
    /// known rows, because blanking them reads as "everything uninstalled".
    pub async fn refresh(&mut self, client: &ConsoleClient) -> Result<(), String> {
        if self.loading {
            return Ok(());
        }
        self.loading = true;
        self.error = None;

        let result = client.integrations.list().await;
        self.loading = false;
        match result {
            Ok(rows) => {
                self.rows = rows;
                Ok(())
            }
            Err(error) => {
                let message = error.to_string();
                self.error = Some(message.clone());
                Err(message)
            }
        }
    }

    /// Installs one tool the server's official way. Refresh shares the busy
    /// flag: while an install runs, a refresh is inert.
    pub async fn install(&mut self, client: &ConsoleClient, id: &str) -> Result<(), String> {
        if self.loading {
            return Ok(());
        }
        self.loading = true;
        self.error = None;

        let result = client.integrations.install(id).await;
        self.loading = false;
        match result {
            Ok(rows) => {
                self.rows = rows;
                Ok(())
            }
            Err(error) => {
                let message = error.to_string();
                self.error = Some(message.clone());
                Err(message)
            }
        }
    }

    pub fn status_for(&self, id: &str) -> Option<&IntegrationStatus> {
        self.rows.iter().find(|row| row.id == id)
    }
}
