//! In-app update state around `console_core::services::update`.

use console_core::services::update;

#[derive(Clone, Debug, Default, PartialEq)]
pub enum UpdateStatus {
    #[default]
    Idle,
    Checking,
    UpToDate,
    Available {
        build: u64,
    },
    Downloading(f32),
    Failed(String),
}

/// CI's run number, baked in at build time. None for local builds.
pub fn installed_build() -> Option<u64> {
    option_env!("CONSOLE_BUILD_NUMBER").and_then(|number| number.parse().ok())
}

#[derive(Clone, Debug, Default)]
pub struct UpdateState {
    pub status: UpdateStatus,
}

impl UpdateState {
    /// Returns the available build number, or None when there is no update
    /// or a check is already in flight. Failures are kept in `status`.
    pub async fn check(&mut self, installed_build: u64) -> Result<Option<u64>, String> {
        if matches!(
            self.status,
            UpdateStatus::Checking | UpdateStatus::Downloading(_)
        ) {
            return Ok(None);
        }
        self.status = UpdateStatus::Checking;

        match update::check(installed_build).await {
            Ok(Some(manifest)) => {
                self.status = UpdateStatus::Available {
                    build: manifest.build,
                };
                Ok(Some(manifest.build))
            }
            Ok(None) => {
                self.status = UpdateStatus::UpToDate;
                Ok(None)
            }
            Err(error) => {
                let message = format!("{error:#}");
                self.status = UpdateStatus::Failed(message.clone());
                Err(message)
            }
        }
    }

    /// Downloads and installs the update. `Ok(true)` means the caller should
    /// quit now so the helper can swap the running binary.
    pub async fn install(&mut self) -> Result<bool, String> {
        if !matches!(self.status, UpdateStatus::Available { .. }) {
            return Ok(false);
        }
        self.status = UpdateStatus::Downloading(0.0);

        let path = update::download(|progress| {
            self.status = UpdateStatus::Downloading(progress);
        })
        .await;
        let result = path.and_then(|archive| update::install_and_relaunch(&archive));

        match result {
            Ok(()) => Ok(true),
            Err(error) => {
                let message = format!("{error:#}");
                self.status = UpdateStatus::Failed(message.clone());
                Err(message)
            }
        }
    }
}
