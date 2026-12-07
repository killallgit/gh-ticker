# GitHub request-volume diagnosis (gh-ticker-7rs.1)

## Historical scope (documentation review: 2026-12-05)

This document preserves the earlier `gh-ticker-7rs.1/.2` **Events-primary** inspection and remediation plan. The original inspection date is not recorded here; the review date above is not a claim that these measurements were taken again. All account/catalog counts, request traces, source references and proof below describe that earlier implementation.

The current collector polls seven native resource families using direct token-authenticated HTTPS, with numeric repository-ID REST routes and bounded multi-repository GraphQL branch batches. `gh` is optional for external one-time token provisioning, not a runtime dependency. Supplementary Events are now raw-only. Watching is implemented separately from participation/display; inline Filters/Settings share the primary window, and ordinary footer counts/source text and visible pager/grouping controls are removed. The historical Events-only fan-out arithmetic is not a current demand measurement or a full cost model for seven resource jobs plus supplementary requests. See [current inventory](github-data-inventory.md), [product behavior](../PRODUCT.md) and [current verification status](e2e-verification.md).

## Current investigation (gh-ticker-7rs.25, 2026-12-07)

The current missing-update report is not reproduced against an identified user build. No private runtime archive/profile, live API or native GUI was inspected for this follow-up.

- Seven resource streams per watched repository can saturate the one-second global dispatch floor even with a 60-second per-stream minimum. Before branch batching, synthetic empty-response probes with 9 repositories stayed continuously busy; a 165-repository fixture required roughly 19 minutes for its first warm branch revisit. These are historical fixture sizes/results, not current account measurements or a measurement of the new GraphQL collector. Initial resource samples are quiet; busy requests alone do not imply new ticker observations.
- The actual App's debounced **Refresh** cancels/rebaselines resource streams before rediscovery. Unlike a direct scheduler-only `LiveState::refresh()`, this intentionally follows the current product's quiet Refresh-baseline policy. Repeated Refresh can absorb changes into durable state without ticker rows or sound; an unchanged revisit cannot recreate those suppressed transitions.
- `actual_manual_refresh_quietly_advances_state_then_normal_polling_resumes` exercises the real `RefreshGithub → Tick` path using public synthetic data: two changed Refresh baselines update stored branch state with zero observations/effects, an unchanged ordinary sample stays quiet, and a subsequent changed ordinary sample produces exactly one observation/arrival. Returned transport/audio tasks are never executed.

Two additional source defects were reproduced offline and corrected without attributing the unidentified runtime report:

- An over-cap third branch page used generic global failure backoff. A synthetic ten-repository/600-second comparison reduced healthy requests from 514 to 48, with 525 global idle seconds, solely from repeated local coverage-cap failures. Incomplete inventories remain rejected; the branch stream now receives its own 60-second cooldown plus one-second yield, while healthy streams remain eligible after ordinary pacing.
- A short HTTP 5xx retry unconditionally invalidated a warm comparison, swallowing the first recovered change permanently. Durable regression covers HTTP 500/502/503/504: changed recovery produces exactly one observation, replay/unchanged 304 produces none, and incomplete page ETags never commit. This intentionally updates the former later-page-500 baseline expectation; it is not behavior-preserving cleanup. Initial/Refresh/pause, malformed/transport-error and long-interruption recovery remain quiet. Independent review found a delayed-reply edge: the 15-minute recovery boundary now includes elapsed transport/queued processing plus future backoff, before scheduling timestamps are replaced. A later full-branch review additionally reproduced suspension after the failure concealing a 937-second interruption. A stream-local absolute cutoff now survives scheduling changes, is checked at actual retry dispatch, and never renews across repeated failed retries; failing-before/passing-after regressions cover both cases. The second full-branch review found a retry completing after its cutoff despite starting before it; successful snapshots now also check final sample receipt, including pagination. Earlier valid receipts remain valid during later storage queuing, consistent with the existing durable sample-age contract.

