//! Wave 0 skeleton: a native zgx window with Console's theme, logging,
//! single-instance guard and restored frame. The GPUI app remains the `console`
//! binary until the later waves replace it.

mod logging;
mod single_instance;

use std::sync::Arc;

use zgx::{
    compose::prelude::*,
    scene::Color,
    theme::{DARK, Theme, ThemeKind, tok, token},
};
use zgx_desktop::{Application, FontData, Titlebar, WindowContext, WindowOptions};

const THEME: &str = "console-dark";

fn register_theme(cx: &mut WindowContext) {
    let themes = cx.ui.theme();
    themes.declare(token("console.canvas"), Color(0x1A, 0x1A, 0x1A, 255));
    themes.declare(token("console.chat"), Color(0, 0, 0, 255));
    themes.declare(token("console.sidebar"), Color(0x18, 0x18, 0x18, 255));
    themes.declare(token("console.accent"), Color(0xE2, 0x79, 0x5B, 255));
    themes.register(
        Theme::new(THEME, ThemeKind::Dark)
            .extending(DARK)
            .with(tok::BACKGROUND, Color(0x1A, 0x1A, 0x1A, 255))
            .with(tok::SURFACE_BASE, Color(0x23, 0x23, 0x23, 255))
            .with(tok::TEXT_PRIMARY, Color(0xE2, 0xE2, 0xE2, 255))
            .with(tok::BORDER, Color(0x2A, 0x2A, 0x2A, 255))
            .with(tok::ACCENT, Color(0xE2, 0x79, 0x5B, 255))
            .with(token("console.canvas"), Color(0x1A, 0x1A, 0x1A, 255))
            .with(token("console.chat"), Color(0, 0, 0, 255))
            .with(token("console.sidebar"), Color(0x18, 0x18, 0x18, 255))
            .with(token("console.accent"), Color(0xE2, 0x79, 0x5B, 255)),
    );
    themes.set(THEME).expect("the Console theme is registered");
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    logging::install();
    let Some(_instance) = single_instance::acquire() else {
        eprintln!("Console is already running");
        return Ok(());
    };

    let print_bounds = std::env::args().any(|arg| arg == "--print-bounds");
    let mut app = Application::new();
    for bytes in [
        &include_bytes!("../../../assets/fonts/Geist.ttf")[..],
        &include_bytes!("../../../assets/fonts/Geist-Medium.ttf")[..],
        &include_bytes!("../../../assets/fonts/Geist-SemiBold.ttf")[..],
        &include_bytes!("../../../assets/fonts/JetBrainsMono-Regular.ttf")[..],
    ] {
        app = app.font(FontData::new(Arc::<[u8]>::from(bytes))?);
    }

    app.window(WindowOptions {
        title: "Console".into(),
        width: 1320.,
        height: 880.,
        min_size: Some((900., 600.)),
        titlebar: Titlebar::Inset,
        frame_autosave: Some("console.zgx.main".into()),
        ..Default::default()
    })
    .run(move |cx| {
        register_theme(cx);
        cx.render(column().w_full().h_full().bg(tok::BACKGROUND));

        if print_bounds {
            let bounds = cx.window_info.bounds.clone();
            cx.tasks.spawn(async move {
                zgx::timer::sleep(std::time::Duration::from_millis(500)).await;
                let bounds = bounds.get();
                println!(
                    "BOUNDS position={:?} size={:?}",
                    bounds.position, bounds.size
                );
            });
        }
    })?;

    Ok(())
}
