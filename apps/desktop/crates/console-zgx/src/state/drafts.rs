//! Composer drafts, kept in plain state and synced with the draft API.
//!
//! A push replaces the whole server draft: an emptied prompt or a removed
//! mention has to travel too. The server's newest `updated_at` wins, so a
//! rejected push carries the draft to adopt locally.

use std::collections::{HashMap, HashSet};
use std::time::{SystemTime, UNIX_EPOCH};

use console_core::ConsoleClient;

pub const FLOATING_KEY: &str = "new_chat";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DraftMention {
    pub start: usize,
    pub end: usize,
    pub path: String,
    pub label: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FloatingDraft {
    pub project_id: String,
    pub branch_mode: String,
    pub branch_name: String,
    pub worktree_base: String,
    pub provider: String,
    pub model_id: String,
    pub thinking_level: String,
    pub approval_mode: String,
    pub server_id: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Draft {
    pub key: String,
    pub text: String,
    pub mentions: Vec<DraftMention>,
    pub floating: Option<FloatingDraft>,
    pub updated_at: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoteDraft {
    pub key: String,
    pub text: String,
    pub mentions: Vec<DraftMention>,
    pub floating: Option<FloatingDraft>,
    pub updated_at: i64,
}

#[derive(Clone, Debug, Default)]
pub struct DraftStore {
    pub by_key: HashMap<String, Draft>,
    pub sidebar_ids: HashSet<String>,
    pub push_pending: HashSet<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PushOutcome {
    Applied,
    Conflicted(Box<RemoteDraft>),
    Rejected(String),
}

impl DraftStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn key(session_id: Option<&str>) -> &str {
        session_id.unwrap_or(FLOATING_KEY)
    }
}

pub fn now_ms() -> i64 {
    i64::try_from(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis(),
    )
    .unwrap_or(i64::MAX)
}

pub fn is_empty(text: &str, mentions: &[DraftMention], floating: Option<&FloatingDraft>) -> bool {
    text.trim().is_empty() && mentions.is_empty() && floating.is_none()
}

/// Store a draft, keeping its timestamp when nothing changed so a rerender
/// does not make this device win over a newer server draft.
pub fn save(
    store: &mut DraftStore,
    key: &str,
    text: &str,
    mentions: Vec<DraftMention>,
    floating: Option<FloatingDraft>,
) {
    if is_empty(text, &mentions, floating.as_ref()) {
        store.by_key.remove(key);
        return;
    }
    let unchanged = store.by_key.get(key).is_some_and(|draft| {
        draft.text == text && draft.mentions == mentions && draft.floating == floating
    });
    if unchanged {
        return;
    }
    store.by_key.insert(
        key.to_owned(),
        Draft {
            key: key.to_owned(),
            text: text.to_owned(),
            mentions,
            floating,
            updated_at: now_ms(),
        },
    );
}

pub fn clear(store: &mut DraftStore, key: &str) {
    store.by_key.remove(key);
    store.sidebar_ids.remove(key);
}

pub fn mark_sidebar(store: &mut DraftStore, session_id: &str, has_content: bool) {
    if has_content {
        store.sidebar_ids.insert(session_id.to_owned());
    } else {
        store.sidebar_ids.remove(session_id);
    }
}

pub fn schedule_push(store: &mut DraftStore, key: &str) -> bool {
    store.push_pending.insert(key.to_owned())
}

pub fn finish_push(store: &mut DraftStore, key: &str) {
    store.push_pending.remove(key);
}

pub fn pending_keys(store: &DraftStore) -> Vec<String> {
    let mut keys: Vec<String> = store.by_key.keys().cloned().collect();
    keys.extend(store.push_pending.iter().cloned());
    keys.sort();
    keys.dedup();
    keys
}

/// A remote draft is adopted only when no local push is queued and it is
/// newer than what this device holds.
pub fn should_adopt(store: &DraftStore, key: &str, remote_updated_at: i64) -> bool {
    if store.push_pending.contains(key) {
        return false;
    }
    let local = store
        .by_key
        .get(key)
        .map(|draft| draft.updated_at)
        .unwrap_or(0);
    remote_updated_at > local
}

pub fn adopt(store: &mut DraftStore, remote: RemoteDraft) -> bool {
    if !should_adopt(store, &remote.key, remote.updated_at) {
        return false;
    }
    let key = remote.key.clone();
    if is_empty(&remote.text, &remote.mentions, remote.floating.as_ref()) {
        store.by_key.remove(&key);
        store.sidebar_ids.remove(&key);
    } else {
        store.by_key.insert(
            key.clone(),
            Draft {
                key: key.clone(),
                text: remote.text,
                mentions: remote.mentions,
                floating: remote.floating,
                updated_at: remote.updated_at,
            },
        );
        if key != FLOATING_KEY {
            store.sidebar_ids.insert(key.clone());
        }
    }
    true
}

pub fn adopt_bootstrap(store: &mut DraftStore, key: &str, text: String, updated_at: i64) -> bool {
    adopt(
        store,
        RemoteDraft {
            key: key.to_owned(),
            text,
            mentions: Vec::new(),
            floating: None,
            updated_at,
        },
    )
}

pub async fn pull(client: &ConsoleClient, key: &str) -> Result<Option<RemoteDraft>, String> {
    let Some(wire) = client
        .drafts
        .get(key)
        .await
        .map_err(|error| error.to_string())?
    else {
        return Ok(None);
    };
    Ok(Some(RemoteDraft {
        key: wire.session_id,
        text: wire.text,
        mentions: wire
            .mentions
            .into_iter()
            .map(|mention| DraftMention {
                start: mention.start as usize,
                end: mention.end as usize,
                path: mention.path,
                label: mention.label,
            })
            .collect(),
        floating: wire.floating.map(|choices| FloatingDraft {
            project_id: choices.project_id,
            branch_mode: choices.branch_mode,
            branch_name: choices.branch_name,
            worktree_base: choices.worktree_base,
            provider: choices.provider,
            model_id: choices.model_id,
            thinking_level: choices.thinking_level,
            approval_mode: choices.approval_mode,
            server_id: choices.server_id,
        }),
        updated_at: wire.updated_at,
    }))
}

pub async fn list_remote_ids(client: &ConsoleClient) -> Result<Vec<String>, String> {
    client
        .drafts
        .list()
        .await
        .map_err(|error| error.to_string())
}

pub async fn clear_remote(client: &ConsoleClient, key: &str) -> Result<(), String> {
    client
        .drafts
        .delete(key)
        .await
        .map_err(|error| error.to_string())
}

/// Start from the stored server draft so fields this layer does not own
/// (such as file comments) survive the replacement write.
pub async fn push(client: &ConsoleClient, store: &DraftStore, key: &str) -> PushOutcome {
    let wire = match client.drafts.get(key).await {
        Ok(Some(wire)) => wire,
        Ok(None) => Default::default(),
        Err(error) => return PushOutcome::Rejected(error.to_string()),
    };
    let mut wire = wire;
    let local = store.by_key.get(key);
    wire.session_id = key.to_owned();
    wire.text = local.map(|draft| draft.text.clone()).unwrap_or_default();
    wire.updated_at = now_ms();
    let mentions = local
        .map(|draft| draft.mentions.as_slice())
        .unwrap_or_default();
    wire.mentions.resize_with(mentions.len(), Default::default);
    for (wire_mention, mention) in wire.mentions.iter_mut().zip(mentions) {
        wire_mention.start = mention.start as u32;
        wire_mention.end = mention.end as u32;
        wire_mention.path = mention.path.clone();
        wire_mention.label = mention.label.clone();
    }
    if let Some(floating) = local.and_then(|draft| draft.floating.as_ref()) {
        wire.floating = Some(Default::default());
        if let Some(choices) = wire.floating.as_mut() {
            choices.project_id = floating.project_id.clone();
            choices.branch_mode = floating.branch_mode.clone();
            choices.branch_name = floating.branch_name.clone();
            choices.worktree_base = floating.worktree_base.clone();
            choices.provider = floating.provider.clone();
            choices.model_id = floating.model_id.clone();
            choices.thinking_level = floating.thinking_level.clone();
            choices.approval_mode = floating.approval_mode.clone();
            choices.server_id = floating.server_id.clone();
        }
    }

    let response = match client.drafts.put(&wire).await {
        Ok(response) => response,
        Err(error) => return PushOutcome::Rejected(error.to_string()),
    };
    if response.applied {
        return PushOutcome::Applied;
    }
    let Some(remote) = response.draft else {
        return PushOutcome::Rejected("Server rejected the draft without sending its own".into());
    };
    PushOutcome::Conflicted(Box::new(RemoteDraft {
        key: remote.session_id,
        text: remote.text,
        mentions: remote
            .mentions
            .into_iter()
            .map(|mention| DraftMention {
                start: mention.start as usize,
                end: mention.end as usize,
                path: mention.path,
                label: mention.label,
            })
            .collect(),
        floating: remote.floating.map(|choices| FloatingDraft {
            project_id: choices.project_id,
            branch_mode: choices.branch_mode,
            branch_name: choices.branch_name,
            worktree_base: choices.worktree_base,
            provider: choices.provider,
            model_id: choices.model_id,
            thinking_level: choices.thinking_level,
            approval_mode: choices.approval_mode,
            server_id: choices.server_id,
        }),
        updated_at: remote.updated_at,
    }))
}
