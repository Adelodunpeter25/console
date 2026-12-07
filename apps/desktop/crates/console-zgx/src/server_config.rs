use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServerConfig {
    pub name: String,
    pub url: String,
    pub token: String,
}

/// One server per line: `name<TAB>url<TAB>device token`.
/// Kept outside the repo so device credentials never enter a commit.
pub fn path() -> PathBuf {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")));
    base.unwrap_or_else(std::env::temp_dir)
        .join("console-zgx")
        .join("servers")
}

pub fn load() -> Result<Vec<ServerConfig>, String> {
    let text = std::fs::read_to_string(path()).map_err(|error| {
        format!(
            "Cannot read {}: {error}. Pair each dev server and write its name, URL and token there.",
            path().display()
        )
    })?;

    let mut servers = Vec::new();
    for line in text.lines().map(str::trim).filter(|line| !line.is_empty()) {
        let mut fields = line.split('\t');
        let (Some(name), Some(url), Some(token)) = (fields.next(), fields.next(), fields.next())
        else {
            return Err(format!("Malformed server line in {}", path().display()));
        };
        servers.push(ServerConfig {
            name: name.to_owned(),
            url: url.to_owned(),
            token: token.to_owned(),
        });
    }
    if servers.is_empty() {
        return Err(format!("No servers in {}", path().display()));
    }
    Ok(servers)
}
