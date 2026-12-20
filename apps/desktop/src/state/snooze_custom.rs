//! Custom snooze deadline picker: a small modal with free-form date and
//! time fields (GPUI has no native date picker). Accepts the forms people
//! actually type — `2026-08-03 15:00`, `03.08.2026 15:00`, `tomorrow 9am`,
//! `in 2h`, `in 90m` — and shows a plain-English preview plus an error for
//! anything it cannot read, so a typo never silently snoozes wrong.

use gpui::{
    App, AppContext as _, Context, Entity, InteractiveElement, IntoElement, ParentElement, Render, Styled,
    Window, div, prelude::FluentBuilder, px,
};
use chrono::{Local, NaiveDate, TimeZone, Timelike};

use console_ui::input::ComposerInput;
use console_ui::theme::Theme;

gpui::actions!(console_snooze_custom, [SnoozeCustomConfirm, SnoozeCustomCancel]);
pub const SNOOZE_CUSTOM_CONTEXT: &str = "ConsoleSnoozeCustom";

pub struct SnoozeCustomPanel {
    when_input: Entity<ComposerInput>,
    session_id: Option<String>,
    open: bool,
    app_entity: Option<gpui::WeakEntity<super::ConsoleDesktopApp>>,
}

impl SnoozeCustomPanel {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let when_input = cx.new(|cx| {
            ComposerInput::new(window, cx)
                .search_field()
                .placeholder("e.g. tomorrow 9am, 2026-08-03 15:00, in 2h")
        });
        Self { when_input, session_id: None, open: false, app_entity: None }
    }

    pub fn open(&mut self, session_id: String, app: gpui::WeakEntity<super::ConsoleDesktopApp>, window: &mut Window, cx: &mut Context<Self>) {
        self.session_id = Some(session_id);
        self.app_entity = Some(app);
        self.open = true;
        self.when_input.update(cx, |input, cx| input.set_content("", cx));
        let focus = self.when_input.read(cx).focus();
        window.on_next_frame(move |window, _| { window.on_next_frame(move |window, cx| window.focus(&focus, cx)); });
        cx.notify();
    }

    fn hide(&mut self, cx: &mut Context<Self>) { self.open = false; self.session_id = None; cx.notify(); }

    fn confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.when_input.read(cx).content().trim().to_string();
        match parse_snooze_when(&text, Local::now()) {
            Ok(until_ms) => {
                let sid = self.session_id.clone(); let app = self.app_entity.clone();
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

impl Render for SnoozeCustomPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.open { return div().into_any_element(); }
        let theme = Theme::current(cx);
        let text = self.when_input.read(cx).content().trim().to_string();
        let preview = match parse_snooze_when(&text, Local::now()) {
            Ok(ms) => {
                let dt = chrono::DateTime::from_timestamp_millis(ms).map(|d| d.with_timezone(&Local));
                match dt { Some(d) => format!("Snooze until {}", d.format("%a %d %b, %H:%M")), None => String::new() }
            }
            Err(e) => e.to_string(),
        };
        let valid = parse_snooze_when(&text, Local::now()).is_ok();
        let entity = cx.entity().downgrade();
        let confirm_entity = entity.clone();
        let card = div()
            .occlude()
            .key_context(SNOOZE_CUSTOM_CONTEXT)
            .on_action(cx.listener(|this, _: &SnoozeCustomConfirm, window, cx| this.confirm(window, cx)))
            .on_action(cx.listener(|this, _: &SnoozeCustomCancel, _, cx| this.hide(cx)))
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .w(px(380.0)).p(px(16.0)).flex().flex_col().gap(px(10.0))
            .rounded(px(12.0)).border_1().border_color(theme.border_strong).bg(theme.menu).shadow_lg()
            .child(div().text_size(px(14.0)).font_weight(gpui::FontWeight::SEMIBOLD).text_color(theme.text).child("Snooze until"))
            .child(div().id("snooze-when-field").h(px(34.0)).px(px(10.0)).rounded(px(8.0)).border_1().border_color(theme.border_strong).bg(theme.inset).flex().items_center().child(self.when_input.clone()))
            .child(div().text_size(px(12.5)).text_color(if valid { theme.text_secondary } else { theme.warning }).child(preview))
            .child(div().flex().justify_end().gap(px(8.0))
                .child(div().id("snooze-cancel").px(px(12.0)).py(px(6.0)).rounded(px(7.0)).cursor_pointer().text_size(px(13.0)).text_color(theme.text_secondary).hover(|s| s.bg(theme.overlay))
                    .on_mouse_down(gpui::MouseButton::Left, { let e = entity.clone(); move |_, window, cx| { if let Some(p) = e.upgrade() { p.update(cx, |this, cx| this.hide(cx)); } window.refresh(); }}).child("Cancel"))
                .child(div().id("snooze-confirm").px(px(12.0)).py(px(6.0)).rounded(px(7.0)).cursor_pointer().text_size(px(13.0)).when(valid, |s| s.bg(theme.accent).text_color(gpui::white()))
                    .when(!valid, |s| s.text_color(theme.text_ghost))
                    .on_mouse_down(gpui::MouseButton::Left, move |_, window, cx| { if valid { if let Some(p) = confirm_entity.upgrade() { p.update(cx, |this, cx| this.confirm(window, cx)); } } window.refresh(); }).child("Snooze")))
            .into_any_element();
        div().absolute().inset_0().bg(theme.backdrop).flex().justify_center().items_start().pt(px(120.0))
            .on_mouse_down(gpui::MouseButton::Left, { let e = cx.entity().downgrade(); move |_, window, cx| { window.refresh(); if let Some(p) = e.upgrade() { p.update(cx, |this, cx| this.hide(cx)); } } })
            .child(card).into_any_element()
    }
}

