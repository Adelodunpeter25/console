//! JNI surface over `console-shared`.
//!
//! The logic is **not** written here. It lives in `console-shared`, the crate
//! the desktop imports directly, so there is one implementation and two
//! callers. This module is only marshalling.
//!
//! Two return shapes, chosen per function:
//!
//! * **Plain `String` / `null`** for a single text result. Nothing to misparse,
//!   so no framing.
//! * **A framed byte array** for anything structured (diffs, pairing). The
//!   frame is `[u32BE magic "CSHR"][u16BE version][body]`, and the body uses
//!   `u32BE`-length-prefixed UTF-8 strings and big-endian integers. A reader
//!   that sees an unknown magic or version must treat the call as failed.
//!
//! Staleness is caught once, up front: Kotlin compares [`abiVersion`] with the
//! value it was built against before it trusts any other symbol, so an APK
//! carrying an older `.so` degrades instead of calling a function that does
//! not exist.
//!
//! Every entry point goes through [`crate::guard`], so a Rust panic becomes a
//! `null` the caller handles rather than an `abort()` that kills the app.

use console_shared::change_summary::{self, ChangeSummary};
use console_shared::composer::bubble;
use console_shared::composer::mentions::{self, ComposerMention};
use console_shared::composer::trigger::{self, ComposerTriggerKind};
use console_shared::diff::{self, DiffLineKind, DiffResult};
use console_shared::git_badges::{self, ChangedFile, GitBadge, GitBadgeRole};
use console_shared::throughput;
use console_shared::usage::UsageTone;
use console_shared::{
    cursors, format, host, icons, markdown, page_title, pairing, path, realtime, session_groups,
    time, tool, update, usage,
};
use jni::objects::{JBooleanArray, JClass, JIntArray, JLongArray, JObjectArray, JString};
use jni::sys::{jboolean, jbyteArray, jdouble, jint, jlong, jstring};
use jni::JNIEnv;

/// `"CSHR"`.
const MAGIC: u32 = 0x4353_4852;
const VERSION: u16 = 1;

/// Bumped whenever a symbol is added, removed, or changes shape. Kotlin's
/// `SharedNative.EXPECTED_ABI` must match.
const ABI_VERSION: jint = 9;

// ── Encoding ──────────────────────────────────────────────────────────────

struct Frame(Vec<u8>);

impl Frame {
    fn new() -> Self {
        let mut buf = Vec::with_capacity(64);
        buf.extend_from_slice(&MAGIC.to_be_bytes());
        buf.extend_from_slice(&VERSION.to_be_bytes());
        Frame(buf)
    }
    fn u8(&mut self, v: u8) -> &mut Self {
        self.0.push(v);
        self
    }
    fn u32(&mut self, v: u32) -> &mut Self {
        self.0.extend_from_slice(&v.to_be_bytes());
        self
    }
    fn i32(&mut self, v: i32) -> &mut Self {
        self.0.extend_from_slice(&v.to_be_bytes());
        self
    }
    fn str(&mut self, v: &str) -> &mut Self {
        self.u32(v.len() as u32);
        self.0.extend_from_slice(v.as_bytes());
        self
    }
    fn diff(&mut self, result: &DiffResult) -> &mut Self {
        self.u32(result.added as u32)
            .u32(result.removed as u32)
            .u32(result.lines.len() as u32);
        for line in &result.lines {
            self.u8(match line.kind {
                DiffLineKind::Context => 0,
                DiffLineKind::Added => 1,
                DiffLineKind::Removed => 2,
            });
            self.i32(line.old_no.map_or(-1, |n| n as i32));
            self.i32(line.new_no.map_or(-1, |n| n as i32));
            self.str(&line.text);
        }
        self
    }
    /// A badge as the pair Kotlin draws: the letter, then the role that says
    /// how loudly it reports itself.
    fn badge(&mut self, badge: GitBadge) -> &mut Self {
        self.str(badge.label());
        self.u8(match badge.role() {
            GitBadgeRole::Success => 0,
            GitBadgeRole::Warning => 1,
            GitBadgeRole::Danger => 2,
            GitBadgeRole::Muted => 3,
        });
        self
    }
}

// ── JNI helpers ───────────────────────────────────────────────────────────

fn read(env: &mut JNIEnv, value: &JString) -> Option<String> {
    crate::arg(env, value)
}

fn text(env: &mut JNIEnv, value: Option<String>) -> jstring {
    match value {
        Some(value) => env
            .new_string(value)
            .map(|s| s.into_raw())
            .unwrap_or(std::ptr::null_mut()),
        None => std::ptr::null_mut(),
    }
}

fn frame(env: &mut JNIEnv, frame: Frame) -> jbyteArray {
    crate::byte_array(env, &frame.0)
}

// ── Entry points ──────────────────────────────────────────────────────────

/// `SharedNative.abiVersion()`.
#[no_mangle]
pub extern "system" fn Java_com_console_mobile_SharedNative_abiVersion(
    _env: JNIEnv,
    _class: JClass,
) -> jint {
    crate::guard(ABI_VERSION, || ABI_VERSION)
}

/// `SharedNative.extractHtmlTitle(html)` — the page title, or `null`.
#[no_mangle]
pub extern "system" fn Java_com_console_mobile_SharedNative_extractHtmlTitle(
    mut env: JNIEnv,
    _class: JClass,
    html: JString,
) -> jstring {
    crate::init_logging();
    crate::guard(std::ptr::null_mut(), || {
        let title = read(&mut env, &html).and_then(|html| page_title::extract_html_title(&html));
        text(&mut env, title)
    })
}

/// `SharedNative.closeHanging(text)` — the repaired tail, or `null` when
/// nothing hangs.
#[no_mangle]
pub extern "system" fn Java_com_console_mobile_SharedNative_closeHanging(
    mut env: JNIEnv,
    _class: JClass,
    value: JString,
) -> jstring {
    crate::init_logging();
    crate::guard(std::ptr::null_mut(), || {
        let repaired = read(&mut env, &value).and_then(|v| markdown::mend::close_hanging(&v));
        text(&mut env, repaired)
    })
}

