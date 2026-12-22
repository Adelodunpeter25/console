//! In-app updates for the desktop build. CI publishes `latest-<platform>.json`
//! next to the platform zips on the rolling `console-desktop` release; the app compares its
//! own build number with it, downloads the zip for this platform and swaps
//! itself out after it quits.

use crate::utils::http_transport::shared_http_client;
use anyhow::{Context, Result, anyhow};
use futures_util::StreamExt;
use reqwest::StatusCode;
use reqwest::header::{ACCEPT_ENCODING, CONTENT_RANGE, ETAG, IF_RANGE, RANGE};
use serde::Deserialize;
use std::path::{Path, PathBuf};

const RELEASE_BASE: &str =
    "https://github.com/Adelodunpeter25/console/releases/download/console-desktop";

#[derive(Clone, Debug, Deserialize, Eq, PartialEq)]
pub struct UpdateManifest {
    pub build: u64,
}

pub fn parse_manifest(text: &str) -> Result<UpdateManifest> {
    serde_json::from_str(text).context("invalid latest.json")
}

impl UpdateManifest {
    pub fn is_newer_than(&self, installed_build: u64) -> bool {
        console_shared::update::is_newer_than(self.build as i64, installed_build as i64)
    }
}

/// Release asset holding this platform's build, or None where there is none.
pub fn asset_name(os: &str, arch: &str) -> Option<&'static str> {
    match (os, arch) {
        ("macos", "aarch64") => Some("Console-macos-arm64.zip"),
        ("macos", "x86_64") => Some("Console-macos-x64.zip"),
        ("windows", "x86_64") => Some("Console-windows-x64.zip"),
        ("linux", "x86_64") => Some("Console-linux-x64.tar.gz"),
        _ => None,
    }
}

fn current_asset() -> Result<&'static str> {
    asset_name(std::env::consts::OS, std::env::consts::ARCH)
        .ok_or_else(|| anyhow!("in-app updates are not available on this platform"))
}

/// The published manifest when it is newer than `installed_build`.
pub async fn check(installed_build: u64) -> Result<Option<UpdateManifest>> {
    let asset = current_asset()?;
    let platform = asset.trim_start_matches("Console-");
    let platform = platform.split('.').next().unwrap_or(platform);
    let response = shared_http_client()
        .get(format!("{RELEASE_BASE}/latest-{platform}.json"))
        .send()
        .await?
        .error_for_status()
        .context("update check failed")?;
    let manifest = parse_manifest(&response.text().await?)?;
    Ok(manifest.is_newer_than(installed_build).then_some(manifest))
}

/// Downloads this platform's zip into the temp dir, reporting 0..1 progress. A
/// cut download carries on from its `.part` file, in this run or a later one.
pub async fn download(mut on_progress: impl FnMut(f32)) -> Result<PathBuf> {
    // Attempts in a row that brought no new bytes.
    const MAX_FAILURES: u32 = 10;
    let asset = current_asset()?;
    let url = format!("{RELEASE_BASE}/{asset}");
    let dest = std::env::temp_dir().join(asset);
    let part = std::env::temp_dir().join(format!("{asset}.part"));
    let tag_file = std::env::temp_dir().join(format!("{asset}.part.etag"));

    let mut failures = 0u32;
    loop {
        let before = file_len(&part).await;
        let Err(error) = download_rest(&url, &part, &tag_file, &mut on_progress).await else {
            break;
        };
        // The server answered and refused; asking again changes nothing.
        let refused = error
            .downcast_ref::<reqwest::Error>()
            .and_then(reqwest::Error::status)
            .is_some_and(|status| status.is_client_error());
        failures = if file_len(&part).await > before {
            1
        } else {
            failures + 1
        };
        if refused || failures > MAX_FAILURES {
            return Err(error);
        }
        log::warn!("Update download interrupted, retrying: {error:#}");
        let delay = (1u64 << failures.min(5)).min(30);
        tokio::time::sleep(std::time::Duration::from_secs(delay)).await;
    }
    let _ = tokio::fs::remove_file(&tag_file).await;
    let _ = tokio::fs::remove_file(&dest).await;
    tokio::fs::rename(&part, &dest).await?;
    Ok(dest)
}

async fn file_len(path: &Path) -> u64 {
    tokio::fs::metadata(path)
        .await
        .map(|meta| meta.len())
        .unwrap_or(0)
}

