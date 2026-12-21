use crate::primitives::tooltip::Tooltip;
use crate::theme::Theme;
use console_core::types::{UsageBucket, UsageStats, UsageTotals};
use gpui::prelude::FluentBuilder;
use gpui::{
    App, ElementId, Hsla, InteractiveElement, IntoElement, MouseButton, ParentElement,
    StatefulInteractiveElement, Styled, Window, div, px,
};
use std::rc::Rc;

const CHART_HEIGHT: f32 = 140.0;

pub fn format_tokens(v: i64) -> String {
    let f = v as f64;
    if f >= 1e9 {
        format!("{:.1}B", f / 1e9)
    } else if f >= 1e6 {
        format!("{:.1}M", f / 1e6)
    } else if f >= 1e3 {
        format!("{:.1}K", f / 1e3)
    } else {
        v.to_string()
    }
}

fn totals_of(bucket: &UsageBucket) -> UsageTotals {
    bucket.totals.clone().unwrap_or_default()
}

fn stat_cell(theme: &Theme, label: &str, value: String, sub: String) -> impl IntoElement {
    div()
        .flex_1()
        .p(px(12.0))
        .flex()
        .flex_col()
        .gap(px(3.0))
        .child(
            div()
                .text_size(px(11.0))
                .text_color(theme.text_tertiary)
                .child(label.to_string()),
        )
        .child(
            div()
                .text_size(px(20.0))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(theme.text)
                .child(value),
        )
        .child(
            div()
                .text_size(px(11.0))
                .text_color(theme.text_tertiary)
                .child(sub),
        )
}

fn card(theme: &Theme, title: &str) -> gpui::Div {
    card_with_action(theme, title, None)
}

fn card_with_action(theme: &Theme, title: &str, action: Option<gpui::AnyElement>) -> gpui::Div {
    div()
        .p(px(14.0))
        .rounded(px(8.0))
        .border_1()
        .border_color(theme.border)
        .bg(theme.surface)
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(px(12.5))
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(theme.text)
                        .child(title.to_string()),
                )
                .children(action),
        )
}

pub fn underline_tabs(
    theme: &Theme,
    id: &str,
    options: Vec<(String, bool, Rc<dyn Fn(&mut Window, &mut App)>)>,
) -> impl IntoElement {
    div()
        .flex()
        .gap(px(20.0))
        .border_b_1()
        .border_color(theme.border)
        .children(
            options
                .into_iter()
                .enumerate()
                .map(|(i, (label, active, on_select))| {
                    div()
                        .id(ElementId::from(format!("{id}-{i}")))
                        .pb(px(8.0))
                        .cursor_pointer()
                        .border_b_2()
                        .border_color(if active {
                            theme.accent
                        } else {
                            gpui::transparent_black()
                        })
                        .on_mouse_down(MouseButton::Left, move |_e, window, cx| {
                            cx.stop_propagation();
                            (on_select)(window, cx);
                        })
                        .child(
                            div()
                                .text_size(px(13.0))
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .text_color(if active {
                                    theme.text
                                } else {
                                    theme.text_secondary
                                })
                                .child(label),
                        )
                }),
        )
}

fn legend(theme: &Theme) -> impl IntoElement {
    let items = [
        ("Cache read", 0),
        ("Cache write", 1),
        ("Input", 2),
        ("Output", 3),
    ];
    div().flex().gap(px(12.0)).children(items.map(|(name, i)| {
        div()
            .flex()
            .items_center()
            .gap(px(4.0))
            .child(
                div()
                    .w(px(8.0))
                    .h(px(8.0))
                    .rounded(px(2.0))
                    .bg(theme.chart[i]),
            )
            .child(
                div()
                    .text_size(px(11.0))
                    .text_color(theme.text_tertiary)
                    .child(name),
            )
    }))
}

fn day_label(key: &str) -> String {
    chrono::NaiveDate::parse_from_str(key, "%Y-%m-%d")
        .map(|d| d.format("%b %-d").to_string())
        .unwrap_or_else(|_| key.to_string())
}

fn day_tooltip(b: &UsageBucket) -> String {
    let t = totals_of(b);
    if t.runs == 0 {
        return format!("{}\nNo runs", day_label(&b.key));
    }
    format!(
        "{}\n{} processed · {:.1}% hit rate\nCache read {}\nCache write {}\nInput {}\nOutput {}\n{} runs",
        day_label(&b.key),
        format_tokens(t.processed),
        t.hit_rate,
        format_tokens(t.cache_read),
        format_tokens(t.cache_write),
        format_tokens(t.input),
        format_tokens(t.output),
        t.runs
    )
}

