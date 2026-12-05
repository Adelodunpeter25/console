//! The pairing URL: the one string a user copies and pastes to connect.
//!
//! Shape (produced by `console pair` / `console status`):
//!
//! ```text
//! http://server.example:3000/console/pair#v=1&server=<server-id>&grant=<one-time-grant>
//! ```
//!
//! The secret lives in the fragment, which a browser never sends to the
//! server, so the grant does not end up in access logs. The base URL is
//! part of the same string, so pasting it is enough: the client learns
//! both which server to talk to and how to prove it may.
//!
//! The parser is strict on purpose. The grant is a credential, and a
//! lenient parser is how a malformed paste becomes a pairing with the
//! wrong machine.

/// The parts of a pairing URL.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PairingUrl {
    /// The server's base URL: scheme, host and port.
    pub base_url: String,
    /// The server the URL was minted by.
    pub server_id: String,
    /// The one-time pairing code.
    pub code: String,
}

/// The scheme a scheme-less address speaks.
///
/// "myserver.opentunnel.xyz" is a public endpoint that only answers https —
/// asking it over http gets a not-found page, not an error a user can act
/// on, which is how a scanned tunnel URL ended up "not found" until the
/// scheme was typed in by hand. A scheme-less address is assumed http only
/// when it is plausibly local: it carries an explicit port (the LAN shape,
/// "192.168.1.10:3000"), is an IP or localhost, or is a bare machine name.
pub fn default_scheme(address: &str) -> &'static str {
    let authority = address
        .split('/')
        .next()
        .unwrap_or(address)
        .trim_end_matches('/');
    let (_, port) = split_authority(authority);
    if port.is_some() {
        return "http";
    }
    let host = host_of_authority(authority);
    if host.parse::<std::net::IpAddr>().is_ok()
        || host.eq_ignore_ascii_case("localhost")
        || host.to_ascii_lowercase().ends_with(".localhost")
    {
        return "http";
    }
    // A DNS name without a port is a public endpoint; everything else is a
    // bare machine name on the LAN ("dell-xps"), which speaks http.
    if host.contains('.') { "https" } else { "http" }
}

/// The address a pairing URL names: its host plus any path the server lives
/// under.
///
/// A server reached through a path-based relay is not at the root of its
/// host: "https://relay.example/peter-dev/console/pair" is the server at
/// "https://relay.example/peter-dev". The pairing path is stripped and what
/// precedes it kept, so requests keep the prefix. Any other path is dropped,
/// as it always was.
fn address_of(rest: &str) -> String {
    let (authority, path) = match rest.split_once('/') {
        Some((authority, path)) => (authority.trim(), format!("/{path}")),
        None => (rest.trim(), String::new()),
    };
    let prefix = path
        .trim_end_matches('/')
        .strip_suffix(PAIRING_PATH)
        .unwrap_or_default()
        .trim_end_matches('/');
    format!("{authority}{prefix}")
}

/// The path a pairing URL points at, after the server's own address.
const PAIRING_PATH: &str = "/console/pair";

/// Split an authority into its host and an optional explicit port.
///
/// IPv6 literals are bracketed ("[::1]:3000") and carry colons of their own,
/// so the port's colon is only honoured outside the brackets.
fn split_authority(authority: &str) -> (&str, Option<&str>) {
    if authority.contains('@') {
        // userinfo@host:port — the host part is what the scheme decision
        // reads.
        if let Some((_, rest)) = authority.split_once('@') {
            return split_authority(rest);
        }
    }
    if let Some(rest) = authority.strip_prefix('[') {
        let (host, tail) = rest.split_once(']').unwrap_or((rest, ""));
        return (host, tail.strip_prefix(':'));
    }
    match authority.split_once(':') {
        Some((host, port)) if !port.is_empty() && port.chars().all(|c| c.is_ascii_digit()) => {
            (host, Some(port))
        }
        _ => (authority, None),
    }
}

/// The host half of an authority, without any port or userinfo.
fn host_of_authority(authority: &str) -> &str {
    split_authority(authority).0
}

/// The scheme of a pairing URL for a server reached over iroh.
pub const IROH_SCHEME: &str = "console-iroh";

/// Whether `host` is an iroh node id: 64 lowercase hex characters.
pub fn is_node_id(host: &str) -> bool {
    host.len() == 64 && host.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// Normalize a pasted backend address into the URL the client dials.
/// Returns `None` for empty input or an iroh address without a valid node id.
pub fn normalize_backend_url(input: &str) -> Option<String> {
    const IROH_PREFIX: &str = "console-iroh://";
    let trimmed = input.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return None;
    }
    if trimmed
        .get(..IROH_PREFIX.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(IROH_PREFIX))
    {
        return iroh_node_id(trimmed).map(|node| format!("{IROH_PREFIX}{node}"));
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        return Some(trimmed.to_owned());
    }
    Some(format!(
        "{}://{trimmed}",
        default_scheme(trimmed)
    ))
}

/// The node ID of a `console-iroh://<node-id>[/...]` address, if it is one.
pub fn iroh_node_id(url: &str) -> Option<&str> {
    let rest = url.trim().strip_prefix("console-iroh://")?;
    let node = rest.split(['/', '#']).next().unwrap_or_default();
    is_node_id(node).then_some(node)
}

