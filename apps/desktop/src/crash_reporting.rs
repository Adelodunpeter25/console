//! Crash reporting to Sentry.
//!
//! The DSN is injected at build time from `SENTRY_DSN` (or a gitignored
//! `.env.local`), never committed. A build without a DSN simply does not
//! report, so forks and local builds are silent.

use std::sync::atomic::{AtomicBool, Ordering};

static ENABLED: AtomicBool = AtomicBool::new(false);

fn dsn() -> Option<&'static str> {
    let value = option_env!("CONSOLE_SENTRY_DSN").unwrap_or("").trim();
    (!value.is_empty()).then_some(value)
}

/// Build-time Sentry options; the DSN and environment are fixed per build.
pub fn options() -> sentry::ClientOptions {
    let mut options = sentry::ClientOptions::new();
    if let Some(dsn) = dsn() {
        options.dsn = dsn.parse().ok();
    }
    options.release = Some(release_name().into());
    options.environment = Some(
        option_env!("CONSOLE_ENV_NAME")
            .unwrap_or(if cfg!(debug_assertions) { "dev" } else { "production" })
            .into(),
    );
    options = options.traces_sample_rate(0.0);
    options.attach_stacktrace = true;
    // Stack traces can carry home paths, server URLs and iroh node IDs; none
    // of those should leave the machine in a crash report.
    options = options.before_send(|mut event| {
        if !enabled() {
            return None;
        }
        if let Some(message) = event.message.as_mut() {
            *message = scrub(message);
        }
        for exception in &mut event.exception.values {
            if let Some(value) = exception.value.as_mut() {
                *value = scrub(value);
            }
        }
        Some(event)
    });
    options
}

/// Called once from `main`, before any threads or the async runtime start.
pub fn init() -> sentry::ClientInitGuard {
    let guard = sentry::init(options());
    ENABLED.store(dsn().is_some(), Ordering::Relaxed);
    guard
}

pub fn set_enabled(enabled: bool) {
    ENABLED.store(enabled && dsn().is_some(), Ordering::Relaxed);
}

pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

/// Report a handled error. Returns the Sentry event id when reported.
pub fn capture_error(error: &dyn std::error::Error) -> Option<String> {
    if !enabled() {
        return None;
    }
    let id = sentry::capture_error(error);
    Some(id.to_string())
}

fn release_name() -> String {
    let version = env!("CARGO_PKG_VERSION");
    match (
        option_env!("CONSOLE_BUILD_NUMBER"),
        option_env!("CONSOLE_GIT_SHA"),
    ) {
        (Some(build), Some(sha)) if !build.is_empty() && !sha.is_empty() => {
            format!("console-desktop@{version}+{build}.{sha}")
        }
        _ => format!("console-desktop@{version}+dev"),
    }
}

fn scrub(input: &str) -> String {
    let mut out = input.to_string();
    for (prefix, replacement) in [
        ("console-iroh://", "[node]"),
        ("iroh://", "[node]"),
        ("/Users/", "/[user]/"),
        ("/home/", "/[user]/"),
    ] {
        out = scrub_prefixed(&out, prefix, replacement);
    }
    out
}

/// Replace a token that starts with `prefix` up to whitespace or a quote.
fn scrub_prefixed(input: &str, prefix: &str, replacement: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(index) = rest.find(prefix) {
        out.push_str(&rest[..index]);
        out.push_str(replacement);
        rest = &rest[index + prefix.len()..];
        let skip = rest
            .find(|c: char| c.is_whitespace() || c == '"' || c == '\'' || c == ')')
            .unwrap_or(rest.len());
        rest = &rest[skip..];
    }
    out.push_str(rest);
    out
}
