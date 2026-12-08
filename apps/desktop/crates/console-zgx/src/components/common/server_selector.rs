use super::*;

/// The server chip. `selected` is the server id currently in use. The GPUI
/// version opened a dropdown through a `ContextMenuHandle`; here `open` is the
/// signal the caller owns.
pub fn server_selector(
    servers: Vec<crate::state::environment::EnvironmentRow>,
    selected: Option<String>,
    open: Signal<bool>,
    on_select: StringAction,
) -> View {
    let label = selected
        .as_deref()
        .and_then(|id| servers.iter().find(|s| s.id == id))
        .map(|s| s.name.clone())
        .unwrap_or_else(|| "Choose a server".to_string());
    let trigger = row()
        .h(26.)
        .px(8.)
        .rounded(6.)
        .bg(token("console.overlay"))
        .hover(|style| style.bg(token("console.overlay_strong")))
        .items_center()
        .gap_x(5.)
        .text_size(11.5)
        .text_color(token("console.text_secondary"))
        .child(app_icon(IconName::Server, 11.))
        .child(text(label.clone()).min_w(0.).truncate())
        .child(app_icon(IconName::ChevronDown, 11.));
    popover("server-selector", open, trigger).children(servers.iter().map(|server| {
        let id = server.id.clone();
        let on_select = on_select.clone();
        let label = if server.probe_state == crate::state::environment::ProbeState::Failed {
            format!("{} (unreachable)", server.name)
        } else {
            server.name.clone()
        };
        menu_item(label)
            .menu_checked(selected.as_deref() == Some(server.id.as_str()))
            .on_click(move || on_select(id.clone()))
    }))
}
