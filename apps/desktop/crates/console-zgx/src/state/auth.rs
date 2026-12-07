//! Provider OAuth state. Server device pairing lives in `server_auth.rs`.

use std::collections::HashSet;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::time::{Duration, Instant};

use console_core::ConsoleClient;
use console_core::types::{
    AccountMutationResponse, AuthStatusResponse, OAuthProviderId, merge_provider_status,
};

const CALLBACK_TIMEOUT: Duration = Duration::from_secs(120);
const DEFAULT_REDIRECT_PORT: u16 = 8085;

#[derive(Clone, Debug, Default)]
pub struct AuthState {
    pub status: Option<AuthStatusResponse>,
    pub logging_in: HashSet<String>,
    pub login_error: Option<(String, String)>,
    pub login_url: Option<(String, String)>,
    pub recent_account: Option<(String, String)>,
    pub account_busy: Option<(String, String)>,
    pub account_error: Option<(String, String)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoginOutcome {
    pub provider: String,
    pub account_id: Option<String>,
}

pub fn oauth_provider(name: &str) -> Option<OAuthProviderId> {
    match name {
        "antigravity" => Some(OAuthProviderId::Antigravity),
        "codex" | "openai" => Some(OAuthProviderId::Codex),
        "claude" | "anthropic" => Some(OAuthProviderId::Claude),
        "devin" => Some(OAuthProviderId::Devin),
        _ => None,
    }
}

impl AuthState {
    /// Keeps the last status when the request fails, so a provider row does
    /// not turn into "Not connected" because the server was unreachable.
    pub async fn refresh_status(&mut self, client: &ConsoleClient) -> Result<(), String> {
        let status = client
            .auth
            .status()
            .await
            .map_err(|error| error.to_string())?;
        self.status = Some(status);
        Ok(())
    }

    /// `open_url` is called after the loopback listener is bound, so a fast
    /// redirect cannot arrive before the listener exists. Returns `Ok(None)`
    /// for an unknown provider or a login already in flight. Model caches
    /// belong to the caller and must be invalidated when this returns.
    pub async fn login(
        &mut self,
        client: &ConsoleClient,
        provider_name: impl Into<String>,
        open_url: impl Fn(&str),
    ) -> Result<Option<LoginOutcome>, String> {
        let provider_name = provider_name.into();
        if self.logging_in.contains(&provider_name) {
            return Ok(None);
        }
        self.logging_in.insert(provider_name.clone());
        self.recent_account = None;
        self.login_error = None;
        self.login_url = None;

        let Some(provider) = oauth_provider(&provider_name) else {
            self.logging_in.remove(&provider_name);
            return Ok(None);
        };

        let response = match client.auth.login_url(provider).await {
            Ok(response) => response,
            Err(error) => {
                let message = format!("Couldn't start sign-in: {error:#}");
                self.fail_login(&provider_name, message.clone());
                let _ = self.refresh_status(client).await;
                return Err(message);
            }
        };
        self.login_url = Some((provider_name.clone(), response.auth_url.clone()));

        let port = redirect_port(&response.redirect_uri);
        let listener = match bind_loopback(port).await {
            Ok(listener) => listener,
            Err(error) => {
                let message = format!(
                    "Sign-in couldn't start because port {port} is already in use. \
                     Close the other Console window (including an older install) and try again. ({error})"
                );
                self.fail_login(&provider_name, message.clone());
                let _ = self.refresh_status(client).await;
                return Err(message);
            }
        };
        if let Err(error) = listener.set_nonblocking(true) {
            let message = format!("Sign-in listener failed to start: {error}");
            self.fail_login(&provider_name, message.clone());
            let _ = self.refresh_status(client).await;
            return Err(message);
        }

        open_url(&response.auth_url);

        let expected_state = response.state.clone();
        let outcome = tokio::task::spawn_blocking(move || {
            wait_for_callback(listener, &expected_state, CALLBACK_TIMEOUT)
        })
        .await
        .ok()
        .flatten();

        let code = match outcome {
            Some(LoopbackResult::Code { code, state }) => (code, state),
            Some(LoopbackResult::Confirmed(message)) => {
                self.fail_login(&provider_name, message.clone());
                let _ = self.refresh_status(client).await;
                return Err(message);
            }
            None => {
                let message =
                    "Sign-in timed out waiting for the browser callback. Try again.".to_owned();
                self.fail_login(&provider_name, message.clone());
                let _ = self.refresh_status(client).await;
                return Err(message);
            }
        };

        match client
            .auth
            .handle_callback(provider, &code.0, Some(&code.1))
            .await
        {
            Ok(response) => {
                let account_id = response.account_id;
                if let Some(id) = account_id.as_ref() {
                    self.recent_account = Some((provider_name.clone(), id.clone()));
                }
                self.login_url = None;
                self.logging_in.remove(&provider_name);
                let _ = self.refresh_status(client).await;
                Ok(Some(LoginOutcome {
                    provider: provider_name,
                    account_id,
                }))
            }
            Err(error) => {
                let message = format!("The server rejected the sign-in callback: {error:#}");
                self.fail_login(&provider_name, message.clone());
                let _ = self.refresh_status(client).await;
                Err(message)
            }
        }
    }

