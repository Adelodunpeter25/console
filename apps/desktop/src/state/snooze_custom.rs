//! Custom snooze deadline picker: a modal calendar with a visual month
//! grid (GPUI has no native date picker), one-tap times with a typed
//! fallback, and a confirm button that names the exact deadline (or says
//! why it is invalid) before anything is sent.

use chrono::{Datelike, Local, NaiveDate, TimeZone, Timelike};
use gpui::{
    App, AppContext as _, Context, Entity, FocusHandle, InteractiveElement, IntoElement,
    ParentElement, Render, StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder,
    px,
};

use console_ui::input::ComposerInput;
use console_ui::primitives::{IconName, app_icon};
use console_ui::theme::Theme;

gpui::actions!(
    console_snooze_custom,
    [SnoozeCustomConfirm, SnoozeCustomCancel]
);
pub const SNOOZE_CUSTOM_CONTEXT: &str = "ConsoleSnoozeCustom";

pub struct SnoozeCustomPanel {
    time_input: Entity<ComposerInput>,
    session_id: Option<String>,
    open: bool,
    app_entity: Option<gpui::WeakEntity<super::ConsoleDesktopApp>>,
    view_year: i32,
    view_month: u32,
    selected: Option<NaiveDate>,
    typing_time: bool,
    focus: FocusHandle,
}

impl SnoozeCustomPanel {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let time_input = cx.new(|cx| {
            ComposerInput::new(window, cx)
                .search_field()
                .placeholder("09:00")
        });
        Self {
            time_input,
            session_id: None,
            open: false,
            app_entity: None,
            view_year: Local::now().year(),
            view_month: Local::now().month(),
            selected: None,
            typing_time: false,
            focus: cx.focus_handle(),
        }
    }

    pub fn open(
        &mut self,
        session_id: String,
        app: gpui::WeakEntity<super::ConsoleDesktopApp>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.session_id = Some(session_id);
        self.app_entity = Some(app);
        self.open = true;
        let now = Local::now();
        self.view_year = now.year();
        self.view_month = now.month();
        self.selected = Some(now.date_naive() + chrono::Duration::days(1));
        self.typing_time = false;
        self.time_input
            .update(cx, |input, cx| input.set_content(TIMES[0], cx));
        let focus = self.focus.clone();
        window.on_next_frame(move |window, _| {
            window.on_next_frame(move |window, cx| window.focus(&focus, cx));
        });
        cx.notify();
    }

    fn hide(&mut self, cx: &mut Context<Self>) {
        self.open = false;
        self.session_id = None;
        cx.notify();
    }

    fn deadline(&self, cx: &App) -> Result<i64, String> {
        let now = Local::now();
        let date = self.selected.ok_or("Pick a day.")?;
        let t = self.time_input.read(cx).content().trim().to_string();
        let (h, m) = parse_time(Some(&t)).ok_or("Time looks like HH:MM.")?;
        let naive = date
            .and_hms_opt(h, m, 0)
            .ok_or("That date/time does not exist.")?;
        let local = Local
            .from_local_datetime(&naive)
            .single()
            .ok_or("That date/time does not exist.")?;
        if local <= now {
            return Err("That time is in the past.".into());
        }
        Ok(local.timestamp_millis())
    }

    fn pick_day(&mut self, date: NaiveDate, cx: &mut Context<Self>) {
        self.selected = Some(date);
        self.view_year = date.year();
        self.view_month = date.month();
        cx.notify();
    }

    fn pick_time(&mut self, time: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        self.typing_time = false;
        self.time_input
            .update(cx, |input, cx| input.set_content(time, cx));
        window.focus(&self.focus, cx);
        cx.notify();
    }

    fn type_time(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.typing_time = true;
        let focus = self.time_input.read(cx).focus();
        window.on_next_frame(move |window, cx| window.focus(&focus, cx));
        cx.notify();
    }

    fn shift_month(&mut self, delta: i32, cx: &mut Context<Self>) {
        let mut y = self.view_year;
        let mut m = self.view_month as i32 + delta;
        while m < 1 {
            m += 12;
            y -= 1;
        }
        while m > 12 {
            m -= 12;
            y += 1;
        }
        let now = Local::now();
        if (y, m as u32) < (now.year(), now.month()) {
            return;
        }
        self.view_year = y;
        self.view_month = m as u32;
        cx.notify();
    }

    fn confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.deadline(cx) {
            Ok(until_ms) => {
                let sid = self.session_id.clone();
                let app = self.app_entity.clone();
                self.hide(cx);
                if let (Some(sid), Some(app)) = (sid, app) {
                    if let Some(app) = app.upgrade() {
                        app.update(cx, |this, cx| this.snooze_session(sid, until_ms, cx));
                    }
                }
                let _ = window;
            }
            Err(_) => cx.notify(),
        }
    }
}

const TIMES: [&str; 3] = ["09:00", "13:00", "18:00"];

