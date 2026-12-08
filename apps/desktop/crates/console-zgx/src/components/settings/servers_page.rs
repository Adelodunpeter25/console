//! The servers settings page, as GPUI `servers_page.rs`.
//!
//! Ported from GPUI `console-ui/src/settings/servers_page.rs`; the component names and
//! layout follow the original, the grammar is zgx compose. Shared helpers and
//! the tab enum live in `super`.

use super::*;
use crate::icons::{IconName, app_icon};
use std::rc::Rc;
use zgx::compose::View;

/// The servers settings page: the environment list, with test/edit/remove
/// actions and the two buttons that open the modals.
pub struct ServersPage {
    pub environments: Vec<EnvironmentRow>,
    /// Open the add/edit modal.
    pub on_toggle_add: Rc<dyn Fn(bool)>,
    /// Open the "pair a phone" modal, which shows a QR code to scan.
    pub on_pair_device: Rc<dyn Fn()>,
    pub on_probe: Rc<dyn Fn(String)>,
    pub on_edit: Rc<dyn Fn(String)>,
    pub on_remove: Rc<dyn Fn(String)>,
}

impl ServersPage {
    pub fn view(&self) -> View {
        let on_probe = self.on_probe.clone();
        let on_edit = self.on_edit.clone();
        let on_remove = self.on_remove.clone();

        column()
            .gap(16.)
            .child(
                row()
                    .justify_between()
                    .items_center()
                    .child(page_header(
                        "Server Environments",
                        "Configure backend servers, local daemons, and endpoints.",
                    ))
                    .child(
                        row()
                            .gap(8.)
                            .items_center()
                            // Pair a phone: a QR code the phone scans.
                            .child(
                                ghost_button("Pair a phone", {
                                    let f = self.on_pair_device.clone();
                                    move || f()
                                })
                                .child(
                                    row()
                                        .text_color(t("console.text"))
                                        .child(app_icon(IconName::Smartphone, 13.)),
                                ),
                            )
                            .child(
                                accent_button("Add Server", {
                                    let on_toggle_add = self.on_toggle_add.clone();
                                    move || on_toggle_add(true)
                                })
                                .child(
                                    row()
                                        .text_color(on_inverse())
                                        .child(app_icon(IconName::Plus, 13.)),
                                ),
                            ),
                    ),
            )
            // Existing environments list
            .child(
                column()
                    .gap(10.)
                    .children(self.environments.iter().map(|env| {
                        let env_id = env.id.clone();
                        let (probe_text, probe_color) = match env.probe_state {
                            ProbeState::Ok => ("Reachable", t("console.accent")),
                            ProbeState::Reconnecting => ("Reconnecting", warning()),
                            ProbeState::Failed => ("Unreachable", danger()),
                            ProbeState::Probing => ("Checking...", t("console.accent")),
                            ProbeState::Unknown => ("Not tested", t("console.text_ghost")),
                        };

                        row()
                            .p(12.)
                            .rounded(8.)
                            .border(1.)
                            .border_color(t("console.border"))
                            .bg(t("console.surface"))
                            .items_center()
                            .justify_between()
                            .gap(10.)
                            .child(
                                row()
                                    .gap(10.)
                                    .items_center()
                                    .child(status_dot(probe_color))
                                    .child(
                                        column()
                                            .gap(2.)
                                            .child(
                                                text(env.name.clone())
                                                    .text_size(13.5)
                                                    .font_weight(500)
                                                    .text_color(t("console.text")),
                                            )
                                            .child(
                                                row()
                                                    .gap(8.)
                                                    .items_center()
                                                    .child(
                                                        text(env.url.clone())
                                                            .text_size(11.5)
                                                            .text_color(t("console.text_tertiary")),
                                                    )
                                                    .child(
                                                        text(format!("· {probe_text}"))
                                                            .text_size(11.5)
                                                            .text_color(probe_color),
                                                    ),
                                            ),
                                    ),
                            )
                            .child(
                                row()
                                    .gap(6.)
                                    .items_center()
                                    .shrink_0()
                                    .child(
                                        button()
                                            .px(8.)
                                            .py(4.)
                                            .rounded(5.)
                                            .border(1.)
                                            .border_color(border_strong())
                                            .bg(t("console.raised"))
                                            .cursor(Cursor::Pointer)
                                            .hover(|s| s.bg(t("console.overlay")))
                                            .on_click({
                                                let on_probe = on_probe.clone();
                                                let env_id = env_id.clone();
                                                move || on_probe(env_id.clone())
                                            })
                                            .child(
                                                text("Test")
                                                    .text_size(11.5)
                                                    .text_color(t("console.text_secondary")),
                                            ),
                                    )
                                    .child(
                                        button()
                                            .px(8.)
                                            .py(4.)
                                            .rounded(5.)
                                            .border(1.)
                                            .border_color(border_strong())
                                            .bg(t("console.raised"))
                                            .cursor(Cursor::Pointer)
                                            .hover(|s| s.bg(t("console.overlay")))
                                            .on_click({
                                                let on_edit = on_edit.clone();
                                                let env_id = env_id.clone();
                                                move || on_edit(env_id.clone())
                                            })
                                            .child(
                                                text("Edit")
                                                    .text_size(11.5)
                                                    .text_color(t("console.text_secondary")),
                                            ),
                                    )
                                    .child(
                                        button()
                                            .px(6.)
                                            .py(4.)
                                            .rounded(5.)
                                            .cursor(Cursor::Pointer)
                                            .hover(|s| s.bg(t("console.overlay_strong")))
                                            .on_click({
                                                let on_remove = on_remove.clone();
                                                let env_id = env_id.clone();
                                                move || on_remove(env_id.clone())
                                            })
                                            .child(
                                                row().text_color(t("console.text_ghost")).child(
                                                    app_icon(IconName::TrashBinMinimalistic, 13.),
                                                ),
                                            ),
                                    ),
                            )
                    })),
            )
    }
}