    /// Activates one stored account. The mutation response carries the
    /// provider's post-mutation status, so no second status read is needed.
    pub async fn use_account(
        &mut self,
        client: &ConsoleClient,
        provider: impl Into<String>,
        account_id: impl Into<String>,
    ) -> Result<AccountMutationResponse, String> {
        let provider = provider.into();
        let account_id = account_id.into();
        self.begin_account_change(&provider, &account_id);

        let result = client
            .auth
            .patch_account(&provider, &account_id, Some(true), None)
            .await;
        self.finish_account_change(&provider, result)
    }

    /// Gives one stored account a display label. The caller closes its rename
    /// form on success and keeps it open on failure.
    pub async fn rename_account(
        &mut self,
        client: &ConsoleClient,
        provider: impl Into<String>,
        account_id: impl Into<String>,
        label: impl Into<String>,
    ) -> Result<AccountMutationResponse, String> {
        let provider = provider.into();
        let account_id = account_id.into();
        self.begin_account_change(&provider, &account_id);

        let result = client
            .auth
            .patch_account(&provider, &account_id, None, Some(&label.into()))
            .await;
        self.finish_account_change(&provider, result)
    }

    /// Removes one stored account. Deleting the active one promotes the next
    /// oldest account server-side; this applies the returned status.
    pub async fn remove_account(
        &mut self,
        client: &ConsoleClient,
        provider: impl Into<String>,
        account_id: impl Into<String>,
    ) -> Result<AccountMutationResponse, String> {
        let provider = provider.into();
        let account_id = account_id.into();
        self.begin_account_change(&provider, &account_id);

        let result = client.auth.delete_account(&provider, &account_id).await;
        let mutated = self.finish_account_change(&provider, result)?;
        if self
            .recent_account
            .as_ref()
            .is_some_and(|(p, id)| *p == provider && id == &account_id)
        {
            self.recent_account = None;
        }
        Ok(mutated)
    }

    fn begin_account_change(&mut self, provider: &str, account_id: &str) {
        self.account_busy = Some((provider.to_owned(), account_id.to_owned()));
        self.account_error = None;
    }

    fn finish_account_change<E: std::fmt::Display>(
        &mut self,
        provider: &str,
        result: Result<AccountMutationResponse, E>,
    ) -> Result<AccountMutationResponse, String> {
        self.account_busy = None;
        match result {
            Ok(mutated) => {
                if let Some(status) = self.status.as_mut() {
                    merge_provider_status(
                        status,
                        &mutated.provider,
                        mutated.status.clone().unwrap_or_default(),
                    );
                }
                Ok(mutated)
            }
            Err(error) => {
                let message = format!("{error:#}");
                self.account_error = Some((provider.to_owned(), message.clone()));
                Err(message)
            }
        }
    }

