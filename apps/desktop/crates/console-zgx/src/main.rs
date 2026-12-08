//! zgx desktop shell backed by the real Console servers. The GPUI app stays
//! the `console` binary until the later waves replace it.

mod components;
mod icons;
mod logging;
mod server_config;
mod shell;
mod sidebar;
mod single_instance;
mod state;
mod theme;
mod workspace;

use std::sync::Arc;

use zgx_desktop::{Application, FontData, Titlebar, WindowContext, WindowOptions};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    logging::install();
    let Some(_instance) = single_instance::acquire() else {
        eprintln!("Console is already running");
        return Ok(());
    };

    let servers = match server_config::load() {
        Ok(servers) => servers,
        Err(error) => {
            eprintln!("{error}");
            Vec::new()
        }
    };
    let config_error = if servers.is_empty() {
        Some(format!(
            "Pair a server and write it to {}",
            server_config::path().display()
        ))
    } else {
        None
    };

    let tokio_runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    let _tokio_guard = tokio_runtime.enter();

    let args: Vec<String> = std::env::args().collect();
    let print_bounds = args.iter().any(|arg| arg == "--print-bounds");
    let print_sessions = args.iter().any(|arg| arg == "--print-sessions");
    let initial_tab = args
        .iter()
        .position(|arg| arg == "--tab")
        .and_then(|at| args.get(at + 1))
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(0);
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
    .run(move |cx: &mut WindowContext| {
        theme::register(cx);
        let state = state::AppState::new(&mut cx.ui, servers.clone());
        state.active_tab.set(initial_tab);
        let view = shell::shell(&state, cx);
        cx.render(view);

        if let Some(error) = config_error.clone() {
            state.error.set(error);
            state.loading.set(false);
        } else {
            let refresh = state.clone();
            cx.tasks.spawn(async move {
                refresh.refresh().await;
                if print_sessions {
                    refresh.sessions.with_untracked(|sessions| {
                        for session in sessions {
                            println!(
                                "SESSION server={} id={} title={:?} provider={:?} status={}",
                                session.server,
                                session.id,
                                session.display_title(),
                                session.provider,
                                session.status
                            );
                        }
                    });
                    let error = refresh.error.get();
                    if !error.is_empty() {
                        println!("SERVER_ERRORS {error}");
                    }
                }
            });
            for index in 0..servers.len() {
                let watcher = state.clone();
                cx.tasks.spawn(async move {
                    watcher.watch_events(index).await;
                });
            }
        }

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
