use super::*;

/// One selectable mode row above the branch list — the floating card's
/// "Project branch" / "New worktree" choices. The docked footer passes none.
pub struct BranchModeRow {
    pub label: &'static str,
    pub selected: bool,
    pub on_choose: Action,
}

/// Rows only the docked footer offers: "New project…" and "No project".
pub struct ProjectMenuExtras {
    pub on_new_project: Action,
    pub on_no_project: Action,
    /// Whether "No project" is the current selection.
    pub none_selected: bool,
}

/// One menu row as the menu builders return them. The GPUI originals returned
/// `primitives::MenuItem`s; the zgx port renders rows directly, so this is the
/// smallest shape that keeps the builder signatures.
pub struct MenuRow {
    pub label: String,
    pub icon: Option<IconName>,
    pub selected: bool,
    pub disabled: bool,
    pub on_click: Option<Action>,
}

/// The project list, optionally followed by the footer's management rows.
/// `with_icons` is the one cosmetic difference between the surfaces.
pub fn project_menu_section(
    projects: &[ProjectInfo],
    selected_id: Option<String>,
    with_icons: bool,
    on_select: &StringAction,
    extras: Option<&ProjectMenuExtras>,
) -> Vec<MenuRow> {
    let mut items: Vec<MenuRow> = projects
        .iter()
        .map(|project| {
            let id = project.id.clone();
            let on_select = on_select.clone();
            MenuRow {
                label: project.name.clone(),
                icon: with_icons.then_some(IconName::Folder),
                selected: selected_id.as_deref() == Some(project.id.as_str()),
                disabled: false,
                on_click: Some(Rc::new(move || on_select(id.clone()))),
            }
        })
        .collect();

    let Some(extras) = extras else {
        return items;
    };
    if !items.is_empty() {
        items.push(MenuRow {
            label: String::new(),
            icon: None,
            selected: false,
            disabled: true,
            on_click: None,
        });
    }
    let on_new_project = extras.on_new_project.clone();
    items.push(MenuRow {
        label: "New project…".into(),
        icon: Some(IconName::FolderNew),
        selected: false,
        disabled: false,
        on_click: Some(on_new_project),
    });
    let on_no_project = extras.on_no_project.clone();
    items.push(MenuRow {
        label: "No project".into(),
        icon: Some(IconName::X),
        selected: extras.none_selected,
        disabled: false,
        on_click: Some(on_no_project),
    });
    items
}

/// The branch list. The card prepends its mode rows; the footer instead
/// appends a "New worktree…" action row via `new_worktree`, and renders "No
/// branches" when the list is empty. `is_selected` says which branch row
/// carries the check.
pub fn branch_menu_section(
    branches: &[GitBranchInfo],
    is_selected: impl Fn(&GitBranchInfo) -> bool,
    on_select: &StringAction,
    with_icons: bool,
    modes: &[BranchModeRow],
    new_worktree: Option<(Action, &str)>,
) -> Vec<MenuRow> {
    let mut items: Vec<MenuRow> = modes
        .iter()
        .map(|mode| {
            let on_choose = mode.on_choose.clone();
            MenuRow {
                label: mode.label.into(),
                icon: None,
                selected: mode.selected,
                disabled: false,
                on_click: Some(on_choose),
            }
        })
        .collect();

    if !items.is_empty() && !branches.is_empty() {
        items.push(MenuRow {
            label: String::new(),
            icon: None,
            selected: false,
            disabled: true,
            on_click: None,
        });
    }
    if items.is_empty() && branches.is_empty() {
        items.push(MenuRow {
            label: "No branches".into(),
            icon: None,
            selected: false,
            disabled: true,
            on_click: None,
        });
    }
    for info in branches.iter() {
        // Remote-tracking rows (origin/…) are worktree base choices, not
        // checkouts — `git switch` cannot check them out in place, so the
        // footer and the card's FromBranch mode never offer them.
        if info.remote {
            continue;
        }
        let name = info.name.clone();
        let on_select = on_select.clone();
        let selected = is_selected(info);
        items.push(MenuRow {
            label: name.clone(),
            icon: with_icons.then_some(IconName::GitBranch),
            selected,
            disabled: false,
            on_click: Some(Rc::new(move || on_select(name.clone()))),
        });
    }
    if let Some((on_new_worktree, label)) = new_worktree {
        if !items.is_empty() {
            items.push(MenuRow {
                label: String::new(),
                icon: None,
                selected: false,
                disabled: true,
                on_click: None,
            });
        }
        items.push(MenuRow {
            label: label.into(),
            icon: Some(IconName::GitBranch),
            selected: false,
            disabled: false,
            on_click: Some(on_new_worktree),
        });
    }
    items
}

/// Paint the menu rows a builder returned. This is the zgx stand-in for the
/// GPUI menu primitives: plain rows with the same metrics as `MenuItem`.
pub fn menu_rows(rows: Vec<MenuRow>) -> View {
    column()
        .w(260.)
        .gap(1.)
        .children(rows.into_iter().map(menu_row))
}

fn menu_row(entry: MenuRow) -> View {
    if entry.disabled && entry.label.is_empty() {
        // The separator row.
        return div().h(1.).w_full().my(4.).bg(token("console.border"));
    }
    let mut item = row()
        .id(format!("menu-row-{}", entry.label))
        .h(28.)
        .px(10.)
        .rounded(6.)
        .items_center()
        .gap(8.)
        .text_size(12.5)
        .text_color(if entry.disabled {
            token("console.text_ghost")
        } else {
            token("console.text_secondary")
        })
        .hover(|style| style.bg(token("console.overlay")));
    if let Some(icon) = entry.icon {
        item = item.child(app_icon(icon, 13.));
    }
    item = item.child(
        text(entry.label.clone())
            .grow()
            .min_w(0.)
            .truncate()
            .text_color(if entry.selected {
                token("console.text")
            } else {
                token("console.text_secondary")
            }),
    );
    if entry.selected {
        item = item.child(app_icon(IconName::Check, 12.));
    }
    if let Some(on_click) = entry.on_click.filter(|_| !entry.disabled) {
        item = item.on_click(move || on_click());
    }
    item
}
