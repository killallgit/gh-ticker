//! Presentation boundary: observations never masquerade as Events API objects.
use super::resources::{ResourceChange, ResourceObservation};
use super::{Actor, FeedEvent};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone)]
pub enum ActivityRecord {
    Event(FeedEvent),
    Resource(ResourceObservation),
}
/// The archive worker owns stable-key construction and cursor ordering. An ID
/// alone is not a mixed-source tie breaker (event and observation IDs can overlap).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MixedHistoryCursor {
    pub sort_at: String,
    pub stable_key: String,
}
impl ActivityRecord {
    pub fn id(&self) -> &str {
        match self {
            Self::Event(e) => e.id(),
            Self::Resource(r) => &r.id,
        }
    }
    pub fn repository_id(&self) -> u64 {
        match self {
            Self::Event(e) => e.repository_id(),
            Self::Resource(r) => r.scope.repository_id,
        }
    }
    pub fn repository_name(&self) -> &str {
        match self {
            Self::Event(e) => e.repository_name(),
            Self::Resource(r) => &r.scope.repository_name,
        }
    }
    pub fn kind(&self) -> &str {
        match self {
            Self::Event(e) => e.kind(),
            Self::Resource(r) => r.kind.observation_kind(),
        }
    }
    pub fn legacy_filter_kind(&self) -> Option<&str> {
        match self {
            Self::Event(e) => Some(e.kind()),
            Self::Resource(r) => r.kind.legacy_filter_kind(),
        }
    }
    pub fn action(&self) -> Option<&str> {
        match self {
            Self::Event(e) => e.action(),
            Self::Resource(_) => Some("observed"),
        }
    }
    pub fn actor(&self) -> Option<&Actor> {
        match self {
            Self::Event(e) => Some(e.actor()),
            // Resource authors and requested reviewers are not the latest action actor.
            Self::Resource(_) => None,
        }
    }
    pub fn occurred_at(&self) -> Option<&str> {
        match self {
            Self::Event(e) => Some(e.created_at()),
            Self::Resource(_) => None,
        }
    }
    pub fn source_updated_at(&self) -> Option<&str> {
        match self {
            Self::Event(_) => None,
            Self::Resource(r) => r.source_updated_at.as_deref(),
        }
    }
    pub fn sort_at(&self) -> &str {
        match self {
            Self::Event(e) => e.created_at(),
            Self::Resource(r) => &r.observed_at,
        }
    }
    pub fn raw(&self) -> &Value {
        match self {
            Self::Event(e) => e.raw(),
            Self::Resource(r) => &r.raw,
        }
    }
    pub fn title(&self) -> String {
        match self {
            Self::Event(e) => e.title(),
            Self::Resource(r) => format!(
                "{} observed{}: {}",
                r.kind.display_name(),
                if r.change == ResourceChange::Changed {
                    " changed"
                } else {
                    ""
                },
                r.label
            ),
        }
    }
    pub fn search_label(&self) -> String {
        match self {
            Self::Event(e) => format!(
                "{} {} {} {} {}",
                e.title(),
                e.repository_name(),
                e.kind(),
                e.actor().login,
                e.action().unwrap_or_default()
            ),
            Self::Resource(r) => format!(
                "{} {} {} {}",
                self.title(),
                r.label,
                r.scope.repository_name,
                self.kind()
            ),
        }
    }
    pub fn matches_text(&self, query: &str) -> bool {
        self.search_label()
            .to_lowercase()
            .contains(&query.trim().to_lowercase())
    }
}
impl From<FeedEvent> for ActivityRecord {
    fn from(e: FeedEvent) -> Self {
        Self::Event(e)
    }
}
impl From<ResourceObservation> for ActivityRecord {
    fn from(r: ResourceObservation) -> Self {
        Self::Resource(r)
    }
}
