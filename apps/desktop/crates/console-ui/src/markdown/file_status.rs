//! Per-reference file existence for transcript links.
//!
//! The renderer must stay synchronous, so the server probe runs off-frame and
//! results are read from this cache. Unknown and failed checks count as
//! missing; when a result arrives the generation changes and markdown views
//! reflatten their cached text.

use std::{
    collections::{HashMap, HashSet},
    future::Future,
    pin::Pin,
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicUsize, Ordering},
    },
};

type Probe = Arc<dyn Fn(String) -> Pin<Box<dyn Future<Output = bool> + Send>> + Send + Sync>;

struct Registry {
    states: HashMap<String, bool>,
    in_flight: HashSet<String>,
    probe: Option<Probe>,
}

fn registry() -> &'static Mutex<Registry> {
    static REGISTRY: OnceLock<Mutex<Registry>> = OnceLock::new();
    REGISTRY.get_or_init(|| {
        Mutex::new(Registry {
            states: HashMap::new(),
            in_flight: HashSet::new(),
            probe: None,
        })
    })
}

static GENERATION: AtomicUsize = AtomicUsize::new(0);

pub fn generation() -> usize {
    GENERATION.load(Ordering::Relaxed)
}

/// Installs the server-backed probe. The last wired pane owns the probe, which
/// is the pane whose links the transcript is currently rendering.
pub fn set_probe(probe: Probe) {
    if let Ok(mut registry) = registry().lock() {
        registry.probe = Some(probe);
    }
}

/// Read the cached answer, starting a probe once when the key is unseen. A
/// `false` answer while loading intentionally renders as muted plain text until
/// the result arrives and the generation bump rebuilds the flatten cache.
pub fn exists(key: &str, path: &str) -> bool {
    let probe = {
        let mut registry = match registry().lock() {
            Ok(registry) => registry,
            Err(_) => return false,
        };
        if let Some(found) = registry.states.get(key) {
            return *found;
        }
        if !registry.in_flight.insert(key.to_owned()) {
            return false;
        }
        registry.probe.clone()
    };
    let Some(probe) = probe else {
        return false;
    };
    let key = key.to_owned();
    let path = path.to_owned();
    tokio::spawn(async move {
        let found = probe(path).await;
        if let Ok(mut registry) = registry().lock() {
            registry.in_flight.remove(&key);
            registry.states.insert(key, found);
        }
        GENERATION.fetch_add(1, Ordering::Relaxed);
    });
    false
}
