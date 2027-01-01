//! Pull request reads and merge: `/api/pull-requests/*`.

use crate::types::{
    ApiResponse, LinkedPullRequest, MergePullRequestResponse, PullRequestDetail,
    PullRequestFileDiffResponse, PullRequestFilesResponse, PullRequestListResponse,
    SessionPullRequestsResponse,
};
use crate::utils::HttpTransport;
use anyhow::{Context, Result, anyhow};
use serde::de::DeserializeOwned;

#[derive(Clone)]
pub struct PullRequestService {
    transport: HttpTransport,
}

impl PullRequestService {
    pub fn new(transport: HttpTransport) -> Self {
        Self { transport }
    }

    /// One page of the list. `scope` is mine | review | repo, `state` open |
    /// closed | merged; `repo` requires a project id and `draft` narrows to
    /// drafts or ready PRs. `cursor` is empty for the first page, else the
    /// previous page's cursor.
    pub async fn list(
        &self,
        scope: &str,
        state: &str,
        project_id: Option<&str>,
        draft: Option<bool>,
        cursor: Option<&str>,
    ) -> Result<PullRequestListResponse> {
        let mut endpoint = format!("/api/pull-requests?scope={scope}&state={state}");
        if let Some(project_id) = project_id {
            endpoint.push_str(&format!("&project_id={}", urlencoding::encode(project_id)));
        }
        if let Some(draft) = draft {
            endpoint.push_str(&format!("&draft={draft}"));
        }
        if let Some(cursor) = cursor.filter(|c| !c.is_empty()) {
            endpoint.push_str(&format!("&cursor={}", urlencoding::encode(cursor)));
        }
        self.get(&endpoint, "pull requests").await
    }

    pub async fn detail(&self, owner: &str, repo: &str, number: u32) -> Result<PullRequestDetail> {
        self.get(&Self::path(owner, repo, number, ""), "pull request")
            .await
    }

    /// One page of changed files. `cursor` is empty for the first page, else the
    /// previous page's cursor; the response says whether another follows.
    pub async fn files(
        &self,
        owner: &str,
        repo: &str,
        number: u32,
        cursor: Option<&str>,
    ) -> Result<PullRequestFilesResponse> {
        let tail = match cursor {
            Some(cursor) if !cursor.is_empty() => {
                format!("/files?cursor={}", urlencoding::encode(cursor))
            }
            _ => "/files".to_string(),
        };
        self.get(&Self::path(owner, repo, number, &tail), "changed files")
            .await
    }

    pub async fn file_diff(
        &self,
        owner: &str,
        repo: &str,
        number: u32,
        path: &str,
    ) -> Result<PullRequestFileDiffResponse> {
        let file = path
            .split('/')
            .map(|part| urlencoding::encode(part).into_owned())
            .collect::<Vec<_>>()
            .join("/");
        self.get(
            &Self::path(owner, repo, number, &format!("/files/{file}")),
            "diff",
        )
        .await
    }

    /// Live pull requests linked to a session.
    pub async fn session_pull_requests(
        &self,
        session_id: &str,
    ) -> Result<SessionPullRequestsResponse> {
        self.get(
            &format!(
                "/api/sessions/{}/pull-requests",
                urlencoding::encode(session_id)
            ),
            "session pull requests",
        )
        .await
    }

    /// Manually link an existing PR to a session.
    pub async fn link_pull_request(
        &self,
        session_id: &str,
        owner: &str,
        repo: &str,
        number: u32,
    ) -> Result<LinkedPullRequest> {
        let url = self
            .transport
            .url(&format!(
                "/api/sessions/{}/pull-requests",
                urlencoding::encode(session_id)
            ))
            .await;
        let response = self
            .transport
            .client()
            .post(url)
            .headers(self.transport.build_headers().await)
            .json(&serde_json::json!({"owner": owner, "repo": repo, "number": number}))
            .send()
            .await
            .context("Failed to link the pull request")?;
        Self::unwrap(
            self.transport.decode_json(response).await?,
            "link the pull request",
        )
    }

