//! Filename and path → file-type icon resolution.
//!
//! *Which* icon a name gets is decided by the server (`icon_key` on file
//! lists); this module only turns a key — or, for paths that never crossed
//! the server, a name — into an embedded asset path and renders it. The
//! name-based fallback below is a small extension table for local paths
//! (restored tabs, dialogs), not the server's full table.
//!
//! The resolved path feeds [`file_type_icon`], which renders the SVG as an
//! image so its authored colors survive — these are multicolor brand marks,
//! unlike the monochrome `icon()` set that is tinted via text color.

use std::path::Path;

use gpui::Img;

use crate::primitives::file_icon;
use crate::primitives::icons::FileTypeIcon;

fn asset_for_key(key: &str) -> &'static str {
    FileTypeIcon::from_key(key)
        .unwrap_or(FileTypeIcon::File)
        .path()
}

/// Resolve a filename to its file-type icon asset path. Local fallback
/// for paths that never crossed the server (see module docs).
pub fn file_icon_for_name(name: &str) -> &'static str {
    asset_for_key(local_file_icon_key(name))
}

fn local_file_icon_key(path_or_name: &str) -> &'static str {
    let name = path_or_name
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(path_or_name)
        .to_ascii_lowercase();
    if let Some(key) = named_local_icon(&name) {
        return key;
    }
    let extension = match name.rfind('.') {
        Some(dot) if dot > 0 => &name[dot + 1..],
        _ => "",
    };
    extension_local_icon(extension).unwrap_or("file")
}

fn named_local_icon(name: &str) -> Option<&'static str> {
    if name.starts_with("readme") {
        Some("readme")
    } else if name.starts_with("license")
        || name.starts_with("licence")
        || name.starts_with("copying")
    {
        Some("certificate")
    } else if name.starts_with("dockerfile") || name.starts_with("compose.") {
        Some("docker")
    } else if name == "cmakelists.txt" || name.starts_with("cmake.") {
        Some("cmake")
    } else if name == "makefile" || name.starts_with("makefile.") || name == "justfile" {
        Some("makefile")
    } else if matches!(name, "cargo.toml" | "cargo.lock" | "rust-toolchain.toml") {
        Some("rust")
    } else if matches!(name, "go.mod" | "go.sum" | "go.work") {
        Some("go")
    } else if name == "package.json" {
        Some("nodejs")
    } else if name == "package-lock.json" {
        Some("npm")
    } else if name.starts_with(".env") {
        Some("settings")
    } else {
        None
    }
}

fn extension_local_icon(ext: &str) -> Option<&'static str> {
    Some(match ext {
        "rs" => "rust",
        "js" | "mjs" | "cjs" => "javascript",
        "ts" | "mts" | "cts" => "typescript",
        "jsx" | "tsx" => "react",
        "py" | "pyi" => "python",
        "go" => "go",
        "c" | "h" | "m" => "c",
        "cc" | "cpp" | "cxx" | "hh" | "hpp" | "hxx" | "mm" => "cpp",
        "cs" => "csharp",
        "swift" => "swift",
        "kt" | "kts" => "kotlin",
        "java" => "java",
        "rb" => "ruby",
        "php" => "php",
        "html" | "htm" => "html",
        "css" | "less" => "css",
        "scss" | "sass" => "sass",
        "json" | "jsonc" | "jsonl" => "json",
        "yaml" | "yml" => "yaml",
        "xml" | "xsl" | "plist" => "xml",
        "md" | "mdx" | "markdown" => "markdown",
        "sh" | "bash" | "zsh" | "fish" => "console",
        "sql" => "database",
        "svelte" => "svelte",
        "vue" => "vue",
        "graphql" | "gql" => "graphql",
        "diff" | "patch" => "diff",
        "toml" | "ini" | "cfg" | "conf" | "env" => "settings",
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "avif" | "ico" | "tiff" => "image",
        "svg" => "svg",
        "pdf" => "pdf",
        "mp3" | "wav" | "flac" | "ogg" | "m4a" => "audio",
        "mp4" | "mov" | "avi" | "webm" | "mkv" => "video",
        "zip" | "gz" | "tgz" | "bz2" | "xz" | "7z" | "rar" | "tar" | "jar" => "zip",
        "wasm" | "wat" => "webassembly",
        "lua" => "lua",
        "dart" => "dart",
        "astro" => "astro",
        "ex" | "exs" => "elixir",
        "erl" | "hrl" => "erlang",
        "clj" | "cljs" | "cljc" | "edn" => "clojure",
        "hs" | "lhs" => "haskell",
        "jl" => "julia",
        "ml" | "mli" => "ocaml",
        "pl" | "pm" => "perl",
        "scala" | "sbt" | "sc" => "scala",
        "tex" | "sty" | "cls" => "tex",
        "zig" => "zig",
        "nix" => "nix",
        "proto" => "proto",
        "exe" | "dll" | "so" | "dylib" => "exe",
        "lock" => "lock",
        _ => return None,
    })
}