fn daily_chart(theme: &Theme, daily: &[UsageBucket]) -> impl IntoElement {
    let max = daily
        .iter()
        .map(|b| {
            let t = totals_of(b);
            t.processed + t.output
        })
        .max()
        .unwrap_or(0)
        .max(1) as f32;
    let seg = |value: i64, color: Hsla| {
        div()
            .w_full()
            .h(px(value as f32 / max * CHART_HEIGHT))
            .bg(color)
    };
    let bars = div()
        .flex()
        .items_end()
        .gap(px(3.0))
        .h(px(CHART_HEIGHT))
        .children(daily.iter().enumerate().map(|(i, b)| {
            let t = totals_of(b);
            div()
                .id(ElementId::from(format!("usage-day-{i}")))
                .flex_1()
                .h_full()
                .flex()
                .flex_col()
                .justify_end()
                .rounded_t(px(2.0))
                .overflow_hidden()
                .hover(|s| s.bg(theme.overlay))
                .tooltip(Tooltip::text(day_tooltip(b)))
                .when(t.runs == 0, |s| {
                    s.child(div().w_full().h(px(2.0)).bg(theme.border_strong))
                })
                .child(seg(t.output, theme.chart[3]))
                .child(seg(t.input, theme.chart[2]))
                .child(seg(t.cache_write, theme.chart[1]))
                .child(seg(t.cache_read, theme.chart[0]))
        }));
    // Every bar is dated, quiet days included. A full "Dec 11" is wider than a
    // bar once there are more than ~14 of them, so denser ranges show the day
    // number and add the month only where it starts or changes. The 90 day chart
    // is too dense even for that and labels every Nth bar.
    let len = daily.len();
    let step = if len > 31 { 8 } else { 1 };
    let compact = len > 14;
    let last = len.saturating_sub(1);
    let labels = div()
        .flex()
        .gap(px(3.0))
        .children(daily.iter().enumerate().map(|(i, b)| {
            let show = i % step == 0 || i == last;
            let new_month = i == 0 || b.key.get(8..10) == Some("01");
            let text = if !compact || len > 31 || new_month {
                day_label(&b.key)
            } else {
                b.key
                    .get(8..)
                    .unwrap_or("")
                    .trim_start_matches('0')
                    .to_string()
            };
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .justify_center()
                .when(show, |s| {
                    s.child(
                        div()
                            .whitespace_nowrap()
                            .text_size(px(if compact { 9.0 } else { 10.0 }))
                            .text_color(theme.text_tertiary)
                            .child(text),
                    )
                })
        }));
    div()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(bars)
        .child(labels)
}

fn share_row(theme: &Theme, name: String, bucket: &UsageBucket, color: Hsla) -> impl IntoElement {
    let t = totals_of(bucket);
    div()
        .flex()
        .flex_col()
        .gap(px(4.0))
        .child(
            div()
                .flex()
                .justify_between()
                .text_size(px(12.0))
                .child(div().text_color(theme.text).child(name))
                .child(div().text_color(theme.text_secondary).child(format!(
                    "{} · {:.1}%",
                    format_tokens(t.processed),
                    bucket.share
                ))),
        )
        .child(
            div()
                .w_full()
                .h(px(5.0))
                .rounded_full()
                .bg(theme.raised)
                .overflow_hidden()
                .child(
                    div()
                        .h_full()
                        .w(gpui::relative((bucket.share / 100.0).clamp(0.0, 1.0) as f32))
                        .rounded_full()
                        .bg(color),
                ),
        )
}

fn model_table(theme: &Theme, models: &[UsageBucket]) -> impl IntoElement {
    let cell = |text: String, w: f32, color: Hsla| {
        div()
            .w(px(w))
            .text_size(px(12.0))
            .text_color(color)
            .child(text)
    };
    let head = div()
        .flex()
        .child(
            div()
                .flex_1()
                .text_size(px(11.0))
                .text_color(theme.text_tertiary)
                .child("Model"),
        )
        .child(cell("Runs".into(), 60.0, theme.text_tertiary))
        .child(cell("Tokens".into(), 80.0, theme.text_tertiary))
        .child(cell("Share".into(), 70.0, theme.text_tertiary))
        .child(cell("Hit rate".into(), 70.0, theme.text_tertiary));
    div()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(head)
        .children(models.iter().map(|b| {
            let t = totals_of(b);
            div()
                .flex()
                .pt(px(8.0))
                .border_t_1()
                .border_color(theme.border)
                .child(
                    div()
                        .flex_1()
                        .text_size(px(12.0))
                        .text_color(theme.text)
                        .child(b.key.clone()),
                )
                .child(cell(t.runs.to_string(), 60.0, theme.text_secondary))
                .child(cell(format_tokens(t.processed), 80.0, theme.text_secondary))
                .child(cell(format!("{:.1}%", b.share), 70.0, theme.text_secondary))
                .child(cell(
                    format!("{:.1}%", t.hit_rate),
                    70.0,
                    theme.text_secondary,
                ))
        }))
}

