use crate::types::ApiResponse;
use crate::types::mcp::{McpServerConfig, McpToolInfo};
use crate::utils::HttpTransport;
use anyhow::{Context, Result, anyhow};

#[derive(Clone)]
pub struct McpService {
    transport: HttpTransport,
}

impl McpService {
    pub fn new(transport: HttpTransport) -> Self {
        Self { transport }
    }

    /// Lists the servers with a tool count each; `server_tools` loads the
    /// tools of one. Servers from before `tools=0` send every tool here.
    pub async fn list_servers(&self) -> Result<Vec<McpServerConfig>> {
        let url = self.transport.url("/api/mcp/servers?tools=0").await;
        let resp = self
            .transport
            .client()
            .get(&url)
            .headers(self.transport.build_headers().await)
            .send()
            .await
            .context("failed to list MCP servers")?;
        if !resp.status().is_success() {
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            anyhow::bail!("failed to list MCP servers: {} {}", status, body);
        }
        let body: ApiResponse<Vec<McpServerConfig>> = self
            .transport
            .decode_json(resp)
            .await
            .context("failed to decode MCP servers response")?;
        if !body.success {
            anyhow::bail!(
                body.error
                    .unwrap_or_else(|| "failed to list MCP servers".into())
            );
        }
        // An empty list is not an error; the settings page just renders it.
        Ok(body.data.unwrap_or_default())
    }

    pub async fn server_tools(&self, id: &str) -> Result<Vec<McpToolInfo>> {
        #[derive(serde::Deserialize)]
        struct Detail {
            #[serde(default)]
            tools: Vec<McpToolInfo>,
        }
        let url = self
            .transport
            .url(&format!("/api/mcp/servers/{}", id))
            .await;
        let resp = self
            .transport
            .client()
            .get(&url)
            .headers(self.transport.build_headers().await)
            .send()
            .await
            .context("failed to load MCP tools")?;
        if !resp.status().is_success() {
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            anyhow::bail!("failed to load MCP tools: {} {}", status, body);
        }
        let body: ApiResponse<Detail> = self
            .transport
            .decode_json(resp)
            .await
            .context("failed to decode MCP tools response")?;
        if !body.success {
            anyhow::bail!(
                body.error
                    .unwrap_or_else(|| "failed to load MCP tools".into())
            );
        }
        Ok(body.data.map(|detail| detail.tools).unwrap_or_default())
    }

    pub async fn save_server(&self, server: &McpServerConfig) -> Result<McpServerConfig> {
        let url = self.transport.url("/api/mcp/servers").await;
        let resp = self
            .transport
            .slow_client()
            .post(&url)
            .headers(self.transport.build_headers().await)
            .json(server)
            .send()
            .await
            .context("failed to save MCP server")?;
        if !resp.status().is_success() {
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            anyhow::bail!("failed to save MCP server: {} {}", status, body);
        }
        let body: ApiResponse<McpServerConfig> = self
            .transport
            .decode_json(resp)
            .await
            .context("failed to decode MCP server response")?;
        if !body.success {
            anyhow::bail!(
                body.error
                    .unwrap_or_else(|| "failed to save MCP server".into())
            );
        }
        body.data
            .ok_or_else(|| anyhow!("MCP server save returned no server"))
    }

    pub async fn delete_server(&self, id: &str) -> Result<()> {
        let url = self
            .transport
            .url(&format!("/api/mcp/servers/{}", id))
            .await;
        let resp = self
            .transport
            .client()
            .delete(&url)
            .headers(self.transport.build_headers().await)
            .send()
            .await
            .context("failed to delete MCP server")?;
        if !resp.status().is_success() {
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            anyhow::bail!("failed to delete MCP server: {} {}", status, body);
        }
        Ok(())
    }

    /// Connect, then poll until the server settles. The route only
    /// acknowledges the request (`{"started":true}`) and finishes in the
    /// background, so a single refresh would leave the chip stuck on
    /// "connecting" until the settings tab is reopened. Returns the refreshed
    /// list for the caller to apply.
    /// Starts a connect and returns once the request is accepted, without
    /// waiting for the flow to settle. When `redirect_uri` is given the
    /// OAuth callback lands on the caller's loopback and the caller opens
    /// the browser plus forwards the result; without it the server keeps
    /// its loopback behavior. Callers poll `list_servers` for progress.
    pub async fn start_connect(&self, id: &str, redirect_uri: Option<&str>) -> Result<()> {
        let url = self
            .transport
            .url(&format!("/api/mcp/servers/{}/connect", id))
            .await;
        let mut req = self
            .transport
            .slow_client()
            .post(&url)
            .headers(self.transport.build_headers().await);
        if let Some(redirect_uri) = redirect_uri {
            req = req.json(&serde_json::json!({ "redirectUri": redirect_uri }));
        }
        let resp = req.send().await.context("failed to connect MCP server")?;
        if !resp.status().is_success() {
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            anyhow::bail!("failed to connect MCP server: {} {}", status, body);
        }
        let body: ApiResponse<serde_json::Value> = self
            .transport
            .decode_json(resp)
            .await
            .context("failed to decode connect MCP response")?;
        if !body.success {
            anyhow::bail!(
                body.error
                    .unwrap_or_else(|| "failed to connect MCP server".into())
            );
        }
        Ok(())
    }

