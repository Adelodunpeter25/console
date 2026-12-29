//! The "Move to another server" dialog, and the bar a chat shows in place of
//! its composer while it moves and after it has.

use console_core::services::{MoveModel, MoveProvider, MoveServer};
use console_ui::settings::Modal;
use console_ui::settings::kit::{button, card, error_note, note, row, row_text};
use console_ui::{Theme, centered_stripe, format_model_name};
use gpui::{
    AnyElement, App, Context, Div, InteractiveElement, IntoElement, MouseButton, ParentElement,
    StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder, px, relative,
};
use std::rc::Rc;

use crate::state::chat_move::{MOVE_CHAT_CONTEXT, MoveChatClose};
use crate::state::{ConsoleDesktopApp, MoveStep, move_progress};

/// Something a button or row does to the app.
fn action<F>(
    cx: &Context<ConsoleDesktopApp>,
    run: F,
) -> impl Fn(&mut Window, &mut App) + 'static + use<F>
where
    F: Fn(&mut ConsoleDesktopApp, &mut Window, &mut Context<ConsoleDesktopApp>) + 'static,
{
    let entity = cx.entity().downgrade();
    move |window, cx| {
        if let Some(app) = entity.upgrade() {
            app.update(cx, |this, cx| run(this, window, cx));
        }
    }
}

fn progress_bar(theme: &Theme, done: f32) -> Div {
    div()
        .h(px(4.0))
        .w_full()
        .rounded_full()
        .bg(theme.overlay_strong)
        .child(
            div()
                .h_full()
                .rounded_full()
                .bg(theme.accent)
                .w(relative(done.clamp(0.0, 1.0))),
        )
}

impl ConsoleDesktopApp {
    pub(super) fn move_chat_dialog(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let dialog = self.chat_moves.dialog.as_ref()?;
        let theme = &Theme::current(cx);
        let close = || {
            button(
                theme,
                "move-close",
                "Close",
                false,
                action(cx, |this, window, cx| this.close_move_chat(window, cx)),
            )
        };
        let mut footer = div().flex().justify_end().gap(px(8.0));
        let body = match &dialog.step {
            MoveStep::Busy(text) | MoveStep::Notice(text) => {
                footer = footer.child(close());
                div().child(note(theme, text.clone()))
            }
            MoveStep::Pick { servers, blocked } => {
                footer = footer.child(close());
                self.move_servers(theme, servers, blocked, cx)
            }
            MoveStep::Model { server, providers } => {
                footer = footer.child(close());
                self.move_models(theme, server, providers, cx)
            }
            MoveStep::Large { server, size } => {
                let server_name = server.name.clone();
                let server = server.clone();
                footer = footer.child(close()).child(button(
                    theme,
                    "move-large",
                    "Send it",
                    true,
                    action(cx, move |this, _, cx| {
                        this.start_chat_move(server.clone(), None, true, cx)
                    }),
                ));
                div().child(note(
                    theme,
                    format!(
                        "This sends {:.1} GB to {server_name}, which can take a while.",
                        *size as f64 / (1024.0 * 1024.0 * 1024.0)
                    ),
                ))
            }
            MoveStep::Running => {
                let (text, done) = self
                    .chat_moves
                    .running(&dialog.chat_id)
                    .map(move_progress)
                    .unwrap_or_else(|| ("Starting…".to_string(), None));
                footer = footer.child(button(
                    theme,
                    "move-cancel",
                    "Cancel move",
                    false,
                    action(cx, |this, _, cx| this.cancel_chat_move(cx)),
                ));
                if dialog.undecided {
                    let chat_id = dialog.chat_id.clone();
                    footer = footer.child(button(
                        theme,
                        "move-use-here",
                        "Use it here",
                        false,
                        action(cx, move |this, window, cx| {
                            this.unlock_chat(chat_id.clone(), window, cx)
                        }),
                    ));
                }
                footer = footer.child(button(
                    theme,
                    "move-hide",
                    if dialog.undecided {
                        "Keep waiting"
                    } else {
                        "Hide"
                    },
                    true,
                    action(cx, |this, window, cx| this.close_move_chat(window, cx)),
                ));
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .child(note(theme, text))
                    .children(done.map(|done| progress_bar(theme, done)))
                    .child(note(
                        theme,
                        "You can close this. The move goes on by itself.",
                    ))
            }
            MoveStep::Done(moved) => {
                let open = moved.clone();
                footer = footer.child(close()).child(button(
                    theme,
                    "move-open",
                    "Open",
                    true,
                    action(cx, move |this, _, cx| {
                        this.open_moved_chat(open.clone(), cx)
                    }),
                ));
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(note(
                        theme,
                        format!("This chat is now on {}.", moved.server_name),
                    ))
                    .when(!moved.left.is_empty(), |el| {
                        el.child(note(
                            theme,
                            format!("Did not go along: {}.", moved.left.join(", ")),
                        ))
                    })
            }
        };
        let content = div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(body)
            .children(dialog.error.clone().map(|error| error_note(theme, error)))
            .into_any_element();
        Some(
            div()
                .absolute()
                .inset_0()
                .occlude()
                .track_focus(&self.move_chat_focus)
                .key_context(MOVE_CHAT_CONTEXT)
                .on_action(cx.listener(|this, _: &MoveChatClose, window, cx| {
                    this.close_move_chat(window, cx)
                }))
                .child(Modal {
                    title: "Move to another server".to_string(),
                    width: 420.0,
                    content,
                    footer: footer.into_any_element(),
                    on_close: Rc::new(action(cx, |this, window, cx| {
                        this.close_move_chat(window, cx)
                    })),
                })
                .into_any_element(),
        )
    }