    fn fail_login(&mut self, provider_name: &str, message: String) {
        self.logging_in.remove(provider_name);
        self.login_error = Some((provider_name.to_owned(), message));
    }
}

enum LoopbackResult {
    Code { code: String, state: String },
    Confirmed(String),
}

fn redirect_port(uri: &str) -> u16 {
    uri.split(':')
        .nth(2)
        .and_then(|part| part.split('/').next())
        .and_then(|port| port.parse().ok())
        .unwrap_or(DEFAULT_REDIRECT_PORT)
}

async fn bind_loopback(port: u16) -> std::io::Result<TcpListener> {
    const ATTEMPTS: u32 = 6;
    let mut last_error = None;

    for attempt in 0..ATTEMPTS {
        match TcpListener::bind(("127.0.0.1", port)) {
            Ok(listener) => return Ok(listener),
            Err(error) => {
                last_error = Some(error);
                if attempt + 1 < ATTEMPTS {
                    tokio::time::sleep(Duration::from_millis(250 * u64::from(attempt + 1))).await;
                }
            }
        }
    }

    match TcpListener::bind(("::1", port)) {
        Ok(listener) => Ok(listener),
        Err(_) => Err(last_error
            .unwrap_or_else(|| std::io::Error::other("no loopback address could be bound"))),
    }
}

fn wait_for_callback(
    listener: TcpListener,
    expected_state: &str,
    timeout: Duration,
) -> Option<LoopbackResult> {
    let deadline = Instant::now() + timeout;

    loop {
        if Instant::now() >= deadline {
            return None;
        }

        match listener.accept() {
            Ok((mut stream, _)) => {
                let _ = stream.set_read_timeout(Some(Duration::from_secs(4)));
                let mut buffer = [0u8; 8192];
                let read = stream.read(&mut buffer).unwrap_or(0);
                if read == 0 {
                    continue;
                }
                let request = String::from_utf8_lossy(&buffer[..read]);

                if request.starts_with("GET /favicon.ico") {
                    respond(&mut stream, "404 Not Found", "");
                    continue;
                }

                match parse_callback(&request) {
                    Some(callback) if callback.error.is_some() => {
                        let message = format!(
                            "The provider refused the sign-in: {}",
                            callback.error.unwrap_or_else(|| "unknown error".to_owned())
                        );
                        respond(&mut stream, "200 OK", DENIED_HTML);
                        return Some(LoopbackResult::Confirmed(message));
                    }
                    Some(callback) if callback.code.is_some() && callback.state.is_some() => {
                        let code = callback.code.unwrap_or_default();
                        let state = callback.state.unwrap_or_default();
                        if state == expected_state {
                            respond(&mut stream, "200 OK", SUCCESS_HTML);
                            return Some(LoopbackResult::Code { code, state });
                        }
                        respond(&mut stream, "400 Bad Request", "");
                    }
                    _ => respond(&mut stream, "400 Bad Request", ""),
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(_) => std::thread::sleep(Duration::from_millis(50)),
        }
    }
}

#[derive(Default)]
struct CallbackParams {
    code: Option<String>,
    state: Option<String>,
    error: Option<String>,
}

fn parse_callback(request: &str) -> Option<CallbackParams> {
    let line = request.lines().next()?;
    let mut fields = line.split_whitespace();
    if fields.next()? != "GET" {
        return None;
    }
    let (_, query) = fields.next()?.split_once('?')?;

    let mut params = CallbackParams::default();
    for pair in query.split('&') {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        let value = decode_query(value);
        match key {
            "code" => params.code = Some(value),
            "state" => params.state = Some(value),
            "error" => params.error = Some(value),
            _ => {}
        }
    }
    Some(params)
}

fn decode_query(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'%' if index + 2 < bytes.len() => {
                if let (Some(high), Some(low)) =
                    (hex_digit(bytes[index + 1]), hex_digit(bytes[index + 2]))
                {
                    decoded.push(high << 4 | low);
                    index += 3;
                } else {
                    decoded.push(bytes[index]);
                    index += 1;
                }
            }
            b'+' => {
                decoded.push(b' ');
                index += 1;
            }
            byte => {
                decoded.push(byte);
                index += 1;
            }
        }
    }
    String::from_utf8_lossy(&decoded).into_owned()
}

fn hex_digit(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn respond(stream: &mut TcpStream, status: &str, body: &str) {
    let content_type = if body.is_empty() {
        "text/plain"
    } else {
        "text/html; charset=utf-8"
    };
    let response = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.write_all(response.as_bytes());
    let _ = stream.flush();
}

const SUCCESS_HTML: &str = "<!DOCTYPE html><html><body style='font-family:-apple-system,BlinkMacSystemFont,sans-serif;background:#18181b;color:#f4f4f5;display:flex;align-items:center;justify-content:center;height:90vh;'><div style='text-align:center;padding:32px;background:#27272a;border-radius:12px;border:1px solid #3f3f46;'><h2 style='margin:0 0 8px 0;color:#22c55e;'>Authentication successful!</h2><p style='margin:0;color:#a1a1aa;'>You can close this tab and return to Console.</p></div></body></html>";

const DENIED_HTML: &str = "<!DOCTYPE html><html><body style='font-family:-apple-system,BlinkMacSystemFont,sans-serif;background:#18181b;color:#f4f4f5;display:flex;align-items:center;justify-content:center;height:90vh;'><div style='text-align:center;padding:32px;background:#27272a;border-radius:12px;border:1px solid #3f3f46;'><h2 style='margin:0 0 8px 0;color:#ef4444;'>Sign-in was not completed</h2><p style='margin:0;color:#a1a1aa;'>The provider refused the request. You can close this tab.</p></div></body></html>";
