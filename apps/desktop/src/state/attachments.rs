//! Composer attachments: staging pasted/dropped/picked images as chips and
//! generic files as upload-backed mentions, removing them, and opening the
//! preview modal.

use std::path::Path;

use console_core::ImageAttachment;
use console_ui::attachment_image;
use gpui::{AppContext, ClipboardEntry, Context, ExternalPaths, Window};

use super::ConsoleDesktopApp;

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
    Some(ImageAttachment {
        data: base64::Engine::encode(&base64::engine::general_purpose::STANDARD, bytes),
        mime_type: mime_type.to_string(),
    })
}

/// Read one generic (non-image) file for upload. Returns `None` silently for
/// directories / unreadable paths (a drop can contain either); an oversized
/// file is also `None` here and reported by name by [`stage_generic_files`]
/// via the size check below.
fn read_generic_file(path: &Path) -> Option<(String, Vec<u8>)> {
    if !path.is_file() {
        return None;
    }
    if std::fs::metadata(path)
        .map(|m| m.len() > MAX_UPLOAD_BYTES)
        .unwrap_or(true)
    {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    if bytes.is_empty() || bytes.len() as u64 > MAX_UPLOAD_BYTES {
        return None;
    }
    let file_name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "upload".to_string());
    Some((file_name, bytes))
}

/// Stage a pasted clipboard image (raw bytes + format) as an attachment.
fn image_attachment_from_clipboard(image: &gpui::Image) -> ImageAttachment {
    ImageAttachment {
        data: base64::Engine::encode(&base64::engine::general_purpose::STANDARD, &image.bytes),
        mime_type: image.format.mime_type().to_string(),
    }
}

/// Normalize a client MIME label once, before the image becomes a chip.
/// Local generic uploads are capped before reading so an oversized pick
/// fails loudly instead of loading unbounded bytes into memory. Mirrors the
/// server's 50 MB upload limit.
const MAX_UPLOAD_BYTES: u64 = 50 << 20;

fn normalize_client_image_mime(mime: &str) -> Option<&'static str> {
    match mime.to_ascii_lowercase().as_str() {
        "image/png" => Some("image/png"),
        "image/jpeg" | "image/jpg" => Some("image/jpeg"),
        "image/gif" => Some("image/gif"),
        "image/webp" => Some("image/webp"),
        _ => None,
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
        let mut paths = Vec::new();
        for entry in entries {
            match entry {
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
        if !paths.is_empty() {
            let entity = cx.entity().downgrade();
            let pane_id = pane_id.to_string();
            cx.spawn(async move |_entity, cx| {
                let split = cx
                    .background_executor()
                    .spawn(async move {
                        let mut images: Vec<ImageAttachment> = Vec::new();
                        let mut files: Vec<(String, Vec<u8>)> = Vec::new();
                        for path in &paths {
                            if let Some(image) = read_image_attachment(path) {
                                images.push(image);
                            } else if let Some(file) = read_generic_file(path) {
                                files.push(file);
                            }
                        }
                        (images, files)
                    })
                    .await;
                cx.update(|cx| {
                    if let Some(app) = entity.upgrade() {
                        app.update(cx, |this, cx| {
                            this.stage_images(&pane_id, split.0, cx);
                            this.stage_generic_files(&pane_id, split.1, cx);
                        });
                    }
                });
            })
            .detach();
        }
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
                .spawn(async move {
                    let mut images: Vec<ImageAttachment> = Vec::new();
                    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
                    for path in &paths {
                        if let Some(image) = read_image_attachment(path) {
                            images.push(image);
                        } else if let Some(file) = read_generic_file(path) {
                            files.push(file);
                        }
                    }
                    (images, files)
                })
                .await;
            cx.update(|cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        this.stage_images(&pane_id, split.0, cx);
                        this.stage_generic_files(&pane_id, split.1, cx);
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
                .spawn(async move {
                    let mut images: Vec<ImageAttachment> = Vec::new();
                    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
                    for path in &paths {
                        if let Some(image) = read_image_attachment(path) {
                            images.push(image);
                        } else if let Some(file) = read_generic_file(path) {
                            files.push(file);
                        }
                    }
                    (images, files)
                })
                .await;
            cx.update(|cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        this.stage_images(&pane_id, split.0, cx);
                        this.stage_generic_files(&pane_id, split.1, cx);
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
        cx: &mut Context<Self>,
    ) {
        if files.is_empty() {
            return;
        }
        if key == super::floating_composer::FLOATING_KEY {
            for (file_name, bytes) in files {
                self.floating_composer
                    .stage_pending_file(file_name, bytes, cx);
            }
            cx.notify();
            return;
        }
        let Some(session_id) = self.active_session_for_pane(key) else {
            self.set_error(
                "Attach this file after opening a chat — uploads need a session.",
                cx,
            );
            return;
        };
        let client = self.client_for_pane(key);
        let pane_id = key.to_string();
        for (file_name, bytes) in files {
            let client = client.clone();
            let session_id = session_id.clone();
            let entity = cx.entity().downgrade();
            let upload_name = file_name.clone();
            let pane_for_upload = pane_id.clone();
            cx.spawn(async move |_entity, cx| {
                let uploaded = client
                    .runs
                    .create_upload(&session_id, &upload_name, bytes)
                    .await;
                cx.update(|cx| {
                    if let Some(app) = entity.upgrade() {
                        app.update(cx, |this, cx| {
                            match uploaded {
                                Ok(result) => {
                                    let input = this.composer_for_pane(&pane_for_upload);
                                    input.update(cx, |input, cx| {
                                        input.insert_paste_mention(
                                            0..0,
                                            &result.path,
                                            result.name.clone(),
                                            cx,
                                        );
                                    });
                                }
                                Err(error) => {
                                    this.set_error(
                                        format!("File upload failed ({upload_name}): {error}"),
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
        let attachment = console_core::ImageAttachment {
            data: base64::Engine::encode(&base64::engine::general_purpose::STANDARD, bytes),
            mime_type: "image/png".to_string(),
        };
        self.stage_images(&pane_id, vec![attachment], cx);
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
        self.append_attachments_for_pane(key, supported);
        self.composer_for_attachment_key(key)
            .update(cx, |input, cx| {
                for number in first..first + count {
                    input.insert_image_chip(number, cx);
                }
            });
        self.save_pane_draft(key, cx);
        cx.notify();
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
        if let Some(staged) = self.attachments.get_mut(key) {
            super::types::rc_slice_edit(staged, |v| {
                for &number in removed.iter().rev() {
                    if number >= 1 && number <= v.len() {
                        v.remove(number - 1);
                    }
                }
            });
            if staged.is_empty() {
                self.attachments.remove(key);
            }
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
            super::types::rc_slice_edit(staged, |v| {
                v.remove(index);
            });
            if staged.is_empty() {
                self.attachments.remove(pane_id);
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
