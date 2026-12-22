//! Composer attachments: staging pasted/dropped/picked images as chips and
//! generic files as upload-backed mentions, removing them, and opening the
//! preview modal.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use console_core::ImageAttachment;
use console_shared::composer::mentions::MentionChipStatus;
use console_ui::attachment_image;
use console_ui::chat::shrink::{needs_shrinking, shrink_image};
use gpui::{AppContext, AsyncApp, ClipboardEntry, Context, ExternalPaths, WeakEntity, Window};

use super::ConsoleDesktopApp;
use super::floating_composer::FLOATING_KEY;
use super::floating_uploads::{UNSENT_UPLOADS, UploadContent};

/// Map a file extension to a MIME type for image attachments staged from
/// disk (drops and picks). Unknown extensions are not staged as images.
fn image_mime_from_path(path: &Path) -> Option<&'static str> {
    match path
        .extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| ext.to_ascii_lowercase())
        .as_deref()
    {
        Some("png") => Some("image/png"),
        Some("jpg") | Some("jpeg") => Some("image/jpeg"),
        Some("gif") => Some("image/gif"),
        Some("webp") => Some("image/webp"),
        // Providers support these formats inconsistently. Reject them at the
        // boundary instead of letting the upstream API return a 400.
        _ => None,
    }
}

/// Read an image file off disk and encode it as a base64 [`ImageAttachment`].
/// Returns `None` for non-image files or unreadable paths.
fn read_image_attachment(path: &Path) -> Option<ImageAttachment> {
    let mime_type = image_mime_from_path(path)?;
    let bytes = std::fs::read(path).ok()?;
    if bytes.is_empty() {
        return None;
    }
    Some(encode_image(bytes, mime_type))
}

/// Shrink a picture where that helps and encode it for a chip. Decoding a
/// large photo takes a while: call it off the UI thread.
fn encode_image(bytes: Vec<u8>, mime_type: &str) -> ImageAttachment {
    let (bytes, mime_type) = shrink_image(bytes, mime_type);
    ImageAttachment {
        data: base64::Engine::encode(&base64::engine::general_purpose::STANDARD, bytes),
        mime_type,
        path: None,
    }
}

/// Read one generic (non-image) file for upload. Returns `None` silently for
/// directories / unreadable / empty paths (a drop can contain either);
/// `Some(Err(name))` reports an oversized file so it can be named in an
/// error instead of vanishing.
fn read_generic_file(path: &Path) -> Option<Result<(String, Vec<u8>), String>> {
    if !path.is_file() {
        return None;
    }
    if std::fs::metadata(path)
        .map(|m| m.len() > MAX_UPLOAD_BYTES)
        .unwrap_or(true)
    {
        return Some(Err(display_name(path)));
    }
    let bytes = std::fs::read(path).ok()?;
    if bytes.is_empty() || bytes.len() as u64 > MAX_UPLOAD_BYTES {
        if bytes.is_empty() {
            return None;
        }
        return Some(Err(display_name(path)));
    }
    Some(Ok((display_name(path), bytes)))
}

fn display_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "upload".to_string())
}

/// Split picked/dropped/pasted paths into image attachments, generic files
/// ready for upload, and the names of oversized files to report.
fn split_attachment_paths(
    paths: &[std::path::PathBuf],
) -> (Vec<ImageAttachment>, Vec<(String, Vec<u8>)>, Vec<String>) {
    let mut images = Vec::new();
    let mut files = Vec::new();
    let mut rejected = Vec::new();
    for path in paths {
        if let Some(image) = read_image_attachment(path) {
            images.push(image);
        } else {
            match read_generic_file(path) {
                Some(Ok(file)) => files.push(file),
                Some(Err(name)) => rejected.push(name),
                None => {}
            }
        }
    }
    (images, files, rejected)
}

