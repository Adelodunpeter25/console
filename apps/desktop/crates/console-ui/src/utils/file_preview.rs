//! Routes a file to the right workspace viewer.
//!
//! The server classifies entries in its filesystem responses, so the desktop
//! reads `previewKind` first and only falls back to its own extension table
//! for paths that did not come from one of those responses. Fetching bytes
//! still uses the server-reported MIME type.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FilePreviewKind {
    Markdown,
    Svg,
    RasterImage,
    Video,
    Audio,
    Pdf,
    /// Opaque binary: a metadata card, not a viewer.
    Details,
    Text,
    /// Generated lockfile: no inline preview.
    Blocked,
}

impl FilePreviewKind {
    pub fn from_server(kind: &str, path: &str) -> Self {
        match kind.trim().to_ascii_lowercase().as_str() {
            "image" => {
                if ends_with(path, ".svg") {
                    Self::Svg
                } else {
                    Self::RasterImage
                }
            }
            "video" => Self::Video,
            "audio" => Self::Audio,
            "pdf" => Self::Pdf,
            "details" => Self::Details,
            "blocked" => Self::Blocked,
            // The server's `text` covers markdown and SVG too; their editor
            // mode is a desktop-only distinction based on the extension.
            "text" | "markdown" | "svg" => Self::from_path(path),
            _ => Self::from_path(path),
        }
    }

    /// Local fallback for files opened through links, tabs restored from
    /// disk, or older servers that do not send a preview kind.
    pub fn from_path(path: &str) -> Self {
        let name = std::path::Path::new(path)
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or(path);
        if is_lock_file(name) {
            return Self::Blocked;
        }
        if ends_with(name, ".svg") {
            return Self::Svg;
        }
        if [".md", ".markdown", ".mdx"]
            .iter()
            .any(|ext| ends_with(name, ext))
        {
            return Self::Markdown;
        }
        if [".png", ".jpg", ".jpeg", ".gif", ".webp", ".bmp", ".ico"]
            .iter()
            .any(|ext| ends_with(name, ext))
        {
            return Self::RasterImage;
        }
        if [".mp4", ".mov", ".avi", ".mkv", ".webm"]
            .iter()
            .any(|ext| ends_with(name, ext))
        {
            return Self::Video;
        }
        if [".mp3", ".wav", ".flac", ".ogg", ".m4a"]
            .iter()
            .any(|ext| ends_with(name, ext))
        {
            return Self::Audio;
        }
        if ends_with(name, ".pdf") {
            return Self::Pdf;
        }
        if DETAILS_EXTENSIONS.iter().any(|ext| ends_with(name, ext)) {
            return Self::Details;
        }
        Self::Text
    }

    pub fn is_media(self) -> bool {
        matches!(self, Self::Video | Self::Audio | Self::Pdf)
    }
}

const DETAILS_EXTENSIONS: &[&str] = &[
    ".icns", ".tiff", ".zip", ".tar", ".gz", ".tgz", ".bz2", ".xz", ".7z", ".rar", ".jar", ".war",
    ".exe", ".dll", ".so", ".dylib", ".a", ".o", ".obj", ".bin", ".iso", ".dmg", ".pkg", ".deb",
    ".rpm", ".apk", ".ipa", ".node", ".ttf", ".otf", ".woff", ".woff2", ".eot", ".wasm", ".psd",
    ".sketch", ".class", ".pyc", ".db", ".sqlite", ".sqlite3",
];

const LOCK_FILE_BASENAMES: &[&str] = &[
    "package-lock.json",
    "npm-shrinkwrap.json",
    "pnpm-lock.yaml",
    "composer.lock",
];

pub fn is_lock_file(file_name: &str) -> bool {
    let lower = file_name.to_ascii_lowercase();
    LOCK_FILE_BASENAMES.iter().any(|name| lower == *name)
        || lower.ends_with(".lock")
        || lower.ends_with(".lockb")
}

fn ends_with(path: &str, suffix: &str) -> bool {
    path.to_ascii_lowercase().ends_with(suffix)
}