pub fn segmented(
    theme: &Theme,
    id: &str,
    options: Vec<(String, bool, Rc<dyn Fn(&mut Window, &mut App)>)>,
) -> impl IntoElement {
    div()
        .flex()
        .rounded(px(6.0))
        .border_1()
        .border_color(theme.border_strong)
        .overflow_hidden()
        .children(
            options
                .into_iter()
                .enumerate()
                .map(|(i, (label, active, on_select))| {
                    div()
                        .id(ElementId::from(format!("{id}-{i}")))
                        .px(px(10.0))
                        .py(px(4.0))
                        .cursor_pointer()
                        .bg(if active {
                            theme.overlay_strong
                        } else {
                            theme.raised
                        })
                        .on_mouse_down(MouseButton::Left, move |_e, window, cx| {
                            cx.stop_propagation();
                            (on_select)(window, cx);
                        })
                        .child(
                            div()
                                .text_size(px(12.0))
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .text_color(if active {
                                    theme.text
                                } else {
                                    theme.text_secondary
                                })
                                .child(label),
                        )
                }),
        )
}

pub fn usage_stats_view(
    theme: &Theme,
    stats: Option<&UsageStats>,
    loading: bool,
    days: i32,
    on_days: Rc<dyn Fn(i32, &mut Window, &mut App)>,
) -> impl IntoElement {
    let make_range = || {
        segmented(
            theme,
            "usage-days",
            [7, 30, 90]
                .into_iter()
                .map(|d| {
                    let cb = on_days.clone();
                    let handler: Rc<dyn Fn(&mut Window, &mut App)> =
                        Rc::new(move |w, cx| (cb)(d, w, cx));
                    (format!("{d}d"), d == days, handler)
                })
                .collect(),
        )
    };
    let body = match stats {
        None => div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(div().flex().justify_end().child(make_range()))
            .child(
                div()
                    .text_size(px(12.0))
                    .text_color(theme.text_tertiary)
                    .child(if loading {
                        "Loading usage..."
                    } else {
                        "No usage data yet."
                    }),
            )
            .into_any_element(),
        Some(s) if s.totals.as_ref().map_or(0, |t| t.runs) == 0 => div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(div().flex().justify_end().child(make_range()))
            .child(
                div()
                    .text_size(px(12.0))
                    .text_color(theme.text_tertiary)
                    .child("No runs recorded in this range yet. Usage is counted from new runs."),
            )
            .into_any_element(),
        Some(s) => {
            let t = s.totals.clone().unwrap_or_default();
            div()
                .flex()
                .flex_col()
                .gap(px(12.0))
                .child(
                    div()
                        .flex()
                        .rounded(px(8.0))
                        .border_1()
                        .border_color(theme.border)
                        .bg(theme.surface)
                        .child(stat_cell(
                            theme,
                            "Processed tokens",
                            format_tokens(t.processed),
                            format!("{} turns · {} runs", t.turns, t.runs),
                        ))
                        .child(stat_cell(
                            theme,
                            "Cached input",
                            format_tokens(t.cache_read),
                            format!("{:.1}% hit rate", t.hit_rate),
                        ))
                        .child(stat_cell(
                            theme,
                            "Uncached input",
                            format_tokens(t.input),
                            format!("{} cache writes", format_tokens(t.cache_write)),
                        ))
                        .child(stat_cell(
                            theme,
                            "Output",
                            format_tokens(t.output),
                            "generated".to_string(),
                        ))
                        .child(stat_cell(
                            theme,
                            "Cache misses",
                            t.miss_turns.to_string(),
                            format!("{} cold", t.cold_misses),
                        )),
                )
                .child(
                    card_with_action(theme, "Daily tokens", Some(make_range().into_any_element()))
                        .child(legend(theme))
                        .child(daily_chart(theme, &s.daily)),
                )
                .child(
                    card(theme, "By provider").children(
                        s.providers
                            .iter()
                            .enumerate()
                            .map(|(i, b)| share_row(theme, b.key.clone(), b, theme.chart[i % 8])),
                    ),
                )
                .child(card(theme, "By model").child(model_table(theme, &s.models)))
                .into_any_element()
        }
    };
    div().flex().flex_col().gap(px(12.0)).child(body)
}
