use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    fmt,
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, Instant, SystemTime},
};

use serde::{Deserialize, Serialize};

use super::{
    Actor, EventOrigin, Feed, FeedEvent, Filters, Repository,
    client::{Error, Response},
    resources::{self, ResourceKind, ResourceRecord, ResourceScope, ResourceSnapshot},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "u64", into = "u64")]
pub struct PollInterval(u64);

impl PollInterval {
    pub const OPTIONS: [Self; 4] = [Self(30), Self(60), Self(120), Self(300)];
    pub fn duration(self) -> Duration {
        Duration::from_secs(self.0)
    }
}
impl Default for PollInterval {
    fn default() -> Self {
        Self(60)
    }
}
impl TryFrom<u64> for PollInterval {
    type Error = &'static str;
    fn try_from(value: u64) -> Result<Self, Self::Error> {
        if (15..=86_400).contains(&value) {
            Ok(Self(value))
        } else {
            Err("poll interval must be between 15 and 86400 seconds")
        }
    }
}
impl From<PollInterval> for u64 {
    fn from(value: PollInterval) -> Self {
        value.0
    }
}
impl fmt::Display for PollInterval {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} seconds", self.0)
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Clock {
    pub monotonic: Instant,
    pub wall: SystemTime,
}
impl Clock {
    pub fn now() -> Self {
        Self {
            monotonic: Instant::now(),
            wall: SystemTime::now(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub endpoint: String,
    pub etag: Option<String>,
    sequence: u64,
    session: String,
    kind: RequestKind,
}
impl Request {
    pub fn request_key(&self) -> String {
        format!("{}:{}", self.session, self.sequence)
    }
    pub fn resource_context(&self) -> Option<(ResourceScope, ResourceKind)> {
        match &self.kind {
            RequestKind::Resource { scope, kind, .. } => Some((scope.clone(), *kind)),
            _ => None,
        }
    }
    pub fn is_collection(&self) -> bool {
        self.repository_id().is_some()
    }
    pub fn repository_id(&self) -> Option<u64> {
        match &self.kind {
            RequestKind::Events { id, .. } => Some(*id),
            RequestKind::Resource { scope, .. } => Some(scope.repository_id),
            _ => None,
        }
    }

    pub fn is_event_feed(&self) -> bool {
        matches!(self.kind, RequestKind::Events { .. })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum RequestKind {
    Account,
    Repositories(usize),
    Events {
        id: u64,
        page: u8,
    },
    Resource {
        scope: ResourceScope,
        kind: ResourceKind,
        page: u32,
    },
}
impl RequestKind {
    fn error_key(&self) -> Option<u64> {
        match self {
            Self::Events { id, .. } => Some(*id),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
struct RepoName(String);
impl RepoName {
    fn parse(name: &str) -> Result<Self, &'static str> {
        let parts: Vec<_> = name.split('/').collect();
        if parts.len() != 2
            || parts.iter().any(|part| {
                part.is_empty()
                    || part.len() > 100
                    || matches!(*part, "." | "..")
                    || !part
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || b"-_.".contains(&c))
            })
        {
            return Err("GitHub returned an invalid repository name");
        }
        Ok(Self(name.to_owned()))
    }
}

#[derive(Debug)]
struct Poll {
    name: RepoName,
    page: u8,
    etag: Option<String>,
    pending_etag: Option<String>,
    due: Instant,
    last_finished: Option<Instant>,
    server_interval: Duration,
    blocked: Option<&'static str>,
}

impl Poll {
    fn due_at(&self, interval: PollInterval) -> Instant {
        if self.page == 1 {
            self.last_finished.map_or(self.due, |last| {
                self.due
                    .max(after(last, interval.duration().max(self.server_interval)))
            })
        } else {
            self.due
        }
    }
}

#[derive(Debug, Clone, Copy)]
enum WaitTiming {
    Known,
    Unknown,
}

#[derive(Debug, Clone, Copy)]
enum Discovery {
    Account,
    Repositories(usize),
    Complete,
    Stopped,
}

/// Only ResourceSnapshot requires a durable storage commit before acknowledgement.
#[derive(Debug, Clone)]
pub enum Completion {
    Ignored,
    AppliedQuietly,
    ResourceSnapshot(ResourceSnapshot),
}

#[derive(Debug, Clone)]
struct ResourcePage {
    endpoint: String,
    etag: Option<String>,
    records: Vec<ResourceRecord>,
    has_next: bool,
}

#[derive(Debug)]
struct ResourceJob {
    scope: ResourceScope,
    kind: ResourceKind,
    page: u32,
    cache: Vec<ResourcePage>,
    staged: Vec<ResourcePage>,
    warm: bool,
    recovery_until: Option<Instant>,
    watched: bool,
    blocked: bool,
    due: Instant,
    last_finished: Option<Instant>,
    server_interval: Duration,
}
impl ResourceJob {
    fn rebase(&mut self) {
        self.warm = false;
        self.recovery_until = None;
        self.discard_cycle();
    }
    fn discard_cycle(&mut self) {
        self.page = 1;
        self.staged.clear();
    }
    fn due_at(&self, interval: PollInterval) -> Instant {
        if self.page > 1 {
            self.due
        } else {
            self.last_finished.map_or(self.due, |last| {
                self.due
                    .max(after(last, interval.duration().max(self.server_interval)))
            })
        }
    }
}

#[derive(Debug)]
struct DurableSnapshot {
    sampled_at: Instant,
    snapshot: ResourceSnapshot,
    pages: Vec<ResourcePage>,
}

fn session_key() -> String {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    format!(
        "{}-{}-{}",
        SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos(),
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    )
}

/// One HTTP dispatch at a time; scheduling is testable without a network or window.
#[derive(Debug)]
pub struct LiveState {
    pub account: Option<Actor>,
    resource_plan: bool,
    session: String,
    resource_jobs: Vec<ResourceJob>,
    durable: Option<DurableSnapshot>,
    resource_errors: BTreeMap<(u64, usize), String>,
    outstanding: BTreeSet<u64>,
    events_disabled: BTreeSet<u64>,
    supplement_due: Instant,
    last_dispatch: Instant,
    discovery: Discovery,
    catalog: BTreeMap<u64, Repository>,
    polls: BTreeMap<u64, Poll>,
    pending: Option<Request>,
    graphql_pending: BTreeMap<u64, Request>,
    graphql_outstanding: BTreeSet<String>,
    graphql_rest_only: BTreeSet<u64>,
    graphql_permitted_at: Instant,
    rest_permitted_at: Instant,
    discard_sequence: Option<u64>,
    sequence: u64,
    permitted_at: Instant,
    waiting: Option<WaitTiming>,
    failures: u32,
    rate_remaining: Option<u64>,
    rate_reset: Option<u64>,
    errors: BTreeMap<Option<u64>, String>,
}

impl LiveState {
    pub fn new(now: Clock) -> Self {
        Self {
            account: None,
            resource_plan: false,
            session: session_key(),
            resource_jobs: Vec::new(),
            durable: None,
            resource_errors: BTreeMap::new(),
            outstanding: BTreeSet::new(),
            events_disabled: BTreeSet::new(),
            supplement_due: after(now.monotonic, Duration::from_secs(900)),
            last_dispatch: now.monotonic,
            discovery: Discovery::Account,
            catalog: BTreeMap::new(),
            polls: BTreeMap::new(),
            pending: None,
            graphql_pending: BTreeMap::new(),
            graphql_outstanding: BTreeSet::new(),
            graphql_rest_only: BTreeSet::new(),
            graphql_permitted_at: now.monotonic,
            rest_permitted_at: now.monotonic,
            discard_sequence: None,
            sequence: 0,
            permitted_at: now.monotonic,
            waiting: None,
            failures: 0,
            rate_remaining: None,
            rate_reset: None,
            errors: BTreeMap::new(),
        }
    }

    /// Production plan; legacy `new` intentionally remains Events-only.
    pub fn for_app(now: Clock) -> Self {
        Self {
            resource_plan: true,
            ..Self::new(now)
        }
    }

    /// Mark a coverage gap (for example source resume), without restoring a persisted ETag.
    pub fn rebase_all_resource_streams(&mut self) {
        self.durable = None;
        self.graphql_pending.clear();
        if let Some(request) = &self.pending
            && request.resource_context().is_some()
        {
            self.discard_sequence = Some(request.sequence);
        }
        for job in &mut self.resource_jobs {
            job.rebase();
        }
    }

    pub fn ack_resource(&mut self, token: &str, now: Clock) -> bool {
        let Some(pending) = &self.durable else {
            return false;
        };
        if pending.snapshot.token != token {
            return false;
        }
        let Some(job) = self.resource_jobs.iter_mut().find(|job| {
            job.scope == pending.snapshot.scope && job.kind == pending.snapshot.kind && job.watched
        }) else {
            return false;
        };
        let pending = self.durable.take().expect("checked durable snapshot");
        job.cache = pending.pages;
        // Storage acknowledgment paces the next request, but is not a new sample.
        // A long storage interruption must leave the next fresh cycle quiet even
        // though moving due/last_finished below hides it from dispatch gap checks.
        job.warm = now.monotonic <= after(pending.sampled_at, Duration::from_secs(900));
        job.recovery_until = None;
        job.page = 1;
        job.staged.clear();
        job.last_finished = Some(now.monotonic);
        job.due = now.monotonic;
        true
    }

    /// Stop applying unwatched event replies, but keep draining them for transport accounting.
    pub fn reconcile_collection(&mut self, filters: &Filters) {
        self.graphql_pending.retain(|_, request| {
            request.resource_context().is_some_and(|(scope, _)| {
                filters.repository_watched(scope.repository_id, &scope.repository_name)
            })
        });
        for (&id, poll) in &mut self.polls {
            if !filters.repository_watched(id, &poll.name.0) {
                if let Some(request) = &self.pending
                    && request.repository_id() == Some(id)
                {
                    // Latch by request identity: re-watching cannot resurrect this reply.
                    self.discard_sequence = Some(request.sequence);
                }
                poll.page = 1;
                poll.pending_etag = None;
            }
        }
        for job in &mut self.resource_jobs {
            let watched =
                filters.repository_watched(job.scope.repository_id, &job.scope.repository_name);
            if !watched {
                job.rebase();
                if self
                    .durable
                    .as_ref()
                    .is_some_and(|p| p.snapshot.scope == job.scope)
                {
                    self.durable = None;
                }
            }
            job.watched = watched;
        }
    }

    /// Cancel collection without clearing repository suspensions or conditional caches.
    pub fn pause(&mut self) {
        self.rebase_all_resource_streams();
        self.pending = None;
        self.discard_sequence = None;
        for poll in self.polls.values_mut() {
            poll.page = 1;
            poll.pending_etag = None;
        }
    }

    /// Explicit refresh permits retrying blocked repositories, but never bypasses global deadlines.
    pub fn refresh(&mut self) {
        self.durable = None;
        self.graphql_pending.clear();
        self.graphql_rest_only.clear();
        self.resource_errors.clear();
        for id in std::mem::take(&mut self.events_disabled) {
            self.errors.remove(&Some(id));
        }
        for job in &mut self.resource_jobs {
            if job.blocked {
                job.rebase();
            }
            job.blocked = false;
            job.page = 1;
            job.staged.clear();
        }
        self.pending = None;
        self.discard_sequence = None;
        self.discovery = Discovery::Account;
        self.catalog.clear();
        for (id, poll) in &mut self.polls {
            if poll.blocked.take().is_some() {
                self.errors.remove(&Some(*id));
            }
        }
    }

    pub fn clear_cache_and_refresh(&mut self) {
        self.refresh();
        self.rebase_all_resource_streams();
        for job in &mut self.resource_jobs {
            job.cache.clear();
        }
        for poll in self.polls.values_mut() {
            poll.etag = None;
            poll.pending_etag = None;
            poll.page = 1;
        }
    }

    pub fn problem(&self) -> Option<String> {
        self.errors
            .values()
            .chain(self.resource_errors.values())
            .next()
            .map(|message| {
                if self.errors.len() + self.resource_errors.len() == 1 {
                    message.clone()
                } else {
                    format!(
                        "{} source errors. {message}",
                        self.errors.len() + self.resource_errors.len()
                    )
                }
            })
    }

    /// Repository ID, safe repository name, and suspension reason; no response payloads.
    pub fn blocked_repositories(&self) -> Vec<(u64, &str, &str)> {
        self.polls
            .iter()
            .filter_map(|(&id, poll)| {
                poll.blocked
                    .map(|reason| (id, poll.name.0.as_str(), reason))
            })
            .collect()
    }

    /// Read-only request metadata. Does not schedule work or expose ETag values.
    pub fn inflight_endpoint(&self) -> Option<&str> {
        if !self.graphql_pending.is_empty() {
            return Some("/graphql (branch inventories)");
        }
        self.pending
            .as_ref()
            .map(|request| request.endpoint.as_str())
    }

    pub fn polling_diagnostics(&self, now: Clock) -> Vec<String> {
        let remaining = self
            .rate_remaining
            .map_or_else(|| "unknown".into(), |n| n.to_string());
        let reset = self
            .rate_reset
            .map_or_else(|| "unknown".into(), |n| n.to_string());
        vec![
            format!(
                "Global dispatch gate: {} ms · GitHub budget remaining: {remaining}",
                self.permitted_at
                    .saturating_duration_since(now.monotonic)
                    .as_millis()
            ),
            format!(
                "Budget reset (Unix seconds): {reset} (REST core) · REST primary gate: {} ms · GraphQL primary gate: {} ms · server and stream intervals may delay requests further",
                self.rest_permitted_at
                    .saturating_duration_since(now.monotonic)
                    .as_millis(),
                self.graphql_permitted_at
                    .saturating_duration_since(now.monotonic)
                    .as_millis()
            ),
            format!(
                "Resource streams: {} · watched: {} · suspended streams: {}",
                self.resource_jobs.len(),
                self.resource_jobs.iter().filter(|job| job.watched).count(),
                self.resource_jobs
                    .iter()
                    .filter(|job| {
                        job.blocked
                            || self
                                .polls
                                .get(&job.scope.repository_id)
                                .is_some_and(|poll| poll.blocked.is_some())
                    })
                    .count()
            ),
        ]
    }

    pub fn debug_summary(&self, now: Clock) -> String {
        let inflight = self.pending.as_ref().map_or_else(
            || {
                if self.graphql_pending.is_empty() {
                    "none".to_owned()
                } else {
                    format!(
                        "POST /graphql ({} branch samples reserved)",
                        self.graphql_pending.len()
                    )
                }
            },
            |request| format!("{:?} {}", request.kind, request.endpoint),
        );
        let blocked = self
            .polls
            .values()
            .filter(|poll| poll.blocked.is_some())
            .count();
        let paginating = self
            .polls
            .values()
            .filter(|poll| poll.blocked.is_none() && poll.page > 1)
            .count();
        let cached = self
            .polls
            .values()
            .filter(|poll| poll.etag.is_some())
            .count();
        let retry = if self.failures == 0 {
            0
        } else {
            (60_u64 * 2_u64.pow(self.failures.min(5) - 1)).min(900)
        };
        format!(
            "status: {}\ninflight: {inflight}\nrepositories: {} queued: {} paginating: {paginating} blocked: {blocked}\nnext_global_delay_ms: {} rate_remaining: {:?} rate_reset_unix: {:?}\nnext_rest_delay_ms: {} next_graphql_delay_ms: {}\ncached_etags: {cached} retry_interval_secs: {retry}",
            self.status(),
            self.polls.len(),
            self.polls.len() - blocked,
            self.permitted_at
                .saturating_duration_since(now.monotonic)
                .as_millis(),
            self.rate_remaining,
            self.rate_reset,
            self.rest_permitted_at
                .saturating_duration_since(now.monotonic)
                .as_millis(),
            self.graphql_permitted_at
                .saturating_duration_since(now.monotonic)
                .as_millis(),
        )
    }

    /// Read-only footer feedback. Rendering it never schedules or probes GitHub.
    pub fn waiting_status(
        &self,
        filters: &Filters,
        interval: PollInterval,
        now: Clock,
    ) -> Option<String> {
        if self.pending.is_some() || !self.graphql_pending.is_empty() || self.durable.is_some() {
            return None;
        }
        let timing = self.waiting?;
        let resume_at = match self.discovery {
            Discovery::Stopped => return None,
            Discovery::Account | Discovery::Repositories(_) => {
                self.permitted_at.max(self.rest_permitted_at)
            }
            Discovery::Complete => self.permitted_at.max(
                self.polls
                    .iter()
                    .filter(|(id, poll)| {
                        poll.blocked.is_none() && filters.repository_watched(**id, &poll.name.0)
                    })
                    .filter(|(id, _)| !self.events_disabled.contains(id))
                    .map(|(_, poll)| {
                        poll.due_at(if self.resource_plan {
                            PollInterval(u64::from(interval).max(900))
                        } else {
                            interval
                        })
                        .max(self.rest_permitted_at)
                    })
                    .chain(
                        self.resource_jobs
                            .iter()
                            .filter(|job| {
                                job.watched
                                    && !job.blocked
                                    && self
                                        .polls
                                        .get(&job.scope.repository_id)
                                        .is_some_and(|p| p.blocked.is_none())
                            })
                            .map(|job| {
                                let budget_gate = if job.kind == ResourceKind::Branches
                                    && job.page == 1
                                    && !self.graphql_rest_only.contains(&job.scope.repository_id)
                                {
                                    self.rest_permitted_at.min(self.graphql_permitted_at)
                                } else {
                                    self.rest_permitted_at
                                };
                                job.due_at(interval).max(budget_gate)
                            }),
                    )
                    .min()?,
            ),
        };
        if now.monotonic >= resume_at {
            return None;
        }
        Some(match timing {
            WaitTiming::Unknown => "Waiting for GitHub".to_owned(),
            WaitTiming::Known => {
                let seconds = resume_at
                    .duration_since(now.monotonic)
                    .as_nanos()
                    .div_ceil(1_000_000_000);
                format!("Resuming in {:02}:{:02}", seconds / 60, seconds % 60)
            }
        })
    }

    pub fn catalog_ready(&self) -> bool {
        matches!(self.discovery, Discovery::Complete)
    }

    pub fn status(&self) -> String {
        match self.discovery {
            Discovery::Account => "Checking GitHub account; waiting if rate-limited".to_owned(),
            Discovery::Repositories(page) => format!("Discovering repositories · page {page}"),
            Discovery::Stopped => "Discovery stopped; review the error and refresh".to_owned(),
            Discovery::Complete => format!(
                "{} accessible repositories · bounded polling",
                self.polls.len()
            ),
        }
    }

    pub fn next_request(
        &mut self,
        filters: &Filters,
        interval: PollInterval,
        now: Clock,
    ) -> Option<Request> {
        self.select_request(filters, interval, now, false)
    }

    /// Production selection may use GraphQL branches while REST's primary budget waits.
    /// The caller must convert eligible branch requests with batch_branches before transport.
    pub fn next_collection_request(
        &mut self,
        filters: &Filters,
        interval: PollInterval,
        now: Clock,
    ) -> Option<Request> {
        self.select_request(filters, interval, now, true)
    }

    fn select_request(
        &mut self,
        filters: &Filters,
        interval: PollInterval,
        now: Clock,
        allow_graphql: bool,
    ) -> Option<Request> {
        self.reconcile_collection(filters);
        let rest_ready = now.monotonic >= self.rest_permitted_at;
        if !rest_ready && !allow_graphql {
            return None;
        }
        if self.pending.is_some()
            || !self.graphql_pending.is_empty()
            || self.durable.is_some()
            || now.monotonic < self.permitted_at
        {
            return None;
        }
        // A short failed cycle may retain its committed comparison, but actual
        // retry dispatch (not predicted backoff) must respect its original cutoff.
        // Other streams can reset last_dispatch; they cannot renew this coverage.
        for job in &mut self.resource_jobs {
            if job
                .recovery_until
                .is_some_and(|until| now.monotonic >= until)
            {
                job.rebase();
            }
        }
        // A stream can be overdue for many rounds while other streams keep
        // collecting. Only treat lateness as a gap when dispatch itself stopped;
        // the per-stream deadline still allows deliberate slow/server intervals.
        if now.monotonic > after(self.last_dispatch, Duration::from_secs(900)) {
            for job in &mut self.resource_jobs {
                if now.monotonic > after(job.due_at(interval), Duration::from_secs(900)) {
                    job.warm = false;
                }
            }
        }
        if !rest_ready && !matches!(self.discovery, Discovery::Complete) {
            return None;
        }
        let (kind, endpoint, etag) = match self.discovery {
            Discovery::Account => (RequestKind::Account, "/user".to_owned(), None),
            Discovery::Repositories(page) => (
                RequestKind::Repositories(page),
                format!(
                    "/user/repos?per_page=100&page={page}&sort=full_name&affiliation=owner,collaborator,organization_member"
                ),
                None,
            ),
            Discovery::Stopped => return None,
            Discovery::Complete => {
                let resource = self
                    .resource_jobs
                    .iter()
                    .filter(|job| {
                        job.watched
                            && (rest_ready
                                || (allow_graphql
                                    && job.kind == ResourceKind::Branches
                                    && job.page == 1
                                    && now.monotonic >= self.graphql_permitted_at
                                    && !self.graphql_rest_only.contains(&job.scope.repository_id)))
                            && !job.blocked
                            && self
                                .polls
                                .get(&job.scope.repository_id)
                                .is_some_and(|p| p.blocked.is_none())
                            && job.due_at(interval) <= now.monotonic
                    })
                    .min_by_key(|job| (job.page == 1, job.due));
                let event_interval = if self.resource_plan {
                    PollInterval(u64::from(interval).max(900))
                } else {
                    interval
                };
                let event = self
                    .polls
                    .iter()
                    .filter(|(id, poll)| {
                        rest_ready
                            && poll.blocked.is_none()
                            && !self.events_disabled.contains(id)
                            && filters.repository_watched(**id, &poll.name.0)
                            && poll.due_at(event_interval) <= now.monotonic
                    })
                    .min_by_key(|(id, poll)| (poll.due, **id));
                if let Some(job) = resource
                    && (now.monotonic < self.supplement_due || event.is_none())
                {
                    let endpoint = job.kind.endpoint(&job.scope, job.page).ok()?;
                    let etag = job
                        .cache
                        .iter()
                        .find(|p| p.endpoint == endpoint)
                        .and_then(|p| p.etag.clone());
                    (
                        RequestKind::Resource {
                            scope: job.scope.clone(),
                            kind: job.kind,
                            page: job.page,
                        },
                        endpoint,
                        etag,
                    )
                } else {
                    let (&id, poll) = event?;
                    if self.resource_plan {
                        self.supplement_due = after(now.monotonic, Duration::from_secs(900));
                    }
                    (
                        RequestKind::Events {
                            id,
                            page: poll.page,
                        },
                        format!(
                            "/repos/{}/events?per_page=100&page={}",
                            poll.name.0, poll.page
                        ),
                        if poll.page == 1 {
                            poll.etag.clone()
                        } else {
                            None
                        },
                    )
                }
            }
        };
        self.last_dispatch = now.monotonic;
        self.sequence = self.sequence.wrapping_add(1);
        let request = Request {
            kind,
            endpoint,
            etag,
            sequence: self.sequence,
            session: self.session.clone(),
        };
        self.permitted_at = after(now.monotonic, Duration::from_secs(1));
        self.outstanding.insert(request.sequence);
        self.pending = Some(request.clone());
        Some(request)
    }

    /// Convert a selected branch request into one physical, bounded GraphQL dispatch.
    /// Reserved members cannot be selected by normal polling, and are invalidated on unwatch.
    pub fn batch_branches(
        &mut self,
        first: &Request,
        interval: PollInterval,
        now: Clock,
    ) -> Option<super::graphql::Dispatch> {
        if self.pending.as_ref() != Some(first) || now.monotonic < self.graphql_permitted_at {
            return None;
        }
        let RequestKind::Resource {
            scope,
            kind: ResourceKind::Branches,
            page: 1,
        } = &first.kind
        else {
            return None;
        };
        if self.graphql_rest_only.contains(&scope.repository_id) {
            return None;
        }
        let mut candidates: Vec<_> = self
            .resource_jobs
            .iter()
            .filter(|job| {
                job.kind == ResourceKind::Branches
                    && job.page == 1
                    && job.watched
                    && !job.blocked
                    && job.scope != *scope
                    && !self.graphql_rest_only.contains(&job.scope.repository_id)
                    && self
                        .polls
                        .get(&job.scope.repository_id)
                        .is_some_and(|p| p.blocked.is_none())
                    && job.due_at(interval) <= now.monotonic
            })
            .collect();
        candidates.sort_by_key(|job| (job.due, job.scope.repository_id));
        let mut members = vec![first.clone()];
        for job in candidates.into_iter().take(super::graphql::MAX_MEMBERS - 1) {
            self.sequence = self.sequence.wrapping_add(1);
            members.push(Request {
                endpoint: job.kind.endpoint(&job.scope, 1).ok()?,
                etag: None,
                sequence: self.sequence,
                session: self.session.clone(),
                kind: RequestKind::Resource {
                    scope: job.scope.clone(),
                    kind: job.kind,
                    page: 1,
                },
            });
        }
        self.pending = None;
        self.outstanding.remove(&first.sequence);
        self.graphql_pending
            .extend(members.iter().map(|r| (r.sequence, r.clone())));
        let dispatch = super::graphql::Dispatch::new(members);
        self.graphql_outstanding.insert(dispatch.key());
        Some(dispatch)
    }

    /// GraphQL and REST primary budgets are distinct. Secondary backoff is shared.
    /// Account a physical reply once, even after cancellation; never fabricate per-alias HTTP.
    pub fn account_graphql_response(
        &mut self,
        dispatch: &super::graphql::Dispatch,
        response: Option<&Response>,
        now: Clock,
    ) {
        if !self.graphql_outstanding.remove(&dispatch.key()) {
            return;
        }
        self.permitted_at = self
            .permitted_at
            .max(after(now.monotonic, Duration::from_secs(1)));
        let root = response.and_then(|r| serde_json::from_slice::<serde_json::Value>(&r.body).ok());
        let application_limited = root
            .as_ref()
            .and_then(|v| v.get("errors"))
            .and_then(serde_json::Value::as_array)
            .is_some_and(|errors| errors.iter().any(super::graphql::is_rate_limit_error));
        let rate = root.as_ref().and_then(|v| v.pointer("/data/rateLimit"));
        let remaining = response
            .and_then(|r| r.header("x-ratelimit-remaining"))
            .and_then(|s| s.parse().ok())
            .or_else(|| {
                rate.and_then(|r| r.get("remaining"))
                    .and_then(serde_json::Value::as_u64)
            });
        let reset = response
            .and_then(|r| r.header("x-ratelimit-reset"))
            .and_then(|s| s.parse().ok())
            .or_else(|| {
                rate.and_then(|r| r.get("resetAt"))
                    .and_then(serde_json::Value::as_str)
                    .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
                    .and_then(|t| u64::try_from(t.timestamp()).ok())
            });
        // Only actual point exhaustion identifies a primary limit. Explicit secondary
        // signals still apply to both transports, even when the primary budget is empty.
        let explicit_secondary = root
            .as_ref()
            .and_then(|v| v.get("errors"))
            .and_then(serde_json::Value::as_array)
            .is_some_and(|errors| {
                errors.iter().any(|error| {
                    error
                        .get("message")
                        .and_then(serde_json::Value::as_str)
                        .is_some_and(|message| {
                            let message = message.to_ascii_lowercase();
                            message.contains("secondary") || message.contains("abuse")
                        })
                })
            });
        let retry = response.map_or(Duration::ZERO, |r| retry_after(r, now.wall));
        let retry_signaled = response
            .and_then(|r| r.header("retry-after"))
            .is_some_and(|value| {
                value.parse::<u64>().is_ok() || httpdate::parse_http_date(value).is_ok()
            });
        let primary_limited =
            remaining == Some(0) && reset.is_some() && !explicit_secondary && !retry_signaled;
        if response.is_none_or(|r| (500..=599).contains(&r.status) || r.status == 429)
            || (application_limited && !primary_limited)
        {
            self.failures = self.failures.saturating_add(1);
            let seconds = (60_u64 * 2_u64.pow(self.failures.min(5) - 1)).min(900);
            self.permitted_at = self
                .permitted_at
                .max(after(now.monotonic, Duration::from_secs(seconds)));
            self.waiting.get_or_insert(WaitTiming::Known);
        }
        let Some(response) = response else {
            return;
        };
        let cost = rate
            .and_then(|r| r.get("cost"))
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(1)
            .max(1);
        // Remaining is points, not HTTP requests. Pace a query by its measured cost.
        let queries_remaining = remaining.map(|points| points / cost);
        let delay = if queries_remaining == Some(0) && reset.is_none() {
            Duration::from_secs(3600)
        } else {
            budget_delay(queries_remaining, reset, now.wall)
        };
        self.graphql_permitted_at = self.graphql_permitted_at.max(after(now.monotonic, delay));
        let secondary = retry.max(
            if response.status == 429 || (response.status == 403 && remaining != Some(0)) {
                Duration::from_secs(60)
            } else {
                Duration::ZERO
            },
        );
        self.permitted_at = self.permitted_at.max(after(now.monotonic, secondary));
        if application_limited && retry.is_zero() {
            self.waiting = Some(if primary_limited && reset.is_some() {
                WaitTiming::Known
            } else {
                WaitTiming::Unknown
            });
        }
    }

    pub fn resource_commit_pending(&self) -> bool {
        self.durable.is_some()
    }

    /// Called only after the complete physical response is archived. One member at a time
    /// retains the existing durable-ack gate without making unrelated streams atomic.
    pub fn finish_graphql_member(
        &mut self,
        request: Request,
        result: Result<Vec<ResourceRecord>, super::graphql::MemberError>,
        now: Clock,
        received_at: Clock,
    ) -> Completion {
        if self.durable.is_some() {
            return Completion::Ignored;
        }
        if self.graphql_pending.remove(&request.sequence).as_ref() != Some(&request) {
            return Completion::Ignored;
        }
        let Some((scope, kind)) = request.resource_context() else {
            return Completion::Ignored;
        };
        let Some(index) = self
            .resource_jobs
            .iter()
            .position(|job| job.scope == scope && job.kind == kind && job.watched)
        else {
            return Completion::Ignored;
        };
        match result {
            Ok(records) => self.finish_resource_page(
                &request,
                index,
                ResourcePage {
                    endpoint: request.endpoint.clone(),
                    etag: None,
                    records,
                    has_next: false,
                },
                now,
                received_at,
            ),
            Err(
                error @ (super::graphql::MemberError::Transient
                | super::graphql::MemberError::Unavailable),
            ) => {
                let preserve = matches!(error, super::graphql::MemberError::Transient)
                    .then(|| after(self.last_dispatch, Duration::from_secs(900)));
                self.resource_error(
                    &request,
                    "GitHub GraphQL request failed; retrying with backoff.",
                    self.permitted_at,
                    now,
                    preserve,
                );
                Completion::Ignored
            }
            Err(error) => {
                // No incomplete GraphQL inventory is ever applied. Retry the full stream
                // via native REST, including normal pagination and permission diagnostics.
                self.graphql_rest_only.insert(scope.repository_id);
                if error != super::graphql::MemberError::Incomplete {
                    self.resource_jobs[index].rebase();
                }
                self.resource_jobs[index].due = now.monotonic;
                Completion::Ignored
            }
        }
    }

    /// Legacy boolean adapter. Production callers must use finish_batch and acknowledge storage.
    pub fn finish(
        &mut self,
        request: Request,
        result: Result<Response, Error>,
        feed: &mut Feed,
        now: Clock,
    ) -> bool {
        !matches!(
            self.finish_batch(request, result, feed, now),
            Completion::Ignored
        )
    }

    pub fn finish_batch(
        &mut self,
        request: Request,
        result: Result<Response, Error>,
        feed: &mut Feed,
        now: Clock,
    ) -> Completion {
        self.finish_batch_received_at(request, result, feed, now, now)
    }

    /// Finish a queued reply without treating storage recovery as sample receipt.
    /// Current time still governs quota, retries and scheduling; receipt time only
    /// timestamps resource samples and determines their age at durable ack.
    pub fn finish_batch_received_at(
        &mut self,
        request: Request,
        result: Result<Response, Error>,
        feed: &mut Feed,
        now: Clock,
        received_at: Clock,
    ) -> Completion {
        // Even cancelled replies consume shared transport budget. Never apply stale payloads.
        if request.session != self.session {
            return Completion::Ignored;
        }
        // Keep the historical Events-only cancellation contract for library callers.
        if !self.resource_plan && self.pending.as_ref() != Some(&request) {
            self.outstanding.remove(&request.sequence);
            return Completion::Ignored;
        }
        if self.outstanding.remove(&request.sequence)
            && let Ok(response) = &result
        {
            self.account_response(response, now);
        }
        if self.pending.as_ref() != Some(&request) {
            return Completion::Ignored;
        }
        self.pending = None;
        let discard = self.discard_sequence.take() == Some(request.sequence);
        if discard && request.resource_context().is_some() {
            return Completion::Ignored;
        }
        let response = match result {
            Ok(response) => response,
            Err(error) => {
                self.fail(
                    &request,
                    &format!("{error}. Check token configuration and connectivity."),
                    Duration::ZERO,
                    now,
                );
                return Completion::Ignored;
            }
        };
        if self.resource_plan
            && response.status == 403
            && request.is_event_feed()
            && self.rate_remaining != Some(0)
            && retry_after(&response, now.wall).is_zero()
            && permission_denied(&response)
            && let Some(id) = request.repository_id()
        {
            self.events_disabled.insert(id);
            self.errors.insert(Some(id), "GitHub HTTP 403. Events stream suspended until explicit refresh; check permissions/SSO.".to_owned());
            return Completion::Ignored;
        }
        if response.status == 451
            && let Some(id) = request.repository_id()
            && let Some(poll) = self.polls.get_mut(&id)
        {
            let reason = "GitHub HTTP 451 (UnavailableForLegalReasons). Repository polling suspended until explicit refresh.";
            poll.blocked = Some(reason);
            poll.page = 1;
            poll.pending_etag = None;
            self.errors.insert(Some(id), reason.to_owned());
            for job in &mut self.resource_jobs {
                if job.scope.repository_id == id {
                    job.rebase();
                }
            }
            return Completion::Ignored;
        }
        if request.resource_context().is_some() {
            return self.finish_resource(&request, &response, now, received_at);
        }
        let valid_status = response.status == 200
            || (response.status == 304
                && matches!(request.kind, RequestKind::Events { page: 1, .. }));
        if !valid_status {
            let hint = match response.status {
                401 => "Replace the GitHub token and restart; check token expiration.",
                403 => "Check token permissions/SSO or wait for the rate limit.",
                404 => "Repository may be unavailable; refresh repository discovery.",
                429 => "GitHub rate limit; requests are paused.",
                451 => "UnavailableForLegalReasons; GitHub access is legally restricted.",
                _ => "GitHub request failed; retrying with backoff.",
            };
            self.fail(
                &request,
                &format!("GitHub HTTP {}. {hint}", response.status),
                retry_after(&response, now.wall),
                now,
            );
            return Completion::Ignored;
        }
        if discard {
            if let RequestKind::Events { id, .. } = request.kind
                && let Some(poll) = self.polls.get_mut(&id)
            {
                poll.page = 1;
                poll.pending_etag = None;
            }
            return Completion::Ignored;
        }
        match self.apply(&request, &response, feed, now) {
            Ok(()) => {
                self.failures = 0;
                self.errors.remove(&request.kind.error_key());
                Completion::AppliedQuietly
            }
            Err(message) => {
                self.fail(&request, message, Duration::ZERO, now);
                Completion::Ignored
            }
        }
    }

    /// Account for a discarded transport reply without applying its payload.
    /// Outstanding identities survive pause/refresh; unrelated pending work is untouched.
    pub fn account_discarded_response(
        &mut self,
        request: &Request,
        response: Option<&Response>,
        now: Clock,
    ) {
        if request.session != self.session || !self.outstanding.remove(&request.sequence) {
            return;
        }
        self.permitted_at = self
            .permitted_at
            .max(after(now.monotonic, Duration::from_secs(1)));
        if let Some(response) = response {
            self.account_response(response, now);
        }
        if self.pending.as_ref() != Some(request) {
            return;
        }
        self.pending = None;
        if self.discard_sequence == Some(request.sequence) {
            self.discard_sequence = None;
        }
        match &request.kind {
            RequestKind::Resource { scope, kind, .. } => {
                if let Some(job) = self
                    .resource_jobs
                    .iter_mut()
                    .find(|job| job.scope == *scope && job.kind == *kind)
                {
                    job.rebase();
                }
            }
            RequestKind::Events { id, .. } => {
                if let Some(poll) = self.polls.get_mut(id) {
                    poll.page = 1;
                    poll.pending_etag = None;
                }
            }
            _ => {}
        }
    }

    fn account_response(&mut self, response: &Response, now: Clock) {
        self.update_budget(response, now);
        let retry = retry_after(response, now.wall);
        let conservative = if response.status == 429
            || (response.status == 403
                && self.rate_remaining != Some(0)
                && !permission_denied(response))
        {
            Duration::from_secs(60)
        } else {
            Duration::ZERO
        };
        let primary = budget_delay(self.rate_remaining, self.rate_reset, now.wall);
        self.rest_permitted_at = self.rest_permitted_at.max(after(now.monotonic, primary));
        let secondary = retry.max(conservative);
        let delay = primary.max(secondary);
        self.permitted_at = self.permitted_at.max(after(now.monotonic, secondary));
        self.waiting = if retry.is_zero()
            && ((self.rate_remaining == Some(0) && self.rate_reset.is_none())
                || (matches!(response.status, 403 | 429)
                    && (self.rate_remaining != Some(0) || self.rate_reset.is_none())))
        {
            Some(WaitTiming::Unknown)
        } else if delay > Duration::from_secs(1) {
            Some(WaitTiming::Known)
        } else {
            None
        };
    }

    fn apply(
        &mut self,
        request: &Request,
        response: &Response,
        feed: &mut Feed,
        now: Clock,
    ) -> Result<(), &'static str> {
        match request.kind.clone() {
            RequestKind::Account => {
                let account: Actor = serde_json::from_slice(&response.body)
                    .map_err(|_| "Invalid GitHub account response")?;
                if account.id == 0 || account.login.trim().is_empty() {
                    return Err("Invalid GitHub account identity");
                }
                if self.account.as_ref().is_some_and(|previous| {
                    previous.id != account.id
                        || (self.resource_plan && previous.login != account.login)
                }) {
                    *feed = Feed::default();
                    self.polls.clear();
                    self.events_disabled.clear();
                    self.resource_jobs.clear();
                    self.resource_errors.clear();
                    self.durable = None;
                    self.errors.clear();
                }
                self.account = Some(account);
                self.catalog.clear();
                self.discovery = Discovery::Repositories(1);
            }
            RequestKind::Repositories(page) => {
                let repositories: Vec<Repository> = serde_json::from_slice(&response.body)
                    .map_err(|_| "Invalid GitHub repository list")?;
                for repo in &repositories {
                    if repo.id == 0 {
                        return Err("Invalid GitHub repository identity");
                    }
                    RepoName::parse(&repo.full_name)?;
                }
                self.catalog
                    .extend(repositories.into_iter().map(|repo| (repo.id, repo)));
                if has_next(response) {
                    if page >= 100 {
                        self.discovery = Discovery::Stopped;
                        self.catalog.clear();
                        return Err(
                            "Repository discovery exceeds 100 pages; incomplete catalog was not applied",
                        );
                    }
                    self.discovery = Discovery::Repositories(page + 1);
                } else {
                    let mut previous = std::mem::take(&mut self.polls);
                    for repo in self.catalog.values() {
                        let name = RepoName::parse(&repo.full_name)?;
                        let mut poll = previous.remove(&repo.id).unwrap_or(Poll {
                            name: name.clone(),
                            page: 1,
                            etag: None,
                            pending_etag: None,
                            due: now.monotonic,
                            last_finished: None,
                            server_interval: Duration::from_secs(60),
                            blocked: None,
                        });
                        if poll.name != name {
                            poll.etag = None;
                            poll.pending_etag = None;
                            poll.page = 1;
                        }
                        poll.name = name;
                        self.polls.insert(repo.id, poll);
                    }
                    if self.resource_plan {
                        self.sync_resource_jobs(now);
                    }
                    feed.set_repositories(self.catalog.values().cloned().collect());
                    self.errors
                        .retain(|key, _| key.is_none_or(|id| self.polls.contains_key(&id)));
                    self.discovery = Discovery::Complete;
                }
            }
            RequestKind::Resource { .. } => unreachable!("resource completion handled separately"),
            RequestKind::Events { id, page } => {
                let events = if response.status == 304 {
                    Vec::new()
                } else {
                    let raw: Vec<serde_json::Value> = serde_json::from_slice(&response.body)
                        .map_err(|_| "Invalid GitHub event list")?;
                    let events = raw
                        .into_iter()
                        .map(FeedEvent::from_value)
                        .collect::<Result<Vec<_>, _>>()
                        .map_err(|_| "Invalid GitHub event envelope; batch not cached")?;
                    if events.iter().any(|event| event.repository_id() != id) {
                        return Err("Repository identity changed; refresh repository discovery");
                    }
                    events
                };
                let poll = self
                    .polls
                    .get_mut(&id)
                    .ok_or("Unknown repository response")?;
                if let Some(seconds) = response
                    .header("x-poll-interval")
                    .and_then(|value| value.parse::<u64>().ok())
                    .filter(|seconds| *seconds > 0)
                {
                    poll.server_interval = Duration::from_secs(seconds);
                }
                if page == 1 && response.status == 200 {
                    poll.pending_etag = response.header("etag").map(str::to_owned);
                }
                feed.ingest(events, EventOrigin::Live);
                if response.status == 200 && has_next(response) && page < 3 {
                    poll.page += 1;
                    poll.due = now.monotonic;
                } else {
                    if response.status == 200 {
                        poll.etag = poll.pending_etag.take();
                    }
                    poll.page = 1;
                    poll.last_finished = Some(now.monotonic);
                    poll.due = after(now.monotonic, poll.server_interval);
                }
            }
        }
        Ok(())
    }

    fn sync_resource_jobs(&mut self, now: Clock) {
        let Some(account) = &self.account else { return };
        // Move each job once into an exact-identity index. Repeated Vec::remove
        // shifts the remaining jobs quadratically on large catalog refreshes.
        let mut old: HashMap<_, _> = std::mem::take(&mut self.resource_jobs)
            .into_iter()
            .map(|job| ((job.scope.clone(), job.kind), job))
            .collect();
        for repo in self.catalog.values() {
            let Ok(scope) = ResourceScope::new("github.com", account.id, repo.id, &repo.full_name)
            else {
                continue;
            };
            for kind in ResourceKind::ALL {
                // Only catalog/kind traversal sets dispatch order, never map iteration.
                let job = old
                    .remove(&(scope.clone(), kind))
                    .unwrap_or_else(|| ResourceJob {
                        scope: scope.clone(),
                        kind,
                        page: 1,
                        cache: Vec::new(),
                        staged: Vec::new(),
                        warm: false,
                        recovery_until: None,
                        watched: true,
                        blocked: false,
                        due: now.monotonic,
                        last_finished: None,
                        server_interval: Duration::ZERO,
                    });
                self.resource_jobs.push(job);
            }
        }
        self.resource_errors
            .retain(|(id, _), _| self.catalog.contains_key(id));
    }

    fn resource_error(
        &mut self,
        request: &Request,
        message: &str,
        deadline: Instant,
        now: Clock,
        preserve_until: Option<Instant>,
    ) {
        if let Some((scope, kind)) = request.resource_context() {
            self.resource_errors.insert(
                (scope.repository_id, resource_index(kind)),
                message.to_owned(),
            );
            if let Some(job) = self
                .resource_jobs
                .iter_mut()
                .find(|job| job.scope == scope && job.kind == kind)
            {
                let recovery_until = preserve_until
                    .map(|until| job.recovery_until.map_or(until, |prior| prior.min(until)))
                    .filter(|until| job.warm && deadline < *until);
                if let Some(until) = recovery_until {
                    // Discard staging without renewing the first retry's coverage.
                    job.discard_cycle();
                    job.recovery_until = Some(until);
                } else {
                    job.rebase();
                }
                job.last_finished = Some(now.monotonic);
                // Failed cycles yield to healthy jobs even at the global retry deadline.
                job.due = after(deadline, Duration::from_secs(1));
            }
        }
    }

    fn finish_resource(
        &mut self,
        request: &Request,
        response: &Response,
        now: Clock,
        received_at: Clock,
    ) -> Completion {
        let RequestKind::Resource { scope, kind, .. } = &request.kind else {
            return Completion::Ignored;
        };
        let Some(index) = self
            .resource_jobs
            .iter()
            .position(|job| job.scope == *scope && job.kind == *kind && job.watched)
        else {
            return Completion::Ignored;
        };
        // Only explicit permission evidence makes a 403 capability-local.
        if response.status == 404
            || (response.status == 403
                && self.rate_remaining != Some(0)
                && retry_after(response, now.wall).is_zero()
                && permission_denied(response))
        {
            self.resource_jobs[index].blocked = true;
            self.resource_error(request, "GitHub resource unavailable. Stream suspended until explicit refresh; check permissions/SSO.", now.monotonic, now, None);
            return Completion::Ignored;
        }
        if !matches!(response.status, 200 | 304) {
            self.fail_with_resource_recovery(
                request,
                &format!(
                    "GitHub HTTP {}. Resource request failed; retrying with backoff.",
                    response.status
                ),
                retry_after(response, now.wall),
                now,
                (500..=599).contains(&response.status),
            );
            return Completion::Ignored;
        }
        if let Some(seconds) = response
            .header("x-poll-interval")
            .and_then(|value| value.parse::<u64>().ok())
            .filter(|seconds| *seconds > 0)
        {
            self.resource_jobs[index].server_interval = Duration::from_secs(seconds);
        }
        let parsed = if response.status == 304 {
            self.resource_jobs[index]
                .cache
                .iter()
                .find(|cached| cached.endpoint == request.endpoint)
                .cloned()
                .map(|mut cached| {
                    if let Some(etag) = response.header("etag") {
                        cached.etag = Some(etag.to_owned());
                    }
                    if response.header("link").is_some() {
                        cached.has_next = has_next(response);
                    }
                    cached
                })
                .ok_or("GitHub resource HTTP 304 without cached page; cycle not applied")
        } else {
            resources::parse(*kind, &response.body)
                .map(|records| ResourcePage {
                    endpoint: request.endpoint.clone(),
                    etag: response.header("etag").map(str::to_owned),
                    records,
                    has_next: has_next(response),
                })
                .map_err(|_| "Invalid GitHub native resource response; cycle not applied")
        };
        let parsed = match parsed {
            Ok(parsed) => parsed,
            Err(message) => {
                self.fail(request, message, Duration::ZERO, now);
                return Completion::Ignored;
            }
        };
        self.finish_resource_page(request, index, parsed, now, received_at)
    }

    fn finish_resource_page(
        &mut self,
        request: &Request,
        index: usize,
        parsed: ResourcePage,
        now: Clock,
        received_at: Clock,
    ) -> Completion {
        let RequestKind::Resource { scope, kind, page } = &request.kind else {
            return Completion::Ignored;
        };
        if *kind == ResourceKind::Branches && *page == 3 && parsed.has_next {
            // This is a stream-local coverage limit, not a transport/rate failure.
            // Keep rejecting the partial inventory without stalling healthy jobs.
            self.resource_error(
                request,
                "GitHub branch inventory exceeds three pages; incomplete inventory not applied",
                after(now.monotonic, Duration::from_secs(60)),
                now,
                None,
            );
            return Completion::Ignored;
        }
        let job = &mut self.resource_jobs[index];
        if *page == 1 {
            job.staged.clear();
        }
        let more = *kind == ResourceKind::Branches && parsed.has_next;
        job.staged.push(parsed);
        self.failures = 0;
        self.resource_errors
            .remove(&(scope.repository_id, resource_index(*kind)));
        if more {
            job.page += 1;
            job.due = now.monotonic;
            return Completion::AppliedQuietly;
        }
        // Pagination is not a point-in-time view: insertions between pages can
        // overlap keys, and any endpoint can return duplicate rows. Reject the
        // entire cycle before it reaches the durable queue; retrying an invalid
        // snapshot there would permanently block all collection.
        let mut keys = BTreeSet::new();
        if job
            .staged
            .iter()
            .flat_map(|page| &page.records)
            .any(|record| !keys.insert(&record.key))
        {
            self.fail(
                request,
                "GitHub resource inventory contains duplicate keys; cycle not applied",
                Duration::ZERO,
                now,
            );
            return Completion::Ignored;
        }
        let snapshot = ResourceSnapshot {
            token: request.request_key(),
            scope: scope.clone(),
            kind: *kind,
            observed_at: chrono::DateTime::<chrono::Utc>::from(received_at.wall)
                .to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
            records: job
                .staged
                .iter()
                .flat_map(|page| page.records.iter().cloned())
                .collect(),
            // A retry can cross its cutoff while in flight, including the final
            // pagination response. Receipt is the sample; later storage queuing
            // must not retroactively invalidate an earlier valid sample.
            baseline: !job.warm
                || job
                    .recovery_until
                    .is_some_and(|until| received_at.monotonic >= until),
        };
        self.durable = Some(DurableSnapshot {
            sampled_at: received_at.monotonic,
            snapshot: snapshot.clone(),
            pages: std::mem::take(&mut job.staged),
        });
        Completion::ResourceSnapshot(snapshot)
    }

    fn update_budget(&mut self, response: &Response, now: Clock) {
        let wall_seconds = now
            .wall
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        if self.rate_reset.is_some_and(|reset| reset < wall_seconds) {
            self.rate_remaining = None;
            self.rate_reset = None;
        }
        if let Some(remaining) = response
            .header("x-ratelimit-remaining")
            .and_then(|value| value.parse().ok())
        {
            self.rate_remaining = Some(remaining);
        } else if response.status != 304 {
            // Missing metadata is not evidence of a replenished budget. A 304 is
            // uncharged; conservatively charge other responses until reset.
            self.rate_remaining = self
                .rate_remaining
                .map(|remaining| remaining.saturating_sub(1));
        }
        if let Some(reset) = response
            .header("x-ratelimit-reset")
            .and_then(|value| value.parse().ok())
        {
            self.rate_reset = Some(reset);
        }
    }

    fn fail(&mut self, request: &Request, message: &str, retry: Duration, now: Clock) {
        self.fail_with_resource_recovery(request, message, retry, now, false);
    }

    fn fail_with_resource_recovery(
        &mut self,
        request: &Request,
        message: &str,
        retry: Duration,
        now: Clock,
        preserve_committed: bool,
    ) {
        self.failures = self.failures.saturating_add(1);
        let seconds = (60_u64 * 2_u64.pow(self.failures.min(5) - 1)).min(900);
        let deadline = after(now.monotonic, retry.max(Duration::from_secs(seconds)));
        self.permitted_at = self.permitted_at.max(deadline);
        self.waiting.get_or_insert(WaitTiming::Known);
        if request.resource_context().is_some() {
            // Include transport/queued-reply stalls and retain an absolute cutoff
            // so later suspension/repeated failures cannot conceal a long gap.
            let recovery_until =
                preserve_committed.then(|| after(self.last_dispatch, Duration::from_secs(900)));
            self.resource_error(request, message, self.permitted_at, now, recovery_until);
        } else {
            self.errors
                .insert(request.kind.error_key(), message.to_owned());
        }
        if let RequestKind::Events { id, .. } = request.kind
            && let Some(poll) = self.polls.get_mut(&id)
        {
            poll.page = 1;
            poll.pending_etag = None;
            poll.due = deadline;
        }
    }
}

// Error text is used only as classification metadata, never surfaced or logged.
fn permission_denied(response: &Response) -> bool {
    let Ok(body) = serde_json::from_slice::<serde_json::Value>(&response.body) else {
        return false;
    };
    let Some(message) = body.get("message").and_then(serde_json::Value::as_str) else {
        return false;
    };
    let message = message.to_ascii_lowercase();
    if ["rate limit", "secondary", "abuse"]
        .iter()
        .any(|term| message.contains(term))
    {
        return false;
    }
    [
        "permission",
        "resource not accessible",
        "saml",
        "sso",
        "requires authentication",
    ]
    .iter()
    .any(|term| message.contains(term))
}

fn resource_index(kind: ResourceKind) -> usize {
    ResourceKind::ALL
        .iter()
        .position(|k| *k == kind)
        .expect("all resource kinds")
}

fn has_next(response: &Response) -> bool {
    response
        .header("link")
        .is_some_and(|value| value.contains("rel=\"next\""))
}

fn retry_after(response: &Response, wall: SystemTime) -> Duration {
    response
        .header("retry-after")
        .and_then(|value| {
            value
                .parse::<u64>()
                .ok()
                .map(Duration::from_secs)
                .or_else(|| {
                    httpdate::parse_http_date(value)
                        .ok()
                        .map(|date| date.duration_since(wall).unwrap_or_default())
                })
        })
        .unwrap_or_default()
}

/// Conservative spacing shared by the app scheduler and opt-in headless check.
pub fn request_delay(response: &Response, wall: SystemTime) -> Duration {
    let remaining = response
        .header("x-ratelimit-remaining")
        .and_then(|value| value.parse::<u64>().ok());
    let reset = response
        .header("x-ratelimit-reset")
        .and_then(|value| value.parse::<u64>().ok());
    budget_delay(remaining, reset, wall).max(retry_after(response, wall))
}

fn budget_delay(remaining: Option<u64>, reset: Option<u64>, wall: SystemTime) -> Duration {
    let now = wall
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let seconds = match (remaining, reset) {
        (Some(0), Some(reset)) => reset.saturating_sub(now).saturating_add(1).max(1),
        (Some(0), None) => 60,
        (Some(remaining), Some(reset)) => reset.saturating_sub(now).div_ceil(remaining).max(1),
        _ => 1,
    };
    Duration::from_secs(seconds)
}

fn after(now: Instant, delay: Duration) -> Instant {
    now.checked_add(delay)
        .unwrap_or_else(|| now + Duration::from_secs(365 * 86_400))
}

#[cfg(test)]
mod resource_job_reuse_tests {
    use super::*;

    fn catalog(state: &mut LiveState, ids: impl IntoIterator<Item = u64>) {
        state.catalog = ids
            .into_iter()
            .map(|id| {
                (
                    id,
                    Repository {
                        id,
                        full_name: format!("org/repo-{id}"),
                    },
                )
            })
            .collect();
    }

    #[test]
    fn reconciliation_moves_whole_jobs_without_resetting_state_or_order() {
        let now = Clock::now();
        let mut state = LiveState::for_app(now);
        state.account = Some(Actor {
            id: 101,
            login: "alice".into(),
        });
        catalog(&mut state, 1..=32);
        state.sync_resource_jobs(now);
        for (i, job) in state.resource_jobs.iter_mut().enumerate() {
            job.page = 2;
            job.cache.push(ResourcePage {
                endpoint: format!("cached-{i}"),
                etag: Some(format!("etag-{i}")),
                records: Vec::new(),
                has_next: true,
            });
            job.staged.push(ResourcePage {
                endpoint: format!("staged-{i}"),
                etag: Some(format!("pending-{i}")),
                records: Vec::new(),
                has_next: false,
            });
            job.warm = i % 2 == 0;
            job.watched = i % 3 == 0;
            job.blocked = i % 5 == 0;
            job.due = after(now.monotonic, Duration::from_secs(i as u64));
            job.last_finished = Some(now.monotonic);
            job.server_interval = Duration::from_secs(600 + i as u64);
        }
        // Match by identity, not prior vector position. Include both lost and new repos.
        state.resource_jobs.reverse();
        let original: Vec<_> = state
            .resource_jobs
            .iter()
            .map(|job| {
                (
                    job.scope.clone(),
                    job.kind,
                    format!("{job:?}"),
                    job.cache.as_ptr(),
                    job.staged.as_ptr(),
                )
            })
            .collect();
        let session = state.session.clone();
        catalog(&mut state, 2..=33);
        state.sync_resource_jobs(now);
        assert_eq!(state.session, session);
        assert_eq!(state.resource_jobs.len(), 32 * ResourceKind::ALL.len());
        for (job, (id, kind)) in state
            .resource_jobs
            .iter()
            .zip((2..=33).flat_map(|id| ResourceKind::ALL.map(|kind| (id, kind))))
        {
            assert_eq!((job.scope.repository_id, job.kind), (id, kind));
            if id == 33 {
                assert_eq!(job.page, 1);
                assert!(job.cache.is_empty() && job.staged.is_empty());
                assert!(!job.warm && job.watched && !job.blocked);
                assert_eq!(job.due, now.monotonic);
                assert_eq!(job.last_finished, None);
                assert_eq!(job.server_interval, Duration::ZERO);
            } else {
                let (_, _, before, cache, staged) = original
                    .iter()
                    .find(|(scope, k, ..)| *scope == job.scope && *k == kind)
                    .unwrap();
                assert_eq!(&format!("{job:?}"), before);
                assert_eq!(job.cache.as_ptr(), *cache);
                assert_eq!(job.staged.as_ptr(), *staged);
            }
        }
    }

    #[test]
    fn catalog_ceiling_reuses_all_seventy_thousand_jobs_in_catalog_order() {
        let now = Clock::now();
        let mut state = LiveState::for_app(now);
        state.account = Some(Actor {
            id: 101,
            login: "alice".into(),
        });
        catalog(&mut state, 1..=10_000);
        state.sync_resource_jobs(now);
        for job in &mut state.resource_jobs {
            job.warm = true;
            job.server_interval = Duration::from_secs(job.scope.repository_id);
        }
        // Exercise both unchanged ordering (the old remove(0) worst case for
        // shifting) and reversed ordering (its worst case for linear searches).
        for reverse in [false, true] {
            if reverse {
                state.resource_jobs.reverse();
            }
            state.sync_resource_jobs(now);
            assert_eq!(state.resource_jobs.len(), 70_000);
            for (job, (id, kind)) in state
                .resource_jobs
                .iter()
                .zip((1..=10_000).flat_map(|id| ResourceKind::ALL.map(|kind| (id, kind))))
            {
                assert_eq!((job.scope.repository_id, job.kind), (id, kind));
                assert!(job.warm);
                assert_eq!(job.server_interval, Duration::from_secs(id));
            }
        }
    }

    #[test]
    fn reconciliation_requires_exact_host_account_repository_name_and_kind() {
        let now = Clock::now();
        for changed_field in 0..5 {
            let mut state = LiveState::for_app(now);
            state.account = Some(Actor {
                id: 101,
                login: "alice".into(),
            });
            catalog(&mut state, [201]);
            state.sync_resource_jobs(now);
            // A single foreign job must not donate its cache to a local stream.
            state.resource_jobs.truncate(1);
            let job = &mut state.resource_jobs[0];
            job.warm = true;
            match changed_field {
                0 => job.scope.host = "other.example".into(),
                1 => job.scope.account_id += 1,
                2 => job.scope.repository_id += 1,
                3 => job.scope.repository_name = "org/renamed".into(),
                4 => job.kind = ResourceKind::Releases,
                _ => unreachable!(),
            }
            state.sync_resource_jobs(now);
            for job in &state.resource_jobs {
                assert_eq!(
                    job.warm,
                    changed_field == 4 && job.kind == ResourceKind::Releases
                );
            }
        }
    }
}
