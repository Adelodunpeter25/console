//! File-path link helpers for clickable transcript paths.
//!
//! The parser linkifies bare paths (`apps/server/index.ts`, `./foo.rs:12:3`,
//! `file://...`) with their own text as the destination. This module decides
//! whether a clicked link is a file (vs a browser URL), strips the `:line:col`
//! suffix for phase 1, and resolves relatives against the session cwd with a
//! pane project-path fallback.

/// True for `http(s)://` destinations, which keep opening in the browser.
pub fn is_http_url(link: &str) -> bool {
    let link = link.trim_start();
    let starts = |prefix: &str| {
        link.get(..prefix.len())
            .is_some_and(|head| head.eq_ignore_ascii_case(prefix))
    };
    starts("http://") || starts("https://")
}

/// True for `http(s)://` and `ws(s)://` destinations.
pub fn is_web_url(link: &str) -> bool {
    let link = link.trim_start();
    let starts = |prefix: &str| {
        link.get(..prefix.len())
            .is_some_and(|head| head.eq_ignore_ascii_case(prefix))
    };
    is_http_url(link) || starts("ws://") || starts("wss://")
}

/// False for an `http(s)`/`ws(s)` address whose host cannot exist, such as the
/// abbreviated `https://p-…`. Other links have no host to judge and pass.
pub fn has_valid_web_host(link: &str) -> bool {
    if !is_web_url(link) {
        return true;
    }
    let Some((_, rest)) = link.trim().split_once("://") else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let authority = authority.rsplit('@').next().unwrap_or(authority);
    if let Some(ipv6) = authority.strip_prefix('[') {
        return ipv6.contains(']');
    }
    let host = authority
        .split_once(':')
        .map_or(authority, |(host, _)| host);
    let host = host.strip_suffix('.').unwrap_or(host);
    host.split('.').all(|label| {
        !label.is_empty()
            && label.chars().all(|c| {
                c.is_ascii_alphanumeric()
                    || matches!(c, '-' | '_')
                    || (!c.is_ascii()
                        && !c.is_whitespace()
                        && !matches!(c, '\u{2024}'..='\u{2026}'))
            })
    })
}

/// True when `link` targets an HTML file (`.html` or `.htm`).
pub fn is_html_link(link: &str) -> bool {
    let path = strip_line_suffix(link.trim());
    let file = path.rsplit('/').next().unwrap_or(path);
    let file = file.rsplit('\\').next().unwrap_or(file);
    match file.rfind('.') {
        Some(dot) if dot + 1 < file.len() => {
            let ext = &file[dot + 1..];
            ext.eq_ignore_ascii_case("html") || ext.eq_ignore_ascii_case("htm")
        }
        _ => false,
    }
}

/// Extensionless file names common enough to treat as files when they stand
/// alone in backticks (`Makefile`, `LICENSE`).
const KNOWN_BARE_NAMES: &[&str] = &[
    "makefile",
    "dockerfile",
    "justfile",
    "license",
    "licence",
    "gemfile",
    "rakefile",
    "procfile",
    "brewfile",
    "vagrantfile",
    "codeowners",
];

/// True for an extensionless name from [`KNOWN_BARE_NAMES`].
pub fn is_known_bare_name(name: &str) -> bool {
    let name = strip_line_suffix(name.trim());
    KNOWN_BARE_NAMES
        .iter()
        .any(|known| name.eq_ignore_ascii_case(known))
}

/// True for an authority prefix such as `api.example.com/v1/Thing.Info`,
/// `127.0.0.1/src/main.rs`, or `[::1]/src/main.rs`. Dots inside directory
/// names (`docs/v1.2/guide.md`) and leading-dot folders (`.github/workflows/ci.yml`)
/// are still paths.
fn has_authority_prefix(link: &str) -> bool {
    let Some((raw_authority, tail)) = link.trim().split_once('/') else {
        return false;
    };
    if raw_authority.is_empty() || tail.is_empty() {
        return false;
    }
    if raw_authority.starts_with('[') {
        return raw_authority.contains(']');
    }
    let host = match raw_authority.rsplit_once(':') {
        Some((host, port)) if !port.is_empty() && port.chars().all(|c| c.is_ascii_digit()) => host,
        _ => raw_authority,
    };
    let host = host.rsplit_once('@').map_or(host, |(_, host)| host);
    !host.is_empty()
        && !host.starts_with('.')
        && (host.contains('.') || host.chars().all(|c| c.is_ascii_digit()))
        && host.split('.').next_back().is_some_and(|label| {
            !label.is_empty() && label.chars().all(|c| c.is_ascii_alphanumeric())
        })
}