/// `SharedNative.fileIconKey(pathOrName)`.
#[no_mangle]
pub extern "system" fn Java_com_console_mobile_SharedNative_fileIconKey(
    mut env: JNIEnv,
    _class: JClass,
    path: JString,
) -> jstring {
    crate::init_logging();
    crate::guard(std::ptr::null_mut(), || {
        let key = read(&mut env, &path).map(|p| icons::file_icon_key(&p).to_owned());
        text(&mut env, key)
    })
}

/// `SharedNative.languageIconKey(tag)` — or `null` for an unknown tag.
#[no_mangle]
pub extern "system" fn Java_com_console_mobile_SharedNative_languageIconKey(
    mut env: JNIEnv,
    _class: JClass,
    tag: JString,
) -> jstring {
    crate::init_logging();
    crate::guard(std::ptr::null_mut(), || {
        let key = read(&mut env, &tag)
            .and_then(|t| icons::language_icon_key(&t))
            .map(str::to_owned);
        text(&mut env, key)
    })
}

/// `SharedNative.formatContextWindow(tokens)`.
#[no_mangle]
pub extern "system" fn Java_com_console_mobile_SharedNative_formatContextWindow(
    mut env: JNIEnv,
    _class: JClass,
    tokens: jint,
) -> jstring {
    crate::init_logging();
    crate::guard(std::ptr::null_mut(), || {
        text(&mut env, Some(format::format_context_window(tokens.max(0) as u32)))
    })
}

/// `SharedNative.formatModelName(id)`.
#[no_mangle]
pub extern "system" fn Java_com_console_mobile_SharedNative_formatModelName(
    mut env: JNIEnv,
    _class: JClass,
    id: JString,
) -> jstring {
    crate::init_logging();
    crate::guard(std::ptr::null_mut(), || {
        let name = read(&mut env, &id).map(|id| format::format_model_name(&id));
        text(&mut env, name)
    })
}

/// `SharedNative.formatTokensPerSecond(rate)` — `null` when unmeasurable.
/// `NaN` stands for "no value".
#[no_mangle]
pub extern "system" fn Java_com_console_mobile_SharedNative_formatTokensPerSecond(
    mut env: JNIEnv,
    _class: JClass,
    rate: jdouble,
) -> jstring {
    crate::init_logging();
    crate::guard(std::ptr::null_mut(), || {
        let rate = if rate.is_nan() { None } else { Some(rate) };
        text(&mut env, throughput::format_tokens_per_second(rate))
    })
}

/// `SharedNative.formatSelectorLabel(selector)`.
#[no_mangle]
pub extern "system" fn Java_com_console_mobile_SharedNative_formatSelectorLabel(
    mut env: JNIEnv,
    _class: JClass,
    selector: JString,
) -> jstring {
    crate::init_logging();
    crate::guard(std::ptr::null_mut(), || {
        let label = read(&mut env, &selector).map(|s| format::format_selector_label(&s));
        text(&mut env, label)
    })
}

/// `SharedNative.parsePairingUrl(raw)` — framed:
/// `[u8 ok]` then `[str base][str serverId][str code]` or `[str error]`.
#[no_mangle]
pub extern "system" fn Java_com_console_mobile_SharedNative_parsePairingUrl(
    mut env: JNIEnv,
    _class: JClass,
    raw: JString,
) -> jbyteArray {
    crate::init_logging();
    crate::guard(std::ptr::null_mut(), || {
        let Some(raw) = read(&mut env, &raw) else {
            return std::ptr::null_mut();
        };
        let mut out = Frame::new();
        match pairing::parse_pairing_url(&raw) {
            Ok(parsed) => {
                out.u8(1)
                    .str(&parsed.base_url)
                    .str(&parsed.server_id)
                    .str(&parsed.code);
            }
            Err(error) => {
                out.u8(0).str(&error);
            }
        }
        frame(&mut env, out)
    })
}

/// `SharedNative.splitPairingLine(text)` — framed `[str address][str code]`.
#[no_mangle]
pub extern "system" fn Java_com_console_mobile_SharedNative_splitPairingLine(
    mut env: JNIEnv,
    _class: JClass,
    raw: JString,
) -> jbyteArray {
    crate::init_logging();
    crate::guard(std::ptr::null_mut(), || {
        let Some(raw) = read(&mut env, &raw) else {
            return std::ptr::null_mut();
        };
        let (address, code) = pairing::split_pairing_line(&raw);
        let mut out = Frame::new();
        out.str(&address).str(&code);
        frame(&mut env, out)
    })
}

/// `SharedNative.hostPort(address)`.
#[no_mangle]
pub extern "system" fn Java_com_console_mobile_SharedNative_hostPort(
    mut env: JNIEnv,
    _class: JClass,
    address: JString,
) -> jstring {
    crate::init_logging();
    crate::guard(std::ptr::null_mut(), || {
        let host = read(&mut env, &address).map(|a| pairing::host_port(&a));
        text(&mut env, host)
    })
}

/// `SharedNative.diffLines(old, new, context)` — framed diff.
#[no_mangle]
pub extern "system" fn Java_com_console_mobile_SharedNative_diffLines(
    mut env: JNIEnv,
    _class: JClass,
    old: JString,
    new: JString,
    context: jint,
) -> jbyteArray {
    crate::init_logging();
    crate::guard(std::ptr::null_mut(), || {
        let (Some(old), Some(new)) = (read(&mut env, &old), read(&mut env, &new)) else {
            return std::ptr::null_mut();
        };
        let result = diff::diff_lines(&old, &new, context.max(0) as usize);
        let mut out = Frame::new();
        out.diff(&result);
        frame(&mut env, out)
    })
}

