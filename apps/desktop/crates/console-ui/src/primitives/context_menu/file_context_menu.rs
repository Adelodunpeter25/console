//! Context-menu presentation for file-tree rows.
//!
//! Offers open (editor / browser for HTML), download, and delete. The row owns
//! the callbacks; this component only decides the entries and their order.

use std::rc::Rc;

use gpui::{
    AnyElement, App, ElementId, InteractiveElement, IntoElement, ParentElement, Styled, Window,
};

use crate::primitives::IconName;
use crate::primitives::menu::{ContextMenuHandle, MenuItem, context_menu};

fn menu_handle(id: &ElementId, window: &mut Window, cx: &mut App) -> ContextMenuHandle {
    window
        .use_keyed_state(id.clone(), cx, |_, cx| ContextMenuHandle::new(cx))
        .read(cx)
        .clone()
}

/// Options for a row's context menu. Callbacks are owned by the row so this
/// component stays independent of app state and the backend client.
pub struct FileMenuActions {
    /// Folders only get Delete; files get the full menu.
    pub is_dir: bool,
    pub on_open_editor: Box<dyn Fn(&mut Window, &mut App) + 'static>,
    /// Present only for HTML files; `None` hides the browser entry.
    pub on_open_browser: Option<Box<dyn Fn(&mut Window, &mut App) + 'static>>,
    pub on_download: Box<dyn Fn(&mut Window, &mut App) + 'static>,
    pub on_delete: Box<dyn Fn(&mut Window, &mut App) + 'static>,
}

/// Attach a file-tree context menu to an element (right-click / context menu).
pub fn file_context_menu<E>(
    element: E,
    id: impl Into<ElementId>,
    window: &mut Window,
    cx: &mut App,
    actions: FileMenuActions,
) -> AnyElement
where
    E: InteractiveElement + ParentElement + Styled + IntoElement + 'static,
{
    let id: ElementId = id.into();
    let handle = menu_handle(&id, window, cx);
    let is_dir = actions.is_dir;
    let on_open_editor = Rc::new(actions.on_open_editor);
    let on_open_browser = actions.on_open_browser.map(Rc::new);
    let on_download = Rc::new(actions.on_download);
    let on_delete = Rc::new(actions.on_delete);

    context_menu(element, id, &handle, move |_| {
        let on_open_editor = on_open_editor.clone();
        let on_open_browser = on_open_browser.clone();
        let on_download = on_download.clone();
        let on_delete = on_delete.clone();
        let mut items = Vec::new();
        // Only HTML rows carry a browser handler; the two open entries belong
        // to those rows, while every other file offers just Download and Delete.
        if !is_dir && on_open_browser.is_some() {
            items.push(
                MenuItem::new("Open in editor", move |window, cx| {
                    on_open_editor(window, cx)
                })
                .icon(IconName::File.path()),
            );
            if let Some(on_open_browser) = on_open_browser {
                items.push(
                    MenuItem::new("Open in browser", move |window, cx| {
                        on_open_browser(window, cx)
                    })
                    .icon(IconName::Globe.path()),
                );
            }
            items.push(MenuItem::Separator);
        }
        if !is_dir {
            items.push(
                MenuItem::new("Download", move |window, cx| on_download(window, cx))
                    .icon(IconName::Download.path()),
            );
            items.push(MenuItem::Separator);
        }
        items.push(
            MenuItem::new("Delete", move |window, cx| on_delete(window, cx))
                .icon(IconName::TrashBinMinimalistic.path())
                .destructive(true),
        );
        items
    })
}