/// One attempt at the bytes `part` still lacks. The release is rolling, so the
/// saved ETag decides whether they belong to the same build; if not, the file
/// starts over.
async fn download_rest(
    url: &str,
    part: &Path,
    tag_file: &Path,
    on_progress: &mut impl FnMut(f32),
) -> Result<()> {
    let have = file_len(part).await;
    let tag = tokio::fs::read_to_string(tag_file)
        .await
        .unwrap_or_default();
    // Byte ranges count the raw file, so a compressed body would not line up.
    let mut request = shared_http_client()
        .get(url)
        .header(ACCEPT_ENCODING, "identity");
    if have > 0 && !tag.is_empty() {
        request = request
            .header(RANGE, format!("bytes={have}-"))
            .header(IF_RANGE, tag.as_str());
    }
    let response = request.send().await?;
    let header = |name: reqwest::header::HeaderName| {
        response
            .headers()
            .get(name)
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default()
            .to_string()
    };
    let new_tag = header(ETAG);
    let range = header(CONTENT_RANGE);
    let resumed = response.status() == StatusCode::PARTIAL_CONTENT;
    let lines_up = new_tag == tag && range.starts_with(&format!("bytes {have}-"));
    if response.status() == StatusCode::RANGE_NOT_SATISFIABLE || (resumed && !lines_up) {
        tokio::fs::remove_file(part).await?;
        return Err(anyhow!("the update changed while downloading"));
    }
    let response = response.error_for_status()?;

    let total = if resumed {
        range
            .rsplit('/')
            .next()
            .and_then(|total| total.parse().ok())
            .unwrap_or(0)
    } else {
        response.content_length().unwrap_or(0)
    };
    let mut read = if resumed { have } else { 0 };
    let mut file = if resumed {
        tokio::fs::OpenOptions::new()
            .append(true)
            .open(part)
            .await?
    } else {
        // A weak tag cannot vouch for byte ranges, so it is not kept.
        let kept = if new_tag.starts_with("W/") {
            ""
        } else {
            new_tag.as_str()
        };
        let file = tokio::fs::File::create(part).await?;
        tokio::fs::write(tag_file, kept).await?;
        file
    };

    let mut stream = response.bytes_stream();
    let mut outcome: Result<()> = Ok(());
    while let Some(chunk) = stream.next().await {
        let chunk = match chunk {
            Ok(chunk) => chunk,
            Err(error) => {
                outcome = Err(error.into());
                break;
            }
        };
        if let Err(error) = tokio::io::AsyncWriteExt::write_all(&mut file, &chunk).await {
            outcome = Err(error.into());
            break;
        }
        read += chunk.len() as u64;
        if total > 0 {
            on_progress(read as f32 / total as f32);
        }
    }
    // Flushed after a failure too: the next attempt resumes from the length.
    tokio::io::AsyncWriteExt::flush(&mut file).await?;
    outcome?;
    if total > 0 && read != total {
        return Err(anyhow!("the download ended early"));
    }
    Ok(())
}

fn unpack_dir() -> Result<PathBuf> {
    let dir = std::env::temp_dir().join("console-update");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}

fn run(command: &mut std::process::Command) -> Result<()> {
    let status = command.status()?;
    if !status.success() {
        return Err(anyhow!("{command:?} exited with {status}"));
    }
    Ok(())
}

/// Unpacks the zip and starts a detached helper that waits for this process to
/// exit, swaps the new build in and relaunches it. The caller must quit right
/// after this returns Ok.
#[cfg(target_os = "macos")]
pub fn install_and_relaunch(zip: &Path) -> Result<()> {
    let exe = std::env::current_exe()?;
    // .../Console.app/Contents/MacOS/console
    let bundle = exe
        .ancestors()
        .find(|p| p.extension().is_some_and(|e| e == "app"))
        .ok_or_else(|| anyhow!("not running from an app bundle"))?
        .to_path_buf();
    let dir = unpack_dir()?;
    run(std::process::Command::new("ditto")
        .args(["-x", "-k"])
        .arg(zip)
        .arg(&dir))?;
    let fresh = std::fs::read_dir(&dir)?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .find(|p| p.extension().is_some_and(|e| e == "app"))
        .ok_or_else(|| anyhow!("the update did not contain an app bundle"))?;
    std::process::Command::new("sh")
        .arg("-c")
        .arg(
            r#"while kill -0 "$3" 2>/dev/null; do sleep 0.2; done; rm -rf "$1" && mv "$2" "$1" && open "$1""#,
        )
        .arg("sh")
        .arg(&bundle)
        .arg(&fresh)
        .arg(std::process::id().to_string())
        .spawn()?;
    Ok(())
}

#[cfg(target_os = "windows")]
pub fn install_and_relaunch(zip: &Path) -> Result<()> {
    let exe = std::env::current_exe()?;
    let dir = unpack_dir()?;
    run(std::process::Command::new("powershell")
        .args([
            "-NoProfile",
            "-Command",
            "Expand-Archive -Force -LiteralPath $args[0] -DestinationPath $args[1]",
        ])
        .arg(zip)
        .arg(&dir))?;
    let installer = dir.join("Console-Setup-x64.exe");
    // The installer overwrites console.exe, so it has to wait for us to exit;
    // it reuses the existing install directory from the registry.
    std::process::Command::new("cmd")
        .arg("/C")
        .arg(format!(
            "timeout /t 2 /nobreak >nul & \"{}\" /S & start \"\" \"{}\"",
            installer.display(),
            exe.display()
        ))
        .spawn()?;
    Ok(())
}

#[cfg(target_os = "linux")]
pub fn install_and_relaunch(archive: &Path) -> Result<()> {
    let exe = std::env::current_exe()?;
    let dir = unpack_dir()?;
    run(std::process::Command::new("tar")
        .args(["-xzf"])
        .arg(archive)
        .arg("-C")
        .arg(&dir))?;
    let fresh = dir.join("console");
    if !fresh.is_file() {
        return Err(anyhow!("the update did not contain a console binary"));
    }
    std::process::Command::new("sh")
        .arg("-c")
        .arg(
            r#"while kill -0 "$3" 2>/dev/null; do sleep 0.2; done; mv -f "$2" "$1" && chmod +x "$1" && "$1" &"#,
        )
        .arg("sh")
        .arg(&exe)
        .arg(&fresh)
        .arg(std::process::id().to_string())
        .spawn()?;
    Ok(())
}

#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
pub fn install_and_relaunch(_zip: &Path) -> Result<()> {
    Err(anyhow!("in-app updates are not available on this platform"))
}