    /// Forwards a code+state captured on the caller's own loopback listener
    /// into the pending server-initiated OAuth flow.
    pub async fn forward_oauth_callback(
        &self,
        id: &str,
        state: &str,
        code: Option<&str>,
        error: Option<&str>,
        iss: Option<&str>,
    ) -> Result<()> {
        let url = self
            .transport
            .url(&format!("/api/mcp/servers/{}/oauth/callback", id))
            .await;
        let resp = self
            .transport
            .client()
            .post(&url)
            .headers(self.transport.build_headers().await)
            .json(&serde_json::json!({
                "state": state,
                "code": code,
                "error": error,
                "iss": iss,
            }))
            .send()
            .await
            .context("failed to forward MCP OAuth callback")?;
        if !resp.status().is_success() {
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            anyhow::bail!("failed to forward MCP OAuth callback: {} {}", status, body);
        }
        let body: ApiResponse<serde_json::Value> = self
            .transport
            .decode_json(resp)
            .await
            .context("failed to decode MCP OAuth callback response")?;
        if !body.success {
            anyhow::bail!(
                body.error
                    .unwrap_or_else(|| "failed to forward MCP OAuth callback".into())
            );
        }
        Ok(())
    }

    /// Cancels any pending connect/OAuth flow for a server before a retry.
    /// Without this the server keeps the stale redirect URI from the first
    /// attempt while the client binds a new loopback port, and the browser
    /// is sent to a listener that no longer exists.
    pub async fn reset_auth(&self, id: &str) -> Result<()> {
        let url = self
            .transport
            .url(&format!("/api/mcp/servers/{}/reset-auth", id))
            .await;
        let resp = self
            .transport
            .client()
            .post(&url)
            .headers(self.transport.build_headers().await)
            .send()
            .await
            .context("failed to reset MCP auth")?;
        if !resp.status().is_success() {
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            anyhow::bail!("failed to reset MCP auth: {} {}", status, body);
        }
        Ok(())
    }

    pub async fn disconnect_server(&self, id: &str) -> Result<()> {
        let url = self
            .transport
            .url(&format!("/api/mcp/servers/{}/disconnect", id))
            .await;
        let resp = self
            .transport
            .client()
            .post(&url)
            .headers(self.transport.build_headers().await)
            .send()
            .await
            .context("failed to disconnect MCP server")?;
        if !resp.status().is_success() {
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            anyhow::bail!("failed to disconnect MCP server: {} {}", status, body);
        }
        Ok(())
    }

    /// Host page that frames one MCP App view. It is fetched with the normal
    /// auth headers and loaded as an HTML string, so the third-party view
    /// never sees a token in its page address.
    pub async fn app_view(&self, request: &serde_json::Value) -> Result<String> {
        let url = self.transport.url("/api/mcp/apps/view").await;
        let resp = self
            .transport
            .slow_client()
            .post(&url)
            .headers(self.transport.build_headers().await)
            .json(request)
            .send()
            .await
            .context("failed to load MCP app view")?;
        let status = resp.status();
        let body = resp.text().await.context("failed to read MCP app view")?;
        if !status.is_success() {
            anyhow::bail!(api_error(&body).unwrap_or_else(|| format!("{status} {body}")));
        }
        Ok(body)
    }

    /// Forward a view's `tools/call` or `resources/read` to its own server.
    pub async fn app_rpc(&self, request: &serde_json::Value) -> Result<serde_json::Value> {
        let url = self.transport.url("/api/mcp/apps/rpc").await;
        let resp = self
            .transport
            .slow_client()
            .post(&url)
            .headers(self.transport.build_headers().await)
            .json(request)
            .send()
            .await
            .context("MCP app request failed")?;
        let status = resp.status();
        let body = resp
            .text()
            .await
            .context("failed to read MCP app response")?;
        if !status.is_success() {
            anyhow::bail!(api_error(&body).unwrap_or_else(|| format!("{status} {body}")));
        }
        let parsed: ApiResponse<serde_json::Value> =
            serde_json::from_str(&body).context("failed to decode MCP app response")?;
        if !parsed.success {
            anyhow::bail!(
                parsed
                    .error
                    .unwrap_or_else(|| "MCP app request failed".into())
            );
        }
        Ok(parsed.data.unwrap_or(serde_json::Value::Null))
    }
}

fn api_error(body: &str) -> Option<String> {
    serde_json::from_str::<serde_json::Value>(body)
        .ok()?
        .get("error")?
        .as_str()
        .map(str::to_owned)
}