/// `SharedNative.parseUnifiedDiff(raw)` — framed diff.
#[no_mangle]
pub extern "system" fn Java_com_console_mobile_SharedNative_parseUnifiedDiff(
    mut env: JNIEnv,
    _class: JClass,
    raw: JString,
) -> jbyteArray {
    crate::init_logging();
    crate::guard(std::ptr::null_mut(), || {
        let Some(raw) = read(&mut env, &raw) else {
            return std::ptr::null_mut();
        };
        let mut out = Frame::new();
        out.diff(&diff::parse_unified_diff(&raw));
        frame(&mut env, out)
    })
}

/// `SharedNative.parseReadFileOutput(raw)` — framed `[str lineNumbers][str body]`.
#[no_mangle]
pub extern "system" fn Java_com_console_mobile_SharedNative_nativeParseReadFileOutput(
    mut env: JNIEnv, _class: JClass, raw: JString,
) -> jbyteArray {
    crate::init_logging();
    crate::guard(std::ptr::null_mut(), || {
        let Some(raw) = read(&mut env, &raw) else { return std::ptr::null_mut(); };
        let (numbers, body) = tool::parse_read_file_output(&raw);
        let mut out = Frame::new();
        out.str(&numbers).str(&body);
        frame(&mut env, out)
    })
}

// Note: `SharedNative.mentionRanges(text)` is deliberately absent: the two clients
// model mentions differently (desktop reconciles chip ranges, Android scans
// raw text), so there is nothing to share yet. See the plan, §3.0.

// ── iroh tunnels ──────────────────────────────────────────────────────────

fn runtime() -> &'static tokio::runtime::Runtime {
    static RT: std::sync::OnceLock<tokio::runtime::Runtime> = std::sync::OnceLock::new();
    RT.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("iroh runtime")
    })
}

fn tunnels() -> &'static std::sync::Mutex<std::collections::HashMap<String, console_iroh::Tunnel>> {
    static T: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<String, console_iroh::Tunnel>>> =
        std::sync::OnceLock::new();
    T.get_or_init(Default::default)
}

/// `SharedNative.nativeIrohTunnel(nodeId)` — the loopback `http://127.0.0.1:<port>`
/// that reaches the server with that node ID over iroh, or `null` when the ID
/// is invalid. One tunnel per node ID; repeat calls return the same port. It
/// does not touch the network: iroh is dialled on the first request.
#[no_mangle]
pub extern "system" fn Java_com_console_mobile_SharedNative_nativeIrohTunnel(
    mut env: JNIEnv,
    _class: JClass,
    node_id: JString,
) -> jstring {
    crate::init_logging();
    crate::guard(std::ptr::null_mut(), || {
        let url = read(&mut env, &node_id).and_then(|id| {
            let mut map = tunnels().lock().ok()?;
            if let Some(existing) = map.get(&id) {
                let _guard = runtime().enter();
                existing.warm_up();
                return Some(existing.base_url());
            }
            let _guard = runtime().enter();
            let tunnel = runtime().block_on(console_iroh::Tunnel::new(&id)).ok()?;
            tunnel.warm_up();
            let url = tunnel.base_url();
            map.insert(id, tunnel);
            Some(url)
        });
        text(&mut env, url)
    })
}

/// `SharedNative.nativeGitBadgeTable()` — framed: `[u32 count]` then per entry
/// `[str code][str label][u8 role]`.
///
/// Every status code the shared rules know, so a client can label and color a
/// code without asking about it one at a time.
#[no_mangle]
pub extern "system" fn Java_com_console_mobile_SharedNative_nativeGitBadgeTable(
    mut env: JNIEnv,
    _class: JClass,
) -> jbyteArray {
    crate::init_logging();
    crate::guard(std::ptr::null_mut(), || {
        let table = git_badges::git_badge_table();
        let mut payload = Frame::new();
        payload.u32(table.len() as u32);
        for (code, badge) in table {
            payload.str(code);
            payload.badge(badge);
        }
        frame(&mut env, payload)
    })
}

/// `SharedNative.nativeGitBadges(paths, statuses)` — framed: `[u32 count]` then
/// per entry `[str path][str label][u8 role]`.
///
/// The badge for every path a changed file sits under, not just the file
/// itself: a folder carries the strongest badge beneath it.
#[no_mangle]
pub extern "system" fn Java_com_console_mobile_SharedNative_nativeGitBadges(
    mut env: JNIEnv,
    _class: JClass,
    paths: JObjectArray,
    statuses: JObjectArray,
) -> jbyteArray {
    crate::init_logging();
    crate::guard(std::ptr::null_mut(), || {
        let Some(changes) = read_changes(&mut env, &paths, &statuses) else {
            return std::ptr::null_mut();
        };
        let files: Vec<ChangedFile<'_>> = changes
            .iter()
            .map(|(path, status)| ChangedFile { path, status })
            .collect();
        let badges = git_badges::aggregate_git_badges(&files);
        let mut payload = Frame::new();
        payload.u32(badges.len() as u32);
        for (path, badge) in badges {
            payload.str(&path);
            payload.badge(badge);
        }
        frame(&mut env, payload)
    })
}

/// Reads two parallel string arrays into `(path, status)` pairs. `None` when
/// the arrays disagree in length or hold a value that is not a string — a
/// mismatch would silently drop a file, so it fails instead.
fn read_changes(
    env: &mut JNIEnv,
    paths: &JObjectArray,
    statuses: &JObjectArray,
) -> Option<Vec<(String, String)>> {
    let path_count = env.get_array_length(paths).ok()?;
    let status_count = env.get_array_length(statuses).ok()?;
    if path_count != status_count {
        return None;
    }
    let mut changes: Vec<(String, String)> = Vec::with_capacity(path_count as usize);
    for index in 0..path_count {
        let path = string_at(env, paths, index)?;
        let status = string_at(env, statuses, index)?;
        changes.push((path, status));
    }
    Some(changes)
}

