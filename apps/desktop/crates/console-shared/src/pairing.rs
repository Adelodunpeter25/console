//! Server addresses: http(s) URLs and `console-iroh://<node-id>`.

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
    Some(format!("{}://{trimmed}", default_scheme(trimmed)))
}

/// The node ID of a `console-iroh://<node-id>[/...]` address, if it is one.
pub fn iroh_node_id(url: &str) -> Option<&str> {
    let rest = url.trim().strip_prefix("console-iroh://")?;
    let node = rest.split(['/', '#']).next().unwrap_or_default();
    is_node_id(node).then_some(node)
}
