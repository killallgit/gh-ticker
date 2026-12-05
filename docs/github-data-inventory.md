# GitHub data inventory

## Scope and current status

This inventory now backs both live GitHub repository-feed polling and an isolated offline ticker (20 captured + 5 labeled synthetic events). Existing gh authentication supplies account/repository discovery and enabled-repository Events requests. No shared cross-provider event interface, authored-user feed collector, dedicated resource collector, or webhook receiver has been added. Credentials and private responses are not saved to fixtures. All received event values are appended before typed parsing, deduplication and display filtering to the private SQLite event archive (`event_receipts`), with duplicate receipts retained and no pruning. It lives in the native data directory, survives startup, and may contain private activity. The feed is a bounded cache, not the archive.

The agreed product is a passive activity ticker: collect as much accessible activity as possible while running; let Subscriptions filter repositories, people, and activity types. The ticker always remains the stream. Filter and cog buttons reuse one independent normal native Controls window ID, selecting shared Filters / Settings top tabs. Controls defaults to 840×640px with a 640px minimum; native X closes it independently. Opening/closing never changes ticker content, collapse state or geometry. Settings owns master activity, source/polling, authentication, errors, Sounds, Open Debug, geometry and Quit. Open Debug and the error footer open an independent native Debug window. Include self, bots, drafts, and all available types by default. No unread workflow, desktop notifications, or click actions. Delay is acceptable; silent claims of complete coverage are not.

Use account-based API access first, without a GitHub App installation in the organization. Webhooks remain a possible future transport, not a prerequisite.

## Inspect the objects

The family directories indexed by the [synthetic manifest](../fixtures/sources/github/manifest.json) contain **synthetic, selected-field examples**. They preserve source field names and nesting, but are not full responses, JSON Schemas, recorded deliveries, or guarantees of field presence. A live collector must pin its API version and handle optional, null, and unknown fields.

The separate [`captured/` set](../fixtures/sources/github/captured/README.md) contains 11 **real public API response bodies** fetched using `gh`, with capture metadata and exact endpoints. Use it for realistic mock data; use synthetic examples for types not represented by that particular feed snapshot. The captured event/repository lists and five supplemental synthetic feed examples are wired into the ticker. Richer resource-response mocks and the webhook example remain inspection material.

| Example | Object shape | Useful fields | What it does not tell us |
| --- | --- | --- | --- |
| [Push feed event](../fixtures/sources/github/events/push.json) | Events array element | `id`, `type`, `actor`, `repo`, `payload.ref`, `payload.before`, `payload.head`, `created_at` | Do not assume commit messages, a commit list, or a human title. Current documented push payload is sparse. |
| [PR feed event](../fixtures/sources/github/events/pull-request.json) | Events array element | `payload.action`, `payload.number`, nested PR fields | Not every PR transition is published to this feed; nested fields can require enrichment. |
| [Conversation comment event](../fixtures/sources/github/events/issue-comment.json) | Events array element | Issue/PR subject, comment body, event actor | PR conversation comments use the issue-comment family, not review comments. |
| [Review event](../fixtures/sources/github/events/review.json) | Events array element | PR subject, review state/body, actor | Approving is a review state, not necessarily the event's action string. |
| [Inline review comment](../fixtures/sources/github/events/review-comment.json) | Events array element | File path, line, body, review association | Location can be outdated or null in other records. |
| [PR resource](../fixtures/sources/github/pulls/pull-request.json) | REST response object | Title/body, draft state, labels, base/head repositories, requested reviewers, counts | A snapshot is not an event log; `updated_at` does not identify who caused a change. |
| [Review resource](../fixtures/sources/github/pulls/review.json) | One review-list element | State, reviewer, body, commit ID, submitted time | Repository identity comes from the request context. |
| [Comment resource](../fixtures/sources/github/issues/comment.json) | One comment-list element | Author, body, creation/update times, issue URL, reactions | No direct `repository` field or guaranteed parent title; edits/deletions can be missed between polls. |
| [Workflow run](../fixtures/sources/github/actions/workflow-run.json) | Element of `workflow_runs` | Workflow name, trigger event, status, conclusion, attempts, actor, triggering actor | `event: pull_request` means the trigger, not a ticker event type. One run can change several times. |
| [Commit resource](../fixtures/sources/github/commits/commit.json) | REST response object | Message, author/committer, dates, files, statistics | Commit authorship and commit time do not establish who pushed, or when. |
| [Push webhook](../fixtures/sources/github/webhooks/push.json) | Delivery body | Ref, before/after, sender, pusher, commits, forced/deleted flags | Unlike the feed, type/delivery ID arrive in headers. Commit arrays can be truncated; `head_commit` can be null. |

