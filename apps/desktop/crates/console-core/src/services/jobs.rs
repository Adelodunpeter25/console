//! Work that can outlast a request. `?async=1` makes the server answer with a
//! job id and carry on by itself, so a lost connection or a closed window does
//! not stop it; the outcome is the reply the plain request would have given.

use crate::signals;
use crate::types::ApiResponse;
use crate::utils::HttpTransport;
use anyhow::{Context, Result, anyhow};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use std::time::{Duration, Instant};

const RECHECK_MIN: Duration = Duration::from_secs(2);
const RECHECK_MAX: Duration = Duration::from_secs(15);
const CHECK_TIMEOUT: Duration = Duration::from_secs(20);
/// How long the server may stay out of reach before waiting is given up.
const UNREACHABLE_LIMIT: Duration = Duration::from_secs(10 * 60);

/// How far a job is; `percent` is `None` when the server cannot say.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct JobProgress {
    pub percent: Option<u32>,
    pub message: String,
}

#[derive(Deserialize)]
struct JobSnapshot {
    state: String,
    #[serde(default)]
    message: String,
    #[serde(default)]
    percent: Option<u32>,
    #[serde(default)]
    status: Option<u16>,
    #[serde(default)]
    response: Option<Value>,
}

impl HttpTransport {
    /// Decode the reply to a `?async=1` request, waiting for the job it names.
    /// An older server answers directly; that reply passes through.
    pub async fn job_reply<T>(
        &self,
        response: reqwest::Response,
        on_progress: impl FnMut(JobProgress),
    ) -> Result<(reqwest::StatusCode, ApiResponse<T>)>
    where
        T: DeserializeOwned,
    {
        let mut status = response.status();
        let mut body: Value = self.decode_json(response).await?;
        if let Some(id) = body.get("job").and_then(Value::as_str) {
            let id = id.to_string();
            (status, body) = self.await_job(&id, on_progress).await?;
        }
        let reply = serde_json::from_value(body).context("Failed to decode JSON response")?;
        Ok((status, reply))
    }

    async fn await_job(
        &self,
        id: &str,
        mut on_progress: impl FnMut(JobProgress),
    ) -> Result<(reqwest::StatusCode, Value)> {
        let key = signals::job(id);
        let mut recheck = RECHECK_MIN;
        let mut unreachable_since: Option<Instant> = None;
        loop {
            let seen = signals::count(&key);
            match self.job_snapshot(id).await {
                Ok(reply) => {
                    unreachable_since = None;
                    let job = reply.data.ok_or_else(|| {
                        anyhow!(
                            reply
                                .error
                                .unwrap_or_else(|| "The server lost track of this job.".into())
                        )
                    })?;
                    if job.state == "done" {
                        let status = job
                            .status
                            .and_then(|code| reqwest::StatusCode::from_u16(code).ok())
                            .unwrap_or(reqwest::StatusCode::OK);
                        return Ok((status, job.response.unwrap_or_default()));
                    }
                    on_progress(JobProgress {
                        percent: job.percent,
                        message: job.message,
                    });
                }
                // The job keeps running while this device is offline.
                Err(error) => {
                    let since = *unreachable_since.get_or_insert_with(Instant::now);
                    if since.elapsed() > UNREACHABLE_LIMIT {
                        return Err(error);
                    }
                }
            }
            signals::wait_for_change(&key, seen, recheck).await;
            recheck = (recheck * 2).min(RECHECK_MAX);
        }
    }

    async fn job_snapshot(&self, id: &str) -> Result<ApiResponse<JobSnapshot>> {
        let url = self.url(&format!("/api/jobs/{id}")).await;
        let response = self
            .client()
            .get(&url)
            .headers(self.build_headers().await)
            .timeout(CHECK_TIMEOUT)
            .send()
            .await
            .context("Failed to check on the job")?;
        self.decode_json(response).await
    }
}