/// The string at `index` of a string array.
fn string_at(env: &mut JNIEnv, array: &JObjectArray, index: jint) -> Option<String> {
    let element = env.get_object_array_element(array, index).ok()?;
    let value = JString::from(element);
    env.get_string(&value).ok().map(|value| value.into())
}

fn strings(env: &mut JNIEnv, array: &JObjectArray) -> Option<Vec<String>> {
    let len = env.get_array_length(array).ok()? as usize;
    (0..len as jint)
        .map(|index| string_at(env, array, index))
        .collect()
}

fn ints(env: &mut JNIEnv, array: &JIntArray) -> Option<Vec<i32>> {
    let len = env.get_array_length(array).ok()? as usize;
    let mut values = vec![0i32; len];
    env.get_int_array_region(array, 0, &mut values).ok()?;
    Some(values)
}

fn longs(env: &mut JNIEnv, array: &JLongArray) -> Option<Vec<i64>> {
    let len = env.get_array_length(array).ok()? as usize;
    let mut values = vec![0i64; len];
    env.get_long_array_region(array, 0, &mut values).ok()?;
    Some(values)
}

fn bools(env: &mut JNIEnv, array: &JBooleanArray) -> Option<Vec<bool>> {
    let len = env.get_array_length(array).ok()? as usize;
    let mut values = vec![0u8; len];
    env.get_boolean_array_region(array, 0, &mut values).ok()?;
    Some(values.into_iter().map(|value| value != 0).collect())
}