pub fn parse_snooze_when(text: &str, now: chrono::DateTime<Local>) -> Result<i64, String> {
    let t = text.trim().to_lowercase();
    if t.is_empty() { return Err("Type when to snooze until.".into()); }
    let to_ms = |d: chrono::DateTime<Local>| d.timestamp_millis();
    if let Some(rest) = t.strip_prefix("in ") {
        let rest = rest.trim();
        let (n, unit) = rest.split_at(rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len()));
        let n: i64 = n.parse().map_err(|_| "Could not read that time.".to_string())?;
        let dur = match unit.trim() { "m" | "min" | "mins" | "minute" | "minutes" => chrono::Duration::minutes(n), "h" | "hr" | "hrs" | "hour" | "hours" => chrono::Duration::hours(n), "d" | "day" | "days" => chrono::Duration::days(n), _ => return Err("Could not read that time.".into()) };
        let when = now + dur;
        if when <= now { return Err("That time is in the past.".into()); }
        return Ok(to_ms(when));
    }
    let (date, time_part) = split_date_time(&t);
    let (h, m) = parse_time(time_part.as_deref()).ok_or("Could not read that time.")?;
    let naive_date = resolve_date(date.as_deref(), now).ok_or("Could not read that date.")?;
    let naive = naive_date.and_hms_opt(h, m, 0).ok_or("Could not read that time.")?;
    let local = Local.from_local_datetime(&naive).single().ok_or("That date/time does not exist.")?;
    if local <= now { return Err("That time is in the past.".into()); }
    Ok(to_ms(local))
}

fn split_date_time(t: &str) -> (Option<String>, Option<String>) {
    let parts: Vec<&str> = t.split_whitespace().collect();
    if parts.len() >= 2 {
        let last = parts[parts.len() - 1];
        if last.contains(':') || is_time_word(last) {
            let (d, rest) = parts.split_at(parts.len() - 1);
            return (Some(d.join(" ")), Some(rest[0].to_string()));
        }
    }
    (if parts.is_empty() { None } else { Some(t.to_string()) }, None)
}

fn is_time_word(s: &str) -> bool {
    let s = s.trim_end_matches(['.', ',']);
    s.ends_with("am") || s.ends_with("pm")
}

fn parse_time(part: Option<&str>) -> Option<(u32, u32)> {
    let Some(p) = part else { return Some((9, 0)); };
    let p = p.trim();
    for fmt in ["%H:%M", "%I:%M%p", "%I%p", "%H.%M"] {
        if let Ok(dt) = chrono::NaiveTime::parse_from_str(&p.to_uppercase().replace(' ', ""), fmt) {
            return Some((dt.hour(), dt.minute()));
        }
    }
    let digits: String = p.chars().filter(|c| c.is_ascii_digit()).collect();
    if digits.len() == 4 { let h: u32 = digits[0..2].parse().ok()?; let m: u32 = digits[2..4].parse().ok()?; if h < 24 && m < 60 { return Some((h, m)); } }
    if digits.len() == 3 { let h: u32 = digits[0..1].parse().ok()?; let m: u32 = digits[1..3].parse().ok()?; if h < 24 && m < 60 { return Some((h, m)); } }
    None
}

fn resolve_date(part: Option<&str>, now: chrono::DateTime<Local>) -> Option<NaiveDate> {
    let today = now.date_naive();
    let Some(p) = part.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()) else { return Some(today); };
    match p.as_str() {
        "today" => return Some(today),
        "tomorrow" => return today.succ_opt(),
        "tonight" => return Some(today),
        _ => {}
    }
    for fmt in ["%Y-%m-%d", "%d.%m.%Y", "%d/%m/%Y", "%m/%d/%Y", "%d-%m-%Y", "%Y/%m/%d"] {
        if let Ok(d) = NaiveDate::parse_from_str(&p, fmt) { return Some(d); }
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