/// Highlight language for an extension (the one thing the icon table used to
/// carry that Android has no use for).
fn extension_lang(ext: &str) -> Option<&'static str> {
    Some(match ext {
        "rs" => "rust",
        "js" => "javascript",
        "mjs" => "javascript",
        "cjs" => "javascript",
        "ts" => "typescript",
        "mts" => "typescript",
        "cts" => "typescript",
        "jsx" => "javascript",
        "tsx" => "typescript",
        "py" => "python",
        "pyi" => "python",
        "pyw" => "python",
        "go" => "go",
        "c" => "c",
        "h" => "c",
        "m" => "c",
        "cc" => "cpp",
        "cpp" => "cpp",
        "cxx" => "cpp",
        "hh" => "cpp",
        "hpp" => "cpp",
        "hxx" => "cpp",
        "mm" => "cpp",
        "cs" => "csharp",
        "swift" => "swift",
        "kt" => "kotlin",
        "kts" => "kotlin",
        "java" => "java",
        "class" => "java",
        "rb" => "ruby",
        "php" => "php",
        "html" => "html",
        "htm" => "html",
        "css" => "css",
        "less" => "css",
        "scss" => "scss",
        "sass" => "scss",
        "json" => "json",
        "jsonc" => "json",
        "jsonl" => "json",
        "yaml" => "yaml",
        "yml" => "yaml",
        "toml" => "toml",
        "ini" => "toml",
        "cfg" => "toml",
        "conf" => "toml",
        "config" => "toml",
        "xml" => "xml",
        "xsl" => "xml",
        "plist" => "xml",
        "md" => "markdown",
        "mdx" => "markdown",
        "markdown" => "markdown",
        "sh" => "bash",
        "bash" => "bash",
        "zsh" => "bash",
        "fish" => "bash",
        "sql" => "sql",
        "svelte" => "html",
        "vue" => "html",
        "graphql" => "graphql",
        "gql" => "graphql",
        "diff" => "diff",
        "patch" => "diff",
        _ => return None,
    })
}

/// Language tag for a file path, for syntax highlighting.
pub fn lang_tag_for_path(path: &str) -> Option<&'static str> {
    let basename = path.rsplit(['/', '\\']).next().unwrap_or(path);
    match basename.to_ascii_lowercase().as_str() {
        "dockerfile" => return Some("dockerfile"),
        "makefile" => return Some("makefile"),
        _ => {}
    }
    let ext = Path::new(basename)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    extension_lang(&ext)
}

/// Resolve a full path to its file-type icon asset path, using the basename.
pub fn file_icon_for_path(path: &str) -> &'static str {
    let name = Path::new(path)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(path);
    file_icon_for_name(name)
}

/// Render the file-type icon for a server-supplied icon key (see
/// FsTreeEntry.icon_key). Unknown keys fall back to the generic file icon.
pub fn file_type_icon_for_key(key: &str, size: f32) -> Img {
    file_icon(asset_for_key(key), size)
}

/// Render the multicolor file-type icon for a filename or path.
pub fn file_type_icon(path_or_name: &str, size: f32) -> Img {
    file_icon(file_icon_for_path(path_or_name), size)
}

/// Resolve a fenced-code language tag (e.g. "ts", "python") to its file-type icon.
/// Returns `None` for unknown/empty tags so the caller can fall back to a
/// text-only header. Fence tags are known only at render time, so this
/// table stays client-side.
pub fn file_icon_for_language(tag: &str) -> Option<&'static str> {
    language_icon_key(tag).map(asset_for_key)
}

