use std::sync::{Arc, OnceLock};

use zgx::svg::SvgData;

fn cached(cell: &'static OnceLock<Arc<SvgData>>, bytes: &'static [u8]) -> Arc<SvgData> {
    cell.get_or_init(|| Arc::new(SvgData::new(bytes).expect("bundled SVG").current_color()))
        .clone()
}

pub fn amp() -> Arc<SvgData> {
    static CACHE: OnceLock<Arc<SvgData>> = OnceLock::new();
    cached(
        &CACHE,
        include_bytes!("../../../assets/icons/provider-amp.svg"),
    )
}

pub fn claude() -> Arc<SvgData> {
    static CACHE: OnceLock<Arc<SvgData>> = OnceLock::new();
    cached(
        &CACHE,
        include_bytes!("../../../assets/icons/provider-claude.svg"),
    )
}

pub fn cursor() -> Arc<SvgData> {
    static CACHE: OnceLock<Arc<SvgData>> = OnceLock::new();
    cached(
        &CACHE,
        include_bytes!("../../../assets/icons/provider-cursor.svg"),
    )
}

pub fn deepseek() -> Arc<SvgData> {
    static CACHE: OnceLock<Arc<SvgData>> = OnceLock::new();
    cached(
        &CACHE,
        include_bytes!("../../../assets/icons/provider-deepseek.svg"),
    )
}

pub fn grok() -> Arc<SvgData> {
    static CACHE: OnceLock<Arc<SvgData>> = OnceLock::new();
    cached(
        &CACHE,
        include_bytes!("../../../assets/icons/provider-grok.svg"),
    )
}

pub fn openai() -> Arc<SvgData> {
    static CACHE: OnceLock<Arc<SvgData>> = OnceLock::new();
    cached(
        &CACHE,
        include_bytes!("../../../assets/icons/provider-openai.svg"),
    )
}

pub fn opencode() -> Arc<SvgData> {
    static CACHE: OnceLock<Arc<SvgData>> = OnceLock::new();
    cached(
        &CACHE,
        include_bytes!("../../../assets/icons/provider-opencode.svg"),
    )
}

pub fn bot() -> Arc<SvgData> {
    static CACHE: OnceLock<Arc<SvgData>> = OnceLock::new();
    cached(&CACHE, include_bytes!("../../../assets/icons/bot.svg"))
}

pub fn running() -> Arc<SvgData> {
    static CACHE: OnceLock<Arc<SvgData>> = OnceLock::new();
    cached(
        &CACHE,
        include_bytes!("../../../assets/icons/loader-circle.svg"),
    )
}

pub fn attention() -> Arc<SvgData> {
    static CACHE: OnceLock<Arc<SvgData>> = OnceLock::new();
    cached(&CACHE, include_bytes!("../../../assets/icons/alert.svg"))
}

pub fn unread() -> Arc<SvgData> {
    static CACHE: OnceLock<Arc<SvgData>> = OnceLock::new();
    cached(
        &CACHE,
        include_bytes!("../../../assets/icons/mail-unread.svg"),
    )
}

pub fn done() -> Arc<SvgData> {
    static CACHE: OnceLock<Arc<SvgData>> = OnceLock::new();
    cached(&CACHE, include_bytes!("../../../assets/icons/done.svg"))
}

pub fn quiet() -> Arc<SvgData> {
    static CACHE: OnceLock<Arc<SvgData>> = OnceLock::new();
    cached(&CACHE, include_bytes!("../../../assets/icons/circle.svg"))
}

pub fn search() -> Arc<SvgData> {
    static CACHE: OnceLock<Arc<SvgData>> = OnceLock::new();
    cached(&CACHE, include_bytes!("../../../assets/icons/search.svg"))
}

pub fn compose() -> Arc<SvgData> {
    static CACHE: OnceLock<Arc<SvgData>> = OnceLock::new();
    cached(&CACHE, include_bytes!("../../../assets/icons/compose.svg"))
}

pub fn settings() -> Arc<SvgData> {
    static CACHE: OnceLock<Arc<SvgData>> = OnceLock::new();
    cached(&CACHE, include_bytes!("../../../assets/icons/settings.svg"))
}

pub fn chevron() -> Arc<SvgData> {
    static CACHE: OnceLock<Arc<SvgData>> = OnceLock::new();
    cached(
        &CACHE,
        include_bytes!("../../../assets/icons/chevron-down.svg"),
    )
}

pub fn server() -> Arc<SvgData> {
    static CACHE: OnceLock<Arc<SvgData>> = OnceLock::new();
    cached(&CACHE, include_bytes!("../../../assets/icons/server.svg"))
}

pub fn close() -> Arc<SvgData> {
    static CACHE: OnceLock<Arc<SvgData>> = OnceLock::new();
    cached(&CACHE, include_bytes!("../../../assets/icons/close.svg"))
}

pub fn provider(name: &str) -> Arc<SvgData> {
    match name.to_ascii_lowercase().as_str() {
        "amp" => amp(),
        "claude" => claude(),
        "cursor" => cursor(),
        "deepseek" => deepseek(),
        "grok" => grok(),
        "openai" => openai(),
        "opencode" => opencode(),
        _ => bot(),
    }
}

pub fn status(name: &str) -> Arc<SvgData> {
    match name {
        "running" | "provisioning" => running(),
        "needs_attention" => attention(),
        "unread" => unread(),
        "done" => done(),
        _ => quiet(),
    }
}
