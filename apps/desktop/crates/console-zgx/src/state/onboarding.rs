//! First-run setup state. Only dismissal is stored; setup completeness is
//! always read from the server, so deleting a project makes the step unmet
//! again without bringing a dismissed panel back.

use console_core::ConsoleClient;
use futures_util::join;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SetupStatus {
    pub has_project: bool,
    pub has_provider: bool,
    pub has_github: bool,
}

impl SetupStatus {
    pub fn is_complete(self) -> bool {
        self.has_project && self.has_provider && self.has_github
    }
}

#[derive(Clone, Debug, Default)]
pub struct OnboardingState {
    pub seen: bool,
    pub server_id: Option<String>,
    pub status: SetupStatus,
    pub loading: bool,
}

impl OnboardingState {
    /// Reads all three signals concurrently. A complete server is left
    /// eligible for future checks, so losing a credential brings the panel
    /// back; only an explicit dismissal stops it permanently.
    pub async fn refresh(&mut self, client: &ConsoleClient, server_id: Option<&str>) {
        if self.seen {
            self.server_id = None;
            return;
        }
        self.loading = true;

        let (projects, providers, github) = join!(
            client.projects.list(),
            client.auth.provider_credentials(),
            client.auth.github_status(),
        );
        let status = SetupStatus {
            has_project: projects.map(|list| !list.is_empty()).unwrap_or(false),
            has_provider: providers
                .map(|statuses| {
                    statuses
                        .providers
                        .values()
                        .any(|status| status.configured == Some(true))
                })
                .unwrap_or(false),
            has_github: github
                .map(|status| status.connected == Some(true))
                .unwrap_or(false),
        };

        if status.is_complete() {
            self.server_id = None;
        } else {
            self.server_id = server_id.map(str::to_owned);
            self.status = status;
        }
        self.loading = false;
    }

    pub fn should_show(&self, server_id: &str) -> bool {
        !self.seen
            && !self.loading
            && self.server_id.as_deref() == Some(server_id)
            && !self.status.is_complete()
    }

    /// Never show the panel again. Persistence is the caller's job.
    pub fn dismiss(&mut self) {
        self.server_id = None;
        self.seen = true;
    }
}
