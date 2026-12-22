use crate::types::*;
use crate::utils::HttpTransport;
use anyhow::{Context, Result, anyhow};

#[derive(Clone)]
pub struct GitService {
    transport: HttpTransport,
}

impl GitService {
    pub fn new(transport: HttpTransport) -> Self {
        Self { transport }
    }

    pub async fn get_status(&self, path: Option<&str>) -> Result<GitStatusSummary> {
        let mut url = self.transport.url("/api/git/status").await;
        if let Some(p) = path {
            url.push_str(&format!("?path={}", urlencoding::encode(p)));
        }

        let resp = self
            .transport
            .client()
            .get(&url)
            .headers(self.transport.build_headers().await)
            .send()
            .await
            .context("Failed to get git status")?;

        let body: ApiResponse<GitStatusSummary> = self
            .transport
            .decode_json(resp)
            .await
            .context("Failed to parse git status response")?;
        if body.success {
            body.data
                .ok_or_else(|| anyhow!("Git status data is missing"))
        } else {
            Err(anyhow!(
                body.error
                    .unwrap_or_else(|| "Failed to get git status".into())
            ))
        }
    }

    /// Live git status via GET /api/git/status/watch SSE.
    /// Mirrors FsService::watch_events: same transport/headers/eventsource
    /// standard, filtering `gitStatus` frames into GitStatusSummary.
    /// Falls back to one-shot get_status when the server lacks the route.
    pub async fn watch_status(
        &self,
        path: &str,
    ) -> Result<std::pin::Pin<Box<dyn futures_util::Stream<Item = Result<GitStatusSummary>> + Send>>>
    {
        use eventsource_stream::Eventsource;
        use futures_util::StreamExt;

        let url = format!(
            "{}/api/git/status/watch?path={}",
            self.transport.url("").await,
            urlencoding::encode(path)
        );
        let resp = self
            .transport
            .client()
            .get(&url)
            .headers(self.transport.build_headers().await)
            .send()
            .await
            .context("Failed to connect to git status watch SSE stream")?;
        if !resp.status().is_success() {
            return Err(crate::utils::http_transport::HttpStatusError(resp.status()).into());
        }

        let stream = crate::utils::sse_reader::live_bytes(resp)
            .eventsource()
            .filter_map(|item| async {
                match item {
                    Ok(event) if event.event == "gitStatus" => {
                        serde_json::from_str::<GitStatusSummary>(&event.data)
                            .ok()
                            .map(Ok)
                    }
                    _ => None,
                }
            });

        Ok(Box::pin(stream))
    }

    /// Live commit history via GET /api/git/log/watch SSE.
    ///
    /// The server pushes page 1 on subscribe and again on every commit, so the
    /// picker never needs a refresh. Later pages and searches stay one-shot
    /// reads: the stream announces "the top changed", it does not page.
    pub async fn watch_commits(
        &self,
        path: &str,
    ) -> Result<
        std::pin::Pin<Box<dyn futures_util::Stream<Item = Result<GitCommitsResponse>> + Send>>,
    > {
        use eventsource_stream::Eventsource;
        use futures_util::StreamExt;

        let url = format!(
            "{}/api/git/log/watch?path={}&limit={}",
            self.transport.url("").await,
            urlencoding::encode(path),
            crate::types::COMMIT_PAGE_SIZE
        );
        let resp = self
            .transport
            .client()
            .get(&url)
            .headers(self.transport.build_headers().await)
            .send()
            .await
            .context("Failed to connect to git log watch SSE stream")?;
        if !resp.status().is_success() {
            return Err(crate::utils::http_transport::HttpStatusError(resp.status()).into());
        }

        let stream = crate::utils::sse_reader::live_bytes(resp)
            .eventsource()
            .filter_map(|item| async {
                match item {
                    Ok(event) if event.event == "gitCommits" => {
                        serde_json::from_str::<GitCommitsResponse>(&event.data)
                            .ok()
                            .map(Ok)
                    }
                    _ => None,
                }
            });

        Ok(Box::pin(stream))
    }

    /// The working-tree diff, or one commit patch when `commit` is set.
    pub async fn get_diff(
        &self,
        repo_path: Option<&str>,
        file_path: Option<&str>,
        commit: Option<&str>,
    ) -> Result<GitDiffResponse> {
        let mut url = self.transport.url("/api/git/diff").await;
        let mut params = Vec::new();
        if let Some(r) = repo_path {
            params.push(format!("cwd={}", urlencoding::encode(r)));
        }
        if let Some(f) = file_path {
            params.push(format!("path={}", urlencoding::encode(f)));
        }
        // The server resolves a commit against a repo; without one it would
        // silently fall back to the working tree and show the wrong patch.
        if let Some(c) = commit.filter(|c| !c.is_empty() && repo_path.is_some()) {
            params.push(format!("commit={}", urlencoding::encode(c)));
        }
        if !params.is_empty() {
            url.push('?');
            url.push_str(&params.join("&"));
        }

        let resp = self
            .transport
            .client()
            .get(&url)
            .headers(self.transport.build_headers().await)
            .send()
            .await
            .context("Failed to get git diff")?;

        let body: ApiResponse<GitDiffResponse> = self
            .transport
            .decode_json(resp)
            .await
            .context("Failed to parse git diff response")?;
        if body.success {
            body.data.ok_or_else(|| anyhow!("Git diff data is missing"))
        } else {
            Err(anyhow!(
                body.error
                    .unwrap_or_else(|| "Failed to get git diff".into())
            ))
        }
    }

