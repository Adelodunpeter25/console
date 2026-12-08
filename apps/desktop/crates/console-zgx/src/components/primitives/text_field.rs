//! A simple styled text field wrapper.

use zgx::{
    compose::prelude::*,
    theme::{ColorToken, tok, token},
};

use super::ct;
use crate::icons::{IconName, app_icon};

/// A simple styled text field wrapper — a fixed-height bordered input shell
/// with an optional leading icon and accent border while focused. Like the
/// GPUI original it draws state only; wire the editing itself through zgx's
/// `text_input` where a live field is wanted.
#[derive(Default)]
pub struct TextField {
    id: Option<String>,
    icon: Option<IconName>,
    placeholder: Option<String>,
    value: String,
    focused: bool,
}

impl TextField {
    pub fn new(id: impl Into<String>) -> Self {
        Self {
            id: Some(id.into()),
            ..Self::default()
        }
    }

    pub fn icon(mut self, icon: IconName) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn placeholder(mut self, text: impl Into<String>) -> Self {
        self.placeholder = Some(text.into());
        self
    }

    pub fn value(mut self, value: impl Into<String>) -> Self {
        self.value = value.into();
        self
    }

    pub fn focused(mut self, focused: bool) -> Self {
        self.focused = focused;
        self
    }

    pub fn view(self) -> View {
        let border_color = if self.focused {
            ColorToken(token("console.accent"))
        } else {
            tok::BORDER_STRONG
        };
        let value = self.value;
        let empty = value.is_empty();
        let mut field = row()
            .h(30.)
            .px(8.)
            .gap(6.)
            .rounded(7.)
            .border_1()
            .border_color(border_color)
            .bg(token("console.surface"))
            .items_center()
            .text_color(token("console.text_ghost"));
        if let Some(id) = self.id {
            field = field.id(id);
        }
        if let Some(icon) = self.icon {
            field = field.child(app_icon(icon, 12.5));
        }
        field.child(
            div()
                .grow()
                .min_w(0.)
                .text_size(12.5)
                .text_color(if empty {
                    token("console.text_ghost")
                } else {
                    token("console.text")
                })
                .truncate()
                .child(if empty {
                    self.placeholder.unwrap_or_default()
                } else {
                    value
                }),
        )
    }
}

impl From<TextField> for View {
    fn from(field: TextField) -> Self {
        field.view()
    }
}