The existing Debug and safe exact `--version` now expose a shared compile-time source fingerprint/configuration for new builds. This reduces future identification friction but cannot retroactively identify an already-running old executable; matching source fingerprints do not prove matching binary bytes.

Do not remove App-level rebaselining as an unqualified fix: preserving healthy warm streams across manual Refresh would change the documented product/integration policy. Resolving the reported incident still needs build identity and bounded Debug metadata (collection/source status, watched streams, response codes, baseline/refresh timing), not credentials or response bodies. The separate Debug polling indicator identifies actual application dispatches, not successful responses, new observations or quota charges.

## Historical observations

The reported symptom is continuous requests and frequent budget exhaustion. The
continuous demand is reproducible; historical exhaustion is **not** reproduced by
this inspection. No retained request log from an exhausted session was available.
The app keeps only 100 in-memory metadata records, not a durable request trace.

A bounded inspection using the existing `gh` login verified the active account
with `gh auth status` and `/user` (matching identity; no credentials extracted).
Four repository-list pages contained **395 accessible repositories**. Saved live
settings had Activity enabled, a **60-second minimum**, 230 excluded repositories,
no owner selection rules, and **165 repositories eligible for collection**. These
are inspection-time counts, not defaults or an assertion about future catalogs.
Repository names, payloads, and authentication material are omitted here.

Available budget was healthy: the initial `gh api rate_limit` reported REST core
**4,995 / 5,000 remaining**, GraphQL 4,614 / 5,000, and search 30 / 30. The app's
collection uses REST core, not GraphQL. A bounded public `iced-rs/iced` feed check
returned `200`, `X-Poll-Interval: 60`, an ETag, a next-page link, and core remaining
4,987. Repeating with `If-None-Match` returned `304` with the same remaining/used
values: this unchanged request did not consume the primary budget. `gh` exits 1
for that `304`, but `GhClient::get` parses the HTTP response before considering
process failure, so the scheduler accepts it rather than retrying it as transport
failure. No event bodies were recorded in the diagnosis.

## Evidence-ranked mechanisms

1. **High confidence: repository fan-out explains continuous request demand.**
   `LiveState::next_request` schedules every repository allowed by
   `Filters::repository_allowed`. Exclusions default empty, including newly
   discovered repositories; discovery covers owner, collaborator and organization
   membership, not just repositories the user intentionally watches. At 165
   repositories, one page per repository per minute demands **9,900 requests/hour**;
   all 395 would demand 23,700. These are offered demand, **not actual throughput
   or charged requests**. Display-only person/type filters cannot reduce it.
2. **High confidence: existing pacing bounds throughput, not demand.**
   One request is in flight, and healthy/missing-budget responses impose at least
   one second after completion. Thus actual dispatch is at most roughly 3,600/hour
   (less with process/network latency), not 9,900/hour. With zero-latency fixture
   responses, 165 repositories keep dispatch busy every second and each repository
   is revisited after 165 seconds, despite the 60-second configured minimum.
   A healthy 5,000/hour budget therefore cannot be exhausted by this scheduler
   alone under those assumptions. Other consumers of the applicable shared budget,
   reduced available budget, or a past application version remain plausible
   contributors to the reported exhaustion, not established causes.
3. **High confidence: pagination amplifies changed-feed demand.**
   A changed `200` with a next-page link requests up to three pages per repository.
   Only page one is conditional. Older event deduplication does not skip these
   requests. At 165 repositories, three pages per minute would offer 29,700/hour,
   still bounded by global pacing. Unchanged `304`s avoid pagination and primary
   charging, but remain real HTTP requests subject to secondary constraints.
4. **Lower confidence for the reported incident: refresh/retry overhead.**
   Startup/manual refresh issues `/user` plus four repository-list requests for
   this catalog. There is no periodic rediscovery path: discovery completes and
   stays complete until explicit refresh or mode change. Refresh is debounced
   500ms; cancellation preserves dispatch deadlines and stale replies are ignored
   by scheduler sequence/app epoch. Failures back off 60–900 seconds globally;
   HTTP 451 suspends the repository until explicit refresh. These mechanisms do
   not support a tight retry/discovery loop in the inspected version.