These objects deliberately have **no common `Event` wrapper**. For example, feed events have `type`, but a PR resource does not. The webhook puts `ref` at the root; the feed puts it under `payload`. Comment resources need collection context to establish their repository.

## Breadth by data family

`gh` is a client of REST/GraphQL, not an additional data source or permission bypass. `gh api` can call endpoints without dedicated commands. Local Git provides cloned history, not a global stream of who pushed.

| Family | Events feed | Resource API | CLI access | Webhook equivalent |
| --- | --- | --- | --- | --- |
| Pushes | `PushEvent` | Commits, comparisons, branches, refs | `gh api`; local `git` | `push` |
| PR lifecycle | `PullRequestEvent`, selected actions | PR records, files, commits, issue timeline | `gh pr`; `gh api` | `pull_request`, broader actions |
| Reviews | `PullRequestReviewEvent` | Review records | `gh pr view`; `gh api` | `pull_request_review` |
| Inline comments | `PullRequestReviewCommentEvent` | Review comments | `gh api` | `pull_request_review_comment` |
| Review-thread resolution | No dedicated type | GraphQL review-thread state | `gh api graphql` | `pull_request_review_thread` |
| PR conversation comments | `IssueCommentEvent` | Issue-comment endpoints | `gh pr view --comments`; `gh api` | `issue_comment` |
| Issues | `IssuesEvent`, selected actions | Issue records, issue events, timelines | `gh issue`; `gh api` | `issues` |
| Issue comments | `IssueCommentEvent` | Repository/issue comments | `gh issue view --comments`; `gh api` | `issue_comment` |
| Commit comments | `CommitCommentEvent` | Commit comments | `gh api` | `commit_comment` |
| Branch/tag creation/deletion | `CreateEvent`, `DeleteEvent` | Current refs, branches, tags | `gh api`; local `git` | `create`, `delete` |
| Releases | `ReleaseEvent`, published releases | Release records/assets, drafts where authorized | `gh release`; `gh api` | `release`, broader actions |
| Discussions | `DiscussionEvent`, selected activity | GraphQL discussions/comments | `gh api graphql` | `discussion`, `discussion_comment` |
| Stars/forks | `WatchEvent` means starring; `ForkEvent` | Stargazers/forks | `gh api` | `star`, `fork` |
| Repository watch subscriptions | Not a dedicated feed family | Subscription/watch endpoints | `gh api` | `watch` |
| Wiki edits | `GollumEvent` | Separate wiki Git repository | `git clone …/repo.wiki.git` | `gollum` |
| Workflows/jobs | No dedicated type | Actions runs/jobs/logs/artifacts | `gh run`; `gh workflow`; `gh api` | `workflow_run`, `workflow_job`, others |
| Checks/statuses | No dedicated type | Check runs/suites, commit statuses | `gh pr checks`; `gh api` | `check_run`, `check_suite`, `status` |
| Deployments | No dedicated type | Deployments/statuses/environments | `gh api` | `deployment`, `deployment_status`, others |
| Reactions | No dedicated type | Reactions on supported objects | `gh api`; GraphQL | No general standalone reaction event |
| Labels/milestones | Some assignment actions inside issue/PR events | Definitions, assignments, timelines | `gh label`; `gh api` | `label`, `milestone`, issue/PR actions |
| Projects | No dedicated type | Projects v2 via GraphQL; available project APIs | `gh project`; `gh api graphql` | Project-related events, restricted by webhook scope |
| Security | No dedicated type | Dependabot, code/secret-scanning, advisories | `gh api` | Corresponding security events |
| Repository/admin | Selected `MemberEvent`, `PublicEvent` | Settings, collaborators, teams, rulesets, authorized audit logs | `gh repo`; `gh api` | Repository/org/admin events |

Availability depends on token grants, organization policies, repository features, and endpoint permissions. The table describes available families, not a guarantee that this user's token can read all of them. API polling cannot reconstruct every mutation; webhook actions also have scope and payload limitations.

## Discovery and feed endpoints

| Purpose | REST endpoint | Notes |
| --- | --- | --- |
| Connected account | `GET /user` | Identity for the configured token |
| Accessible repositories | `GET /user/repos` | Paginate; token visibility is not necessarily all account visibility |
| Watched repositories | `GET /user/subscriptions` | Optional suggestions for app-local subscriptions |
| Starred repositories | `GET /user/starred` | Optional suggestions, not automatic subscriptions |
| Organizations | `GET /user/orgs` | Permissions affect membership visibility |
| People suggestions | Repository collaborators/contributors; organization teams/members; `/user/following` | Contributors are historical contributors, not an authoritative coworker roster |
| Repository activity | `GET /repos/{owner}/{repo}/events` | Repository-local collection |
| Person's authored activity | `GET /users/{username}/events` | Someone else's public activity; own private events when suitably authenticated |
| Your received activity | `GET /users/{you}/received_events` | Activity delivered through watching/following; not an exhaustive account audit log |
| Your organization dashboard | `GET /users/{you}/events/orgs/{org}` | Must authenticate as that user |
| Public organization activity | `GET /orgs/{org}/events` | Public, not a private organization firehose |