/// Parse a pairing URL into its parts.
///
/// Rejects anything it cannot read exactly, rather than repairing it.
///
/// Three shapes are accepted, and they all mean the same thing:
/// - "http://host:3000/console/pair#v=1&server=..&code=abc" — the full URL
/// - "192.168.1.10:3000#abc" — an address and a code
/// - "192.168.1.10:3000" — an address, no code
///
/// The rule is one line: everything after the "#" is the code, everything
/// before it is the address.
pub fn parse_pairing_url(raw: &str) -> Result<PairingUrl, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("The pairing URL is empty.".to_string());
    }
    let (base, fragment) = trimmed
        .split_once('#')
        .ok_or_else(|| "That is not a pairing URL — it has no pairing code.".to_string())?;

    // The address, with or without a scheme. A scheme is only assumed when
    // the text has none at all, and `default_scheme` picks it: a local
    // address stays http, a public DNS name is reached over https.
    // The scheme is compared case-insensitively (a URL copied from a browser or
    // a chat app can be `HTTPS://`), and normalised to lowercase so the base
    // URL the client talks to has one spelling. `split_pairing_line` already
    // behaved this way; the two parsers disagreed on the same paste.
    let (scheme, authority) = match base.split_once("://") {
        Some((scheme, rest)) => (scheme.to_ascii_lowercase(), rest.to_string()),
        None => (default_scheme(base).to_string(), base.to_string()),
    };
    if scheme == IROH_SCHEME {
        // The host is the server's node ID; the client dials it directly.
        let node = authority.split('/').next().unwrap_or_default();
        if !is_node_id(node) {
            return Err("That pairing URL has an invalid iroh node id.".to_string());
        }
    } else if scheme != "http" && scheme != "https" {
        return Err(
            "A pairing URL must start with http://, https:// or console-iroh://.".to_string(),
        );
    }
    // The path ends in /console/pair; what precedes it is where the server
    // lives (a relay's /<name>), and is kept.
    let host = address_of(&authority);
    if authority
        .split('/')
        .next()
        .unwrap_or_default()
        .trim()
        .is_empty()
    {
        return Err("A pairing URL must name a server.".to_string());
    }

    let mut server_id = String::new();
    let mut code = String::new();
    let mut version = String::new();
    let mut query = false;
    for pair in fragment.split('&') {
        let Some((key, value)) = pair.split_once('=') else {
            continue;
        };
        query = true;
        let value = percent_decode(value);
        match key {
            "v" => version = value,
            "server" => server_id = value,
            "code" => code = value,
            _ => {}
        }
    }
    if query {
        // The full URL carries a version, so an unknown one is refused
        // rather than guessed at.
        if version != "1" {
            return Err("That pairing URL was made by a newer version of Console.".to_string());
        }
        if code.is_empty() {
            return Err("That pairing URL has no pairing code.".to_string());
        }
    } else {
        // A bare fragment is the code itself.
        code = fragment.to_string();
        if code.is_empty() {
            return Err("That pairing URL has no pairing code.".to_string());
        }
    }
    Ok(PairingUrl {
        base_url: format!("{scheme}://{host}"),
        server_id,
        code,
    })
}

/// Split a pasted line into an address and a pairing code.
///
/// Three shapes are accepted, and they all mean the same thing:
/// - "192.168.1.100:8080" — an address, no code
/// - "192.168.1.100:8080#abc-123-xyz" — an address and a code
/// - "http://192.168.1.100:8080/console/pair#v=1&server=..&code=abc" — the whole URL
///
/// The rule is one line: everything after the "#" is the code, everything
/// before it is the address. The code lives in the fragment because a
/// browser never sends a fragment to the server, so it stays out of access
/// logs.
pub fn split_pairing_line(text: &str) -> (String, String) {
    let trimmed = text.trim();
    let Some((base, fragment)) = trimmed.split_once('#') else {
        return (trimmed.to_string(), String::new());
    };
    let address = match base.split_once("://") {
        Some((scheme, rest)) => {
            let authority = address_of(rest);
            // The host field assumes http when it carries no scheme, so the
            // scheme is only dropped when it is the default one. An https
            // address has to keep its own or it would be spoken to in the
            // wrong protocol.
            if scheme.eq_ignore_ascii_case("http") {
                authority
            } else {
                format!("{scheme}://{authority}")
            }
        }
        None => base.trim().to_string(),
    };
    // A bare code, or a query string the full URL carries.
    if !fragment.contains('=') {
        return (address, fragment.to_string());
    }
    let code = fragment
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .find(|(key, _)| *key == "code")
        .map(|(_, value)| value.to_string())
        .unwrap_or_default();
    (address, code)
}

/// The host of an address as a host field accepts it, for display naming.
///
/// "http://192.168.1.10:3000/some/path" -> "192.168.1.10:3000"
///
/// http is dropped because a host field without a scheme is spoken to in
/// http. https has to stay: stripping it would send the address back over
/// http, and a public endpoint — the tunnel a QR names — answers that with
/// a not-found page. This is the same rule `split_pairing_line` applies.
pub fn host_port(address: &str) -> String {
    let trimmed = address.trim();
    let Some((scheme, rest)) = trimmed.split_once("://") else {
        return trimmed.to_string();
    };
    let authority = rest.split('/').next().unwrap_or_default().trim();
    if authority.is_empty() {
        return trimmed.to_string();
    }
    if scheme.eq_ignore_ascii_case("http") {
        authority.to_string()
    } else {
        format!("{scheme}://{authority}")
    }
}

/// Percent-decode a fragment value.
///
/// Only the escapes that can appear in a URL-encoded query value are
/// handled; anything else is left as-is rather than guessed at.
fn percent_decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'%' if i + 2 < bytes.len() => {
                let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or("");
                match u8::from_str_radix(hex, 16) {
                    Ok(byte) => {
                        out.push(byte);
                        i += 3;
                    }
                    Err(_) => {
                        out.push(bytes[i]);
                        i += 1;
                    }
                }
            }
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            byte => {
                out.push(byte);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}