    fn move_servers(
        &self,
        theme: &Theme,
        servers: &[MoveServer],
        blocked: &str,
        cx: &Context<Self>,
    ) -> Div {
        let mut list = card(theme);
        for (index, server) in servers.iter().enumerate() {
            let why_not = if !blocked.is_empty() {
                None
            } else if !server.allows {
                Some("Remote access is off there")
            } else if !server.online {
                Some("Offline")
            } else {
                None
            };
            let open = blocked.is_empty() && why_not.is_none();
            let hover = theme.overlay;
            let pick = server.clone();
            let run = action(cx, move |this, _, cx| {
                this.pick_move_server(pick.clone(), cx)
            });
            list = list.child(
                row(theme, index)
                    .id(gpui::ElementId::from(format!("move-to-{}", server.id)))
                    .child(row_text(
                        theme,
                        server.name.clone(),
                        why_not.unwrap_or_default(),
                        theme.text_secondary,
                    ))
                    .when(!open, |el| el.opacity(0.5))
                    .when(open, |el| {
                        el.cursor_pointer()
                            .hover(move |s| s.bg(hover))
                            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                                cx.stop_propagation();
                                run(window, cx)
                            })
                    }),
            );
        }
        let line = if !blocked.is_empty() {
            blocked.to_string()
        } else if servers.is_empty() {
            "You have no other server to move it to.".to_string()
        } else {
            "The conversation, code, unsaved work and .env files move there, and this copy is deleted. Terminals, browser tabs and MCP sign-ins stay behind."
                .to_string()
        };
        div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(note(theme, line))
            .when(!servers.is_empty(), |el| {
                el.child(
                    div()
                        .id("move-servers")
                        .max_h(px(320.0))
                        .overflow_y_scroll()
                        .child(list),
                )
            })
    }

    fn move_models(
        &self,
        theme: &Theme,
        server: &MoveServer,
        providers: &[MoveProvider],
        cx: &Context<Self>,
    ) -> Div {
        if providers.is_empty() {
            return div().child(note(
                theme,
                format!(
                    "{} is not signed in to any model. Sign in to one there first.",
                    server.name
                ),
            ));
        }
        let mut list = card(theme);
        let mut index = 0;
        for provider in providers {
            for model in &provider.models {
                let hover = theme.overlay;
                let server = server.clone();
                let pick = MoveModel {
                    id: model.id.clone(),
                    provider: if model.provider.is_empty() {
                        provider.name.clone()
                    } else {
                        model.provider.clone()
                    },
                };
                let run = action(cx, move |this, _, cx| {
                    this.start_chat_move(server.clone(), Some(pick.clone()), false, cx)
                });
                list = list.child(
                    row(theme, index)
                        .id(gpui::ElementId::from(format!(
                            "move-model-{}-{}",
                            provider.name, model.id
                        )))
                        .child(row_text(
                            theme,
                            format_model_name(&model.id),
                            provider.display_name.clone(),
                            theme.text_secondary,
                        ))
                        .cursor_pointer()
                        .hover(move |s| s.bg(hover))
                        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                            cx.stop_propagation();
                            run(window, cx)
                        }),
                );
                index += 1;
            }
        }
        div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(note(
                theme,
                format!(
                    "{} does not have this chat's model. Pick one to go on with.",
                    server.name
                ),
            ))
            .child(
                div()
                    .id("move-models")
                    .max_h(px(320.0))
                    .overflow_y_scroll()
                    .child(list),
            )
    }

    /// None for a chat that is neither moving nor moved.
    pub(super) fn chat_move_stripe(
        &self,
        session_id: &str,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let theme = &Theme::current(cx);
        let running = self.chat_moves.running(session_id);
        let moved = self.moved_chat(session_id);
        let id = session_id.to_string();
        let bar = div()
            .w_full()
            .max_w(px(768.0))
            .px(px(12.0))
            .py(px(8.0))
            .rounded(px(8.0))
            .bg(theme.composer)
            .border_1()
            .border_color(theme.border)
            .flex()
            .items_center()
            .gap(px(8.0));
        let bar = if let Some(running) = running {
            let (text, _) = move_progress(running);
            bar.child(note(theme, text).flex_1().min_w_0())
                .child(button(
                    theme,
                    "move-details",
                    "Details",
                    false,
                    action(cx, move |this, window, cx| {
                        this.open_move_chat(id.clone(), window, cx)
                    }),
                ))
        } else {
            let moved = moved?.clone();
            let text = if moved.pending {
                format!("This chat is moving to {}.", moved.server_name)
            } else {
                format!("This chat moved to {}.", moved.server_name)
            };
            bar.child(note(theme, text).flex_1().min_w_0())
                .child(button(
                    theme,
                    "moved-use-here",
                    "Use it here",
                    false,
                    action(cx, move |this, window, cx| {
                        this.unlock_chat(id.clone(), window, cx)
                    }),
                ))
                .when(!moved.pending, |el| {
                    el.child(button(
                        theme,
                        "moved-open",
                        "Open",
                        true,
                        action(cx, move |this, _, cx| {
                            this.open_moved_chat(moved.clone(), cx)
                        }),
                    ))
                })
        };
        Some(centered_stripe(bar, 8.0).into_any_element())
    }
}