pub fn language_icon_key(tag: &str) -> Option<&'static str> {
    let tag = tag.trim().to_ascii_lowercase();
    if tag.is_empty() {
        return None;
    }
    Some(match tag.as_str() {
        "astro" => "astro",
        "bash" => "console",
        "c" => "c",
        "c#" => "csharp",
        "c++" => "cpp",
        "cc" => "cpp",
        "cfg" => "settings",
        "cjs" => "javascript",
        "class" => "java",
        "clj" => "clojure",
        "cljc" => "clojure",
        "cljs" => "clojure",
        "clojure" => "clojure",
        "cls" => "tex",
        "cmake" => "cmake",
        "cmakelists" => "cmake",
        "conf" => "settings",
        "config" => "settings",
        "console" => "console",
        "cpp" => "cpp",
        "cr" => "crystal",
        "crystal" => "crystal",
        "cs" => "csharp",
        "csharp" => "csharp",
        "css" => "css",
        "cts" => "typescript",
        "cxx" => "cpp",
        "dart" => "dart",
        "diff" => "diff",
        "docker" => "docker",
        "dockerfile" => "docker",
        "edn" => "clojure",
        "elixir" => "elixir",
        "elm" => "elm",
        "erl" => "erlang",
        "erlang" => "erlang",
        "ex" => "elixir",
        "exs" => "elixir",
        "fish" => "console",
        "gemfile" => "ruby",
        "go" => "go",
        "golang" => "go",
        "gql" => "graphql",
        "graphql" => "graphql",
        "h" => "c",
        "haskell" => "haskell",
        "helm" => "helm",
        "hh" => "cpp",
        "hpp" => "cpp",
        "hrl" => "erlang",
        "hs" => "haskell",
        "htm" => "html",
        "html" => "html",
        "hxx" => "cpp",
        "ini" => "settings",
        "java" => "java",
        "javascript" => "javascript",
        "jl" => "julia",
        "js" => "javascript",
        "json" => "json",
        "json5" => "json",
        "jsonc" => "json",
        "jsx" => "react",
        "julia" => "julia",
        "kotlin" => "kotlin",
        "kt" => "kotlin",
        "kts" => "kotlin",
        "less" => "css",
        "lhs" => "haskell",
        "lua" => "lua",
        "m" => "c",
        "make" => "makefile",
        "makefile" => "makefile",
        "markdown" => "markdown",
        "md" => "markdown",
        "mdx" => "markdown",
        "mjs" => "javascript",
        "ml" => "ocaml",
        "mli" => "ocaml",
        "mm" => "cpp",
        "mts" => "typescript",
        "mysql" => "database",
        "nix" => "nix",
        "node" => "javascript",
        "ocaml" => "ocaml",
        "patch" => "diff",
        "perl" => "perl",
        "php" => "php",
        "pl" => "perl",
        "plist" => "xml",
        "pm" => "perl",
        "postgres" => "database",
        "postgresql" => "database",
        "powershell" => "powershell",
        "prisma" => "prisma",
        "proto" => "proto",
        "ps1" => "powershell",
        "psm1" => "powershell",
        "py" => "python",
        "pyi" => "python",
        "python" => "python",
        "python3" => "python",
        "pyw" => "python",
        "rake" => "ruby",
        "rb" => "ruby",
        "rs" => "rust",
        "ruby" => "ruby",
        "rust" => "rust",
        "sass" => "sass",
        "sbt" => "scala",
        "sc" => "scala",
        "scala" => "scala",
        "scss" => "sass",
        "sh" => "console",
        "shell" => "console",
        "shellscript" => "console",
        "sol" => "solidity",
        "solidity" => "solidity",
        "sql" => "database",
        "sqlite" => "database",
        "sty" => "tex",
        "svelte" => "svelte",
        "svg" => "svg",
        "swift" => "swift",
        "terraform" => "terraform",
        "tex" => "tex",
        "tf" => "terraform",
        "tfvars" => "terraform",
        "toml" => "settings",
        "ts" => "typescript",
        "tsx" => "react",
        "typescript" => "typescript",
        "vue" => "vue",
        "wasm" => "webassembly",
        "wat" => "webassembly",
        "webassembly" => "webassembly",
        "xml" => "xml",
        "xsl" => "xml",
        "yaml" => "yaml",
        "yml" => "yaml",
        "zig" => "zig",
        "zsh" => "console",
        _ => return None,
    })
}

/// Basename of a path, handling both separator styles.
pub fn base_name(path: &str) -> String {
    console_shared::path::base_name(path)
}
