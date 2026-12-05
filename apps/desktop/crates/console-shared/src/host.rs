//! Host names worth asking a favicon service about.

/// Accepts `http(s)://` and `www.` addresses, strips credentials, port and
/// path, and rejects local/private/IP hosts.
pub fn favicon_host(url: &str) -> Option<String> {
    let trimmed = url.trim();
    let rest = if let Some(value) = trimmed.strip_prefix("https://").or_else(|| {
        trimmed
            .strip_prefix("http://")
            .or_else(|| trimmed.strip_prefix("www."))
    }) {
        value
    } else if trimmed
        .get(..8)
        .is_some_and(|head| head.eq_ignore_ascii_case("https://"))
    {
        &trimmed[8..]
    } else if trimmed
        .get(..7)
        .is_some_and(|head| head.eq_ignore_ascii_case("http://"))
    {
        &trimmed[7..]
    } else if trimmed
        .get(..4)
        .is_some_and(|head| head.eq_ignore_ascii_case("www."))
    {
        &trimmed[4..]
    } else {
        return None;
    };

    let authority = rest
        .split(['/', '?', '#'])
        .next()
        .unwrap_or_default();
    let authority = authority.rsplit('@').next().unwrap_or(authority);
    let host = authority.split_once(':').map_or(authority, |(host, _)| host);
    let host = host.to_ascii_lowercase();
    if host.is_empty()
        || !host.contains('.')
        || host == "localhost"
        || host.ends_with(".localhost")
        || host.ends_with(".local")
        || host.ends_with(".internal")
        || is_private_ip(&host)
        || host.chars().all(|c| c.is_ascii_digit() || c == '.')
    {
        return None;
    }
    Some(host)
}

fn is_private_ip(host: &str) -> bool {
    let mut octets = host.split('.');
    let (Some(first), Some(second)) = (octets.next(), octets.next()) else {
        return false;
    };
    let (Ok(first), Ok(second)) = (first.parse::<u8>(), second.parse::<u8>()) else {
        return false;
    };
    first == 10
        || first == 127
        || first == 0
        || (first == 172 && (16..=31).contains(&second))
        || (first == 192 && second == 168)
        || (first == 169 && second == 254)
}
