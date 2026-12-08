//! Ported from GPUI `console-ui/src/onboarding/`: full-window first-run setup
//! for one server, shown once per server instead of the workspace. Live setup
//! status mirrors the app's `state::onboarding::SetupStatus`, which this
//! library cannot name.

use std::rc::Rc;

use zgx::{
    compose::{View, component, prelude::*, scroll},
    scene::Color,
    theme::{Themed, token, tok},
};

use crate::icons::{IconName, app_icon};

/// Live setup status behind the steps.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SetupStatus {
    pub has_project: bool,
    pub has_provider: bool,
    pub has_github: bool,
}

impl SetupStatus {
    #[must_use]
    pub fn is_complete(&self) -> bool {
        self.has_project && self.has_provider && self.has_github
    }
}

/// Everything [`onboarding_panel`] renders, mapped from app state by the
/// caller. Callbacks fire when the matching step button or the skip button is
/// pressed.
#[derive(Clone)]
pub struct OnboardingPanel {
    pub server_name: String,
    pub status: SetupStatus,
    pub loading: bool,
    pub on_add_project: Rc<dyn Fn()>,
    pub on_open_providers: Rc<dyn Fn()>,
    pub on_open_github: Rc<dyn Fn()>,
    pub on_dismiss: Rc<dyn Fn()>,
}

/// Full-window first-run setup for one server. Fills the main window outright;
/// the window renders this instead of the workspace, which keeps the sidebar
/// and title bar out of the way.
#[must_use]
pub fn onboarding_panel(panel: OnboardingPanel) -> View {
    component(move |cx| {
        struct Step {
            icon: IconName,
            title: &'static str,
            detail: &'static str,
            done: bool,
            action: &'static str,
            on_click: Rc<dyn Fn()>,
        }

        let steps = vec![
            Step {
                icon: IconName::Folder,
                title: "Add a project",
                detail: "A project is the folder Console works in. Pick one to get going.",
                done: panel.status.has_project,
                action: "Add project",
                on_click: panel.on_add_project.clone(),
            },
            Step {
                icon: IconName::KeyMinimalistic,
                title: "Sign in to an AI provider",
                detail:
                    "Needed before a run can talk to a model. Paste a key or connect an account.",
                done: panel.status.has_provider,
                action: "Open providers",
                on_click: panel.on_open_providers.clone(),
            },
            Step {
                icon: IconName::Check,
                title: "Add a GitHub key",
                detail: "Lets the server clone your private repositories on your behalf.",
                done: panel.status.has_github,
                action: "Open account",
                on_click: panel.on_open_github.clone(),
            },
        ];

        let done_count = [
            panel.status.has_project,
            panel.status.has_provider,
            panel.status.has_github,
        ]
        .iter()
        .filter(|d| **d)
        .count();

        let cards = steps
            .into_iter()
            .map(|s| {
                (
                    s.icon,
                    s.title,
                    s.detail,
                    s.done,
                    s.action,
                    s.on_click,
                )
            })
            .map(|step| step_card(step, panel.loading))
            .collect::<Vec<_>>();

        div()
            .id("onboarding-scroll")
            .h_full()
            .w_full()
            .bg(token("console.canvas"))
            .child(
                scroll(cx.state(0.))
                    .h_full()
                    .w_full()
                    .scrollbar(true)
                    .child(
                        div()
                            .w(560.)
                            .max_w(560.)
                            .px(32.)
                            .py(72.)
                            .flex()
                            .flex_col()
                            // Heading
                            .child(
                                text("GETTING STARTED")
                                    .text_size(13.)
                                    .font_weight(600)
                                    .text_color(token("console.accent")),
                            )
                            .child(
                                text(format!("Set up {}", panel.server_name))
                                    .mt(10.)
                                    .text_size(28.)
                                    .font_weight(700)
                                    .text_color(token("console.text")),
                            )
                            .child(
                                text(
                                    "Three things make a server useful. None of them are \
                                     required to start working — skip anything you do not need \
                                     yet.",
                                )
                                .mt(10.)
                                .text_size(14.)
                                .text_wrap(true)
                                .text_color(token("console.text_secondary")),
                            )
                            // Progress, so a half-configured server is legible
                            // at a glance
                            .child(
                                div()
                                    .mt(24.)
                                    .h(4.)
                                    .w(186.)
                                    .rounded(2.)
                                    .bg(token("console.raised"))
                                    .child(
                                        div()
                                            .h(4.)
                                            .rounded(2.)
                                            .bg(token("console.accent"))
                                            // 0/3 reads as no bar; never negative.
                                            .w(match done_count {
                                                0 => 0.,
                                                _ => 186. * (done_count as f32 / 3.),
                                            }),
                                    ),
                            )
                            .child(
                                text(if panel.loading {
                                    "Checking what is already set up…".to_string()
                                } else if panel.status.is_complete() {
                                    "All set — this server is ready to use.".to_string()
                                } else {
                                    format!("{done_count} of 3 done")
                                })
                                .mt(8.)
                                .text_size(12.)
                                .text_color(token("console.text_tertiary")),
                            )
                            .child(div().h(28.))
                            // Steps
                            .child(div().flex().flex_col().gap(10.).children_vec(cards))
                            .child(div().h(28.))
                            // Footer
                            .child(
                                row()
                                    .items_center()
                                    .justify_end()
                                    .child(
                                        div()
                                            .id("onboarding-dismiss")
                                            .px(18.)
                                            .py(9.)
                                            .rounded(8.)
                                            .bg(token("console.raised"))
                                            .border(1.)
                                            .border_color(tok::BORDER_STRONG)
                                            .cursor(zgx::cursor::Cursor::Pointer)
                                            .hover(|s| s.bg(token("console.overlay")))
                                            .on_click({
                                                let on_dismiss = panel.on_dismiss.clone();
                                                move || (on_dismiss)()
                                            })
                                            .child(
                                                text("Skip setup")
                                                    .text_size(13.)
                                                    .font_weight(500)
                                                    .text_color(token("console.text")),
                                            ),
                                    ),
                            ),
                    ),
            )
    })
}

