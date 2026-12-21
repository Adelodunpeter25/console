use crate::types::*;
use crate::utils::{HttpTransport, SseStreamReader};
use anyhow::{Context, Result, anyhow};
use futures_util::StreamExt;
use std::pin::Pin;

/// One agent run event with the hub sequence it arrived under (`id:` line).
/// The sequence is the resume cursor for `?since=` on a reconnect.
#[derive(Clone, Debug)]
pub struct RunStreamItem {
    pub seq: Option<u64>,
    pub event: AgentSessionEvent,
}

/// Agent run events as one owned stream type.
pub type RunEventStream = Pin<Box<dyn futures_util::Stream<Item = Result<RunStreamItem>> + Send>>;

#[derive(Clone)]
pub struct RunService {
    transport: HttpTransport,
}

impl RunService {
    pub fn new(transport: HttpTransport) -> Self {
        Self { transport }
    }

    pub async fn abort(&self, session_id: &str) -> Result<()> {
        let url = self
            .transport
            .url(&format!("/api/sessions/{}/abort", session_id))
            .await;
        let resp = self
            .transport
            .client()
            .post(&url)
            .headers(self.transport.build_headers().await)
            .send()
            .await
            .context("Failed to abort run")?;

        let body: ApiResponse<serde_json::Value> = self
            .transport
            .decode_json(resp)
            .await
            .context("Failed to parse abort response")?;
        if body.success {
            Ok(())
        } else {
            Err(anyhow!(
                body.error.unwrap_or_else(|| "Failed to abort run".into())
            ))
        }
    }

    /// Upload a large pasted block; the server stores it as a session paste
    /// file and returns the path the composer inserts as a mention.
    pub async fn create_paste(&self, session_id: &str, text: &str) -> Result<PasteResult> {
        let url = self
            .transport
            .url(&format!("/api/sessions/{}/pastes", session_id))
            .await;
        let resp = self
            .transport
            .client()
            .post(&url)
            .headers(self.transport.build_headers().await)
            .json(&CreatePasteDto {
                text: text.to_string(),
            })
            .send()
            .await
            .context("Failed to upload pasted text")?;

        let body: ApiResponse<PasteResult> = self
            .transport
            .decode_json(resp)
            .await
            .context("Failed to parse paste response")?;
        if body.success {
            body.data.ok_or_else(|| anyhow!("Paste data is missing"))
        } else {
            Err(anyhow!(
                body.error
                    .unwrap_or_else(|| "Failed to store pasted text".into())
            ))
        }
    }

    /// Upload one generic composer file (any type, up to the server's
    /// 50 MB cap); the server stores it under the session's uploads dir and
    /// returns the path the composer inserts as a mention.
    pub async fn create_upload(
        &self,
        session_id: &str,
        file_name: &str,
        bytes: Vec<u8>,
    ) -> Result<UploadResult> {
        let url = self
            .transport
            .url(&format!("/api/sessions/{}/uploads", session_id))
            .await;
        let part = reqwest::multipart::Part::bytes(bytes).file_name(file_name.to_string());
        let form = reqwest::multipart::Form::new().part("file", part);
        // See SttService::transcribe: the shared JSON Content-Type must
        // not precede the multipart one or the server misses the file.
        let mut headers = self.transport.build_headers().await;
        headers.remove(reqwest::header::CONTENT_TYPE);
        let resp = self
            .transport
            .client()
            .post(&url)
            .headers(headers)
            .multipart(form)
            .send()
            .await
            .context("Failed to upload file")?;

        let body: ApiResponse<UploadResult> = self
            .transport
            .decode_json(resp)
            .await
            .context("Failed to parse upload response")?;
        if body.success {
            body.data.ok_or_else(|| anyhow!("Upload data is missing"))
        } else {
            Err(anyhow!(
                body.error
                    .unwrap_or_else(|| "Failed to store uploaded file".into())
            ))
        }
    }

    /// Drop one uploaded file (a removed composer chip) so it does not wait
    /// for the server's sweeper.
    pub async fn delete_upload(&self, session_id: &str, path: &str) -> Result<()> {
        let url = self
            .transport
            .url(&format!("/api/sessions/{}/uploads", session_id))
            .await;
        let resp = self
            .transport
            .client()
            .delete(&url)
            .headers(self.transport.build_headers().await)
            .json(&serde_json::json!({ "path": path }))
            .send()
            .await
            .context("Failed to delete upload")?;
        let body: ApiResponse<serde_json::Value> = self
            .transport
            .decode_json(resp)
            .await
            .context("Failed to parse delete upload response")?;
        if body.success {
            Ok(())
        } else {
            Err(anyhow!(
                body.error
                    .unwrap_or_else(|| "Failed to delete upload".into())
            ))
        }
    }