/// Stage a pasted clipboard image (raw bytes + format) as an attachment.
fn image_attachment_from_clipboard(image: &gpui::Image) -> ImageAttachment {
    ImageAttachment {
        data: base64::Engine::encode(&base64::engine::general_purpose::STANDARD, &image.bytes),
        mime_type: image.format.mime_type().to_string(),
        path: None,
    }
}

/// Normalize a client MIME label once, before the image becomes a chip.
/// Local generic uploads are capped before reading so an oversized pick
/// fails loudly instead of loading unbounded bytes into memory. Mirrors the
/// server's 50 MB upload limit.
const MAX_UPLOAD_BYTES: u64 = 50 << 20;

pub(crate) fn upload_placeholder(name: &str) -> String {
    format!(
        "upload:{}:{}",
        UPLOAD_SEQ.fetch_add(1, Ordering::Relaxed),
        name
    )
}

/// Uniqueness suffix for placeholder chip paths, so two uploads of the same
/// filename keep independent statuses.
static UPLOAD_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn normalize_client_image_mime(mime: &str) -> Option<&'static str> {
    match mime.to_ascii_lowercase().as_str() {
        "image/png" => Some("image/png"),
        "image/jpeg" | "image/jpg" => Some("image/jpeg"),
        "image/gif" => Some("image/gif"),
        "image/webp" => Some("image/webp"),
        _ => None,
    }
}

/// Where the upload of one staged picture stands.
pub(crate) enum ImageUpload {
    Running,
    /// A prompt that was already sent off is waiting for it.
    Claimed,
    /// The server path, or `None` when the upload failed.
    Finished(Option<String>),
}

fn upload_key(session_id: &str, data: &str) -> u64 {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut hasher = DefaultHasher::new();
    session_id.hash(&mut hasher);
    data.hash(&mut hasher);
    hasher.finish()
}

/// Wait for a prompt's claimed uploads and put their server paths on its
/// pictures. One whose upload failed keeps its bytes and travels inline.
pub(crate) async fn await_image_uploads(
    entity: &WeakEntity<ConsoleDesktopApp>,
    session_id: &str,
    claimed: Vec<u64>,
    attachments: &mut [ImageAttachment],
    cx: &AsyncApp,
) {
    // An upload that hangs must not hold the prompt back forever.
    const MAX_WAIT: std::time::Duration = std::time::Duration::from_secs(300);
    let started = std::time::Instant::now();
    for upload in claimed {
        let path = loop {
            if started.elapsed() >= MAX_WAIT {
                cx.update(|cx| {
                    if let Some(app) = entity.upgrade() {
                        app.update(cx, |this, _| {
                            this.image_uploads.remove(&upload);
                        });
                    }
                });
                break None;
            }
            let finished = cx.update(|cx| {
                let app = entity.upgrade()?;
                app.update(cx, |this, _| match this.image_uploads.get(&upload) {
                    Some(ImageUpload::Finished(_)) => this.image_uploads.remove(&upload),
                    Some(_) => Some(ImageUpload::Claimed),
                    None => None,
                })
            });
            match finished {
                Some(ImageUpload::Finished(path)) => break path,
                None => break None,
                Some(_) => {
                    cx.background_executor()
                        .timer(std::time::Duration::from_millis(100))
                        .await;
                }
            }
        };
        if let Some(item) = attachments
            .iter_mut()
            .find(|item| item.path.is_none() && upload_key(session_id, &item.data) == upload)
        {
            item.path = path;
        }
    }
}