## Budget handling already present

`request_delay` spaces responses by `ceil((reset - now) / remaining)`, at least one
second, honors `Retry-After`, and waits until reset plus one second when remaining
is zero. Unknown remaining/reset defaults to one second (zero remaining without
reset waits 60 seconds). Headers are response-local: a later response missing
budget headers originally replaced the reported budget with unknown; `gh-ticker-7rs.2`
fixes that loss as described below. The UI Debug summary
reports remaining/reset, the global wait, cache count and blocked repositories;
recent records report HTTP status, remaining and retry-after without bodies.

The 150ms UI tick only asks whether collection is due; it is not a 150ms network
poll. Activity-off, offline mode, an in-flight task, debounce and archive durability
backpressure prevent dispatch. Search, person and event-type selections operate
on retained events and do not narrow collection.

## Deterministic proof and follow-up

`tests/github_live.rs` now reproduces two full 165-repository rounds: one request
per second, no rediscovery/retry, ETags on round two, and 304 acceptance. A separate
backlog test verifies shared-budget spacing still wins when other repositories
are already due. Existing tests cover pagination cache commit, 304/server polling
intervals, exhaustion/reset, Retry-After, cancellation, refresh, legal blocks and
stale replies. No production scheduling behavior changes in this diagnostic bead.

- **gh-ticker-7rs.2 (implemented):** preserve known budget metadata and add
  nonblocking countdown/unknown-timing feedback; details below. Existing pacing
  applies to every actual request, including discovery and pagination; no demand
  estimator based on displayed event counts was added.
- **gh-ticker-7rs.3 (planned at inspection; now implemented):** explicit watching
  separate from participation/display, with safe discovery inheritance, to remove
  unintended repository demand.

## Remediation (gh-ticker-7rs.2)

A regression first demonstrated the concrete pacing gap: a headerless discovery
response erased a preceding low-budget snapshot and restored one-second spacing.
The scheduler now retains valid budget data until its observed reset, accepts
new authoritative headers when present, and conservatively decrements cached
remaining for headerless non-304 responses. Headerless 304s preserve the count.
After a known reset passes, stale snapshots expire rather than constraining a
new window forever. Reset/Retry-After/backoff deadlines survive pause, refresh
and live/offline changes; configured and server polling intervals still apply.

The expanded footer replaces the ordinary count/source label during waits; the
collapsed bar retains its latest-event name with waiting text alongside it:
**Resuming in MM:SS**, rounded up from the monotonic next-attempt deadline.
The deadline also accounts for a later eligible repository/server poll time.
**Waiting for GitHub** is used for exhausted budgets without reset timing and
403/429 responses without applicable reset/Retry-After timing, including possible
secondary limits with positive primary remaining. Existing local retry backoff
still applies; it is not presented as a known server recovery time. There is no
popup, override, additional API probe, or change to repository participation.
Pause/offline hides waiting feedback; no eligible repository means no countdown.
Rendering reads state and the existing UI clock without scheduling a request.

Deterministic tests cover headerless-budget retention/expiry, unchanged 304
accounting, known/unknown footer timing, countdown rounding, server constraints,
source/participation gates, read-only updates, and refresh/mode deadline safety.
Native UI validation was incomplete at this remediation stage and further testing
was then deferred by the user. Later historical results and the pending current
resource-suite rerun are separated in [verification status](e2e-verification.md). The historical
exhaustion report remains unproven; these changes do not assert its root cause.

If exhaustion recurs, capture the bounded Debug metadata before restarting:
status/HTTP failures, active repository count, remaining/reset, global delay,
conditional versus uncached requests, pagination and refresh timing. Compare
budget deltas with ticker request counts to distinguish shared consumption from
local activity. Never capture tokens or full response bodies.