    /// Send one raw chunk of a chunked upload. `upload_id` is `None` on the
    /// first chunk; the response carries the id every chunk after. The final
    /// chunk (received == total) returns the stored path in `path`.
    pub async fn create_upload_chunk(
        &self,
        session_id: &str,
        upload_id: Option<&str>,
        file_name: &str,
        total: u64,
        chunk: Vec<u8>,
    ) -> Result<UploadChunkResult> {
        let url = self
            .transport
            .url(&format!("/api/sessions/{}/uploads/chunks", session_id))
            .await;
        let mut request = self
            .transport
            .client()
            .post(&url)
            .headers(self.transport.build_headers().await)
            .header("X-Upload-Name", file_name)
            .header("X-Upload-Total", total.to_string())
            .body(chunk);
        if let Some(id) = upload_id {
            request = request.header("X-Upload-Id", id);
        }
        let resp = request.send().await.context("Failed to upload file")?;

        let body: ApiResponse<UploadChunkResult> = self
            .transport
            .decode_json(resp)
            .await
            .context("Failed to parse upload response")?;
        if body.success {
            body.data.ok_or_else(|| anyhow!("Upload data is missing"))
        } else {
            Err(anyhow!(
                body.error
                    .unwrap_or_else(|| "Failed to store uploaded file".into())
            ))
        }
    }

    pub async fn answer_question(
        &self,
        session_id: &str,
        payload: AnswerQuestionDto,
    ) -> Result<()> {
        let url = self
            .transport
            .url(&format!("/api/sessions/{}/answer", session_id))
            .await;
        let resp = self
            .transport
            .client()
            .post(&url)
            .headers(self.transport.build_headers().await)
            .json(&payload)
            .send()
            .await
            .context("Failed to answer question")?;

        let body: ApiResponse<serde_json::Value> = self
            .transport
            .decode_json(resp)
            .await
            .context("Failed to parse answer response")?;
        if body.success {
            Ok(())
        } else {
            Err(anyhow!(
                body.error
                    .unwrap_or_else(|| "Failed to answer question".into())
            ))
        }
    }

    /// Start a run and stream its events over SSE.
    ///
    /// Returns an owned stream so the transport switch in
    /// [`crate::services::Transport`] can hand back either transport's stream
    /// under one `'static` type.
    pub async fn stream_prompt(
        &self,
        session_id: &str,
        payload: RunPromptDto,
    ) -> Result<RunEventStream> {
        let url = self
            .transport
            .url(&format!("/api/sessions/{}/run", session_id))
            .await;
        let resp = self
            .transport
            .client()
            .post(&url)
            .headers(self.transport.build_headers().await)
            .json(&payload)
            .send()
            .await
            .context("Failed to initiate agent run stream")?;

        if !resp.status().is_success() {
            let err_text = resp.text().await.unwrap_or_default();
            return Err(anyhow!("Run failed with status: {}", err_text));
        }

        Ok(Box::pin(SseStreamReader::parse_run_stream(resp).map(
            |item| item.map(|(seq, event)| RunStreamItem { seq, event }),
        )))
    }

    /// Attach to a run in flight and stream its events over SSE. Returns an
    /// owned stream — see [`Self::stream_prompt`].
    pub async fn attach_run_stream(
        &self,
        session_id: &str,
        since: Option<u64>,
    ) -> Result<RunEventStream> {
        let path = if let Some(seq) = since {
            format!("/api/sessions/{}/run/stream?since={}", session_id, seq)
        } else {
            format!("/api/sessions/{}/run/stream", session_id)
        };
        let url = self.transport.url(&path).await;
        let resp = self
            .transport
            .client()
            .get(&url)
            .headers(self.transport.build_headers().await)
            .send()
            .await
            .context("Failed to attach to agent run stream")?;

        if !resp.status().is_success() {
            let status = resp.status();
            let err_text = resp.text().await.unwrap_or_default();
            return Err(anyhow!(
                "Attach stream failed with status {}: {}",
                status,
                err_text
            ));
        }

        Ok(Box::pin(SseStreamReader::parse_run_stream(resp).map(
            |item| item.map(|(seq, event)| RunStreamItem { seq, event }),
        )))
    }