/// True for a non-file URI scheme. A Windows drive (`C:\...`) and a line
/// suffix (`foo.rs:12`) are not schemes.
fn has_uri_scheme(link: &str) -> bool {
    let Some((scheme, rest)) = link.trim().split_once(':') else {
        return false;
    };
    scheme.len() > 1
        && scheme.chars().all(|c| c.is_ascii_alphabetic())
        && !rest.starts_with(|c: char| c.is_ascii_digit())
}

/// True when `link` should open as a workspace file instead of a browser URL.
/// Covers `file://` URLs plus anything that looks like a path with a file
/// extension (bare linkified paths and `[label](path)` markdown destinations).
pub fn is_file_link(link: &str) -> bool {
    let link = link.trim();
    if link.is_empty() || is_web_url(link) {
        return false;
    }
    if link.starts_with("file://") || is_known_bare_name(link) {
        return true;
    }
    if has_authority_prefix(link) || has_uri_scheme(link) {
        return false;
    }
    // Strip the :line:col suffix before checking for an extension.
    let path = strip_line_suffix(link);
    // A bare `pr.diff` is usually a dotted symbol name in agent output, not a
    // file. Directory-qualified patch/diff paths are still real files.
    if !path.contains(['/', '\\'])
        && let Some((_, ext)) = path.rsplit_once('.')
        && (ext.eq_ignore_ascii_case("diff") || ext.eq_ignore_ascii_case("patch"))
    {
        return false;
    }
    let file = path.rsplit('/').next().unwrap_or(path);
    let file = file.rsplit('\\').next().unwrap_or(file);
    match file.rfind('.') {
        Some(dot) if dot + 1 < file.len() => {
            let ext = &file[dot + 1..];
            !ext.is_empty()
                && ext.len() <= 10
                && ext.chars().all(|c| c.is_ascii_alphanumeric())
                && ext.chars().any(|c| c.is_ascii_alphabetic())
        }
        _ => false,
    }
}

/// Strip a trailing `:line` / `:line:col` suffix (`foo.ts:12:3` → `foo.ts`).
/// Phase 1 opens the file only; line jumping waits on viewer scroll support.
pub fn strip_line_suffix(link: &str) -> &str {
    let bytes = link.as_bytes();
    let mut end = link.len();
    let mut i = end;
    while i > 0 && bytes[i - 1].is_ascii_digit() {
        i -= 1;
    }
    if i < end && i > 0 && bytes[i - 1] == b':' && i != end {
        end = i - 1;
        // Optional :line (when both present, this is the line; else the single number)
        let mut j = end;
        while j > 0 && bytes[j - 1].is_ascii_digit() {
            j -= 1;
        }
        if j < end && j > 0 && bytes[j - 1] == b':' && j != end {
            end = j - 1;
        }
        // `end` is a byte offset into possibly non-ASCII text (a truncated
        // URL can end `…:12…`); snap back to a char boundary before slicing.
        while !link.is_char_boundary(end) {
            end -= 1;
        }
        link[..end].trim_end()
    } else {
        link.trim_end()
    }
}

/// Parse an optional 1-based line number from a trailing `:line` or `:line:col` suffix.
pub fn parse_line_suffix(link: &str) -> Option<u32> {
    let trimmed = link.trim();
    let stripped = strip_line_suffix(trimmed);
    if stripped.len() >= trimmed.len() {
        return None;
    }
    let suffix = &trimmed[stripped.len()..];
    let suffix = suffix.strip_prefix(':')?;
    let mut parts = suffix.split(':');
    let line_str = parts.next()?;
    line_str.parse::<u32>().ok().filter(|&l| l > 0)
}