fn month_cells(year: i32, month: u32) -> Vec<Option<NaiveDate>> {
    let first = NaiveDate::from_ymd_opt(year, month, 1).expect("valid month");
    let lead = first.weekday().num_days_from_monday() as usize;
    let mut cells: Vec<Option<NaiveDate>> = vec![None; lead];
    let mut day = 1u32;
    loop {
        match NaiveDate::from_ymd_opt(year, month, day) {
            Some(d) => {
                cells.push(Some(d));
                day += 1;
            }
            None => break,
        }
    }
    while cells.len() % 7 != 0 {
        cells.push(None);
    }
    cells
}

fn month_title(year: i32, month: u32) -> String {
    let first = NaiveDate::from_ymd_opt(year, month, 1).expect("valid month");
    first.format("%B %Y").to_string()
}

impl Render for SnoozeCustomPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.open {
            return div().into_any_element();
        }
        let theme = Theme::current(cx);
        let now = Local::now();
        let today = now.date_naive();
        let result = self.deadline(cx);
        let valid = result.is_ok();
        let preview = match &result {
            Ok(ms) => {
                let dt =
                    chrono::DateTime::from_timestamp_millis(*ms).map(|d| d.with_timezone(&Local));
                match dt {
                    Some(d) => format!("Snooze until {}", d.format("%a %-d %b, %H:%M")),
                    None => String::new(),
                }
            }
            Err(e) => e.clone(),
        };
        let entity = cx.entity().downgrade();
        let confirm_entity = entity.clone();
        // Header: month title + prev/next.
        let nav_btn =
            |id: &'static str, icon: IconName, entity: gpui::WeakEntity<Self>, delta: i32| {
                let e2 = entity;
                div()
                    .id(id)
                    .size(px(26.0))
                    .rounded(px(6.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .text_color(theme.text_secondary)
                    .hover(|s| s.bg(theme.overlay))
                    .on_mouse_down(gpui::MouseButton::Left, move |_, window, cx| {
                        window.refresh();
                        if let Some(p) = e2.upgrade() {
                            p.update(cx, |this, cx| this.shift_month(delta, cx));
                        }
                        cx.stop_propagation();
                    })
                    .child(app_icon(icon, 13.0, theme.text_secondary))
            };
        let header = div()
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .text_size(px(14.0))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(theme.text)
                    .child(month_title(self.view_year, self.view_month)),
            )
            .child(
                div()
                    .flex()
                    .gap(px(4.0))
                    .child(nav_btn(
                        "snooze-prev-month",
                        IconName::ChevronLeft,
                        entity.clone(),
                        -1,
                    ))
                    .child(nav_btn(
                        "snooze-next-month",
                        IconName::ChevronRight,
                        entity.clone(),
                        1,
                    )),
            );
        // Weekday header (Mon-first).
        let weekday_row = div().flex().gap(px(2.0)).children(
            ["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"]
                .into_iter()
                .map(|d| {
                    div()
                        .w(px(36.0))
                        .h(px(22.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(11.0))
                        .text_color(theme.text_ghost)
                        .child(d.to_string())
                }),
        );
        // Day grid.
        let mut grid = div().flex().flex_col().gap(px(2.0));
        let cells = month_cells(self.view_year, self.view_month);
        let current_weeks = cells
            .chunks(7)
            .filter(|week| week.iter().flatten().any(|date| *date >= today));
        for week in current_weeks {
            let mut row = div().flex().gap(px(2.0));
            for cell in week {
                match cell {
                    None => {
                        row = row.child(div().w(px(36.0)).h(px(32.0)));
                    }
                    Some(date) => {
                        let date = *date;
                        let is_sel = self.selected == Some(date);
                        let is_today = date == today;
                        let past = date < today;
                        let e2 = entity.clone();
                        let mut c = div()
                            .id(gpui::ElementId::Name(
                                format!("snooze-day-{}", date.format("%Y-%m-%d")).into(),
                            ))
                            .w(px(36.0))
                            .h(px(32.0))
                            .rounded(px(7.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(12.5))
                            .when(is_sel, |s| {
                                s.bg(theme.text)
                                    .text_color(theme.canvas)
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                            })
                            .when(!is_sel && is_today, |s| {
                                s.text_color(theme.accent)
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                            })
                            .when(!is_sel && !is_today && past, |s| {
                                s.text_color(theme.text_ghost)
                            })
                            .when(!is_sel && !is_today && !past, |s| s.text_color(theme.text));
                        if !past || is_sel {
                            c = c
                                .cursor_pointer()
                                .when(!is_sel, |s| s.hover(|s| s.bg(theme.overlay)))
                                .on_mouse_down(gpui::MouseButton::Left, move |_, window, cx| {
                                    window.refresh();
                                    if let Some(p) = e2.upgrade() {
                                        p.update(cx, |this, cx| this.pick_day(date, cx));
                                    }
                                    cx.stop_propagation();
                                });
                        }
                        row = row.child(c.child(date.day().to_string()));
                    }
                }
            }
            grid = grid.child(row);
        }
        let typed = self.time_input.read(cx).content().trim().to_string();
        let time_chip = |id: &'static str, label: &'static str, active: bool| {
            div()
                .id(id)
                .flex_1()
                .h(px(30.0))
                .rounded(px(8.0))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .text_size(px(12.0))
                .when(active, |s| s.bg(theme.text).text_color(theme.canvas))
                .when(!active, |s| {
                    s.bg(theme.overlay)
                        .text_color(theme.text)
                        .hover(|s| s.bg(theme.overlay_strong))
                })
                .child(label)
        };
        let times = div()
            .flex()
            .gap(px(6.0))
            .children(TIMES.into_iter().map(|time| {
                time_chip(time, time, !self.typing_time && typed == time).on_click(
                    cx.listener(move |this, _, window, cx| this.pick_time(time, window, cx)),
                )
            }))
            .child(
                time_chip("snooze-time-other", "Other", self.typing_time)
                    .on_click(cx.listener(|this, _, window, cx| this.type_time(window, cx))),
            );
        let confirm = div()
            .id("snooze-confirm")
            .h(px(34.0))
            .rounded(px(8.0))
            .flex()
            .items_center()
            .justify_center()
            .text_size(px(12.5))
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .when(valid, |s| {
                s.bg(theme.text)
                    .text_color(theme.canvas)
                    .cursor_pointer()
                    .hover(|s| s.opacity(0.9))
            })
            .when(!valid, |s| s.bg(theme.overlay).text_color(theme.warning))
            .on_mouse_down(gpui::MouseButton::Left, move |_, window, cx| {
                if valid && let Some(p) = confirm_entity.upgrade() {
                    p.update(cx, |this, cx| this.confirm(window, cx));
                }
                window.refresh();
            })
            .child(preview);
        let card = div()
            .occlude()
            .track_focus(&self.focus)
            .key_context(SNOOZE_CUSTOM_CONTEXT)
            .on_action(
                cx.listener(|this, _: &SnoozeCustomConfirm, window, cx| this.confirm(window, cx)),
            )
            .on_action(cx.listener(|this, _: &SnoozeCustomCancel, _, cx| this.hide(cx)))
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .w(px(294.0))
            .p(px(14.0))
            .flex()
            .flex_col()
            .gap(px(12.0))
            .rounded(px(14.0))
            .border_1()
            .border_color(theme.border_strong)
            .bg(theme.menu)
            .shadow_lg()
            .child(header)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(weekday_row)
                    .child(grid),
            )
            .child(div().h(px(1.0)).bg(theme.border))
            .child(times)
            .when(self.typing_time, |el| {
                el.child(
                    div()
                        .h(px(32.0))
                        .px(px(10.0))
                        .rounded(px(8.0))
                        .border_1()
                        .border_color(theme.border_strong)
                        .bg(theme.inset)
                        .flex()
                        .items_center()
                        .child(self.time_input.clone()),
                )
            })
            .child(confirm)
            .into_any_element();
        div()
            .absolute()
            .inset_0()
            .bg(theme.backdrop)
            .flex()
            .justify_center()
            .items_start()
            .pt(px(96.0))
            .on_mouse_down(gpui::MouseButton::Left, {
                let e = cx.entity().downgrade();
                move |_, window, cx| {
                    window.refresh();
                    if let Some(p) = e.upgrade() {
                        p.update(cx, |this, cx| this.hide(cx));
                    }
                }
            })
            .child(card)
            .into_any_element()
    }
}
fn parse_time(part: Option<&str>) -> Option<(u32, u32)> {
    let Some(p) = part else {
        return Some((9, 0));
    };
    let p = p.trim();
    for fmt in ["%H:%M", "%I:%M%p", "%I%p", "%H.%M"] {
        if let Ok(dt) = chrono::NaiveTime::parse_from_str(&p.to_uppercase().replace(' ', ""), fmt) {
            return Some((dt.hour(), dt.minute()));
        }
    }
    let digits: String = p.chars().filter(|c| c.is_ascii_digit()).collect();
    if digits.len() == 4 {
        let h: u32 = digits[0..2].parse().ok()?;
        let m: u32 = digits[2..4].parse().ok()?;
        if h < 24 && m < 60 {
            return Some((h, m));
        }
    }
    if digits.len() == 3 {
        let h: u32 = digits[0..1].parse().ok()?;
        let m: u32 = digits[1..3].parse().ok()?;
        if h < 24 && m < 60 {
            return Some((h, m));
        }
    }
    None
}

pub fn init(cx: &mut App) {
    use gpui::KeyBinding;
    cx.bind_keys([
        KeyBinding::new("enter", SnoozeCustomConfirm, Some(SNOOZE_CUSTOM_CONTEXT)),
        KeyBinding::new("escape", SnoozeCustomCancel, Some(SNOOZE_CUSTOM_CONTEXT)),
    ]);
}