    /// Unlink a PR from a session. The server keeps a tombstone so branch
    /// discovery cannot silently add it back.
    pub async fn unlink_pull_request(
        &self,
        session_id: &str,
        owner: &str,
        repo: &str,
        number: u32,
    ) -> Result<()> {
        let url = self
            .transport
            .url(&format!(
                "/api/sessions/{}/pull-requests/{}/{}/{}",
                urlencoding::encode(session_id),
                urlencoding::encode(owner),
                urlencoding::encode(repo),
                number
            ))
            .await;
        let response = self
            .transport
            .client()
            .delete(url)
            .headers(self.transport.build_headers().await)
            .send()
            .await
            .context("Failed to unlink the pull request")?;
        let body: ApiResponse<serde_json::Value> = self
            .transport
            .decode_json(response)
            .await
            .context("Failed to unlink the pull request")?;
        Self::unwrap(body, "unlink the pull request").map(|_| ())
    }

    /// `expected_head` is the head SHA from the last read; GitHub refuses the
    /// merge with a 409 if the branch moved since.
    pub async fn merge(
        &self,
        owner: &str,
        repo: &str,
        number: u32,
        method: &str,
        expected_head: &str,
        delete_branch: bool,
    ) -> Result<MergePullRequestResponse> {
        let url = self
            .transport
            .url(&Self::path(owner, repo, number, "/merge"))
            .await;
        let response = self
            .transport
            .slow_client()
            .post(url)
            .headers(self.transport.build_headers().await)
            .json(&serde_json::json!({ "method": method, "expectedHead": expected_head, "deleteBranch": delete_branch }))
            .send()
            .await
            .context("Failed to merge the pull request")?;
        Self::unwrap(
            self.transport.decode_json(response).await?,
            "merge the pull request",
        )
    }

    /// Take a draft out of draft. The server answers with the refreshed detail,
    /// which callers re-read anyway, so only success is reported.
    pub async fn mark_ready(&self, owner: &str, repo: &str, number: u32) -> Result<()> {
        let url = self
            .transport
            .url(&Self::path(owner, repo, number, ""))
            .await;
        let response = self
            .transport
            .client()
            .patch(url)
            .headers(self.transport.build_headers().await)
            .json(&serde_json::json!({ "draft": false }))
            .send()
            .await
            .context("Failed to mark the pull request ready")?;
        let body: ApiResponse<serde_json::Value> = self.transport.decode_json(response).await?;
        Self::unwrap(body, "mark the pull request ready").map(|_| ())
    }

    fn path(owner: &str, repo: &str, number: u32, tail: &str) -> String {
        format!(
            "/api/pull-requests/{}/{}/{number}{tail}",
            urlencoding::encode(owner),
            urlencoding::encode(repo)
        )
    }

    async fn get<T: DeserializeOwned + Send + 'static>(
        &self,
        endpoint: &str,
        what: &str,
    ) -> Result<T> {
        let url = self.transport.url(endpoint).await;
        let response = self
            .transport
            .client()
            .get(url)
            .headers(self.transport.build_headers().await)
            .send()
            .await
            .with_context(|| format!("Failed to fetch {what}"))?;
        let body: ApiResponse<T> = self
            .transport
            .decode_json(response)
            .await
            .with_context(|| format!("Failed to parse {what}"))?;
        Self::unwrap(body, &format!("load {what}"))
    }

    fn unwrap<T>(body: ApiResponse<T>, action: &str) -> Result<T> {
        if body.success {
            body.data
                .ok_or_else(|| anyhow!("The server sent no data to {action}"))
        } else {
            Err(anyhow!(
                body.error.unwrap_or_else(|| format!("Failed to {action}"))
            ))
        }
    }
}
