//! Filename and path → file-type icon resolution.
//!
//! *Which* icon a name gets is decided in `console_shared::icons`, the same
//! table the Android app uses, so a file looks the same on both. This module
//! only turns that key into a typed icon and renders it.

use zgx::compose::View;

use crate::icons::{FileTypeIcon, IconName, app_icon};

/// The icon key for a file name or path, following
/// `console_shared::icons::file_icon_key`'s rules: file-name rules first
/// (lockfiles, configs, dotfiles), then the extension, then `file`. The
/// shared crate is not a dependency of `console-zgx`, so the tables live
/// here until it is; keep both copies in step.
fn file_icon_key(path_or_name: &str) -> &'static str {
    let name = path_or_name
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(path_or_name)
        .to_ascii_lowercase();
    if let Some(key) = named_icon(&name) {
        return key;
    }
    let extension = match name.rfind('.') {
        Some(dot) if dot > 0 => &name[dot + 1..],
        _ => "",
    };
    extension_icon(extension).unwrap_or("file")
}

fn named_icon(name: &str) -> Option<&'static str> {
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
    } else if name == "pyproject.toml" || name == "pipfile" || name.starts_with("requirements") {
        Some("python")
    } else if matches!(name, "bun.lock" | "bun.lockb" | "bunfig.toml") {
        Some("bun")
    } else if name.starts_with("pnpm-") || name == ".pnpmfile.cjs" {
        Some("pnpm")
    } else if name == "yarn.lock" || name.starts_with(".yarnrc") {
        Some("yarn")
    } else if name == "package.json" {
        Some("nodejs")
    } else if name == "package-lock.json" {
        Some("npm")
    } else if name.starts_with("tsconfig.") {
        Some("typescript")
    } else if name.starts_with("jsconfig.") {
        Some("javascript")
    } else if matches!(
        name,
        ".gitignore" | ".gitattributes" | ".gitmodules" | ".gitconfig"
    ) {
        Some("git")
    } else if name == ".editorconfig" {
        Some("editorconfig")
    } else if name.starts_with(".env") {
        Some("settings")
    } else if name.starts_with(".prettier") || name.starts_with("prettier.config.") {
        Some("prettier")
    } else if name.starts_with(".eslint") || name.starts_with("eslint.config.") {
        Some("eslint")
    } else if name == "biome.json" {
        Some("biome")
    } else if name == "pom.xml" {
        Some("java")
    } else {
        None
    }
}

fn extension_icon(ext: &str) -> Option<&'static str> {
    Some(match ext {
        "rs" => "rust",
        "js" | "mjs" | "cjs" => "javascript",
        "ts" | "mts" | "cts" => "typescript",
        "jsx" | "tsx" => "react",
        "py" | "pyi" | "pyw" => "python",
        "go" => "go",
        "c" | "h" | "m" => "c",
        "cc" | "cpp" | "cxx" | "hh" | "hpp" | "hxx" | "mm" => "cpp",
        "cs" => "csharp",
        "swift" => "swift",
        "kt" | "kts" => "kotlin",
        "java" | "class" => "java",
        "rb" => "ruby",
        "php" => "php",
        "html" | "htm" => "html",
        "css" | "less" => "css",
        "scss" | "sass" => "sass",
        "json" | "jsonc" | "jsonl" => "json",
        "yaml" | "yml" => "yaml",
        "toml" | "ini" | "cfg" | "conf" | "config" | "env" => "settings",
        "xml" | "xsl" | "plist" => "xml",
        "md" | "mdx" | "markdown" => "markdown",
        "sh" | "bash" | "zsh" | "fish" => "console",
        "ps1" | "psm1" => "powershell",
        "sql" | "db" | "sqlite" | "sqlite3" => "database",
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "avif" | "ico" | "tiff" => "image",
        "svg" => "svg",
        "pdf" => "pdf",
        "mp3" | "wav" | "flac" | "ogg" | "m4a" => "audio",
        "mp4" | "mov" | "avi" | "webm" | "mkv" => "video",
        "zip" | "gz" | "tgz" | "bz2" | "xz" | "7z" | "rar" | "tar" | "jar" => "zip",
        "wasm" | "wat" => "webassembly",
        "svelte" => "svelte",
        "vue" => "vue",
        "tf" | "tfvars" => "terraform",
        "graphql" | "gql" => "graphql",
        "lua" => "lua",
        "dart" => "dart",
        "astro" => "astro",
        "coffee" | "cson" => "coffee",
        "cr" => "crystal",
        "ex" | "exs" => "elixir",
        "elm" => "elm",
        "erl" | "hrl" => "erlang",
        "clj" | "cljs" | "cljc" | "edn" => "clojure",
        "hs" | "lhs" => "haskell",
        "hx" | "hxml" => "haxe",
        "jinja" | "jinja2" | "j2" => "jinja",
        "jl" => "julia",
        "ml" | "mli" => "ocaml",
        "pl" | "pm" => "perl",
        "prisma" => "prisma",
        "pug" | "jade" => "pug",
        "scala" | "sbt" | "sc" => "scala",
        "sol" => "solidity",
        "tex" | "sty" | "cls" => "tex",
        "xaml" => "xaml",
        "zig" => "zig",
        "nix" => "nix",
        "proto" => "proto",
        "diff" | "patch" => "diff",
        "exe" | "dll" | "so" | "dylib" => "exe",
        "lock" => "lock",
        _ => return None,
    })
}