impl ConsoleDesktopApp {
    /// Stage attachments pasted into the composer: clipboard images are
    /// encoded immediately; image files dropped or pasted as paths are read
    /// off disk on the background executor. The target pane is captured by
    /// the caller (paste event / drop site) so splits stage into the pane
    /// the user acted in, not whatever is active when async work finishes.
    pub fn stage_clipboard_attachments(
        &mut self,
        pane_id: &str,
        entries: Vec<ClipboardEntry>,
        cx: &mut Context<Self>,
    ) {
        let mut staged: Vec<ImageAttachment> = Vec::new();
        let mut large: Vec<(Vec<u8>, &'static str)> = Vec::new();
        let mut paths = Vec::new();
        for entry in entries {
            match entry {
                ClipboardEntry::Image(image)
                    if needs_shrinking(&image.bytes, image.format.mime_type()) =>
                {
                    large.push((image.bytes, image.format.mime_type()));
                }
                ClipboardEntry::Image(image) if !image.bytes.is_empty() => {
                    staged.push(image_attachment_from_clipboard(&image));
                }
                ClipboardEntry::ExternalPaths(external) => {
                    paths.extend(external.paths().iter().cloned());
                }
                ClipboardEntry::String(_) | ClipboardEntry::Image(_) => {}
            }
        }

        if !staged.is_empty() {
            self.stage_images(pane_id, staged, cx);
        }
        if !large.is_empty() {
            self.stage_large_images(pane_id, large, cx);
        }
        if !paths.is_empty() {
            let entity = cx.entity().downgrade();
            let pane_id = pane_id.to_string();
            cx.spawn(async move |_entity, cx| {
                let split = cx
                    .background_executor()
                    .spawn(async move { split_attachment_paths(&paths) })
                    .await;
                cx.update(|cx| {
                    if let Some(app) = entity.upgrade() {
                        app.update(cx, |this, cx| {
                            this.stage_images(&pane_id, split.0, cx);
                            this.stage_generic_files(&pane_id, split.1, split.2, cx);
                        });
                    }
                });
            })
            .detach();
        }
    }

    /// Shrink pictures in the background, then stage them.
    fn stage_large_images(
        &mut self,
        pane_id: &str,
        images: Vec<(Vec<u8>, &'static str)>,
        cx: &mut Context<Self>,
    ) {
        let pane_id = pane_id.to_string();
        cx.spawn(async move |entity, cx| {
            let staged = cx
                .background_executor()
                .spawn(async move {
                    images
                        .into_iter()
                        .map(|(bytes, mime_type)| encode_image(bytes, mime_type))
                        .collect::<Vec<_>>()
                })
                .await;
            cx.update(|cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| this.stage_images(&pane_id, staged, cx));
                }
            });
        })
        .detach();
    }

    /// Stage image files dropped onto the composer as attachment chips.
    /// `pane_id` is the drop site's pane — captured, not re-read, so drops
    /// onto a non-focused split land where the user dropped them.
    pub fn stage_dropped_files(
        &mut self,
        pane_id: &str,
        paths: &ExternalPaths,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if paths.paths().is_empty() {
            return;
        }
        let paths = paths.paths().to_vec();
        let entity = cx.entity().downgrade();
        let drop_pane_id = pane_id.to_string();
        let focus_pane_id = drop_pane_id.clone();
        let pane_id = drop_pane_id;
        cx.spawn(async move |_entity, cx| {
            let split = cx
                .background_executor()
                .spawn(async move { split_attachment_paths(&paths) })
                .await;
            cx.update(|cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        this.stage_images(&pane_id, split.0, cx);
                        this.stage_generic_files(&pane_id, split.1, split.2, cx);
                    });
                }
            });
        })
        .detach();
        self.focus_composer_for(&focus_pane_id, window, cx);
    }

    /// Open the native file picker and stage the chosen image. Dismissing the
    /// dialog is a silent no-op, like the folder picker. The target pane is
    /// captured up front so the chip lands where the picker was opened even
    /// if focus moved while the dialog was open.
    pub fn pick_image(&mut self, pane_id: &str, cx: &mut Context<Self>) {
        let pane_id = pane_id.to_string();
        let entity = cx.entity().downgrade();
        let window_handle = self.main_window_handle;
        let focus = self.composer_focus_handle(&pane_id, cx);
        cx.spawn(async move |_entity, cx| {
            // The panel is awaited rather than blocked on: a runModal-based
            // picker re-enters GPUI's dispatcher and double-borrows the App
            // RefCell. Decoding the image afterwards is real work and stays
            // on the background executor.
            let picked = cx.update(crate::picker::pick_image_file);
            let Some(path) = crate::picker::resolve_single_path(picked).await else {
                return;
            };
            if path.trim().is_empty() {
                return;
            }
            let path = std::path::PathBuf::from(path);
            let attachment = cx
                .background_executor()
                .spawn(async move { read_image_attachment(&path) })
                .await;
            cx.update(|cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| match attachment {
                        Some(attachment) => this.stage_images(&pane_id, vec![attachment], cx),
                        None => this.set_error("That file is not a supported image.", cx),
                    });
                }
                // The picker dialog took focus; hand it straight back so
                // typing continues after the chip lands.
                if let Some(handle) = window_handle {
                    let _ = cx.update_window(handle, |_, window, cx| window.focus(&focus, cx));
                }
            });
        })
        .detach();
    }

    /// Open the native file picker (any file type, multiple) and stage the
    /// picks: images become image chips, everything else uploads as a
    /// generic file mention. Dismissing the dialog is a silent no-op.
    pub fn pick_files(&mut self, pane_id: &str, cx: &mut Context<Self>) {
        let pane_id = pane_id.to_string();
        let entity = cx.entity().downgrade();
        let window_handle = self.main_window_handle;
        let focus = self.composer_focus_handle(&pane_id, cx);
        cx.spawn(async move |_entity, cx| {
            // Same async-panel discipline as pick_image (see picker.rs).
            let picked = cx.update(crate::picker::pick_files);
            let paths = crate::picker::resolve_paths(picked).await;
            if paths.is_empty() {
                return;
            }
            let split = cx
                .background_executor()
                .spawn(async move { split_attachment_paths(&paths) })
                .await;
            cx.update(|cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        this.stage_images(&pane_id, split.0, cx);
                        this.stage_generic_files(&pane_id, split.1, split.2, cx);
                    });
                }
                if let Some(handle) = window_handle {
                    let _ = cx.update_window(handle, |_, window, cx| window.focus(&focus, cx));
                }
            });
        })
        .detach();
    }

    /// Stage generic (non-image) files for a pane: upload each to the
    /// session and land a mention chip on success. In the floating card
    /// there is no session yet, so the bytes are held for upload at launch.
    /// Without any session (docked pane, no active chat) the file is
    /// reported and skipped — a server path cannot exist before a session.
    pub(crate) fn stage_generic_files(
        &mut self,
        key: &str,
        files: Vec<(String, Vec<u8>)>,
        rejected: Vec<String>,
        cx: &mut Context<Self>,
    ) {
        if !rejected.is_empty() {
            self.set_error(
                format!(
                    "Skipped {} — over the 50 MB upload limit.",
                    rejected.join(", ")
                ),
                cx,
            );
        }
        if files.is_empty() {
            return;
        }
        let (session_id, client) = if key == FLOATING_KEY {
            (UNSENT_UPLOADS.to_string(), self.floating_upload_client())
        } else {
            let Some(session_id) = self.active_session_for_pane(key) else {
                self.set_error(
                    "Attach this file after opening a chat — uploads need a session.",
                    cx,
                );
                return;
            };
            (session_id, self.client_for_pane(key))
        };
        for (file_name, bytes) in files {
            // Chip in place: the pill lands at the caret immediately with a
            // spinner, keyed by a placeholder path until the server names it.
            let placeholder = upload_placeholder(&file_name);
            let input = self.composer_for_attachment_key(key);
            input.update(cx, |input, cx| {
                input.insert_paste_mention(0..0, &placeholder, file_name.clone(), cx);
                input.set_mention_status(&placeholder, Some(MentionChipStatus::Uploading), cx);
            });
            self.upload_file_chip(
                key,
                session_id.clone(),
                client.clone(),
                placeholder,
                file_name,
                Arc::new(bytes),
                cx,
            );
        }
    }

    /// Upload the bytes behind a chip already showing `placeholder`, then
    /// point the chip at the server path.
    pub(crate) fn upload_file_chip(
        &mut self,
        key: &str,
        session_id: String,
        client: console_core::ConsoleClient,
        placeholder: String,
        upload_name: String,
        bytes: Arc<Vec<u8>>,
        cx: &mut Context<Self>,
    ) {
        let pane_for_upload = key.to_string();
        let server_id = self.floating_composer.server_id.clone();
        cx.spawn(async move |_entity, cx| {
            let total = bytes.len() as u64;
            const CHUNK_BYTES: u64 = 1 << 20;
            let mut upload_id: Option<String> = None;
            let mut uploaded: u64 = 0;
            let mut outcome: Option<anyhow::Result<String>> = None;
            while uploaded < total {
                let end = (uploaded + CHUNK_BYTES).min(total);
                match client
                    .runs
                    .create_upload_chunk(
                        &session_id,
                        upload_id.as_deref(),
                        &upload_name,
                        total,
                        bytes[uploaded as usize..end as usize].to_vec(),
                    )
                    .await
                {
                    Ok(chunk) => {
                        upload_id = Some(chunk.upload_id.clone());
                        uploaded = chunk.received.max(0) as u64;
                        if let Some(path) = chunk.path {
                            outcome = Some(Ok(path));
                        }
                        let percent = if total > 0 {
                            uploaded * 100 / total
                        } else {
                            100
                        };
                        let _ = _entity.update(cx, |this, cx| {
                            let input = this.composer_for_attachment_key(&pane_for_upload);
                            input.update(cx, |input, cx| {
                                input.set_mention_progress(&placeholder, percent, cx);
                            });
                        });
                    }
                    Err(error) => {
                        outcome = Some(Err(error));
                        break;
                    }
                }
            }
            cx.update(|cx| {
                if let Some(app) = _entity.upgrade() {
                    app.update(cx, |this, cx| {
                        let input = this.composer_for_attachment_key(&pane_for_upload);
                        match outcome {
                            Some(Ok(path)) => {
                                input.update(cx, |input, cx| {
                                    input.clear_mention_progress(&placeholder, cx);
                                    input.rename_mention_path(&placeholder, path.clone(), cx);
                                });
                                if pane_for_upload == FLOATING_KEY {
                                    this.finish_floating_upload(
                                        path,
                                        server_id,
                                        UploadContent::File {
                                            name: upload_name,
                                            bytes,
                                        },
                                        cx,
                                    );
                                }
                            }
                            other => {
                                input.update(cx, |input, cx| {
                                    input.clear_mention_progress(&placeholder, cx);
                                    input.set_mention_status(
                                        &placeholder,
                                        Some(MentionChipStatus::Failed),
                                        cx,
                                    );
                                });
                                let detail = match other {
                                    Some(Err(error)) => format!(": {error}"),
                                    _ => " — the upload did not finish".to_string(),
                                };
                                this.set_error(
                                    format!("File upload failed ({upload_name}){detail}"),
                                    cx,
                                );
                            }
                        }
                        cx.notify();
                    });
                }
            });
        })
        .detach();
    }

    /// Stage a device screenshot capture as a composer attachment chip.
    /// Targets the active pane (falling back to `pane-main`), matching the
    /// submit path so the chip lands where the next prompt will read it.
    pub fn stage_device_screenshot(
        &mut self,
        bytes: Vec<u8>,
        _device_name: String,
        cx: &mut Context<Self>,
    ) {
        if bytes.is_empty() {
            self.set_error("Device screenshot came back empty.", cx);
            return;
        }
        let pane_id = self
            .active_pane_id
            .clone()
            .unwrap_or_else(|| "pane-main".to_string());
        self.stage_large_images(&pane_id, vec![(bytes, "image/png")], cx);
    }

    /// Stage images and put an `[Image N]` chip for each in the prompt text,
    /// so the model sees where in the message each picture belongs.
    pub(crate) fn stage_images(
        &mut self,
        key: &str,
        items: Vec<ImageAttachment>,
        cx: &mut Context<Self>,
    ) {
        if items.is_empty() {
            return;
        }
        let mut supported = Vec::with_capacity(items.len());
        let mut rejected = 0;
        for item in items {
            match normalize_client_image_mime(&item.mime_type) {
                Some(mime) => supported.push(ImageAttachment {
                    data: item.data,
                    mime_type: mime.to_string(),
                    path: None,
                }),
                None => rejected += 1,
            }
        }
        if rejected > 0 {
            self.set_error("Unsupported image format. Use PNG, JPEG, GIF, or WebP.", cx);
        }
        if supported.is_empty() {
            return;
        }
        let first = self.attachments_for_pane(key).len() + 1;
        let count = supported.len();
        // The floating card and a docked pane without a chat have no session
        // to upload into yet; those images travel inline with the prompt.
        let upload_session = if key == super::floating_composer::FLOATING_KEY {
            None
        } else {
            self.active_session_for_pane(key)
        };
        let to_upload = if upload_session.is_some() {
            supported.clone()
        } else {
            Vec::new()
        };
        self.append_attachments_for_pane(key, supported);
        self.composer_for_attachment_key(key)
            .update(cx, |input, cx| {
                for number in first..first + count {
                    input.insert_image_chip(number, cx);
                }
            });
        self.save_pane_draft(key, cx);
        if let Some(session_id) = upload_session {
            for item in to_upload {
                self.upload_staged_image(key, &session_id, item, cx);
            }
        }
        cx.notify();
    }

    /// Upload a freshly staged image so the run request can carry its server
    /// path instead of megabytes of base64. The bytes stay on the chip for
    /// rendering; a failed or unfinished upload just leaves the chip inline.
    fn upload_staged_image(
        &mut self,
        key: &str,
        session_id: &str,
        item: ImageAttachment,
        cx: &mut Context<Self>,
    ) {
        let client = self.client_for_pane(key);
        self.image_uploads
            .insert(upload_key(session_id, &item.data), ImageUpload::Running);
        let key = key.to_string();
        let session_id = session_id.to_string();
        let entity = cx.entity().downgrade();
        cx.spawn(async move |_, cx| {
            let data = item.data.clone();
            let bytes = cx
                .background_executor()
                .spawn(async move {
                    base64::Engine::decode(&base64::engine::general_purpose::STANDARD, data).ok()
                })
                .await;
            let file_name = "image".to_string();
            let result = match bytes {
                Some(bytes) => {
                    client
                        .runs
                        .create_upload(&session_id, &file_name, bytes)
                        .await
                }
                None => Err(anyhow::anyhow!("the image is not valid base64")),
            };
            cx.update(|cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        this.finish_image_upload(&key, &session_id, &item.data, result, cx)
                    });
                }
            });
        })
        .detach();
    }

    /// Record the uploaded path on the chip it belongs to. When the chip is
    /// gone (removed or already sent inline) or its pane moved to another
    /// chat, the upload is orphaned and deleted straight away.
    fn finish_image_upload(
        &mut self,
        key: &str,
        session_id: &str,
        data: &str,
        result: anyhow::Result<console_core::UploadResult>,
        cx: &mut Context<Self>,
    ) {
        let upload = upload_key(session_id, data);
        if matches!(self.image_uploads.get(&upload), Some(ImageUpload::Claimed)) {
            let path = result.ok().map(|uploaded| uploaded.path);
            self.image_uploads
                .insert(upload, ImageUpload::Finished(path));
            return;
        }
        if matches!(self.image_uploads.get(&upload), Some(ImageUpload::Running)) {
            self.image_uploads.remove(&upload);
        }
        let Ok(uploaded) = result else { return };
        let mut attached = false;
        if self.active_session_for_pane(key).as_deref() == Some(session_id)
            && let Some(staged) = self.attachments.get_mut(key)
        {
            super::types::rc_slice_edit(staged, |items| {
                if let Some(item) = items
                    .iter_mut()
                    .find(|item| item.path.is_none() && item.data == data)
                {
                    item.path = Some(uploaded.path.clone());
                    attached = true;
                }
            });
        }
        if attached {
            cx.notify();
        } else {
            self.delete_uploaded_images(session_id, vec![uploaded.path], cx);
        }
    }

    /// Take over the uploads still running for a prompt's pictures, so sending
    /// it waits for them instead of pushing the same bytes a second time.
    pub(crate) fn claim_image_uploads(
        &mut self,
        session_id: &str,
        attachments: Option<&[ImageAttachment]>,
    ) -> Vec<u64> {
        let mut claimed = Vec::new();
        for item in attachments.unwrap_or_default() {
            if item.path.is_some() {
                continue;
            }
            let upload = upload_key(session_id, &item.data);
            if let Some(state) = self.image_uploads.get_mut(&upload)
                && matches!(state, ImageUpload::Running)
            {
                *state = ImageUpload::Claimed;
                claimed.push(upload);
            }
        }
        claimed
    }

    fn delete_uploaded_images(
        &mut self,
        session_id: &str,
        paths: Vec<String>,
        cx: &mut Context<Self>,
    ) {
        if paths.is_empty() {
            return;
        }
        let client = self.client_for_session(session_id);
        let session_id = session_id.to_string();
        cx.spawn(async move |_, _| {
            for path in paths {
                let _ = client.runs.delete_upload(&session_id, &path).await;
            }
        })
        .detach();
    }

    fn composer_for_attachment_key(&self, key: &str) -> gpui::Entity<console_ui::ComposerInput> {
        if key == super::floating_composer::FLOATING_KEY {
            self.floating_composer.input.clone()
        } else {
            self.composer_for_pane(key)
        }
    }

    /// Drop the attachments whose chips an edit deleted (1-based numbers) and
    /// renumber the chips left, so `[Image N]` keeps matching the Nth image.
    pub(crate) fn remove_images_by_number(
        &mut self,
        key: &str,
        removed: &[usize],
        cx: &mut Context<Self>,
    ) {
        let mut dropped_paths = Vec::new();
        if let Some(staged) = self.attachments.get_mut(key) {
            super::types::rc_slice_edit(staged, |v| {
                for &number in removed.iter().rev() {
                    if number >= 1 && number <= v.len() {
                        dropped_paths.extend(v.remove(number - 1).path);
                    }
                }
            });
            if staged.is_empty() {
                self.attachments.remove(key);
            }
        }
        if let Some(session_id) = self.active_session_for_pane(key) {
            self.delete_uploaded_images(&session_id, dropped_paths, cx);
        }
        let removed = removed.to_vec();
        self.composer_for_attachment_key(key)
            .update(cx, |input, cx| input.renumber_images(&removed, cx));
        self.save_pane_draft(key, cx);
        cx.notify();
    }

    /// Remove a staged attachment by index. Pane-scoped like the rest of the
    /// staging path — the chip row for `pane_id` renders that pane's list,
    /// so removal must hit the same pane.
    pub fn remove_attachment(&mut self, pane_id: &str, index: usize, cx: &mut Context<Self>) {
        if let Some(staged) = self.attachments.get_mut(pane_id)
            && index < staged.len()
        {
            let mut dropped_path = None;
            super::types::rc_slice_edit(staged, |v| {
                dropped_path = v.remove(index).path;
            });
            if staged.is_empty() {
                self.attachments.remove(pane_id);
            }
            if let (Some(path), Some(session_id)) =
                (dropped_path, self.active_session_for_pane(pane_id))
            {
                self.delete_uploaded_images(&session_id, vec![path], cx);
            }
            self.save_pane_draft(pane_id, cx);
            cx.notify();
        }
    }

    /// Open the image preview modal for a staged attachment.
    pub fn preview_attachment(&mut self, pane_id: &str, index: usize, cx: &mut Context<Self>) {
        if let Some(attachment) = self
            .attachments
            .get(pane_id)
            .and_then(|v| v.get(index))
            .cloned()
            && let Some(image) = attachment_image(&attachment)
        {
            self.open_image_viewer(image, cx);
        }
    }

    /// Open the image preview modal for a decoded message image.
    pub fn preview_image_data(
        &mut self,
        image: std::sync::Arc<gpui::Image>,
        cx: &mut Context<Self>,
    ) {
        self.open_image_viewer(image, cx);
    }

    /// Open the zoomable image viewer, replacing any viewer already open.
    pub fn open_image_viewer(
        &mut self,
        image: std::sync::Arc<gpui::Image>,
        cx: &mut Context<Self>,
    ) {
        let app = cx.entity().downgrade();
        self.zoomed_image = Some(cx.new(|_| {
            console_ui::ImageViewer::new(image, move |_window, cx| {
                if let Some(app) = app.upgrade() {
                    app.update(cx, |this, cx| {
                        this.zoomed_image = None;
                        cx.notify();
                    });
                }
            })
        }));
        cx.notify();
    }

    /// Stage a large pasted block: upload it as a session paste file and
    /// replace it in the composer with one mention chip. Without a session
    /// to upload to (no active chat), the paste falls back to today's
    /// inline behavior — the collapse is a UX improvement, not a dependency.
    /// `pane_id` is the paste event's pane, captured so async results land
    /// where the paste happened even if focus moves during the upload.
    pub fn stage_large_paste(&mut self, pane_id: &str, text: String, cx: &mut Context<Self>) {
        let Some(session_id) = self.active_session_for_pane(pane_id) else {
            self.paste_text_inline(pane_id, text, cx);
            return;
        };
        let client = self.client_for_pane(pane_id);
        let pane_id = pane_id.to_string();
        let entity = cx.entity().downgrade();
        cx.spawn(async move |_entity, cx| {
            let uploaded = client.runs.create_paste(&session_id, &text).await;
            cx.update(|cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        this.finish_large_paste(&pane_id, uploaded, text, cx);
                    });
                }
            });
        })
        .detach();
    }

    /// Resolve the upload: chip on success, inline paste + notice on
    /// failure (fail soft — see docs/plan/composer-large-paste.md §1.5).
    fn finish_large_paste(
        &mut self,
        pane_id: &str,
        uploaded: anyhow::Result<console_core::PasteResult>,
        text: String,
        cx: &mut Context<Self>,
    ) {
        match uploaded {
            Ok(result) => {
                let input = self.composer_for_pane(pane_id);
                input.update(cx, |input, cx| {
                    input.insert_paste_mention(
                        0..0,
                        &result.path,
                        format!(
                            "pasted {} lines",
                            console_ui::input::thousands(result.lines)
                        ),
                        cx,
                    );
                });
                cx.notify();
            }
            Err(error) => {
                self.set_error(format!("Paste upload failed: {error}"), cx);
                self.paste_text_inline(pane_id, text, cx);
            }
        }
    }

    /// Fallback insert of the raw paste text at the caret.
    fn paste_text_inline(&mut self, pane_id: &str, text: String, cx: &mut Context<Self>) {
        let input = self.composer_for_pane(pane_id);
        input.update(cx, |input, cx| {
            let caret = input.cursor()..input.cursor();
            input.replace_range(caret, &text, cx);
        });
        cx.notify();
    }
}
