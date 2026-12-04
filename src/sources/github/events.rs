use serde::Deserialize;
use serde_json::Value;

#[derive(Debug, Clone, Deserialize)]
pub struct Actor {
    pub id: u64,
    pub login: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Repository {
    pub id: u64,
    pub full_name: String,
}

impl Repository {
    pub fn owner(&self) -> &str {
        super::owners::owner_of(&self.full_name)
    }
    pub fn name(&self) -> &str {
        self.full_name
            .split_once('/')
            .map_or(self.full_name.as_str(), |(_, name)| name)
    }
}

#[derive(Debug, Clone, Deserialize)]
struct EventRepository {
    id: u64,
    name: String,
}

#[derive(Debug, Clone, Deserialize)]
struct Envelope {
    id: String,
    #[serde(rename = "type")]
    kind: String,
    actor: Actor,
    repo: EventRepository,
    created_at: String,
}

/// A GitHub Events API object, not a common event interface for other providers.
#[derive(Debug, Clone)]
pub struct FeedEvent {
    envelope: Envelope,
    raw: Value,
}

impl FeedEvent {
    pub fn from_value(raw: Value) -> serde_json::Result<Self> {
        use serde::de::Error;
        let envelope: Envelope = serde_json::from_value(raw.clone())?;
        if [
            envelope.id.as_str(),
            &envelope.kind,
            &envelope.actor.login,
            &envelope.repo.name,
            &envelope.created_at,
        ]
        .iter()
        .any(|value| value.trim().is_empty())
            || !raw.get("payload").is_some_and(Value::is_object)
        {
            return Err(serde_json::Error::custom(
                "GitHub event requires nonempty identity fields and an object payload",
            ));
        }
        Ok(Self { envelope, raw })
    }

    pub fn raw(&self) -> &Value {
        &self.raw
    }
    pub fn id(&self) -> &str {
        &self.envelope.id
    }
    pub fn kind(&self) -> &str {
        &self.envelope.kind
    }
    pub fn actor(&self) -> &Actor {
        &self.envelope.actor
    }
    pub fn repository_id(&self) -> u64 {
        self.envelope.repo.id
    }
    pub fn repository_name(&self) -> &str {
        &self.envelope.repo.name
    }
    pub fn created_at(&self) -> &str {
        &self.envelope.created_at
    }

    pub fn action(&self) -> Option<&str> {
        self.raw.pointer("/payload/action").and_then(Value::as_str)
    }

    fn field(&self, pointer: &str, fallback: &str) -> String {
        self.raw
            .pointer(pointer)
            .and_then(Value::as_str)
            .filter(|value| !value.trim().is_empty())
            .unwrap_or(fallback)
            .to_owned()
    }

    /// Presentation only: the original payload stays intact, including unknown fields/types.
    pub fn title(&self) -> String {
        let actor = &self.actor().login;
        let action = self.action().unwrap_or("updated");
        let title = match self.kind() {
            "PushEvent" => {
                let reference = self.field("/payload/ref", "a ref");
                let reference = reference
                    .strip_prefix("refs/heads/")
                    .or_else(|| reference.strip_prefix("refs/tags/"))
                    .unwrap_or(&reference);
                format!("{actor} pushed to {reference}")
            }
            "PullRequestEvent" => {
                let action = match action {
                    "synchronize" => "pushed commits to",
                    "closed"
                        if self.raw.pointer("/payload/pull_request/merged")
                            == Some(&Value::Bool(true)) =>
                    {
                        "merged"
                    }
                    action => action,
                };
                format!(
                    "{actor} {action} PR: {}",
                    self.field("/payload/pull_request/title", "Pull request")
                )
            }
            "IssuesEvent" => format!(
                "{actor} {action} issue: {}",
                self.field("/payload/issue/title", "Issue")
            ),
            "IssueCommentEvent" => format!(
                "{actor} commented: {}",
                self.field("/payload/issue/title", "Issue or pull request")
            ),
            "PullRequestReviewEvent" => format!(
                "{actor} reviewed PR ({}): {}",
                self.field("/payload/review/state", action).to_lowercase(),
                self.field("/payload/pull_request/title", "Pull request")
            ),
            "PullRequestReviewCommentEvent" => format!(
                "{actor} commented on {}: {}",
                self.field("/payload/comment/path", "a diff"),
                self.field("/payload/pull_request/title", "Pull request")
            ),
            "CreateEvent" | "DeleteEvent" => format!(
                "{actor} {} {} {}",
                if self.kind() == "CreateEvent" {
                    "created"
                } else {
                    "deleted"
                },
                self.field("/payload/ref_type", "ref"),
                self.field("/payload/ref", "")
            ),
            "ReleaseEvent" => format!(
                "{actor} {action} release: {}",
                self.field(
                    "/payload/release/name",
                    &self.field("/payload/release/tag_name", "Release")
                )
            ),
            "WatchEvent" => format!("{actor} starred {}", self.repository_name()),
            "ForkEvent" => format!("{actor} forked {}", self.repository_name()),
            "CommitCommentEvent" => format!("{actor} commented on a commit"),
            "GollumEvent" => format!("{actor} edited the wiki"),
            "DiscussionEvent" => format!(
                "{actor} {action} discussion: {}",
                self.field("/payload/discussion/title", "Discussion")
            ),
            "MemberEvent" => format!("{actor} {action} a repository collaborator"),
            "PublicEvent" => format!("{actor} made the repository public"),
            other => format!("{actor} · {other} · {action}"),
        };
        let single_line = title.split_whitespace().collect::<Vec<_>>().join(" ");
        let mut clipped: String = single_line.chars().take(180).collect();
        if single_line.chars().count() > 180 {
            clipped.push('…');
        }
        clipped
    }

    pub fn matches_text(&self, query: &str) -> bool {
        let query = query.trim().to_lowercase();
        [
            self.title(),
            self.repository_name().to_owned(),
            self.actor().login.clone(),
            self.kind().to_owned(),
            self.action().unwrap_or_default().to_owned(),
        ]
        .iter()
        .any(|value| value.to_lowercase().contains(&query))
    }
}

pub const FEED_TYPES: &[&str] = &[
    "CommitCommentEvent",
    "CreateEvent",
    "DeleteEvent",
    "DiscussionEvent",
    "ForkEvent",
    "GollumEvent",
    "IssueCommentEvent",
    "IssuesEvent",
    "MemberEvent",
    "PublicEvent",
    "PullRequestEvent",
    "PullRequestReviewEvent",
    "PullRequestReviewCommentEvent",
    "PushEvent",
    "ReleaseEvent",
    "WatchEvent",
];