fn json(raw: Option<String>) -> serde_json::Value {
    raw.and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

/// Kotlin's editor cursor counts UTF-16 code units; shared logic counts bytes.
fn byte_at_utf16(text: &str, cursor: usize) -> usize {
    let mut units = 0;
    for (byte, character) in text.char_indices() {
        if units == cursor {
            return byte;
        }
        units += character.len_utf16();
        if units > cursor {
            return byte + character.len_utf8();
        }
    }
    text.len()
}

fn scalar_at(text: &str, byte_offset: usize) -> u32 {
    text.get(..byte_offset)
        .map_or(0, |before| before.chars().count() as u32)
}

fn mentions_frame(out: &mut Frame, text: &str, mentions: &[ComposerMention]) {
    out.u32(mentions.len() as u32);
    for mention in mentions {
        out.u32(scalar_at(text, mention.range.start))
            .u32(scalar_at(text, mention.range.end))
            .str(&mention.path);
    }
}

fn tone_code(tone: UsageTone) -> jint {
    match tone {
        UsageTone::Normal => 0,
        UsageTone::Warning => 1,
        UsageTone::Danger => 2,
    }
}

fn present(value: jdouble) -> Option<f64> {
    (!value.is_nan()).then_some(value)
}

// ── Backend URLs ──────────────────────────────────────────────────────────

/// `SharedNative.normalizeBackendUrl(raw)`.
#[no_mangle]
pub extern "system" fn Java_com_console_mobile_SharedNative_nativeNormalizeBackendUrl(
    mut env: JNIEnv,
    _class: JClass,
    raw: JString,
) -> jstring {
    crate::init_logging();
    crate::guard(std::ptr::null_mut(), || {
        let normalized = read(&mut env, &raw).and_then(|raw| pairing::normalize_backend_url(&raw));
        text(&mut env, normalized)
    })
}

/// `SharedNative.irohNodeId(url)`.
#[no_mangle]
pub extern "system" fn Java_com_console_mobile_SharedNative_nativeIrohNodeId(
    mut env: JNIEnv,
    _class: JClass,
    url: JString,
) -> jstring {
    crate::init_logging();
    crate::guard(std::ptr::null_mut(), || {
        let node =
            read(&mut env, &url).and_then(|url| pairing::iroh_node_id(&url).map(str::to_owned));
        text(&mut env, node)
    })
}

// ── File links ────────────────────────────────────────────────────────────

/// `SharedNative.isFileLink(link)`.
#[no_mangle]
pub extern "system" fn Java_com_console_mobile_SharedNative_nativeIsFileLink(
    mut env: JNIEnv,
    _class: JClass,
    link: JString,
) -> jboolean {
    crate::init_logging();
    crate::guard(0, || {
        read(&mut env, &link).is_some_and(|link| markdown::file_links::is_file_link(&link))
            as jboolean
    })
}

/// `SharedNative.knownBareName(name)`.
#[no_mangle]
pub extern "system" fn Java_com_console_mobile_SharedNative_nativeIsKnownBareName(
    mut env: JNIEnv,
    _class: JClass,
    name: JString,
) -> jboolean {
    crate::init_logging();
    crate::guard(0, || {
        read(&mut env, &name).is_some_and(|name| markdown::file_links::is_known_bare_name(&name))
            as jboolean
    })
}

/// `SharedNative.strippedLineSuffix(link)`.
#[no_mangle]
pub extern "system" fn Java_com_console_mobile_SharedNative_nativeStripLineSuffix(
    mut env: JNIEnv,
    _class: JClass,
    link: JString,
) -> jstring {
    crate::init_logging();
    crate::guard(std::ptr::null_mut(), || {
        let stripped = read(&mut env, &link)
            .map(|link| markdown::file_links::strip_line_suffix(&link).to_owned());
        text(&mut env, stripped)
    })
}

/// `SharedNative.lineSuffix(link)` — 0 when there is no line.
#[no_mangle]
pub extern "system" fn Java_com_console_mobile_SharedNative_nativeParseLineSuffix(
    mut env: JNIEnv,
    _class: JClass,
    link: JString,
) -> jint {
    crate::init_logging();
    crate::guard(0, || {
        read(&mut env, &link).map_or(0, |link| {
            markdown::file_links::parse_line_suffix(&link).unwrap_or(0) as jint
        })
    })
}

/// `SharedNative.resolveFileLink(link, cwd, project)`.
#[no_mangle]
pub extern "system" fn Java_com_console_mobile_SharedNative_nativeResolveFileLink(
    mut env: JNIEnv,
    _class: JClass,
    link: JString,
    cwd: JString,
    project: JString,
) -> jstring {
    crate::init_logging();
    crate::guard(std::ptr::null_mut(), || {
        let (Some(link), Some(cwd), Some(project)) = (
            read(&mut env, &link),
            read(&mut env, &cwd),
            read(&mut env, &project),
        ) else {
            return std::ptr::null_mut();
        };
        let resolved = markdown::file_links::resolve_file_link_keep_home(
            &link,
            (!cwd.is_empty()).then_some(cwd.as_str()),
            (!project.is_empty()).then_some(project.as_str()),
        );
        text(&mut env, Some(resolved))
    })
}

/// `SharedNative.isBareFileName(link)`.
#[no_mangle]
pub extern "system" fn Java_com_console_mobile_SharedNative_nativeIsBareFileName(
    mut env: JNIEnv,
    _class: JClass,
    link: JString,
) -> jboolean {
    crate::init_logging();
    crate::guard(0, || {
        read(&mut env, &link).is_some_and(|link| markdown::file_links::is_bare_file_name(&link))
            as jboolean
    })
}

/// `SharedNative.closestMatch(cwd, candidates)`.
#[no_mangle]
pub extern "system" fn Java_com_console_mobile_SharedNative_nativeClosestMatch(
    mut env: JNIEnv,
    _class: JClass,
    cwd: JString,
    candidates: JObjectArray,
) -> jstring {
    crate::init_logging();
    crate::guard(std::ptr::null_mut(), || {
        let (Some(cwd), Some(candidates)) = (read(&mut env, &cwd), strings(&mut env, &candidates))
        else {
            return std::ptr::null_mut();
        };
        let closest = markdown::file_links::closest_match(
            (!cwd.is_empty()).then_some(cwd.as_str()),
            &candidates,
        )
        .map(str::to_owned);
        text(&mut env, closest)
    })
}

// ── Composer ──────────────────────────────────────────────────────────────

/// `SharedNative.chatRefs(text)` — framed ranges in Unicode scalars.
#[no_mangle]
pub extern "system" fn Java_com_console_mobile_SharedNative_nativeParseChatRefs(
    mut env: JNIEnv,
    _class: JClass,
    text: JString,
) -> jbyteArray {
    crate::init_logging();
    crate::guard(std::ptr::null_mut(), || {
        let Some(text) = read(&mut env, &text) else {
            return std::ptr::null_mut();
        };
        let refs = mentions::parse_chat_refs(&text);
        let mut out = Frame::new();
        out.u32(refs.len() as u32);
        for reference in refs {
            out.u32(scalar_at(&text, reference.range.start))
                .u32(scalar_at(&text, reference.range.end))
                .str(&reference.slug);
        }
        frame(&mut env, out)
    })
}

/// `SharedNative.bubbleMentions(text, paths, streaming)` — framed text and mentions.
#[no_mangle]
pub extern "system" fn Java_com_console_mobile_SharedNative_nativeBubbleResolve(
    mut env: JNIEnv,
    _class: JClass,
    text: JString,
    paths: JObjectArray,
    streaming: jboolean,
) -> jbyteArray {
    crate::init_logging();
    crate::guard(std::ptr::null_mut(), || {
        let (Some(text), Some(paths)) = (read(&mut env, &text), strings(&mut env, &paths)) else {
            return std::ptr::null_mut();
        };
        let (resolved, found) = bubble::resolve(&text, &paths, streaming != 0);
        let mut out = Frame::new();
        out.str(&resolved);
        mentions_frame(&mut out, &resolved, &found);
        frame(&mut env, out)
    })
}

/// `SharedNative.composerTrigger(text, cursor)` — framed trigger, or null.
///
/// The cursor arrives as a UTF-16 index and the shared trigger reports byte
/// offsets; both are converted at this boundary.
#[no_mangle]
pub extern "system" fn Java_com_console_mobile_SharedNative_nativeDetectComposerTrigger(
    mut env: JNIEnv,
    _class: JClass,
    text: JString,
    cursor: jint,
) -> jbyteArray {
    crate::init_logging();
    crate::guard(std::ptr::null_mut(), || {
        let Some(text) = read(&mut env, &text) else {
            return std::ptr::null_mut();
        };
        let cursor = byte_at_utf16(&text, cursor.max(0) as usize);
        let Some(trigger) = trigger::detect_trigger(&text, cursor) else {
            return std::ptr::null_mut();
        };
        // The shared trigger starts at the one-byte marker and holds the query
        // after it, so the frame's end is marker + query.
        let start = scalar_at(&text, trigger.start);
        let end = scalar_at(
            &text,
            (trigger.start + 1 + trigger.query.len()).min(text.len()),
        );
        let mut out = Frame::new();
        out.u8(match trigger.kind {
            ComposerTriggerKind::Slash => 0,
            ComposerTriggerKind::File => 1,
            ComposerTriggerKind::Chat => 2,
        })
        .u32(start)
        .u32(end)
        .str(&trigger.query);
        frame(&mut env, out)
    })
}

/// `SharedNative.composerTriggerSlug(title)`.
#[no_mangle]
pub extern "system" fn Java_com_console_mobile_SharedNative_nativeSlugifyTitle(
    mut env: JNIEnv,
    _class: JClass,
    title: JString,
) -> jstring {
    crate::init_logging();
    crate::guard(std::ptr::null_mut(), || {
        let slug = read(&mut env, &title).map(|title| trigger::slugify_title(&title));
        text(&mut env, slug)
    })
}

// ── Tools ─────────────────────────────────────────────────────────────────

/// `SharedNative.toolSingleLine(value)`.
#[no_mangle]
pub extern "system" fn Java_com_console_mobile_SharedNative_nativeToolSingleLine(
    mut env: JNIEnv,
    _class: JClass,
    value: JString,
) -> jstring {
    crate::init_logging();
    crate::guard(std::ptr::null_mut(), || {
        let result = read(&mut env, &value).map(|value| tool::single_line(&value));
        text(&mut env, result)
    })
}

/// `SharedNative.toolTruncate(value, maxChars)`.
#[no_mangle]
pub extern "system" fn Java_com_console_mobile_SharedNative_nativeToolTruncate(
    mut env: JNIEnv,
    _class: JClass,
    value: JString,
    max_chars: jint,
) -> jstring {
    crate::init_logging();
    crate::guard(std::ptr::null_mut(), || {
        let result =
            read(&mut env, &value).map(|value| tool::truncate(&value, max_chars.max(0) as usize));
        text(&mut env, result)
    })
}

/// `SharedNative.toolRelativePath(path, cwd)`.
#[no_mangle]
pub extern "system" fn Java_com_console_mobile_SharedNative_nativeToolRelativePath(
    mut env: JNIEnv,
    _class: JClass,
    value: JString,
    cwd: JString,
) -> jstring {
    crate::init_logging();
    crate::guard(std::ptr::null_mut(), || {
        let (Some(value), Some(cwd)) = (read(&mut env, &value), read(&mut env, &cwd)) else {
            return std::ptr::null_mut();
        };
        let cwd = (!cwd.is_empty()).then_some(cwd.as_str());
        text(&mut env, Some(tool::to_relative_path(&value, cwd)))
    })
}

/// `SharedNative.toolArgumentPath(argumentsJson)`.
#[no_mangle]
pub extern "system" fn Java_com_console_mobile_SharedNative_nativeToolArgumentPath(
    mut env: JNIEnv,
    _class: JClass,
    arguments_json: JString,
) -> jstring {
    crate::init_logging();
    crate::guard(std::ptr::null_mut(), || {
        let arguments = json(read(&mut env, &arguments_json));
        let found = tool::argument_path(&arguments).map(str::to_owned);
        text(&mut env, found)
    })
}

/// Unwrap nested content envelopes and join the text payloads.
fn result_text(content: &serde_json::Value) -> String {
    let mut content = content;
    while let Some(inner) = content
        .as_object()
        .and_then(|object| object.get("content"))
    {
        content = inner;
    }
    if let Some(value) = content.as_str() {
        value.to_owned()
    } else if let Some(value) = content
        .as_object()
        .and_then(|object| object.get("text"))
        .and_then(serde_json::Value::as_str)
    {
        value.to_owned()
    } else if let Some(items) = content.as_array() {
        items
            .iter()
            .filter_map(|item| {
                item.as_str().map(str::to_owned).or_else(|| {
                    item.as_object()
                        .and_then(|object| object.get("text"))
                        .and_then(serde_json::Value::as_str)
                        .map(str::to_owned)
                })
            })
            .collect::<Vec<_>>()
            .join("\n")
    } else {
        serde_json::to_string_pretty(content).unwrap_or_else(|_| content.to_string())
    }
}

/// `SharedNative.toolResultText(contentJson)`.
#[no_mangle]
pub extern "system" fn Java_com_console_mobile_SharedNative_nativeToolResultText(
    mut env: JNIEnv,
    _class: JClass,
    content_json: JString,
) -> jstring {
    crate::init_logging();
    crate::guard(std::ptr::null_mut(), || {
        let content = json(read(&mut env, &content_json));
        text(&mut env, Some(result_text(&content)))
    })
}

// ── Counts, usage and time ────────────────────────────────────────────────

/// `SharedNative.compactCount(n)`.
#[no_mangle]
pub extern "system" fn Java_com_console_mobile_SharedNative_nativeFormatCompactCount(
    mut env: JNIEnv,
    _class: JClass,
    count: jint,
) -> jstring {
    crate::init_logging();
    crate::guard(std::ptr::null_mut(), || {
        text(
            &mut env,
            Some(format::format_compact_count(count.max(0) as u32)),
        )
    })
}

/// `SharedNative.changeTotals(paths, additions, deletions)` — framed totals.
#[no_mangle]
pub extern "system" fn Java_com_console_mobile_SharedNative_nativeChangeSummary(
    mut env: JNIEnv,
    _class: JClass,
    paths: JObjectArray,
    additions: JIntArray,
    deletions: JIntArray,
) -> jbyteArray {
    crate::init_logging();
    crate::guard(std::ptr::null_mut(), || {
        let (Some(paths), Some(additions), Some(deletions)) = (
            strings(&mut env, &paths),
            ints(&mut env, &additions),
            ints(&mut env, &deletions),
        ) else {
            return std::ptr::null_mut();
        };
        if paths.len() != additions.len() || paths.len() != deletions.len() {
            return std::ptr::null_mut();
        }
        let rows: Vec<&str> = paths.iter().map(String::as_str).collect();
        let added: Vec<u32> = additions.iter().map(|n| (*n).max(0) as u32).collect();
        let removed: Vec<u32> = deletions.iter().map(|n| (*n).max(0) as u32).collect();
        let summary: ChangeSummary = change_summary::from_rows(&rows, &added, &removed);
        let mut out = Frame::new();
        out.u32(summary.files)
            .u32(summary.additions.try_into().unwrap_or(u32::MAX))
            .u32(summary.deletions.try_into().unwrap_or(u32::MAX));
        frame(&mut env, out)
    })
}

/// `SharedNative.usageAmount(value, unit)`.
#[no_mangle]
pub extern "system" fn Java_com_console_mobile_SharedNative_nativeFormatUsageAmount(
    mut env: JNIEnv,
    _class: JClass,
    value: jdouble,
    unit: JString,
) -> jstring {
    crate::init_logging();
    crate::guard(std::ptr::null_mut(), || {
        let result = read(&mut env, &unit).map(|unit| usage::format_amount(value, &unit));
        text(&mut env, result)
    })
}

/// `SharedNative.usageValue(used, limit, unit, percent)`; NaN means no value.
#[no_mangle]
pub extern "system" fn Java_com_console_mobile_SharedNative_nativeFormatUsageValue(
    mut env: JNIEnv,
    _class: JClass,
    used: jdouble,
    limit: jdouble,
    unit: JString,
    percent: jdouble,
) -> jstring {
    crate::init_logging();
    crate::guard(std::ptr::null_mut(), || {
        let result = read(&mut env, &unit)
            .map(|unit| usage::format_usage_value(present(used), present(limit), &unit, percent));
        text(&mut env, result)
    })
}

/// `SharedNative.usageLimitTone(status, percent)`.
#[no_mangle]
pub extern "system" fn Java_com_console_mobile_SharedNative_nativeUsageLimitTone(
    mut env: JNIEnv,
    _class: JClass,
    status: JString,
    percent: jdouble,
) -> jint {
    crate::init_logging();
    crate::guard(0, || {
        read(&mut env, &status).map_or(0, |status| tone_code(usage::limit_tone(&status, percent)))
    })
}

/// `SharedNative.usageContextTone(percent, thresholdRatio)`.
#[no_mangle]
pub extern "system" fn Java_com_console_mobile_SharedNative_nativeContextTone(
    _env: JNIEnv,
    _class: JClass,
    percent: jdouble,
    threshold_ratio: jdouble,
) -> jint {
    crate::init_logging();
    crate::guard(0, || {
        tone_code(usage::context_tone(percent, threshold_ratio))
    })
}

/// `SharedNative.usageRingTone(percent)`.
#[no_mangle]
pub extern "system" fn Java_com_console_mobile_SharedNative_nativeRingTone(
    _env: JNIEnv,
    _class: JClass,
    percent: jdouble,
) -> jint {
    crate::init_logging();
    crate::guard(0, || tone_code(usage::ring_tone(percent)))
}

/// `SharedNative.timeAgo(timestampMs, nowMs, dateText)`.
#[no_mangle]
pub extern "system" fn Java_com_console_mobile_SharedNative_nativeFormatTimeAgo(
    mut env: JNIEnv,
    _class: JClass,
    timestamp_ms: jlong,
    now_ms: jlong,
    date_text: JString,
) -> jstring {
    crate::init_logging();
    crate::guard(std::ptr::null_mut(), || {
        let result = read(&mut env, &date_text)
            .map(|date_text| time::format_time_ago(timestamp_ms, now_ms, &date_text));
        text(&mut env, result)
    })
}

/// `SharedNative.updateIsNewer(candidate, installed)`.
#[no_mangle]
pub extern "system" fn Java_com_console_mobile_SharedNative_nativeUpdateIsNewer(
    _env: JNIEnv,
    _class: JClass,
    candidate: jlong,
    installed: jlong,
) -> jboolean {
    crate::init_logging();
    crate::guard(0, || {
        update::is_newer_than(candidate, installed) as jboolean
    })
}

/// `SharedNative.cursorAdvance(current, seq)` — `-1` means no value.
#[no_mangle]
pub extern "system" fn Java_com_console_mobile_SharedNative_nativeCursorAdvance(
    _env: JNIEnv,
    _class: JClass,
    current: jlong,
    seq: jlong,
) -> jlong {
    crate::init_logging();
    crate::guard(-1, || {
        let current = (current > 0).then_some(current);
        let seq = (seq > 0).then_some(seq);
        cursors::advance(current, seq)
            .filter(|value| *value > 0)
            .unwrap_or(-1)
    })
}

/// `SharedNative.cursorReset(seq)` — `0` means no value.
#[no_mangle]
pub extern "system" fn Java_com_console_mobile_SharedNative_nativeCursorReset(
    _env: JNIEnv,
    _class: JClass,
    seq: jlong,
) -> jlong {
    crate::init_logging();
    crate::guard(0, || cursors::reset(seq))
}

// ── Event bus ─────────────────────────────────────────────────────────────

/// `SharedNative.confirmedOffline(failures, windowMs)`.
#[no_mangle]
pub extern "system" fn Java_com_console_mobile_SharedNative_nativeConfirmedOffline(
    _env: JNIEnv,
    _class: JClass,
    failures: jint,
    window_ms: jlong,
) -> jboolean {
    crate::guard(0, || {
        realtime::confirmed_offline(failures.max(0) as u32, window_ms.max(0) as u64) as jboolean
    })
}

/// `SharedNative.nextRetryDelayMs(currentMs)`.
#[no_mangle]
pub extern "system" fn Java_com_console_mobile_SharedNative_nativeNextRetryDelayMs(
    _env: JNIEnv,
    _class: JClass,
    current_ms: jlong,
) -> jlong {
    crate::guard(current_ms, || {
        realtime::next_retry_delay_ms(current_ms.max(0) as u64) as jlong
    })
}

/// `SharedNative.acceptVersion(held, incoming)` — `-1` means no held version.
#[no_mangle]
pub extern "system" fn Java_com_console_mobile_SharedNative_nativeAcceptVersion(
    _env: JNIEnv,
    _class: JClass,
    held: jlong,
    incoming: jlong,
) -> jboolean {
    crate::guard(1, || {
        realtime::accept_version((held >= 0).then_some(held), incoming) as jboolean
    })
}

/// `SharedNative.isOwnOrigin(origin, deviceId)` — empty means unknown.
#[no_mangle]
pub extern "system" fn Java_com_console_mobile_SharedNative_nativeIsOwnOrigin(
    mut env: JNIEnv,
    _class: JClass,
    origin: JString,
    device_id: JString,
) -> jboolean {
    crate::init_logging();
    crate::guard(0, || {
        let origin = read(&mut env, &origin);
        let device_id = read(&mut env, &device_id);
        realtime::is_own_origin(origin.as_deref(), device_id.as_deref()) as jboolean
    })
}

/// `SharedNative.messageSessionId(data)` — the chat, or `null`.
#[no_mangle]
pub extern "system" fn Java_com_console_mobile_SharedNative_nativeMessageSessionId(
    mut env: JNIEnv,
    _class: JClass,
    data: JString,
) -> jstring {
    crate::init_logging();
    crate::guard(std::ptr::null_mut(), || {
        let session = read(&mut env, &data).and_then(|data| realtime::message_session_id(&data));
        text(&mut env, session)
    })
}

/// `SharedNative.busIdleTimeoutSeconds()`.
#[no_mangle]
pub extern "system" fn Java_com_console_mobile_SharedNative_nativeBusIdleTimeoutSeconds(
    _env: JNIEnv,
    _class: JClass,
) -> jlong {
    crate::guard(45, || (realtime::BUS_IDLE_TIMEOUT_MS / 1_000) as jlong)
}

// ── Display helpers ───────────────────────────────────────────────────────

/// `SharedNative.faviconHost(url)`.
#[no_mangle]
pub extern "system" fn Java_com_console_mobile_SharedNative_nativeFaviconHost(
    mut env: JNIEnv,
    _class: JClass,
    url: JString,
) -> jstring {
    crate::init_logging();
    crate::guard(std::ptr::null_mut(), || {
        let host = read(&mut env, &url).and_then(|url| host::favicon_host(&url));
        text(&mut env, host)
    })
}

/// `SharedNative.baseName(path)`.
#[no_mangle]
pub extern "system" fn Java_com_console_mobile_SharedNative_nativeBaseName(
    mut env: JNIEnv,
    _class: JClass,
    value: JString,
) -> jstring {
    crate::init_logging();
    crate::guard(std::ptr::null_mut(), || {
        let result = read(&mut env, &value).map(|value| path::base_name(&value));
        text(&mut env, result)
    })
}

/// `SharedNative.parentDir(path)`.
#[no_mangle]
pub extern "system" fn Java_com_console_mobile_SharedNative_nativeParentDir(
    mut env: JNIEnv,
    _class: JClass,
    value: JString,
) -> jstring {
    crate::init_logging();
    crate::guard(std::ptr::null_mut(), || {
        let result = read(&mut env, &value).map(|value| path::parent_dir(&value).to_owned());
        text(&mut env, result)
    })
}

/// `SharedNative.folderDisplayName(path)`.
#[no_mangle]
pub extern "system" fn Java_com_console_mobile_SharedNative_nativeFolderDisplayName(
    mut env: JNIEnv,
    _class: JClass,
    value: JString,
) -> jstring {
    crate::init_logging();
    crate::guard(std::ptr::null_mut(), || {
        let result = read(&mut env, &value).map(|value| path::format_folder_display_name(&value));
        text(&mut env, result)
    })
}

// ── Session lists ─────────────────────────────────────────────────────────

/// `SharedNative.partitionSettled(flags, timestamps)` — framed active then settled indices.
#[no_mangle]
pub extern "system" fn Java_com_console_mobile_SharedNative_nativePartitionSettled(
    mut env: JNIEnv,
    _class: JClass,
    settled: JBooleanArray,
    timestamps: JLongArray,
) -> jbyteArray {
    crate::init_logging();
    crate::guard(std::ptr::null_mut(), || {
        let (Some(settled), Some(timestamps)) =
            (bools(&mut env, &settled), longs(&mut env, &timestamps))
        else {
            return std::ptr::null_mut();
        };
        if settled.len() != timestamps.len() {
            return std::ptr::null_mut();
        }
        let (active, settled_indices) = session_groups::partition_settled(
            settled.len(),
            |index| settled[index],
            |index| timestamps[index],
        );
        let mut out = Frame::new();
        out.u32(active.len() as u32)
            .u32(settled_indices.len() as u32);
        for index in active.iter().chain(&settled_indices) {
            out.u32(*index as u32);
        }
        frame(&mut env, out)
    })
}

/// `SharedNative.groupByProject(keys, timestamps, ids, createdAt)` — framed sections.
#[no_mangle]
pub extern "system" fn Java_com_console_mobile_SharedNative_nativeGroupByProject(
    mut env: JNIEnv,
    _class: JClass,
    keys: JObjectArray,
    timestamps: JLongArray,
    ids: JObjectArray,
    created_at: JLongArray,
) -> jbyteArray {
    crate::init_logging();
    crate::guard(std::ptr::null_mut(), || {
        let (Some(keys), Some(timestamps), Some(ids), Some(created_at)) = (
            strings(&mut env, &keys),
            longs(&mut env, &timestamps),
            strings(&mut env, &ids),
            longs(&mut env, &created_at),
        ) else {
            return std::ptr::null_mut();
        };
        if keys.len() != timestamps.len() || ids.len() != created_at.len() {
            return std::ptr::null_mut();
        }
        let created: std::collections::HashMap<&str, i64> = ids
            .iter()
            .zip(&created_at)
            .map(|(id, at)| (id.as_str(), *at))
            .collect();
        let grouped = session_groups::group_indices_by_project(
            keys.len(),
            |index| {
                if keys[index].is_empty() {
                    None
                } else {
                    Some(keys[index].clone())
                }
            },
            |index| timestamps[index],
            |key| created.get(key).copied().unwrap_or(0),
        );
        let mut out = Frame::new();
        out.u32(grouped.len() as u32);
        for (key, indices) in grouped {
            out.str(key.as_deref().unwrap_or(""));
            out.u32(indices.len() as u32);
            for index in indices {
                out.u32(index as u32);
            }
        }
        frame(&mut env, out)
    })
}
