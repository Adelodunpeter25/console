//! The sign-in screen, rendered as the whole window while there is no account.

use std::rc::Rc;

use console_ui::LoginScreen;
use gpui::{AnyElement, App, Context, IntoElement, Window};

use crate::state::ConsoleDesktopApp;

impl ConsoleDesktopApp {
    pub(crate) fn render_login(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let entity = cx.entity().downgrade();
        let state = self.account.read(cx);
        let on = |f: fn(&mut ConsoleDesktopApp, &mut Context<ConsoleDesktopApp>)| {
            let entity = entity.clone();
            Rc::new(move |_w: &mut Window, cx: &mut App| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| f(this, cx));
                }
            }) as Rc<dyn Fn(&mut Window, &mut App)>
        };
        LoginScreen {
            creating: state.creating,
            name_input: self.login_inputs.name.clone(),
            email_input: self.login_inputs.email.clone(),
            password_input: self.login_inputs.password.clone(),
            password_visible: state.password_visible,
            busy: state.busy,
            error: state.error.clone(),
            on_submit: on(Self::submit_login),
            on_toggle_mode: on(Self::toggle_login_mode),
            on_toggle_password: on(Self::toggle_password_visible),
        }
        .into_any_element()
    }
}
