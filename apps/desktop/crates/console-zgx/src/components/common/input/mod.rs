use super::*;

/// Composer text field growth cap, matching the GPUI `COMPOSER_MAX_HEIGHT`.
pub const COMPOSER_MAX_HEIGHT: f32 = 132.;
/// Large pastes get staged as an attachment instead of spilling into the
/// field, matching the GPUI thresholds.
pub const LARGE_PASTE_MAX_LINES: usize = 25;
pub const LARGE_PASTE_MAX_BYTES: usize = 4 * 1024;

/// Whether a pasted text should stage as an attachment rather than land in
/// the field.
pub fn is_large_paste(text: &str) -> bool {
    text.len() > LARGE_PASTE_MAX_BYTES || text.lines().count() > LARGE_PASTE_MAX_LINES
}

/// Group digits with thin separators, e.g. 12345 → "12 345".
pub fn thousands(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index) % 3 == 0 {
            out.push('\u{2009}');
        }
        out.push(digit);
    }
    out
}

/// Which surface the field renders as. The GPUI version styled a single
/// engine per mode; zgx maps `Single` to `text_input` and `Multiline` to
/// `text_area`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum FieldMode {
    #[default]
    Single,
    Multiline,
}

/// Events the composer field emits. The GPUI version subscribed via entities;
/// zgx callers observe the `value` signal directly, so `Edited` is the only
/// event worth carrying.
#[derive(Clone, Debug)]
pub enum ComposerEvent {
    Edited,
    Submitted,
}

/// The composer text field. The GPUI original was a 2k-line custom editor
/// (cursor history, IME, boundaries, native menus); zgx ships an editor
/// widget with all of that, so this struct keeps the component's public shape
/// — value signal, placeholder, mode, and events — over `text_input` /
/// `text_area`.
pub struct ComposerInput {
    value: Signal<String>,
    placeholder: Signal<String>,
    focused: Signal<bool>,
    mode: FieldMode,
    padding_x: f32,
    on_event: Option<Box<dyn FnMut(ComposerEvent) + 'static>>,
}

impl ComposerInput {
    pub fn new(cx: &mut Context) -> Self {
        let value = cx.state(String::new());
        Self::with_value(cx, value)
    }

    pub fn with_value(cx: &mut Context, value: Signal<String>) -> Self {
        let on_event: Option<Box<dyn FnMut(ComposerEvent)>> = None;
        let placeholder = cx.state(String::new());
        let focused = cx.state(false);
        let on_event_cell = std::cell::RefCell::new(on_event);
        // Notify Edited whenever the text changes and a listener is attached.
        let watched = value.clone();
        cx.retain(cx.runtime().effect(move || {
            let _ = watched.get();
            if let Some(on_event) = on_event_cell.borrow_mut().as_mut() {
                on_event(ComposerEvent::Edited);
            }
        }));
        Self {
            value,
            placeholder,
            focused,
            mode: FieldMode::Multiline,
            padding_x: 12.,
            on_event: None,
        }
    }

    pub fn value(&self) -> Signal<String> {
        self.value.clone()
    }

    pub fn content(&self) -> String {
        self.value.get()
    }

    pub fn set_content(&self, content: String) {
        self.value.set(content);
    }

    pub fn clear(&self) {
        self.value.set(String::new());
    }

    pub fn is_empty(&self) -> bool {
        self.value.get().trim().is_empty()
    }

    pub fn set_placeholder(&mut self, placeholder: impl Into<String>) {
        self.placeholder.set(placeholder.into());
    }

    pub fn padding_x(mut self, padding: f32) -> Self {
        self.padding_x = padding;
        self
    }

    /// A one-line search field instead of the multiline composer.
    pub fn search_field(mut self) -> Self {
        self.mode = FieldMode::Single;
        self
    }

    /// Observe edits and submits.
    pub fn on_event(mut self, handler: impl FnMut(ComposerEvent) + 'static) -> Self {
        self.on_event = Some(Box::new(handler));
        self
    }

    pub fn is_visually_focused(&self) -> bool {
        self.focused.get()
    }

    pub fn view(&self) -> View {
        let value = self.value.clone();
        let focused = self.focused.clone();
        let field = match self.mode {
            FieldMode::Single => text_input("composer-input", value),
            FieldMode::Multiline => text_area("composer-input", value),
        };
        let placeholder = self.placeholder.clone();
        field
            .grow()
            .min_w(0.)
            .min_h(36.)
            .max_h(COMPOSER_MAX_HEIGHT)
            .px(self.padding_x)
            .py(2.)
            .text_size(13.)
            .text_color(token("console.text"))
            .placeholder_when(move || placeholder.get())
            .focusable(true)
            .on_click(move || {
                focused.set(true);
            })
    }
}
