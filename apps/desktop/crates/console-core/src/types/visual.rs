//! Render models for workspace image visuals (`read_file`).

use std::sync::Arc;

use serde::Deserialize;

use crate::types::agent::VisualArtifact;

pub const SUPPORTED_VISUAL_VERSION: u32 = 1;

#[derive(Clone, Debug, PartialEq)]
pub struct VisualSpec {
    pub version: u32,
    pub title: Option<Arc<str>>,
    pub subtitle: Option<Arc<str>>,
    pub blocks: Vec<VisualBlock>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum VisualBlock {
    Image {
        path: Arc<str>,
        alt: Option<Arc<str>>,
        // Session-store ref for rendered images; path remains the fallback.
        ref_id: Option<Arc<str>>,
        mime_type: Option<Arc<str>>,
    },
    Media {
        kind: MediaKind,
        path: Arc<str>,
        ref_id: Option<Arc<str>>,
        mime_type: Option<Arc<str>>,
        label: Option<Arc<str>>,
        pages: Option<u32>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MediaKind {
    Pdf,
    Audio,
    Video,
}

#[derive(Clone, Debug, PartialEq)]
pub enum VisualParse {
    Ok(VisualSpec),
    Unsupported,
    Invalid,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireVisualSpec {
    version: u32,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    subtitle: Option<String>,
    #[serde(default)]
    blocks: Vec<WireVisualBlock>,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
enum WireVisualBlock {
    Image {
        #[serde(default)]
        path: String,
        #[serde(default)]
        alt: Option<String>,
        #[serde(default, rename = "ref")]
        ref_id: Option<String>,
        #[serde(default)]
        mime_type: Option<String>,
    },
    Media {
        kind: MediaKind,
        #[serde(default)]
        path: String,
        #[serde(default, rename = "ref")]
        ref_id: Option<String>,
        #[serde(default)]
        mime_type: Option<String>,
        #[serde(default)]
        label: Option<String>,
        #[serde(default)]
        pages: Option<u32>,
    },
}

pub fn parse_visual(artifact: &VisualArtifact) -> VisualParse {
    artifact
        .parsed()
        .get_or_init(|| {
            if artifact.version != SUPPORTED_VISUAL_VERSION {
                return VisualParse::Unsupported;
            }
            match serde_json::from_value::<WireVisualSpec>(artifact.spec().clone()) {
                Ok(wire) if wire.version == SUPPORTED_VISUAL_VERSION => {
                    VisualParse::Ok(VisualSpec {
                        version: wire.version,
                        title: wire.title.map(|value| Arc::from(value.as_str())),
                        subtitle: wire.subtitle.map(|value| Arc::from(value.as_str())),
                        blocks: wire
                            .blocks
                            .into_iter()
                            .map(|block| match block {
                                WireVisualBlock::Image {
                                    path,
                                    alt,
                                    ref_id,
                                    mime_type,
                                } => VisualBlock::Image {
                                    path: Arc::from(path.as_str()),
                                    alt: alt.map(|value| Arc::from(value.as_str())),
                                    ref_id: ref_id.map(|value| Arc::from(value.as_str())),
                                    mime_type: mime_type.map(|value| Arc::from(value.as_str())),
                                },
                                WireVisualBlock::Media {
                                    kind,
                                    path,
                                    ref_id,
                                    mime_type,
                                    label,
                                    pages,
                                } => VisualBlock::Media {
                                    kind,
                                    path: Arc::from(path.as_str()),
                                    ref_id: ref_id.map(|value| Arc::from(value.as_str())),
                                    mime_type: mime_type.map(|value| Arc::from(value.as_str())),
                                    label: label.map(|value| Arc::from(value.as_str())),
                                    pages,
                                },
                            })
                            .collect(),
                    })
                }
                Ok(_) => VisualParse::Unsupported,
                Err(_) => VisualParse::Invalid,
            }
        })
        .clone()
}
