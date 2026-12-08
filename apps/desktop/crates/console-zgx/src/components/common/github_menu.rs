use super::*;

/// The GitHub section shared by the two project menus. The parent owns all
/// backend calls; this only paints state and forwards callbacks.
pub fn github_menu_section(
    repos: Option<Vec<GithubRepo>>,
    loading: bool,
    has_error: bool,
    on_open: impl Fn(GithubRepo) + Clone + 'static,
    on_refresh: Action,
    on_connect: Action,
) -> Vec<MenuRow> {
    let mut items = vec![MenuRow {
        label: "GitHub".into(),
        icon: None,
        selected: false,
        disabled: true,
        on_click: None,
    }];
    if loading {
        items.push(MenuRow {
            label: "Loading repositories…".into(),
            icon: None,
            selected: false,
            disabled: true,
            on_click: None,
        });
        return items;
    }
    if let Some(repos) = repos {
        if repos.is_empty() {
            items.push(MenuRow {
                label: "No repositories found".into(),
                icon: None,
                selected: false,
                disabled: true,
                on_click: None,
            });
        }
        for repo in repos.iter().take(20) {
            let repo_for_click = repo.clone();
            let on_open = on_open.clone();
            items.push(MenuRow {
                label: repo.full_name.clone(),
                icon: Some(IconName::Github),
                selected: false,
                disabled: false,
                on_click: Some(Rc::new(move || on_open(repo_for_click.clone()))),
            });
        }
        items.push(MenuRow {
            label: "Refresh".into(),
            icon: Some(IconName::Refresh),
            selected: false,
            disabled: false,
            on_click: Some(on_refresh),
        });
        return items;
    }
    if has_error {
        // A real failure (network, server). The text is too long for a menu
        // row — it is logged by the caller — so the row stays inert and the
        // retry sits under it.
        items.push(MenuRow {
            label: "Couldn't load repositories".into(),
            icon: None,
            selected: false,
            disabled: true,
            on_click: None,
        });
        items.push(MenuRow {
            label: "Retry".into(),
            icon: Some(IconName::Refresh),
            selected: false,
            disabled: false,
            on_click: Some(on_refresh),
        });
        return items;
    }
    // Not connected: the fetch reports this as a state, not an error. Offer
    // the handoff to Settings > Providers.
    items.push(MenuRow {
        label: "Connect GitHub…".into(),
        icon: Some(IconName::Github),
        selected: false,
        disabled: false,
        on_click: Some(on_connect),
    });
    items
}