    /// One page of HEAD history, newest first.
    ///
    /// `before` is the sha to resume from (the server explains why it is a sha
    /// and not an offset); `query` filters by commit message. Absent values are
    /// simply omitted, so the tip read and a search share one call.
    pub async fn log(
        &self,
        repo_path: &str,
        limit: usize,
        before: Option<&str>,
        query: Option<&str>,
    ) -> Result<GitCommitsResponse> {
        let mut params = vec![
            format!("path={}", urlencoding::encode(repo_path)),
            format!("limit={limit}"),
        ];
        if let Some(before) = before {
            params.push(format!("before={}", urlencoding::encode(before)));
        }
        if let Some(query) = query.filter(|q| !q.trim().is_empty()) {
            params.push(format!("q={}", urlencoding::encode(query)));
        }
        let url = format!(
            "{}/api/git/log?{}",
            self.transport.url("").await,
            params.join("&")
        );
        let resp = self
            .transport
            .client()
            .get(&url)
            .headers(self.transport.build_headers().await)
            .send()
            .await
            .context("Failed to list git commits")?;
        let body: ApiResponse<GitCommitsResponse> = self
            .transport
            .decode_json(resp)
            .await
            .context("Failed to parse git commits response")?;
        if body.success {
            body.data
                .ok_or_else(|| anyhow!("Git commits data is missing"))
        } else {
            Err(anyhow!(
                body.error
                    .unwrap_or_else(|| "Failed to list git commits".into())
            ))
        }
    }

    /// The files one commit touched, with numstat counts.
    pub async fn commit_files(&self, repo_path: &str, sha: &str) -> Result<GitCommitFilesResponse> {
        let url = format!(
            "{}/api/git/commit-files?path={}&commit={}",
            self.transport.url("").await,
            urlencoding::encode(repo_path),
            urlencoding::encode(sha)
        );
        let resp = self
            .transport
            .client()
            .get(&url)
            .headers(self.transport.build_headers().await)
            .send()
            .await
            .context("Failed to list commit files")?;
        let body: ApiResponse<GitCommitFilesResponse> = self
            .transport
            .decode_json(resp)
            .await
            .context("Failed to parse commit files response")?;
        if body.success {
            body.data
                .ok_or_else(|| anyhow!("Commit files data is missing"))
        } else {
            Err(anyhow!(
                body.error
                    .unwrap_or_else(|| "Failed to list commit files".into())
            ))
        }
    }

    pub async fn list_branches(&self, path: Option<&str>) -> Result<GitBranchesResponse> {
        let mut url = self.transport.url("/api/git/branches").await;
        if let Some(p) = path {
            url.push_str(&format!("?path={}", urlencoding::encode(p)));
        }

        let resp = self
            .transport
            .client()
            .get(&url)
            .headers(self.transport.build_headers().await)
            .send()
            .await
            .context("Failed to list git branches")?;

        let body: ApiResponse<GitBranchesResponse> = self
            .transport
            .decode_json(resp)
            .await
            .context("Failed to parse git branches response")?;
        if body.success {
            body.data
                .ok_or_else(|| anyhow!("Git branches data is missing"))
        } else {
            Err(anyhow!(
                body.error
                    .unwrap_or_else(|| "Failed to list git branches".into())
            ))
        }
    }

    pub async fn checkout_branch(&self, path: Option<&str>, branch: &str) -> Result<()> {
        let url = self.transport.url("/api/git/checkout").await;
        // Canonical bytes match the old hand-built object. None path
        // encodes as "" and is rejected server-side, as before.
        let payload = crate::types::GitCheckoutRequest {
            path: path.unwrap_or_default().to_string(),
            branch: branch.to_string(),
        };

        let resp = self
            .transport
            .slow_client()
            .post(&url)
            .headers(self.transport.build_headers().await)
            .json(&payload)
            .send()
            .await
            .context("Failed to checkout git branch")?;

        let body: ApiResponse<serde_json::Value> = self
            .transport
            .decode_json(resp)
            .await
            .context("Failed to parse checkout response")?;
        if body.success {
            Ok(())
        } else {
            Err(anyhow!(
                body.error
                    .unwrap_or_else(|| "Failed to checkout branch".into())
            ))
        }
    }
}
