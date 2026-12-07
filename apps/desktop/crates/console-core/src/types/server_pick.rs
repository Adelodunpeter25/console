//! Which server a surface with no chat of its own starts on.

/// One saved server, as the picker sees it.
pub struct ServerChoice<'a> {
    pub id: &'a str,
    pub online: bool,
    /// Reachable state not known yet: saved, not probed, or reconnecting. The
    /// first frame happens before any probe answers, so a pick remembered from
    /// last launch is `pending`, not unusable.
    pub pending: bool,
    pub is_local: bool,
}

/// The starting server: the user's own pick if it is still saved and online,
/// else the filter, else the server of the chat opened last, else the local
/// server, else the first.
///
/// A server whose state is not known yet keeps its place in that order rather
/// than being skipped: at first paint nothing has been probed, and treating
/// "not answered yet" as "not there" silently started the app on a different
/// server on every launch. Only a server known to be down is skipped while a
/// live alternative exists, and with nothing live the first saved server is
/// returned so the page can say it is unreachable.
pub fn starting_server<'a>(
    servers: &[ServerChoice<'a>],
    picked: Option<&str>,
    filter: Option<&str>,
    last_chat: Option<&str>,
) -> Option<&'a str> {
    let preference = [picked, filter, last_chat];
    let usable = |live_only: bool| {
        preference
            .iter()
            .flatten()
            .find_map(|id| {
                servers
                    .iter()
                    .find(|s| s.id == *id && (s.online || (!live_only && s.pending)))
                    .map(|s| s.id)
            })
    };
    usable(true)
        .or_else(|| usable(false))
        .or_else(|| {
            servers
                .iter()
                .find(|s| (s.online || s.pending) && s.is_local)
                .map(|s| s.id)
        })
        .or_else(|| {
            servers
                .iter()
                .find(|s| s.online || s.pending)
                .map(|s| s.id)
        })
        .or_else(|| servers.first().map(|s| s.id))
}
