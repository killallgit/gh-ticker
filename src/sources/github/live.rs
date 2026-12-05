use std::{
    collections::BTreeMap,
    fmt,
    time::{Duration, Instant, SystemTime},
};

use serde::{Deserialize, Serialize};

use super::{
    Actor, EventOrigin, Feed, FeedEvent, Filters, Repository,
    client::{Error, Response},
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
    kind: RequestKind,
}
impl Request {
    pub fn is_event_feed(&self) -> bool {
        matches!(self.kind, RequestKind::Events { .. })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum RequestKind {
    Account,
    Repositories(usize),
    Events { id: u64, page: u8 },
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

/// One request at a time; all scheduling is testable without invoking gh or a window.
#[derive(Debug)]
pub struct LiveState {
    pub account: Option<Actor>,
    discovery: Discovery,
    catalog: BTreeMap<u64, Repository>,
    polls: BTreeMap<u64, Poll>,
    pending: Option<Request>,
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
            discovery: Discovery::Account,
            catalog: BTreeMap::new(),
            polls: BTreeMap::new(),
            pending: None,
            sequence: 0,
            permitted_at: now.monotonic,
            waiting: None,
            failures: 0,
            rate_remaining: None,
            rate_reset: None,
            errors: BTreeMap::new(),
        }
    }

    /// Cancel collection without clearing repository suspensions or conditional caches.
    pub fn pause(&mut self) {
        self.pending = None;
        for poll in self.polls.values_mut() {
            poll.page = 1;
            poll.pending_etag = None;
        }
    }

    /// Explicit refresh permits retrying blocked repositories, but never bypasses global deadlines.
    pub fn refresh(&mut self) {
        self.pending = None;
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
        for poll in self.polls.values_mut() {
            poll.etag = None;
            poll.pending_etag = None;
            poll.page = 1;
        }
    }

    pub fn problem(&self) -> Option<String> {
        self.errors.values().next().map(|message| {
            if self.errors.len() == 1 {
                message.clone()
            } else {
                format!("{} source errors. {message}", self.errors.len())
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

    pub fn debug_summary(&self, now: Clock) -> String {
        let inflight = self.pending.as_ref().map_or_else(
            || "none".to_owned(),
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
            "status: {}\ninflight: {inflight}\nrepositories: {} queued: {} paginating: {paginating} blocked: {blocked}\nnext_global_delay_ms: {} rate_remaining: {:?} rate_reset_unix: {:?}\ncached_etags: {cached} retry_interval_secs: {retry}",
            self.status(),
            self.polls.len(),
            self.polls.len() - blocked,
            self.permitted_at
                .saturating_duration_since(now.monotonic)
                .as_millis(),
            self.rate_remaining,
            self.rate_reset,
        )
    }

    /// Read-only footer feedback. Rendering it never schedules or probes GitHub.
    pub fn waiting_status(
        &self,
        filters: &Filters,
        interval: PollInterval,
        now: Clock,
    ) -> Option<String> {
        if self.pending.is_some() {
            return None;
        }
        let timing = self.waiting?;
        let resume_at = match self.discovery {
            Discovery::Stopped => return None,
            Discovery::Account | Discovery::Repositories(_) => self.permitted_at,
            Discovery::Complete => self.permitted_at.max(
                self.polls
                    .iter()
                    .filter(|(id, poll)| {
                        poll.blocked.is_none() && filters.repository_allowed(**id, &poll.name.0)
                    })
                    .map(|(_, poll)| poll.due_at(interval))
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
            Discovery::Account => "Checking gh account; waiting if rate-limited".to_owned(),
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
        if self.pending.is_some() || now.monotonic < self.permitted_at {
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
                let (&id, poll) = self
                    .polls
                    .iter()
                    .filter(|(id, poll)| {
                        poll.blocked.is_none()
                            && filters.repository_allowed(**id, &poll.name.0)
                            && poll.due_at(interval) <= now.monotonic
                    })
                    .min_by_key(|(id, poll)| (poll.due, **id))?;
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
        };
        self.sequence = self.sequence.wrapping_add(1);
        let request = Request {
            kind,
            endpoint,
            etag,
            sequence: self.sequence,
        };
        self.permitted_at = after(now.monotonic, Duration::from_secs(1));
        self.pending = Some(request.clone());
        Some(request)
    }

    /// True only when this pending request was accepted and its response applied successfully.
    pub fn finish(
        &mut self,
        request: Request,
        result: Result<Response, Error>,
        feed: &mut Feed,
        now: Clock,
    ) -> bool {
        if self.pending.as_ref() != Some(&request) {
            return false;
        }
        self.pending = None;
        let response = match result {
            Ok(response) => response,
            Err(error) => {
                self.fail(
                    &request,
                    &format!("{error}. Check gh installation/login and connectivity."),
                    Duration::ZERO,
                    now,
                );
                return false;
            }
        };
        self.update_budget(&response, now);
        let retry = retry_after(&response, now.wall);
        let delay = budget_delay(self.rate_remaining, self.rate_reset, now.wall).max(retry);
        self.permitted_at = self.permitted_at.max(after(now.monotonic, delay));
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
        if response.status == 451
            && let RequestKind::Events { id, .. } = request.kind
            && let Some(poll) = self.polls.get_mut(&id)
        {
            let reason = "GitHub HTTP 451 (UnavailableForLegalReasons). Repository polling suspended until explicit refresh.";
            poll.blocked = Some(reason);
            poll.page = 1;
            poll.pending_etag = None;
            self.errors.insert(Some(id), reason.to_owned());
            return false;
        }
        let valid_status = response.status == 200
            || (response.status == 304
                && matches!(request.kind, RequestKind::Events { page: 1, .. }));
        if !valid_status {
            let hint = match response.status {
                401 => "Run gh auth login for github.com, then refresh.",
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
            return false;
        }
        match self.apply(&request, &response, feed, now) {
            Ok(()) => {
                self.failures = 0;
                self.errors.remove(&request.kind.error_key());
                true
            }
            Err(message) => {
                self.fail(&request, message, Duration::ZERO, now);
                false
            }
        }
    }

    fn apply(
        &mut self,
        request: &Request,
        response: &Response,
        feed: &mut Feed,
        now: Clock,
    ) -> Result<(), &'static str> {
        match request.kind {
            RequestKind::Account => {
                let account: Actor = serde_json::from_slice(&response.body)
                    .map_err(|_| "Invalid GitHub account response")?;
                if account.id == 0 || account.login.trim().is_empty() {
                    return Err("Invalid GitHub account identity");
                }
                if self
                    .account
                    .as_ref()
                    .is_some_and(|previous| previous.id != account.id)
                {
                    *feed = Feed::default();
                    self.polls.clear();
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
                    feed.set_repositories(self.catalog.values().cloned().collect());
                    self.errors
                        .retain(|key, _| key.is_none_or(|id| self.polls.contains_key(&id)));
                    self.discovery = Discovery::Complete;
                }
            }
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
        self.failures = self.failures.saturating_add(1);
        let seconds = (60_u64 * 2_u64.pow(self.failures.min(5) - 1)).min(900);
        let deadline = after(now.monotonic, retry.max(Duration::from_secs(seconds)));
        self.permitted_at = self.permitted_at.max(deadline);
        self.waiting.get_or_insert(WaitTiming::Known);
        self.errors
            .insert(request.kind.error_key(), message.to_owned());
        if let RequestKind::Events { id, .. } = request.kind
            && let Some(poll) = self.polls.get_mut(&id)
        {
            poll.page = 1;
            poll.pending_etag = None;
            poll.due = deadline;
        }
    }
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
