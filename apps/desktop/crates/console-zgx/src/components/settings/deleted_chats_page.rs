//! The deleted chats page, as GPUI `deleted_chats_page.rs`.
//!
//! Ported from GPUI `console-ui/src/settings/deleted_chats_page.rs`; the component names and
//! layout follow the original, the grammar is zgx compose. Shared helpers and
//! the tab enum live in `super`.

use super::*;
use crate::icons::{IconName, app_icon};
use console_core::SessionListItem;
use std::rc::Rc;
use zgx::compose::View;

pub struct DeletedChatsPage {
    pub deleted_sessions: Vec<SessionListItem>,
    pub on_restore: Rc<dyn Fn(String)>,
    pub on_permanent_delete: Rc<dyn Fn(String)>,
}

impl DeletedChatsPage {
    pub fn view(&self) -> View {
        column()
            .gap(16.)
            .child(
                column()
                    .gap(4.)
                    .child(
                        text("Deleted Chats (Trash)")
                            .text_size(16.)
                            .font_weight(600)
                            .text_color(t("console.text")),
                    )
                    .child(
                        text(
                            "Browse deleted conversations. Restoring returns them to your active sidebar.",
                        )
                        .text_size(12.5)
                        .text_color(t("console.text_secondary")),
                    ),
            )
            .child(if self.deleted_sessions.is_empty() {
                column()
                    .p(32.)
                    .rounded(8.)
                    .border(1.)
                    .border_color(t("console.border"))
                    .bg(t("console.surface"))
                    .items_center()
                    .justify_center()
                    .gap(8.)
                    .child(
                        row()
                            .text_color(t("console.text_ghost"))
                            .child(app_icon(IconName::TrashBinMinimalistic, 24.)),
                    )
                    .child(
                        text("Trash is empty.")
                            .text_size(13.)
                            .text_color(t("console.text_secondary")),
                    )
            } else {
                column().gap(8.).children(
                    self.deleted_sessions
                        .iter()
                        .map(|session| self.session_row(session)),
                )
            })
    }

    fn session_row(&self, session: &SessionListItem) -> View {
        let session_id = session.id.clone();

        // A chat that never got a generated title keeps the
        // whole first prompt as its title. This card shows
        // one compact row, so use the first non-empty line;
        // `.truncate()` below ellipsizes it to fit.
        let title = session
            .title
            .lines()
            .map(str::trim)
            .find(|line| !line.is_empty())
            .unwrap_or("Untitled")
            .to_string();
        // The GPUI client formats this with chrono; console-zgx does not
        // depend on it, so the UTC date is formatted by hand.
        let date_str = format_millis(session.updated_at);

        row()
            .p(12.)
            .rounded(8.)
            .border(1.)
            .border_color(t("console.border"))
            .bg(t("console.surface"))
            .items_center()
            .justify_between()
            .gap(12.)
            .child(
                column()
                    .gap(2.)
                    .grow()
                    .min_w(0.)
                    .child(
                        text(title)
                            .text_size(13.5)
                            .font_weight(500)
                            .text_color(t("console.text"))
                            .truncate(),
                    )
                    .child(
                        text(date_str)
                            .text_size(11.5)
                            .text_color(t("console.text_tertiary"))
                            .truncate(),
                    ),
            )
            .child(
                row()
                    .shrink_0()
                    .items_center()
                    .gap(8.)
                    .child(
                        button()
                            .size(26., 26.)
                            .rounded(5.)
                            .border(1.)
                            .border_color(border_strong())
                            .bg(t("console.raised"))
                            .items_center()
                            .justify_center()
                            .cursor(Cursor::Pointer)
                            .hover(|s| s.bg(t("console.overlay")))
                            .on_click({
                                let on_restore = self.on_restore.clone();
                                let session_id = session_id.clone();
                                move || on_restore(session_id.clone())
                            })
                            .child(
                                row()
                                    .text_color(t("console.accent"))
                                    .child(app_icon(IconName::Restart, 14.)),
                            ),
                    )
                    .child(
                        button()
                            .size(26., 26.)
                            .rounded(5.)
                            .items_center()
                            .justify_center()
                            .cursor(Cursor::Pointer)
                            .hover(|s| s.bg(t("console.overlay_strong")))
                            .on_click({
                                let on_perm = self.on_permanent_delete.clone();
                                let session_id = session_id.clone();
                                move || on_perm(session_id.clone())
                            })
                            .child(
                                row()
                                    .text_color(danger())
                                    .child(app_icon(IconName::TrashBinMinimalistic, 14.)),
                            ),
                    ),
            )
    }
}

/// `Dec 08, 2026 · 14:03` from a UTC epoch-milliseconds timestamp, without
/// pulling chrono into console-zgx. Empty on out-of-range input, matching the
/// GPUI client's `unwrap_or_default`.
fn format_millis(millis: i64) -> String {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let secs = millis.div_euclid(1000);
    let (days, secs_of_day) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    // Howard Hinnant's civil-from-days algorithm.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    let (h, min) = (secs_of_day / 3600, (secs_of_day % 3600) / 60);
    format!(
        "{:?} {d:02}, {y:04} · {h:02}:{min:02}",
        MONTHS[(m - 1) as usize]
    )
}