Overlapping feeds can contain the same event. Deduplicate feed deliveries by GitHub event ID, not by title or commit author. A resource's ID identifies the object, not all its state transitions. A workflow run additionally has attempts and changing state. Do not apply feed deduplication rules blindly to resource snapshots.

## Repository filtering belongs in Subscriptions

Owner/org and repository selection are first-class app preferences alongside people and event types; polling interval belongs to Settings. Controls' Filters tab has Repositories / Event types / People tables with only Name, event count and checkbox (no redundant On/Off labels), retaining owner mixed selected/total counts, and groups collapsed owner roots above repo and event-type children. Owner checkbox scope includes all of its repos, even hidden search results; owner-off also covers future repos unless an individual child is explicitly selected. It must not mutate GitHub watch/star settings.

The collection request often knows the repository even when the response object does not. Preserve that context rather than inventing a `repository` field inside the original object.

| Shape | Repository context for selection/filtering | Important distinction |
| --- | --- | --- |
| Events feed | `repo.id`, `repo.name` | User/org feeds also need repository filtering, not just repo-specific feeds |
| PR resource | Request repository; `base.repo.id/full_name` where present | The head repository can be a contributor's fork; it is not the PR's destination |
| Review/comment resource | `{owner}/{repo}` collection parameters | Do not guess from comment text or the actor's account |
| Workflow run | Request repository; `repository.id/full_name` | `head_repository` can be a fork |
| Commit resource | Repository used for the commit request | The same commit can exist in multiple repositories |
| Webhook | `repository.id/full_name` where supplied | Not every webhook is repository-scoped; future non-repo sources need an explicit decision |

Use stable repository IDs for saved selections when available; names are display/discovery data and can change. This is a repository-selection concern, not a cross-provider event interface.

Repository exclusions apply even to events matching an enabled person. Live and offline filtering intersect owner, repository, global type, per-repo type, and actor selections. The current catalog owner controls historical events after repository transfers, without rewriting their original payloads. The expandable repository Subscriptions table owns local type choices; hidden parents/global types still win. Drill-down and text search independently narrow that result; their view state resets on startup without changing saved subscriptions. Hidden events remain in memory; re-enabling restores retained rows. Repository exclusions also stop future polling; type/actor filters are local. The master switch stops all requests/display while preserving selections. Account-wide teammate subscriptions and archive-wide search/export remain future decisions. SQLite history pages are available: latest 100 unique events on startup, then Newer/Older keyset navigation. Filters/group counts apply to the loaded page. Completed discovery limits display to the current accessible catalog while leaving all raw receipts intact.

The feed's temporary text search/view facets are separate from subscription rules and cannot bypass them. Subscriptions searches/bulk actions affect only the chosen filter category; owner checkbox actions explicitly affect the entire owner. Owner/repo expansion, `SubscriptionTab` and per-tab queries in `Preferences.subscriptions` restore between runs. Serde aliases accept legacy `settings`; the former App tab migrates to Repositories. `settings_window` now stores actual independent Controls geometry, distinct from ticker geometry; Controls visibility is not saved. Startup always opens the expanded activity feed with empty feed search, All events grouping and no facets; it does not reopen Controls or clear subscriptions/history.

## Runtime diagnostics and sound eligibility

Sequential GETs allow one request in flight, with a one-second dispatch deadline surviving cancellation. Manual Refresh is debounced by 500ms; Activity pause preserves retained data and filters. HTTP 451 suspends only the affected repository until explicit Refresh, not rate-limit reset. Blocked replies must not leak into display or sound. Conditional caching/304 preservation has been exercised with actual conditional replies. Debug shows status and at most 100 recent metadata records: endpoints, HTTP codes, ETags, rate budget, backoff and blocked repositories; no tokens or response bodies.

Automatic sound is opt-in (default off) and requires accepted LIVE events with new unique database IDs passing persistent subscription filters, not temporary search/view facets. History, duplicates, stale replies and malformed batches are silent. Settings offers All Events / Per Event Type and local-file Browse/Preview/Clear; unassigned types are silent. Paths persist in preferences; clips have a 30-second limit. Preview works while disabled; disabling aborts playback. A bounded eight-item queue coalesces duplicate paths per batch. macOS afplay supports WAV/AIFF/MP3/M4A; Windows WAV is code-tested only. Linux has no picker; path input works. Native-picker automation and all-OS playback are not verified.