    pub async fn queue_prompt(
        &self,
        session_id: &str,
        payload: RunPromptDto,
    ) -> Result<QueuedPrompt> {
        let url = self
            .transport
            .url(&format!("/api/sessions/{}/queue", session_id))
            .await;
        let resp = self
            .transport
            .client()
            .post(&url)
            .headers(self.transport.build_headers().await)
            .json(&payload)
            .send()
            .await
            .context("Failed to queue prompt")?;

        let body: ApiResponse<QueuedPrompt> = self
            .transport
            .decode_json(resp)
            .await
            .context("Failed to parse queue prompt response")?;
        if body.success {
            body.data
                .ok_or_else(|| anyhow!("Queue prompt response missing data"))
        } else {
            Err(anyhow!(
                body.error
                    .unwrap_or_else(|| "Failed to queue prompt".into())
            ))
        }
    }

    /// Remove one queued prompt; true when it was queued.
    pub async fn delete_queued_prompt(&self, session_id: &str, queue_id: &str) -> Result<bool> {
        let url = self
            .transport
            .url(&format!("/api/sessions/{}/queue/{}", session_id, queue_id))
            .await;
        let resp = self
            .transport
            .client()
            .delete(&url)
            .headers(self.transport.build_headers().await)
            .send()
            .await
            .context("Failed to delete queued prompt")?;

        let body: ApiResponse<serde_json::Value> = self
            .transport
            .decode_json(resp)
            .await
            .context("Failed to parse delete queued prompt response")?;
        if body.success {
            Ok(body
                .data
                .and_then(|v| v.get("deleted").and_then(|b| b.as_bool()))
                .unwrap_or(true))
        } else {
            Err(anyhow!(
                body.error
                    .unwrap_or_else(|| "Failed to delete queued prompt".into())
            ))
        }
    }

    /// Steer a staged prompt by id; the server pops it itself.
    pub async fn steer_queued(&self, session_id: &str, queue_id: &str) -> Result<()> {
        let url = self
            .transport
            .url(&format!("/api/sessions/{}/steer/{}", session_id, queue_id))
            .await;
        let resp = self
            .transport
            .client()
            .post(&url)
            .headers(self.transport.build_headers().await)
            .send()
            .await
            .context("Failed to steer queued prompt")?;

        let body: ApiResponse<serde_json::Value> = self
            .transport
            .decode_json(resp)
            .await
            .context("Failed to parse steer queued response")?;
        if body.success {
            Ok(())
        } else {
            Err(anyhow!(
                body.error
                    .unwrap_or_else(|| "Failed to steer queued prompt".into())
            ))
        }
    }

    pub async fn steer(&self, session_id: &str, payload: RunPromptDto) -> Result<()> {
        let url = self
            .transport
            .url(&format!("/api/sessions/{}/steer", session_id))
            .await;
        let resp = self
            .transport
            .client()
            .post(&url)
            .headers(self.transport.build_headers().await)
            .json(&payload)
            .send()
            .await
            .context("Failed to steer run")?;

        let body: ApiResponse<serde_json::Value> = self
            .transport
            .decode_json(resp)
            .await
            .context("Failed to parse steer response")?;
        if body.success {
            Ok(())
        } else {
            Err(anyhow!(
                body.error.unwrap_or_else(|| "Failed to steer run".into())
            ))
        }
    }

    /// Background work (detached shells, subagents) for a session.
    pub async fn list_background_work(&self, session_id: &str) -> Result<Vec<BackgroundWork>> {
        let url = self
            .transport
            .url(&format!("/api/sessions/{session_id}/background-work"))
            .await;
        let resp = self
            .transport
            .client()
            .get(&url)
            .headers(self.transport.build_headers().await)
            .send()
            .await
            .context("Failed to list background work")?;
        let body: ApiResponse<Vec<BackgroundWork>> = self
            .transport
            .decode_json(resp)
            .await
            .context("Failed to parse background work response")?;
        if body.success {
            Ok(body.data.unwrap_or_default())
        } else {
            Err(anyhow!(
                body.error
                    .unwrap_or_else(|| "Failed to list background work".into())
            ))
        }
    }

    /// Stop one detached shell; returns the server's updated record.
    pub async fn cancel_background_work(
        &self,
        session_id: &str,
        work_id: &str,
    ) -> Result<BackgroundWork> {
        let url = self
            .transport
            .url(&format!(
                "/api/sessions/{session_id}/background-work/{work_id}/cancel"
            ))
            .await;
        let resp = self
            .transport
            .client()
            .post(&url)
            .headers(self.transport.build_headers().await)
            .send()
            .await
            .context("Failed to cancel background work")?;
        let body: ApiResponse<BackgroundWork> = self
            .transport
            .decode_json(resp)
            .await
            .context("Failed to parse cancel response")?;
        match (body.success, body.data) {
            (true, Some(work)) => Ok(work),
            _ => Err(anyhow!(body.error.unwrap_or_else(|| {
                "Failed to cancel background work".into()
            }))),
        }
    }
}