/// Resolve a file link against the session cwd, then the pane project path.
/// Leaves `~/` paths for the caller: the desktop expands them against its
/// own home dir, a platform bridge resolves them on its own side.
pub fn resolve_file_link(link: &str, cwd: Option<&str>, project_path: Option<&str>) -> String {
    let mut raw = link.trim().to_owned();
    if raw.starts_with("file://") {
        raw = raw.trim_start_matches("file://").to_owned();
        if let Some(stripped) = raw.strip_prefix("localhost") {
            raw = stripped.to_owned();
        }
    }
    let mut path = strip_line_suffix(&raw).trim().to_owned();
    if path.contains('%') {
        path = percent_decode(&path);
    }
    if path.starts_with("~/") {
        return path;
    }
    if path.starts_with('/') || path.starts_with('\\') {
        return path;
    }
    let relative = path.strip_prefix("./").unwrap_or(&path);
    if let Some(cwd) = cwd.filter(|c| !c.is_empty()) {
        return crate::path::join_path_lexical(cwd, relative);
    }
    if let Some(root) = project_path.filter(|p| !p.is_empty()) {
        return crate::path::join_path_lexical(root, relative);
    }
    relative.to_owned()
}

fn percent_decode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '%' {
            let hi = chars.next().and_then(|c| c.to_digit(16));
            let lo = chars.next().and_then(|c| c.to_digit(16));
            match (hi, lo) {
                (Some(h), Some(l)) => out.push(char::from_u32(h * 16 + l).unwrap_or('\u{FFFD}')),
                _ => {
                    out.push('%');
                    if let Some(h) = hi {
                        out.push(char::from_u32(h).unwrap_or('\u{FFFD}'));
                    }
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// True for a link that is just a file name: no directory, not absolute, not
/// `~`-relative, not a `file://` URL. Joining one onto the session cwd only
/// finds the file when it happens to sit in that exact folder, so callers
/// look these up in the project instead.
pub fn is_bare_file_name(link: &str) -> bool {
    let name = strip_line_suffix(link.trim());
    !name.is_empty()
        && !name.contains(['/', '\\'])
        && !name.starts_with('~')
        && !link.trim().starts_with("file://")
}

/// Of several files that share a name, the one a person most likely meant:
/// the one living closest to `cwd`. Closeness is the number of leading path
/// components shared with `cwd`; ties go to the shallower path, then to
/// alphabetical order so the choice is stable between runs.
pub fn closest_match<'a>(cwd: Option<&str>, candidates: &'a [String]) -> Option<&'a str> {
    let cwd_parts: Vec<&str> = cwd
        .unwrap_or("")
        .split('/')
        .filter(|part| !part.is_empty())
        .collect();
    candidates
        .iter()
        .map(|candidate| {
            let parts: Vec<&str> = candidate.split('/').filter(|p| !p.is_empty()).collect();
            let shared = parts
                .iter()
                .zip(&cwd_parts)
                .take_while(|(a, b)| a == b)
                .count();
            (shared, parts.len(), candidate.as_str())
        })
        .min_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)).then(a.2.cmp(b.2)))
        .map(|(_, _, candidate)| candidate)
}

/// What opening a transcript file link should do. Decided purely from the
/// link text and session context — never from client-local disk state — so
/// desktop and mobile agree on when a link opens directly versus needs a
/// server-side lookup first.
pub enum FileLinkPlan {
    /// Open this resolved path directly; the fs endpoints resolve it
    /// server-side.
    Open {
        path: String,
        line: Option<u32>,
    },
    /// A bare name only resolves when the file sits in the cwd, so search the
    /// server's project for it and open the best match; `fallback` is the
    /// cwd-resolved guess for when the search finds nothing.
    Search {
        name: String,
        fallback: String,
        line: Option<u32>,
    },
}

/// Plan how to open a transcript file link. `expand_home` expands a leading
/// `~/` with the client's home directory, since only the client knows it.
pub fn plan_file_link(
    link: &str,
    cwd: Option<&str>,
    project_path: Option<&str>,
    expand_home: impl Fn(String) -> String,
) -> FileLinkPlan {
    let line = parse_line_suffix(link);
    let resolved = expand_home(resolve_file_link(link, cwd, project_path));
    if is_bare_file_name(link) {
        return FileLinkPlan::Search {
            name: strip_line_suffix(link.trim()).to_owned(),
            fallback: resolved,
            line,
        };
    }
    FileLinkPlan::Open {
        path: resolved,
        line,
    }
}
