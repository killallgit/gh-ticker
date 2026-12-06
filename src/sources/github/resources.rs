//! Native REST resource observations, not inferred GitHub events.
//! Recent windows never establish absence/deletion. Branch inventory pagination
//! follows Link headers (at most three pages) in the caller, not in this parser.
//! .21.1: versions are bounded v1 SHA-256 fingerprints of selected canonical JSON.
//! Prototype selected-JSON versions are quietly replaced by the first-session
//! baseline, without notifications; receipts and native payloads remain intact.
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::fmt;

pub type ResourceResult<T> = Result<T, ResourceError>;

#[derive(Debug)]
pub enum ResourceError {
    Json(serde_json::Error),
    Shape {
        kind: ResourceKind,
        expected: &'static str,
    },
    Field {
        kind: ResourceKind,
        index: usize,
        field: String,
        expected: &'static str,
    },
    Scope(&'static str),
    Page {
        kind: ResourceKind,
        page: u32,
    },
}
impl fmt::Display for ResourceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for ResourceError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ResourceKind {
    Branches,
    PullRequests,
    Issues,
    IssueComments,
    ReviewComments,
    WorkflowRuns,
    Releases,
}
impl ResourceKind {
    pub const ALL: [Self; 7] = [
        Self::Branches,
        Self::PullRequests,
        Self::Issues,
        Self::IssueComments,
        Self::ReviewComments,
        Self::WorkflowRuns,
        Self::Releases,
    ];
    pub fn display_name(self) -> &'static str {
        match self {
            Self::Branches => "Ref",
            Self::PullRequests => "PR",
            Self::Issues => "Issue",
            Self::IssueComments => "Issue comment",
            Self::ReviewComments => "Review comment",
            Self::WorkflowRuns => "Workflow run",
            Self::Releases => "Release",
        }
    }
    pub fn observation_kind(self) -> &'static str {
        match self {
            Self::Branches => "BranchObservation",
            Self::PullRequests => "PullRequestObservation",
            Self::Issues => "IssueObservation",
            Self::IssueComments => "IssueCommentObservation",
            Self::ReviewComments => "ReviewCommentObservation",
            Self::WorkflowRuns => "WorkflowRunObservation",
            Self::Releases => "ReleaseObservation",
        }
    }
    pub fn legacy_filter_kind(self) -> Option<&'static str> {
        Some(match self {
            Self::Branches => "PushEvent",
            Self::PullRequests => "PullRequestEvent",
            Self::Issues => "IssuesEvent",
            Self::IssueComments => "IssueCommentEvent",
            Self::ReviewComments => "PullRequestReviewCommentEvent",
            Self::Releases => "ReleaseEvent",
            Self::WorkflowRuns => return None,
        })
    }
    /// Identity-bound REST endpoint; names are display metadata, not request identity.
    /// All seven numeric routes verified with unauthenticated public GETs against
    /// repository 1296269 (per_page=1). ReviewComments are inline comments, not reviews.
    /// Only branches allow pages 1..=3; all other kinds are a recent first-100 window.
    pub fn endpoint(self, scope: &ResourceScope, page: u32) -> ResourceResult<String> {
        scope.validate()?;
        if page == 0 || page > if self == Self::Branches { 3 } else { 1 } {
            return Err(ResourceError::Page { kind: self, page });
        }
        let path = match self {
            Self::Branches => "branches",
            Self::PullRequests => "pulls",
            Self::Issues => "issues",
            Self::IssueComments => "issues/comments",
            Self::ReviewComments => "pulls/comments",
            Self::WorkflowRuns => "actions/runs",
            Self::Releases => "releases",
        };
        let extra = match self {
            Self::PullRequests | Self::Issues => "&state=all&sort=updated&direction=desc",
            Self::IssueComments | Self::ReviewComments => "&sort=updated&direction=desc",
            _ => "",
        };
        Ok(format!(
            "/repositories/{}/{path}?per_page=100&page={page}{extra}",
            scope.repository_id
        ))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "ScopeFields")]
