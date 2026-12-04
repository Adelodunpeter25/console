//! Which server a surface with no chat of its own starts on.

/// One saved server, as the picker sees it.
pub struct ServerChoice<'a> {
    pub id: &'a str,
    pub online: bool,
    pub is_local: bool,
}

/// The starting server: the user's own pick if it is still saved and online, else
/// the filter, else the server of the chat opened last, else the local server,
/// else the first. Only an online server is used as a starting value, so a stale
/// id never lands on a server that is not there; with nothing online the first
/// saved server is returned so the page can say it is unreachable.
pub fn starting_server<'a>(
    servers: &[ServerChoice<'a>],
    picked: Option<&str>,
    filter: Option<&str>,
    last_chat: Option<&str>,
) -> Option<&'a str> {
    let usable = |id: Option<&str>| {
        id.and_then(|id| servers.iter().find(|s| s.id == id && s.online))
            .map(|s| s.id)
    };
    usable(picked)
        .or_else(|| usable(filter))
        .or_else(|| usable(last_chat))
        .or_else(|| {
            servers
                .iter()
                .find(|s| s.online && s.is_local)
                .map(|s| s.id)
        })
        .or_else(|| servers.iter().find(|s| s.online).map(|s| s.id))
        .or_else(|| servers.first().map(|s| s.id))
}
