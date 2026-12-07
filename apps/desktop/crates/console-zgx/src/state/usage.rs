//! Usage/quota state and a per-session context snapshot cache.

use std::collections::HashMap;
use std::time::SystemTime;

use console_core::{ConsoleClient, ContextSnapshot, UsageReport};

#[derive(Clone, Debug, Default)]
pub struct UsageState {
    pub reports: Option<HashMap<String, Option<UsageReport>>>,
    pub loading: bool,
    pub last_fetched: Option<SystemTime>,
    pub context: HashMap<String, ContextSnapshot>,
}

impl UsageState {
    /// No-ops while a fetch is in flight. A failed fetch leaves the last
    /// reports in place, so the page does not read as "no usage data".
    pub async fn fetch_all(&mut self, client: &ConsoleClient) -> Result<(), String> {
        if self.loading {
            return Ok(());
        }
        self.loading = true;
        let result = client.usage.get_all().await;
        self.loading = false;

        match result {
            Ok(reports) => {
                self.reports = Some(reports);
                self.last_fetched = Some(SystemTime::now());
                Ok(())
            }
            Err(error) => Err(error.to_string()),
        }
    }

    /// Fetches one provider's report and merges it into the cached map.
    /// No-ops while another usage request is in flight.
    pub async fn fetch_provider(
        &mut self,
        client: &ConsoleClient,
        provider: &str,
    ) -> Result<(), String> {
        if self.loading {
            return Ok(());
        }
        self.loading = true;
        let result = client.usage.get_provider(provider).await;
        self.loading = false;

        match result {
            Ok(report) => {
                self.reports
                    .get_or_insert_with(HashMap::new)
                    .insert(provider.to_owned(), report);
                Ok(())
            }
            Err(error) => Err(error.to_string()),
        }
    }

    /// Single-shot estimate for a session. Live movement arrives separately
    /// through `contextUpdate` bus frames.
    pub async fn fetch_context(
        &mut self,
        client: &ConsoleClient,
        session_id: &str,
    ) -> Result<(), String> {
        if session_id.is_empty() {
            return Ok(());
        }
        let snapshot = client
            .sessions
            .get_context(session_id)
            .await
            .map_err(|error| error.to_string())?;
        self.context.insert(session_id.to_owned(), snapshot);
        Ok(())
    }

    pub fn report(&self, provider: &str) -> Option<&UsageReport> {
        self.reports.as_ref()?.get(provider)?.as_ref()
    }

    pub fn context_for(&self, session_id: &str) -> Option<&ContextSnapshot> {
        self.context.get(session_id)
    }
}
