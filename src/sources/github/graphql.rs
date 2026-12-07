//! Bounded branch-inventory batching. Other resource families retain native REST.
//! Incomplete/errored aliases never become snapshots; they fall back to REST.
use super::{
    client::Response,
    live::Request,
    resources::{self, ResourceKind, ResourceRecord, ResourceScope},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub const MAX_MEMBERS: usize = 8; // <=800 refs, no nested connections

#[derive(Debug, Clone)]
pub struct Dispatch {
    pub members: Vec<Request>,
    pub query: String,
}
impl Dispatch {
    pub(crate) fn new(members: Vec<Request>) -> Self {
        let mut query =
            String::from("query BranchInventories { rateLimit { cost remaining resetAt } ");
        for (i, request) in members.iter().enumerate() {
            let (scope, kind) = request.resource_context().expect("resource member");
            assert_eq!(kind, ResourceKind::Branches);
            let (owner, name) = scope.repository_name.split_once('/').expect("parsed scope");
            query.push_str(&format!("r{i}: repository(owner: {}, name: {}) {{ databaseId refs(refPrefix: \"refs/heads/\", first: 100, orderBy: {{field: ALPHABETICAL, direction: ASC}}) {{ nodes {{ name target {{ oid }} }} pageInfo {{ hasNextPage }} }} }} ",
                json!(owner), json!(name)));
        }
        query.push('}');
        Self { members, query }
    }
    pub fn key(&self) -> String {
        self.members[0].request_key()
    }
    pub fn receipt(&self, response: &Response, observed_at: String) -> Receipt {
        Receipt {
            request_key: self.key(),
            observed_at,
            query: self.query.clone(),
            scopes: self
                .members
                .iter()
                .map(|r| r.resource_context().unwrap().0)
                .collect(),
            status: response.status,
            body: response.body.clone(),
        }
    }
}

/// One physical response, not a fabricated response per alias. Additive archive format.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Receipt {
    pub request_key: String,
    pub observed_at: String,
    pub query: String,
    pub scopes: Vec<ResourceScope>,
    pub status: u16,
    pub body: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MemberError {
    Fallback,
    Incomplete,
    Transient,
    Unavailable,
}

/// GitHub may signal throttling in an HTTP-200 GraphQL error. Inspect only for
/// control flow: provider messages must never enter diagnostics or user-facing errors.
pub(super) fn is_rate_limit_error(error: &Value) -> bool {
    error.get("type").and_then(Value::as_str) == Some("RATE_LIMITED")
        || error.pointer("/extensions/code").and_then(Value::as_str) == Some("RATE_LIMITED")
        || error
            .get("message")
            .and_then(Value::as_str)
            .is_some_and(|message| {
                let message = message.to_ascii_lowercase();
                message.contains("rate limit") || message.contains("abuse detection")
            })
}

/// Reject global errors and errors touching an alias, without displaying server messages.
/// An identity mismatch (rename/name reuse) is never accepted into numeric-ID state.
pub fn parse(
    dispatch: &Dispatch,
    response: &Response,
) -> Vec<Result<Vec<ResourceRecord>, MemberError>> {
    let root = if response.status == 200 {
        serde_json::from_slice::<Value>(&response.body).ok()
    } else {
        None
    };
    dispatch
        .members
        .iter()
        .enumerate()
        .map(|(i, request)| {
            if (500..=599).contains(&response.status) {
                return Err(MemberError::Transient);
            }
            if response.status == 429 {
                return Err(MemberError::Unavailable);
            }
            let alias = format!("r{i}");
            let root = root.as_ref().ok_or(MemberError::Fallback)?;
            if let Some(errors) = root.get("errors") {
                let errors = errors.as_array().ok_or(MemberError::Fallback)?;
                for error in errors.iter().filter(|e| {
                    e.get("path")
                        .and_then(Value::as_array)
                        .and_then(|p| p.first())
                        .and_then(Value::as_str)
                        .is_none_or(|p| p == alias)
                }) {
                    if is_rate_limit_error(error) {
                        return Err(MemberError::Unavailable);
                    }
                }
                if errors.iter().any(|e| {
                    e.get("path")
                        .and_then(Value::as_array)
                        .and_then(|p| p.first())
                        .and_then(Value::as_str)
                        .is_none_or(|p| p == alias)
                }) {
                    return Err(MemberError::Fallback);
                }
            }
            let repo = root
                .get("data")
                .and_then(|d| d.get(&alias))
                .ok_or(MemberError::Fallback)?;
            let (scope, _) = request.resource_context().ok_or(MemberError::Fallback)?;
            if repo.get("databaseId").and_then(Value::as_u64) != Some(scope.repository_id) {
                return Err(MemberError::Fallback);
            }
            let refs = repo.get("refs").ok_or(MemberError::Fallback)?;
            // Larger inventories use the existing 3-page REST collector; never truncate.
            match refs
                .pointer("/pageInfo/hasNextPage")
                .and_then(Value::as_bool)
            {
                Some(false) => {}
                Some(true) => return Err(MemberError::Incomplete),
                None => return Err(MemberError::Fallback),
            }
            let nodes = refs
                .get("nodes")
                .and_then(Value::as_array)
                .filter(|n| n.len() <= 100)
                .ok_or(MemberError::Fallback)?;
            let rows: Vec<_> = nodes
                .iter()
                .map(|node| {
                    json!({
                        "name": node.get("name"), "commit": {"sha": node.pointer("/target/oid")},
                        "_graphql": node,
                    })
                })
                .collect();
            resources::parse(
                ResourceKind::Branches,
                &serde_json::to_vec(&rows).map_err(|_| MemberError::Fallback)?,
            )
            .map_err(|_| MemberError::Fallback)
        })
        .collect()
}
