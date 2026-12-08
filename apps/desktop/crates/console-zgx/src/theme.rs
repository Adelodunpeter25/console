use zgx::{
    scene::Color,
    theme::{DARK, LIGHT, Theme, ThemeKind, tok, token},
};
use zgx_desktop::WindowContext;

pub const DARK_NAME: &str = "console-dark";
pub const LIGHT_NAME: &str = "console-light";

const fn color(red: u8, green: u8, blue: u8) -> Color {
    Color(red, green, blue, 255)
}

pub fn register(cx: &mut WindowContext) {
    use ThemeKind::{Dark, Light};

    let themes = cx.ui.theme();
    for name in [
        "console.canvas",
        "console.chat",
        "console.sidebar",
        "console.sidebar_item",
        "console.surface",
        "console.raised",
        "console.border",
        "console.text",
        "console.text_secondary",
        "console.text_tertiary",
        "console.text_ghost",
        "console.overlay",
        "console.overlay_strong",
        "console.accent",
        "console.badge",
        "console.success",
    ] {
        themes.declare(token(name), color(0, 0, 0));
    }

    themes.register(
        Theme::new(DARK_NAME, Dark)
            .extending(DARK)
            .with(tok::BACKGROUND, color(0x1A, 0x1A, 0x1A))
            .with(tok::SURFACE_BASE, color(0x23, 0x23, 0x23))
            .with(tok::TEXT_PRIMARY, color(0xE2, 0xE2, 0xE2))
            .with(tok::BORDER, color(0x2A, 0x2A, 0x2A))
            .with(tok::ACCENT, color(0xE2, 0x79, 0x5B))
            .with(tok::TERMINAL_BACKGROUND, color(0, 0, 0))
            .with(tok::TERMINAL_FOREGROUND, color(0xE2, 0xE2, 0xE2))
            .with(tok::TERMINAL_CURSOR, color(0xE2, 0x79, 0x5B))
            .with(tok::TERMINAL_CURSOR_TEXT, color(0, 0, 0))
            .with(tok::TERMINAL_SELECTION_BACKGROUND, color(0x2F, 0x52, 0x7A))
            .with(tok::TERMINAL_SELECTION_FOREGROUND, color(0xFF, 0xFF, 0xFF))
            .with(tok::TERMINAL_ANSI_0, color(0x18, 0x18, 0x18))
            .with(tok::TERMINAL_ANSI_1, color(0xE2, 0x72, 0x6A))
            .with(tok::TERMINAL_ANSI_2, color(0x62, 0xC9, 0x87))
            .with(tok::TERMINAL_ANSI_3, color(0xE0, 0xB3, 0x6A))
            .with(tok::TERMINAL_ANSI_4, color(0x8F, 0xB8, 0xD9))
            .with(tok::TERMINAL_ANSI_5, color(0xC9, 0x8B, 0xC0))
            .with(tok::TERMINAL_ANSI_6, color(0x94, 0xC0, 0x8A))
            .with(tok::TERMINAL_ANSI_7, color(0xE2, 0xE2, 0xE2))
            .with(token("console.canvas"), color(0x1A, 0x1A, 0x1A))
            .with(token("console.chat"), color(0, 0, 0))
            .with(token("console.sidebar"), color(0x18, 0x18, 0x18))
            .with(token("console.sidebar_item"), Color(0xFF, 0xFF, 0xFF, 16))
            .with(token("console.surface"), color(0x1A, 0x1A, 0x1A))
            .with(token("console.raised"), color(0x23, 0x23, 0x23))
            .with(token("console.border"), color(0x2A, 0x2A, 0x2A))
            .with(token("console.text"), color(0xE2, 0xE2, 0xE2))
            .with(token("console.text_secondary"), color(0xA3, 0xA3, 0xA3))
            .with(token("console.text_tertiary"), color(0x7D, 0x7D, 0x7D))
            .with(token("console.text_ghost"), color(0x57, 0x57, 0x57))
            .with(token("console.overlay"), Color(0xFF, 0xFF, 0xFF, 13))
            .with(token("console.overlay_strong"), Color(0xFF, 0xFF, 0xFF, 23))
            .with(token("console.accent"), color(0xE2, 0x79, 0x5B))
            .with(token("console.badge"), color(0xE2, 0x72, 0x6A))
            .with(token("console.success"), color(0x62, 0xC9, 0x87)),
    );

    themes.register(
        Theme::new(LIGHT_NAME, Light)
            .extending(LIGHT)
            .with(tok::BACKGROUND, color(0xF6, 0xF5, 0xF6))
            .with(tok::SURFACE_BASE, color(0xEC, 0xEC, 0xEC))
            .with(tok::TEXT_PRIMARY, color(0x24, 0x24, 0x24))
            .with(tok::BORDER, color(0xD9, 0xD7, 0xD9))
            .with(tok::ACCENT, color(0xC8, 0x5F, 0x44))
            .with(tok::TERMINAL_BACKGROUND, color(0xFF, 0xFF, 0xFF))
            .with(tok::TERMINAL_FOREGROUND, color(0x24, 0x24, 0x24))
            .with(tok::TERMINAL_CURSOR, color(0xC8, 0x5F, 0x44))
            .with(tok::TERMINAL_CURSOR_TEXT, color(0xFF, 0xFF, 0xFF))
            .with(tok::TERMINAL_SELECTION_BACKGROUND, color(0xD9, 0xD7, 0xD9))
            .with(tok::TERMINAL_SELECTION_FOREGROUND, color(0x24, 0x24, 0x24))
            .with(tok::TERMINAL_ANSI_0, color(0xF3, 0xF3, 0xF3))
            .with(tok::TERMINAL_ANSI_1, color(0xC6, 0x4A, 0x42))
            .with(tok::TERMINAL_ANSI_2, color(0x2F, 0x8F, 0x52))
            .with(tok::TERMINAL_ANSI_3, color(0xA6, 0x6B, 0x20))
            .with(tok::TERMINAL_ANSI_4, color(0x2F, 0x66, 0x90))
            .with(tok::TERMINAL_ANSI_5, color(0x9A, 0x4B, 0x92))
            .with(tok::TERMINAL_ANSI_6, color(0x3F, 0x7A, 0x36))
            .with(tok::TERMINAL_ANSI_7, color(0x24, 0x24, 0x24))
            .with(token("console.canvas"), color(0xF6, 0xF5, 0xF6))
            .with(token("console.chat"), color(0xF6, 0xF5, 0xF6))
            .with(token("console.sidebar"), color(0xF3, 0xF3, 0xF3))
            .with(token("console.sidebar_item"), Color(0, 0, 0, 15))
            .with(token("console.surface"), color(0xF6, 0xF5, 0xF6))
            .with(token("console.raised"), color(0xEC, 0xEC, 0xEC))
            .with(token("console.border"), color(0xDD, 0xD9, 0xDD))
            .with(token("console.text"), color(0x24, 0x24, 0x24))
            .with(token("console.text_secondary"), color(0x66, 0x66, 0x66))
            .with(token("console.text_tertiary"), color(0x85, 0x85, 0x85))
            .with(token("console.text_ghost"), color(0xA4, 0xA4, 0xA4))
            .with(token("console.overlay"), Color(0, 0, 0, 13))
            .with(token("console.overlay_strong"), Color(0, 0, 0, 23))
            .with(token("console.accent"), color(0xC8, 0x5F, 0x44))
            .with(token("console.badge"), color(0xC6, 0x4A, 0x42))
            .with(token("console.success"), color(0x2F, 0x8F, 0x52)),
    );

    themes
        .set(DARK_NAME)
        .expect("the Console dark theme is registered");
}