pub struct ResourceScope {
    pub host: String,
    pub account_id: u64,
    pub repository_id: u64,
    pub repository_name: String,
}
#[derive(Deserialize)]
struct ScopeFields {
    host: String,
    account_id: u64,
    repository_id: u64,
    repository_name: String,
}
impl TryFrom<ScopeFields> for ResourceScope {
    type Error = ResourceError;
    fn try_from(s: ScopeFields) -> ResourceResult<Self> {
        Self::new(s.host, s.account_id, s.repository_id, s.repository_name)
    }
}
impl ResourceScope {
    pub fn new(
        host: impl Into<String>,
        account_id: u64,
        repository_id: u64,
        repository_name: impl Into<String>,
    ) -> ResourceResult<Self> {
        let scope = Self {
            host: host.into(),
            account_id,
            repository_id,
            repository_name: repository_name.into(),
        };
        scope.validate()?;
        Ok(scope)
    }
    pub fn validate(&self) -> ResourceResult<()> {
        if self.host != "github.com" {
            return Err(ResourceError::Scope("host must be github.com"));
        }
        if self.account_id == 0 || self.repository_id == 0 {
            return Err(ResourceError::Scope("IDs must be positive"));
        }
        let parts: Vec<_> = self.repository_name.split('/').collect();
        if parts.len() != 2
            || parts.iter().any(|p| {
                p.is_empty()
                    || *p == "."
                    || *p == ".."
                    || !p
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || b"-_.".contains(&c))
            })
        {
            return Err(ResourceError::Scope(
                "expected safe owner/repository full name",
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResourceRecord {
    pub key: String,
    pub label: String,
    pub version: String,
    pub created_at: Option<String>,
    pub updated_at: Option<String>,
    pub raw: Value,
}
impl ResourceRecord {
    pub(crate) fn birth_time(&self, kind: ResourceKind) -> ResourceResult<Option<String>> {
        if kind == ResourceKind::Releases {
            Native {
                raw: &self.raw,
                kind,
                index: 0,
            }
            .publication_time()
        } else {
            Ok(self.created_at.clone())
        }
    }
}
/// token must be caller-generated and unique across sessions. Storage uses
/// baseline and its birth-time eligibility policy; this type does not infer freshness.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResourceSnapshot {
    pub token: String,
    pub scope: ResourceScope,
    pub kind: ResourceKind,
    pub observed_at: String,
    pub records: Vec<ResourceRecord>,
    pub baseline: bool,
}
/// Original HTTP response bytes, including whitespace and unknown fields.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResourceReceipt {
    pub request_key: String,
    pub scope: ResourceScope,
    pub kind: ResourceKind,
    pub endpoint: String,
    pub status: u16,
    pub observed_at: String,
    pub etag: Option<String>,
    pub body: Vec<u8>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ResourceChange {
    Appeared,
    Changed,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResourceObservation {
    pub id: String,
    pub scope: ResourceScope,
    pub kind: ResourceKind,
    pub key: String,
    pub label: String,
    pub observed_at: String,
    pub source_updated_at: Option<String>,
    pub change: ResourceChange,
    pub raw: Value,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResourceCommit {
    pub observations: Vec<ResourceObservation>,
    pub replayed: bool,
}

struct Native<'a> {
    raw: &'a Value,
    kind: ResourceKind,
    index: usize,
}
impl Native<'_> {
    fn error(&self, field: &str, expected: &'static str) -> ResourceError {
        ResourceError::Field {
            kind: self.kind,
            index: self.index,
            field: field.into(),
            expected,
        }
    }
    fn text(&self, field: &str) -> ResourceResult<&str> {
        self.raw
            .pointer(field)
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .ok_or_else(|| self.error(field, "nonempty string"))
    }
    fn id(&self, field: &str) -> ResourceResult<u64> {
        self.raw
            .pointer(field)
            .and_then(Value::as_u64)
            .filter(|n| *n > 0)
            .ok_or_else(|| self.error(field, "positive integer"))
    }
    fn optional(
        &self,
        field: &str,
        predicate: fn(&Value) -> bool,
        expected: &'static str,
    ) -> ResourceResult<()> {
        if let Some(v) = self.raw.pointer(field)
            && !v.is_null()
            && !predicate(v)
        {
            return Err(self.error(field, expected));
        }
        Ok(())
    }
    fn time(&self, field: &str, required: bool) -> ResourceResult<Option<String>> {
        match self.raw.pointer(field) {
            None | Some(Value::Null) if !required => Ok(None),
            Some(Value::String(s)) if chrono::DateTime::parse_from_rfc3339(s).is_ok() => {
                Ok(Some(s.clone()))
            }
            _ => Err(self.error(field, "RFC3339 timestamp")),
        }
    }
    fn publication_time(&self) -> ResourceResult<Option<String>> {
        let draft = self
            .raw
            .get("draft")
            .and_then(Value::as_bool)
            .ok_or_else(|| self.error("/draft", "boolean"))?;
        let published = self.time("/published_at", false)?;
        // Release created_at is the associated commit date, not release creation.
        // Drafts (even with a timestamp) and null publication have no known birth.
        Ok(if draft { None } else { published })
    }
    // Nested objects require a stable ID when present. Other selected metadata
    // may be absent/null, but present values must have their native JSON type.
    // Unknown fields remain exclusively in raw, never in the version projection.
    fn project_object(
        &self,
        path: &str,
        texts: &[&str],
        numbers: &[&str],
    ) -> ResourceResult<(u64, Value)> {
        if !self.raw.pointer(path).is_some_and(Value::is_object) {
            return Err(self.error(path, "object with positive integer id"));
        }
        let id = self.id(&format!("{path}/id"))?;
        let mut selected = vec![Value::from(id)];
        for (fields, predicate, expected) in [
            (
                texts,
                Value::is_string as fn(&Value) -> bool,
                "string or null",
            ),
            (
                numbers,
                Value::is_u64 as fn(&Value) -> bool,
                "nonnegative integer or null",
            ),
        ] {
            for field in fields {
                let field = format!("{path}/{field}");
                self.optional(&field, predicate, expected)?;
                selected.push(self.raw.pointer(&field).cloned().unwrap_or(Value::Null));
            }
        }
        Ok((id, Value::Array(selected)))
    }
    fn project_collection(
        &self,
        path: &str,
        texts: &[&str],
        numbers: &[&str],
    ) -> ResourceResult<Value> {
        let rows = match self.raw.pointer(path) {
            None | Some(Value::Null) => return Ok(Value::Null),
            Some(Value::Array(rows)) => rows,
            _ => return Err(self.error(path, "array or null")),
        };
        let mut selected = rows
            .iter()
            .enumerate()
            .map(|(i, _)| self.project_object(&format!("{path}/{i}"), texts, numbers))
            .collect::<ResourceResult<Vec<_>>>()?;
        selected.sort_by_key(|(id, _)| *id);
        Ok(Value::Array(selected.into_iter().map(|(_, v)| v).collect()))
    }
    fn project(&self, path: &str) -> ResourceResult<Value> {
        match path {
            "/milestone" => match self.raw.pointer(path) {
                None | Some(Value::Null) => Ok(Value::Null),
                _ => Ok(self.project_object(path, &["title", "state"], &[])?.1),
            },
            // Neither download counters nor asset timestamps identify content changes.
            "/assets" => self.project_collection(
                path,
                &[
                    "name",
                    "label",
                    "state",
                    "content_type",
                    "browser_download_url",
                ],
                &["size"],
            ),
            "/labels" => self.project_collection(path, &["name", "color", "description"], &[]),
            "/assignees" | "/requested_reviewers" | "/requested_teams" => {
                self.project_collection(path, &[], &[])
            }
            // A release target can be a case-sensitive branch name OR a full SHA.
            "/target_commitish"
                if self
                    .raw
                    .pointer(path)
                    .and_then(Value::as_str)
                    .is_some_and(|s| {
                        [40, 64].contains(&s.len()) && s.bytes().all(|c| c.is_ascii_hexdigit())
                    }) =>
            {
                Ok(Value::String(self.sha(path)?.to_ascii_lowercase()))
            }
            "/commit/sha" | "/head/sha" | "/base/sha" | "/head_sha" | "/commit_id" => {
                match self.raw.pointer(path) {
                    None | Some(Value::Null) => Ok(Value::Null),
                    _ => Ok(Value::String(self.sha(path)?.to_ascii_lowercase())),
                }
            }
            _ => Ok(self.raw.pointer(path).cloned().unwrap_or(Value::Null)),
        }
    }
    fn sha(&self, field: &str) -> ResourceResult<&str> {
        let s = self.text(field)?;
        if ![40, 64].contains(&s.len()) || !s.bytes().all(|c| c.is_ascii_hexdigit()) {
            return Err(self.error(field, "40 or 64 hexadecimal Git SHA"));
        }
        Ok(s)
    }
}

/// Parse native REST collections atomically. Unknown fields and native objects
/// remain intact; deleted/null users are not fabricated into action actors.
pub fn parse(kind: ResourceKind, body: &[u8]) -> ResourceResult<Vec<ResourceRecord>> {
    let root: Value = serde_json::from_slice(body).map_err(ResourceError::Json)?;
    let rows = if kind == ResourceKind::WorkflowRuns {
        root.as_object()
            .and_then(|o| o.get("workflow_runs"))
            .and_then(Value::as_array)
    } else {
        root.as_array()
    }
    .ok_or(ResourceError::Shape {
        kind,
        expected: if kind == ResourceKind::WorkflowRuns {
            "object with workflow_runs array"
        } else {
            "array"
        },
    })?;
    let mut result = Vec::with_capacity(rows.len());
    for (index, raw) in rows.iter().enumerate() {
        let n = Native { raw, kind, index };
        if !raw.is_object() {
            return Err(n.error("/", "object"));
        }
        if kind == ResourceKind::Issues
            && let Some(pr) = raw.get("pull_request")
            && !pr.is_null()
        {
            if !pr.is_object() {
                return Err(n.error("/pull_request", "object or null"));
            }
            continue;
        }
        let mut created_at = None;
        let mut updated_at = None;
        let (key, label, fields): (String, String, &[&str]) = if kind == ResourceKind::Branches {
            let name = n.text("/name")?;
            let sha = n.sha("/commit/sha")?;
            (
                name.into(),
                format!("{name} {}", &sha[..7]),
                &["/commit/sha"],
            )
        } else {
            let id = n.id("/id")?.to_string();
            created_at = n.time("/created_at", true)?;
            updated_at = n.time("/updated_at", kind != ResourceKind::Releases)?;
            n.optional("/body", Value::is_string, "string or null")?;
            for field in [
                "/state_reason",
                "/display_title",
                "/head_sha",
                "/target_commitish",
            ] {
                n.optional(field, Value::is_string, "string or null")?;
            }
            for field in ["/head", "/base", "/milestone"] {
                n.optional(field, Value::is_object, "object or null")?;
            }
            for field in ["/assets", "/requested_reviewers", "/requested_teams"] {
                n.optional(field, Value::is_array, "array or null")?;
            }
            for field in ["/head/sha", "/base/sha"] {
                if raw.pointer(field).is_some_and(|v| !v.is_null()) {
                    n.sha(field)?;
                }
            }

            match kind {
                ResourceKind::PullRequests | ResourceKind::Issues => {
                    let number = n.id("/number")?;
                    let title = n.text("/title")?;
                    let state = n.text("/state")?;
                    if !["open", "closed"].contains(&state) {
                        return Err(n.error("/state", "open or closed"));
                    }
                    n.optional("/draft", Value::is_boolean, "boolean or null")?;
                    n.optional("/locked", Value::is_boolean, "boolean or null")?;
                    n.optional("/labels", Value::is_array, "array or null")?;
                    n.optional("/assignees", Value::is_array, "array or null")?;
                    n.time("/closed_at", false)?;
                    n.time("/merged_at", false)?;
                    let head = if kind == ResourceKind::PullRequests {
                        if raw.pointer("/head/sha").is_some_and(|v| !v.is_null()) {
                            format!(" {}", &n.sha("/head/sha")?[..7])
                        } else {
                            String::new()
                        }
                    } else {
                        String::new()
                    };
                    (
                        id,
                        format!("#{number} {title} ({state}){head}"),
                        &[
                            "/updated_at",
                            "/title",
                            "/body",
                            "/state",
                            "/state_reason",
                            "/draft",
                            "/locked",
                            "/closed_at",
                            "/merged_at",
                            "/head/sha",
                            "/base/sha",
                            "/labels",
                            "/assignees",
                            "/milestone",
                        ],
                    )
                }
                ResourceKind::IssueComments | ResourceKind::ReviewComments => {
                    for field in [
                        "/line",
                        "/start_line",
                        "/original_line",
                        "/original_start_line",
                    ] {
                        n.optional(field, Value::is_u64, "nonnegative integer or null")?;
                    }
                    for field in ["/side", "/start_side", "/subject_type"] {
                        n.optional(field, Value::is_string, "string or null")?;
                    }
                    if raw.get("commit_id").is_some_and(|v| !v.is_null()) {
                        n.sha("/commit_id")?;
                    }
                    let body = raw.get("body").and_then(Value::as_str).unwrap_or("");
                    let path = if kind == ResourceKind::ReviewComments {
                        n.text("/path")?
                    } else {
                        ""
                    };
                    (
                        id.clone(),
                        format!(
                            "#{id} {path} {}",
                            body.split_whitespace()
                                .take(16)
                                .collect::<Vec<_>>()
                                .join(" ")
                        ),
                        &[
                            "/updated_at",
                            "/body",
                            "/path",
                            "/line",
                            "/side",
                            "/start_line",
                            "/commit_id",
                            "/subject_type",
                        ],
                    )
                }
                ResourceKind::WorkflowRuns => {
                    n.id("/run_number")?;
                    n.id("/workflow_id")?;
                    let status = n.text("/status")?;
                    if ![
                        "queued",
                        "in_progress",
                        "completed",
                        "waiting",
                        "requested",
                        "pending",
                    ]
                    .contains(&status)
                    {
                        return Err(n.error("/status", "native workflow status"));
                    }
                    n.optional("/name", Value::is_string, "string or null")?;
                    n.optional("/conclusion", Value::is_string, "string or null")?;
                    if raw.get("run_attempt").is_some_and(|v| !v.is_null()) {
                        n.id("/run_attempt")?;
                    }
                    if raw.get("head_sha").is_some_and(|v| !v.is_null()) {
                        n.sha("/head_sha")?;
                    }
                    n.time("/run_started_at", false)?;
                    let name = raw
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or("Workflow run");
                    (
                        id,
                        format!("{name} ({status})"),
                        &[
                            "/updated_at",
                            "/name",
                            "/display_title",
                            "/status",
                            "/conclusion",
                            "/run_attempt",
                            "/head_sha",
                            "/run_started_at",
                        ],
                    )
                }
                ResourceKind::Releases => {
                    let tag = n.text("/tag_name")?;
                    if !raw.pointer("/prerelease").is_some_and(Value::is_boolean) {
                        return Err(n.error("/prerelease", "boolean"));
                    }
                    n.optional("/name", Value::is_string, "string or null")?;
                    n.publication_time()?;
                    (
                        id,
                        tag.into(),
                        &[
                            "/updated_at",
                            "/name",
                            "/body",
                            "/tag_name",
                            "/target_commitish",
                            "/draft",
                            "/prerelease",
                            "/published_at",
                            "/assets",
                        ],
                    )
                }
                ResourceKind::Branches => unreachable!(),
            }
        };
        // Preserve the meaningful projection and its fixed field order, not raw-object churn.
        let mut selected = fields
            .iter()
            .map(|p| n.project(p))
            .collect::<ResourceResult<Vec<_>>>()?;
        if kind == ResourceKind::PullRequests {
            selected.push(n.project("/requested_reviewers")?);
            selected.push(n.project("/requested_teams")?);
        }
        let mut selected = Value::Array(selected);
        // Explicitly canonicalize object keys, including any objects inside arrays,
        // even if serde_json's preserve_order feature is enabled by another dependency.
        // Nested resource collections above already sort by stable ID.
        selected.sort_all_objects();
        let canonical = serde_json::to_vec(&selected).map_err(ResourceError::Json)?;
        let version = format!("v1:sha256:{:x}", Sha256::digest(&canonical));
        result.push(ResourceRecord {
            key,
            label,
            version,
            created_at,
            updated_at,
            raw: raw.clone(),
        });
    }
    Ok(result)
}
