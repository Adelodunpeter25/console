//! Uploads made from the floating composer, which has no chat yet: files and
//! large pastes go to the server's holding area as soon as they are attached,
//! so the draft stores a real path that survives closing the card.

use std::sync::Arc;

use console_shared::composer::mentions::MentionChipStatus;
use gpui::Context;

use super::ConsoleDesktopApp;
use super::attachments::upload_placeholder;
use super::floating_composer::FLOATING_KEY;

/// The server's stand-in session id for files whose chat does not exist yet.
pub(crate) const UNSENT_UPLOADS: &str = "unsent";

#[derive(Clone)]
pub(crate) enum UploadContent {
    File { name: String, bytes: Arc<Vec<u8>> },
    Paste(Arc<str>),
}

/// Kept so the upload can be repeated if the card switches servers.
pub(crate) struct FloatingUpload {
    server_id: Option<String>,
    content: UploadContent,
}

fn is_unsent_path(path: &str) -> bool {
    let path = path.replace('\\', "/");
    path.contains("/uploads/unsent/") || path.contains("/pastes/unsent/")
}

impl ConsoleDesktopApp {
    pub(crate) fn floating_upload_client(&self) -> console_core::ConsoleClient {
        match self.floating_composer.server_id.as_deref() {
            Some(id) => self.client_for_server(id),
            None => self.client_for_desk(),
        }
    }

    /// Collapse a large paste into a chip and upload its text.
    pub(crate) fn stage_floating_paste(&mut self, text: String, cx: &mut Context<Self>) {
        let lines = text.split('\n').count() - usize::from(text.ends_with('\n'));
        let label = format!("pasted {} lines", console_ui::input::thousands(lines));
        let placeholder = upload_placeholder("pasted.txt");
        let input = self.floating_composer.input.clone();
        input.update(cx, |input, cx| {
            input.insert_paste_mention(0..0, &placeholder, label, cx);
        });
        self.upload_floating_paste(placeholder, text.into(), cx);
    }

    fn upload_floating_paste(
        &mut self,
        placeholder: String,
        text: Arc<str>,
        cx: &mut Context<Self>,
    ) {
        let input = self.floating_composer.input.clone();
        input.update(cx, |input, cx| {
            input.preload_hover(&placeholder, &text, cx);
            input.set_mention_status(&placeholder, Some(MentionChipStatus::Uploading), cx);
        });
        let client = self.floating_upload_client();
        let server_id = self.floating_composer.server_id.clone();
        cx.spawn(async move |entity, cx| {
            let uploaded = client.runs.create_paste(UNSENT_UPLOADS, &text).await;
            cx.update(|cx| {
                let Some(app) = entity.upgrade() else {
                    return;
                };
                app.update(cx, |this, cx| {
                    let input = this.floating_composer.input.clone();
                    match uploaded {
                        Ok(result) => {
                            input.update(cx, |input, cx| {
                                input.preload_hover(&result.path, &text, cx);
                                input.rename_mention_path(&placeholder, result.path.clone(), cx);
                            });
                            this.finish_floating_upload(
                                result.path,
                                server_id,
                                UploadContent::Paste(text),
                                cx,
                            );
                        }
                        Err(error) => {
                            input.update(cx, |input, cx| {
                                input.replace_mention_with_text(&placeholder, &text, cx);
                            });
                            this.set_error(format!("Paste upload failed: {error}"), cx);
                        }
                    }
                    cx.notify();
                });
            });
        })
        .detach();
    }

    pub(crate) fn finish_floating_upload(
        &mut self,
        path: String,
        server_id: Option<String>,
        content: UploadContent,
        cx: &mut Context<Self>,
    ) {
        self.floating_uploads
            .insert(path, FloatingUpload { server_id, content });
        // The server may have been switched while this was in flight.
        self.move_floating_uploads(false, cx);
        self.stash_floating_prompt(cx);
    }

    /// Make every chip's file exist on the card's server. `switched` means the
    /// user just changed servers, so a file that cannot be uploaded again is
    /// known to be on the wrong one.
    pub(crate) fn move_floating_uploads(&mut self, switched: bool, cx: &mut Context<Self>) {
        let server_id = self.floating_composer.server_id.clone();
        let input = self.floating_composer.input.clone();
        let paths: Vec<String> = input
            .read(cx)
            .mentions()
            .iter()
            .map(|mention| mention.path.clone())
            .collect();
        for path in paths {
            let Some(upload) = self.floating_uploads.get(&path) else {
                if switched && is_unsent_path(&path) {
                    input.update(cx, |input, cx| {
                        input.set_mention_status(&path, Some(MentionChipStatus::Failed), cx);
                    });
                    self.set_error("Attach the file again for this server.", cx);
                }
                continue;
            };
            if upload.server_id == server_id {
                continue;
            }
            let content = upload.content.clone();
            let name = match &content {
                UploadContent::File { name, .. } => name.as_str(),
                UploadContent::Paste(_) => "pasted.txt",
            };
            let placeholder = upload_placeholder(name);
            input.update(cx, |input, cx| {
                input.rename_mention_path(&path, placeholder.clone(), cx);
                input.set_mention_status(&placeholder, Some(MentionChipStatus::Uploading), cx);
            });
            match content {
                UploadContent::File { name, bytes } => {
                    let client = self.floating_upload_client();
                    self.upload_file_chip(
                        FLOATING_KEY,
                        UNSENT_UPLOADS.to_string(),
                        client,
                        placeholder,
                        name,
                        bytes,
                        cx,
                    );
                }
                UploadContent::Paste(text) => self.upload_floating_paste(placeholder, text, cx),
            }
        }
    }

    /// A restored chip still holding a placeholder with no upload running (the
    /// app quit first) has nothing behind it, so it must not be sent.
    pub(crate) fn fail_lost_floating_uploads(&mut self, cx: &mut Context<Self>) {
        let input = self.floating_composer.input.clone();
        input.update(cx, |input, cx| {
            // Ready paths carry no status, so a running upload is left alone.
            for path in input.ready_mention_paths() {
                if ["upload:", "pending-file:", "pending-paste:"]
                    .iter()
                    .any(|prefix| path.starts_with(prefix))
                {
                    input.set_mention_status(&path, Some(MentionChipStatus::Failed), cx);
                }
            }
        });
    }
}