/// One step as a full-width card.
fn step_card(step: OnboardingStep, loading: bool) -> View {
    let (icon, title, detail, done, action, on_click) = step;
    // While the three checks are in flight the state is unknown, not false. A
    // greyed card plus a live button would read as "not done" for a server
    // that may already be fully configured.
    let actionable = !done && !loading;

    let tail: View = if done {
        text("Done")
            .shrink_0()
            .text_size(12.5)
            .font_weight(500)
            .text_color(tok::SUCCESS)
            .into()
    } else if loading {
        text("Checking…")
            .shrink_0()
            .text_size(12.5)
            .text_color(token("console.text_ghost"))
            .into()
    } else {
        div()
            .id(format!("onboarding-step-{title}"))
            .shrink_0()
            .px(14.)
            .py(8.)
            .rounded(7.)
            .bg(token("console.accent"))
            .cursor(zgx::cursor::Cursor::Pointer)
            .hover(|s| s.opacity(0.9))
            .on_click(move || {
                if actionable {
                    (on_click)();
                }
            })
            .child(
                text(action)
                    .text_size(12.5)
                    .font_weight(500)
                    .text_color(tok::ACCENT_TEXT),
            )
            .into()
    };

    row()
        .items_center()
        .gap(14.)
        .p(16.)
        .rounded(10.)
        .border(1.)
        .border_color(if done {
            color_of(token("console.border"))
        } else {
            color_of(tok::BORDER_STRONG)
        })
        .bg(token("console.surface"))
        .child(
            div()
                .shrink_0()
                .w(36.)
                .h(36.)
                .items_center()
                .justify_center()
                .rounded(8.)
                .bg(if done {
                    color_of(token("console.raised"))
                } else {
                    color_of(token("console.overlay"))
                })
                .text_color(if done {
                    color_of(tok::SUCCESS)
                } else {
                    color_of(token("console.text_secondary"))
                })
                .child(app_icon(if done { IconName::Check } else { icon }, 17.)),
        )
        .child(
            div()
                .grow()
                // A flex item's width never drops below its content's minimum,
                // and a text run reports its whole line as the minimum: without
                // this the detail never wraps and the row grows past the card.
                .min_w(0.)
                .flex()
                .flex_col()
                .gap(3.)
                .child(
                    text(title)
                        .text_size(14.5)
                        .font_weight(600)
                        // Done rows recede; pending rows are what the eye lands on.
                        .text_color(if done {
                            color_of(token("console.text_tertiary"))
                        } else {
                            color_of(token("console.text"))
                        }),
                )
                .child(
                    text(detail)
                        .text_size(12.5)
                        .text_wrap(true)
                        .text_color(token("console.text_tertiary")),
                ),
        )
        .child(tail)
}

/// Pin a token to a colour-typed style value, so `if` branches agree.
fn color_of(value: impl Into<Themed<Color>>) -> Themed<Color> {
    value.into()
}

/// One setup step: `(icon, title, detail, done, action label, on_click)`.
type OnboardingStep = (
    IconName,
    &'static str,
    &'static str,
    bool,
    &'static str,
    Rc<dyn Fn()>,
);