/// Highlight language for an extension.
fn extension_lang(ext: &str) -> Option<&'static str> {
    Some(match ext {
        "rs" => "rust",
        "js" | "mjs" | "cjs" | "jsx" => "javascript",
        "ts" | "mts" | "cts" | "tsx" => "typescript",
        "py" | "pyi" | "pyw" => "python",
        "go" => "go",
        "c" | "h" | "m" => "c",
        "cc" | "cpp" | "cxx" | "hh" | "hpp" | "hxx" | "mm" => "cpp",
        "cs" => "csharp",
        "swift" => "swift",
        "kt" | "kts" => "kotlin",
        "java" | "class" => "java",
        "rb" => "ruby",
        "php" => "php",
        "html" | "htm" => "html",
        "css" | "less" => "css",
        "scss" | "sass" => "scss",
        "json" | "jsonc" | "jsonl" => "json",
        "yaml" | "yml" => "yaml",
        "toml" | "ini" | "cfg" | "conf" | "config" => "toml",
        "xml" | "xsl" | "plist" => "xml",
        "md" | "mdx" | "markdown" => "markdown",
        "sh" | "bash" | "zsh" | "fish" => "bash",
        "sql" => "sql",
        "svelte" | "vue" => "html",
        "graphql" | "gql" => "graphql",
        "diff" | "patch" => "diff",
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
    let ext = match basename.rfind('.') {
        Some(dot) if dot > 0 => basename[dot + 1..].to_ascii_lowercase(),
        _ => String::new(),
    };
    extension_lang(&ext)
}

/// Resolve a full path to its icon key, using the basename.
pub fn file_icon_for_path(path: &str) -> &'static str {
    file_icon_key(path)
}

/// Resolve a filename to its file-type icon key.
pub fn file_icon_for_name(name: &str) -> &'static str {
    file_icon_key(name)
}

/// The typed icon for a file name or path, for callers that style the icon
/// themselves.
pub fn file_type_icon_name(path_or_name: &str) -> IconName {
    IconName::FileType(
        FileTypeIcon::from_key(file_icon_key(path_or_name)).unwrap_or(FileTypeIcon::File),
    )
}

/// Render the file-type icon for a filename or path.
///
/// Gap: the GPUI original drew these multicolor brand marks untinted so their
/// authored colours survive; zgx `icons.rs` keeps untinted `SvgData` private,
/// so this goes through the tinted path and follows the parent's text colour.
pub fn file_type_icon(path_or_name: &str, size: f32) -> View {
    app_icon(file_type_icon_name(path_or_name), size)
}

/// Resolve a fenced-code language tag (e.g. "ts", "python") to its typed
/// file-type icon. Returns `None` for unknown/empty tags so the caller can
/// fall back to a text-only header.
pub fn file_icon_for_language(tag: &str) -> Option<IconName> {
    let tag = tag.trim().to_ascii_lowercase();
    if tag.is_empty() {
        return None;
    }
    let key = match tag.as_str() {
        "bash" | "sh" | "zsh" | "fish" | "shell" | "shellscript" | "console" => "console",
        "python" | "python3" => "python",
        "typescript" => "typescript",
        "javascript" | "node" => "javascript",
        "golang" => "go",
        "c++" | "cc" => "cpp",
        "c#" => "csharp",
        "rust" => "rust",
        "dockerfile" | "docker" => "docker",
        "makefile" | "make" => "makefile",
        "kotlin" => "kotlin",
        "swift" => "swift",
        "java" => "java",
        "ruby" => "ruby",
        "php" => "php",
        "html" => "html",
        "css" => "css",
        "json" => "json",
        "yaml" => "yaml",
        "toml" => "settings",
        "xml" => "xml",
        "markdown" => "markdown",
        "sql" => "database",
        "graphql" => "graphql",
        "diff" => "diff",
        "tsx" => "react",
        "jsx" => "react",
        other => other,
    };
    FileTypeIcon::from_key(key).map(IconName::FileType)
}

/// Basename of a path, handling both separator styles.
pub fn base_name(path: &str) -> String {
    path.rsplit(['/', '\\']).next().unwrap_or(path).to_owned()
}
