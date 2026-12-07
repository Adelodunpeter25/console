use std::{fs::OpenOptions, io::Write, panic, path::PathBuf, sync::Once};

static INIT: Once = Once::new();

/// Panics must survive a windowless crash and a terminal-less launch.
pub fn install() {
    INIT.call_once(|| {
        let path = log_path();
        let _ = std::fs::create_dir_all(path.parent().unwrap_or(&path));
        panic::set_hook(Box::new(move |info| {
            let message = format!("console-zgx panicked: {info}");
            eprintln!("{message}");
            if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(&path) {
                let _ = writeln!(file, "{message}");
            }
        }));
    });
}

fn log_path() -> PathBuf {
    #[cfg(windows)]
    let base = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
    #[cfg(target_os = "macos")]
    let base = std::env::var_os("HOME").map(|home| PathBuf::from(home).join("Library/Logs"));
    #[cfg(all(not(windows), not(target_os = "macos")))]
    let base = std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/state")));

    base.unwrap_or_else(std::env::temp_dir)
        .join("console")
        .join("panic.log")
}
