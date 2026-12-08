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

use std::{env, error::Error, sync::Arc};

use zgx_desktop::{Application, FontData, Titlebar, WindowContext, WindowOptions};

fn terminal_size() -> Option<(u16, u16)> {
    #[cfg(unix)]
    {
        let mut size = std::mem::MaybeUninit::<libc::winsize>::uninit();
        let ok = unsafe { libc::ioctl(1, libc::TIOCGWINSZ, size.as_mut_ptr()) } == 0;
        if ok {
            let size = unsafe { size.assume_init() };
            if size.ws_col > 0 && size.ws_row > 0 {
                return Some((size.ws_col, size.ws_row));
            }
        }
    }
    None
}

/// Local PTY child: proxies zgx-terminal's stdin/stdout to the server's raw
/// terminal WebSocket, so the view keeps its local key handling and grid.
async fn run_terminal_bridge() -> Result<(), Box<dyn Error>> {
    use console_core::{HttpTransport, types::client_resize};
    use futures_util::{SinkExt, StreamExt};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio_tungstenite::tungstenite::Message;

    let base = env::var("CONSOLE_ZGX_TERMINAL_URL")?;
    let token = env::var("CONSOLE_ZGX_TERMINAL_TOKEN")?;
    let cwd = env::var("CONSOLE_ZGX_TERMINAL_CWD")
        .or_else(|_| env::current_dir().map(|path| path.display().to_string()))?;
    let (cols, rows) = terminal_size().unwrap_or((80, 24));
    let ws_base = if let Some(rest) = base.strip_prefix("https://") {
        format!("wss://{rest}")
    } else if let Some(rest) = base.strip_prefix("http://") {
        format!("ws://{rest}")
    } else {
        base.clone()
    };
    let url = format!(
        "{}/api/terminals?cwd={}&cols={}&rows={}&proto=binary",
        ws_base.trim_end_matches('/'),
        urlencoding::encode(&cwd),
        cols,
        rows
    );
    let transport = HttpTransport::new_with_auth(Some(base), Some(token));
    let request = transport.ws_request(&url).await?;
    let (socket, _) = tokio_tungstenite::connect_async(request).await?;
    let (mut write, mut read) = socket.split();
    let mut stdin = tokio::io::stdin();
    let mut stdout = tokio::io::stdout();
    let mut buffer = [0u8; 4096];
    let mut resize = tokio::time::interval(std::time::Duration::from_secs(1));
    let mut last_size = (cols, rows);

    loop {
        tokio::select! {
            count = stdin.read(&mut buffer) => {
                let count = count?;
                if count == 0 {
                    break;
                }
                let mut frame = Vec::with_capacity(count + 1);
                frame.push(0x01);
                frame.extend_from_slice(&buffer[..count]);
                write.send(Message::Binary(frame.into())).await?;
            }
            message = read.next() => {
                match message {
                    Some(Ok(Message::Binary(frame))) => {
                        if frame.first() == Some(&0x01) {
                            stdout.write_all(&frame[1..]).await?;
                            stdout.flush().await?;
                        }
                    }
                    Some(Ok(Message::Text(text))) => {
                        if let Ok(value) = serde_json::from_str::<serde_json::Value>(&text)
                            && let Some(error) = value.get("error").and_then(|value| value.as_str())
                        {
                            let line = format!("\r\n[terminal] {error}\r\n");
                            stdout.write_all(line.as_bytes()).await?;
                            stdout.flush().await?;
                        }
                    }
                    Some(Ok(Message::Close(_))) | None => break,
                    Some(Err(error)) => return Err(Box::new(error)),
                    _ => {}
                }
            }
            _ = resize.tick() => {
                if let Some(size) = terminal_size()
                    && size != last_size
                {
                    last_size = size;
                    let message = serde_json::to_string(&client_resize(size.0, size.1))?;
                    write.send(Message::Text(message.into())).await?;
                }
            }
        }
    }
    let _ = write.send(Message::Close(None)).await;
    Ok(())
}

fn main() -> Result<(), Box<dyn Error>> {
    logging::install();
    if env::args().any(|arg| arg == "--terminal-bridge") {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        return runtime.block_on(run_terminal_bridge());
    }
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
        let state = state::AppState::new(&mut cx.ui, cx.tasks.clone(), servers.clone());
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