PR `synchronize` uses “push commits” wording and a push icon without changing the source kind/action tooltip. A branch PushEvent is not evidence of PR activity; do not infer a PR from it.

## Collection bounds

For the Events API, GitHub documents:

- A timeline of at most 300 events, limited to the past 30 days.
- Event availability latency of 30 seconds to 6 hours, regardless of polling frequency.
- `X-Poll-Interval` specifies the allowed poll interval; use the slower of this and the configured N seconds.
- ETags/`If-None-Match` permit `304` responses; qualifying unchanged Events requests do not consume the primary limit.
- Personal-token REST access generally has a 5,000-request/hour budget, shared with other applicable usage. Secondary limits also apply.

Resource endpoints have their own pagination, filtering, permissions, and rate-limit behavior. Response headers pace the scheduler; `Retry-After`, reset times, and backoff are enforced. A known budget survives missing headers until reset, with headerless non-304 responses conservatively reducing its remaining count. Footer feedback is read-only: **Resuming in MM:SS** for a known next-attempt deadline, **Waiting for GitHub** when rate-limit timing is unknown; later server/repository timing still applies. Refresh/source changes cannot bypass waits. See the [request-volume diagnosis and remediation](github-request-diagnosis.md). No polling when the app is closed, no catch-up guarantee, and no assertion that the Events feed is a complete audit log.

Example request cost before conditional responses: 50 repository feeds × one poll/minute = 3,000 requests/hour before resource enrichment or extra pages. Broad enrichment therefore needs scheduling, not one eager request per visible row.

## Module boundary after inspection

The fixture tree already separates GitHub families:

```text
fixtures/sources/github/
  manifest.json
  events/
  pulls/
  issues/
  actions/
  commits/
  webhooks/
```

`src/sources/github/` owns `client.rs` (bounded asynchronous gh GET transport), `live.rs` (account/repo discovery, rate-aware request scheduling and feed cursors), `feed.rs` (session retention, deduplication/catalogs), `events.rs` (source envelope/raw JSON/display helpers), `filters.rs` (GitHub selections), and `mocks.rs` (offline loading). Other providers get sibling directories. Add concrete modules when they acquire behavior, not empty placeholder traits. No shared cross-provider event interface has been introduced.

## Verification and next slice

`cargo test --test github_payload_inventory` checks that the inventory parses, documented field paths exist, and repo/push shapes remain distinct. These are fixture-integrity tests, **not proof of GitHub schema conformance or live access**.

Offline behavior is covered by `tests/github_ticker.rs`; `tests/github_client.rs` uses fake CLI processes, and `tests/github_live.rs` checks scheduling/caching/rates with deterministic clocks. An opt-in `github_check --live` example verifies real account access, a limited repository page, and a public event feed without launching UI, printing private data, or saving responses. Live defaults to enabled, with --mock available for isolated development. A separate live/subscription cache retains up to 2,000 events; startup displays the latest 100 unique archived events with bounded Newer/Older pagination. A GitHub-specific read index incrementally backfills raw receipts in 500-row transactions and preserves all originals. SQLite stores all received values without pruning; archive-wide search/export and resource-snapshot change semantics remain deferred. The startup diagnosis found zero receipts in the actual running SQLite archive and legacy log. The received-event/reopen regression passed; no history was fabricated or imported, and no startup code fix was needed. Further UI/native testing is currently deferred by user instruction and requires fresh approval. Budget-footer native validation is incomplete (`gh-ticker-7rs.16`). The earlier repeatable native harness passed two launches with eight requests each, conditional 304, suspended 451 polling, greater-than-one-second request spacing and one coalesced sound across silent archive restoration. See [verification proof and limits](e2e-verification.md). This does not verify Windows playback, native-picker automation or all-platform behavior.

## Official references

- [Events endpoints and polling rules](https://docs.github.com/en/rest/activity/events)
- [Events-feed payload types](https://docs.github.com/en/rest/using-the-rest-api/github-event-types)
- [REST reference](https://docs.github.com/en/rest)
- [GraphQL reference](https://docs.github.com/en/graphql/reference)
- [Webhook payload catalog](https://docs.github.com/en/webhooks/webhook-events-and-payloads)
- [REST rate limits](https://docs.github.com/en/rest/using-the-rest-api/rate-limits-for-the-rest-api)
- [GitHub CLI manual](https://cli.github.com/manual/)
