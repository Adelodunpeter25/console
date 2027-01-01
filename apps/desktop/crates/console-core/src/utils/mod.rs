// The pure helpers live in `console-shared` (one implementation, shared with
// the Android client); these modules keep the old paths working.
/// Display model for a server-parsed diff. Parsing happens on the server
/// (console.v1.ParsedDiff); these types only carry lines to the editor.
pub mod diff {
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum DiffLineKind {
        Context,
        Added,
        Removed,
    }

    #[derive(Clone, Debug)]
    pub struct DiffLine {
        pub kind: DiffLineKind,
        pub text: String,
        pub old_no: Option<usize>,
        pub new_no: Option<usize>,
    }

    #[derive(Clone, Debug, Default)]
    pub struct DiffResult {
        pub lines: Vec<DiffLine>,
        pub added: usize,
        pub removed: usize,
    }

    impl DiffResult {
        pub fn is_empty(&self) -> bool {
            self.lines.is_empty()
        }
    }

    #[derive(Clone, Debug, Default)]
    pub struct FileDiff {
        pub path: String,
        pub diff: DiffResult,
    }

    impl FileDiff {
        pub fn new(path: impl Into<String>, diff: DiffResult) -> Self {
            Self {
                path: path.into(),
                diff,
            }
        }
    }
}
pub mod pairing_url {
    pub use console_shared::pairing::*;
}
pub mod bootstrap_delta;
pub mod desktop_paths;
pub mod http_transport;
mod page_title;
pub mod server_auth_store;
pub mod sse_reader;
pub mod step_text;
pub mod sync_log;
pub mod wake;

pub use desktop_paths::{
    downloads_dir, home_dir, log_directory, storage_directory, unix_folder_name,
};
pub use diff::{DiffLine, DiffLineKind, DiffResult, FileDiff};

/// Visit each line of a server-parsed diff without building the shared model.
pub fn for_each_proto_diff_line(
    parsed: &console_proto::ParsedDiff,
    mut f: impl FnMut(DiffLineKind, &str, Option<usize>, Option<usize>),
) {
    for line in &parsed.lines {
        let kind = match line.kind {
            x if x == console_proto::DiffLineKind::Added as i32 => DiffLineKind::Added,
            x if x == console_proto::DiffLineKind::Removed as i32 => DiffLineKind::Removed,
            _ => DiffLineKind::Context,
        };
        f(
            kind,
            &line.text,
            (line.old_no > 0).then_some(line.old_no as usize),
            (line.new_no > 0).then_some(line.new_no as usize),
        );
    }
}

/// Convert a server-parsed diff (console.v1.ParsedDiff) into the shared
/// display model. Line numbers are 1-based on the wire; 0 means absent.
pub fn diff_result_from_proto(parsed: &console_proto::ParsedDiff) -> DiffResult {
    DiffResult {
        lines: parsed
            .lines
            .iter()
            .map(|line| DiffLine {
                kind: match line.kind {
                    x if x == console_proto::DiffLineKind::Added as i32 => DiffLineKind::Added,
                    x if x == console_proto::DiffLineKind::Removed as i32 => DiffLineKind::Removed,
                    _ => DiffLineKind::Context,
                },
                text: line.text.clone(),
                old_no: (line.old_no > 0).then_some(line.old_no as usize),
                new_no: (line.new_no > 0).then_some(line.new_no as usize),
            })
            .collect(),
        added: parsed.added as usize,
        removed: parsed.removed as usize,
    }
}
pub use http_transport::{
    HttpTransport, decode_json_bytes, fetch_url_bytes, http_status, never_sent, probe_backend,
    reply_was_lost,
};
pub use page_title::{extract_html_title, fetch_page_title};
pub use server_auth_store::StoredServerAuth;
pub use sse_reader::{NamedEvent, SseStreamReader};
