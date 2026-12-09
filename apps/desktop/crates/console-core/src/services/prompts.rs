use anyhow::{Context, Result, anyhow};

use crate::types::{
    ApiResponse, CreatePromptRequest, DeletePromptResponse, Prompt, UpdatePromptRequest,
};
use crate::utils::HttpTransport;

#[derive(Clone)]
pub struct PromptService {
    transport: HttpTransport,
}

impl PromptService {
    pub fn new(transport: HttpTransport) -> Self {
        Self { transport }
    }

    /// Without a project, returns every prompt for Settings. With one, the
    /// server returns global prompts plus that project's prompts.
    pub async fn list(&self, project_id: Option<&str>) -> Result<Vec<Prompt>> {
        let mut path = "/api/prompts".to_string();
        if let Some(id) = project_id.filter(|id| !id.is_empty()) {
            path.push_str("?projectId=");
            path.push_str(&urlencoding::encode(id));
        }
        let url = self.transport.url(&path).await;
        let response = self
            .transport
            .client()
            .get(&url)
            .headers(self.transport.build_headers().await)
            .send()
            .await
            .context("Failed to list saved prompts")?;
        let body: ApiResponse<Vec<Prompt>> = self
            .transport
            .decode_json(response)
            .await
            .context("Failed to parse saved prompts response")?;
        if body.success {
            Ok(body.data.unwrap_or_default())
        } else {
            Err(anyhow!(
                body.error
                    .unwrap_or_else(|| "Failed to list saved prompts".into())
            ))
        }
    }

    pub async fn create(&self, body: &CreatePromptRequest) -> Result<Prompt> {
        let url = self.transport.url("/api/prompts").await;
        let response = self
            .transport
            .client()
            .post(&url)
            .headers(self.transport.build_headers().await)
            .json(body)
            .send()
            .await
            .context("Failed to create saved prompt")?;
        parse_one(
            self.transport.decode_json(response).await,
            "create saved prompt",
        )
    }

    pub async fn update(&self, id: &str, patch: &UpdatePromptRequest) -> Result<Prompt> {
        let url = self
            .transport
            .url(&format!("/api/prompts/{}", encode_segment(id)))
            .await;
        let response = self
            .transport
            .client()
            .patch(&url)
            .headers(self.transport.build_headers().await)
            .json(patch)
            .send()
            .await
            .context("Failed to update saved prompt")?;
        parse_one(
            self.transport.decode_json(response).await,
            "update saved prompt",
        )
    }

    pub async fn delete(&self, id: &str) -> Result<()> {
        let url = self
            .transport
            .url(&format!("/api/prompts/{}", encode_segment(id)))
            .await;
        let response = self
            .transport
            .client()
            .delete(&url)
            .headers(self.transport.build_headers().await)
            .send()
            .await
            .context("Failed to delete saved prompt")?;
        let body: ApiResponse<DeletePromptResponse> = self
            .transport
            .decode_json(response)
            .await
            .context("Failed to parse prompt delete response")?;
        if body.success {
            Ok(())
        } else {
            Err(anyhow!(
                body.error
                    .unwrap_or_else(|| "Failed to delete saved prompt".into())
            ))
        }
    }
}

fn parse_one(body: Result<ApiResponse<Prompt>>, action: &str) -> Result<Prompt> {
    let body = body.with_context(|| format!("Failed to parse {action} response"))?;
    if body.success {
        body.data
            .ok_or_else(|| anyhow!("Server did not return the saved prompt"))
    } else {
        Err(anyhow!(
            body.error.unwrap_or_else(|| format!("Failed to {action}"))
        ))
    }
}

fn encode_segment(value: &str) -> String {
    value
        .bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (byte as char).to_string()
            }
            _ => format!("%{byte:02X}"),
        })
        .collect()
}
