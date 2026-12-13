// The pure helpers live in `console-shared` (one implementation, shared with
// the Android client); these modules keep the old paths working.
pub mod diff {
    pub use console_shared::diff::*;
}
pub mod pairing_url {
    pub use console_shared::pairing::*;
}
pub mod desktop_paths;
pub mod http_transport;
mod page_title;
pub mod server_auth_store;
pub mod sse_reader;

pub use desktop_paths::{home_dir, log_directory, storage_directory, unix_folder_name};
pub use diff::{DiffLine, DiffLineKind, DiffResult, FileDiff, diff_lines, parse_unified_diff};
pub use http_transport::{HttpTransport, decode_json_bytes, fetch_url_bytes, probe_backend};
pub use page_title::{extract_html_title, fetch_page_title};
pub use pairing_url::{PairingUrl, host_port, parse_pairing_url, split_pairing_line};
pub use server_auth_store::StoredServerAuth;
pub use sse_reader::{NamedEvent, SseStreamReader};
