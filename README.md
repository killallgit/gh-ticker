# GH Ticker

A small Rust + [Iced](https://github.com/iced-rs/iced) **activity ticker**. Live GitHub access uses the existing GitHub CLI login. No separate token form, inbox/read state, desktop notifications, or row click actions.

## Development tasks

Install [Task](https://taskfile.dev/installation/) alongside Rust and `gh`. Running `task` only lists commands; it does not open a window.

| Command | Purpose | Opens UI? |
| --- | --- | --- |
| `task setup` | Fetch locked Rust dependencies | No |
| `task dev` | Start the app using saved settings; live GitHub is the default | **Yes** |
| `task dev:mock` | Start offline mocks with a separate saved profile | **Yes** |
| `task dev:gallery` | Open debug-only, memory-only production component gallery | **Yes** |
| `task bundle:macos` | Build an unsigned macOS `.app` with stable bundle ID; prints its path | No |
| `task test:bundle` | Check bundle metadata/layout and a fake launcher | No |
| `task build` | Compile the app without launching it | No |
| `task test` | Offline unit/integration tests with fake CLI processes | No |
| `task test:live` | Real account/repository/public-feed API smoke check through `gh` | No |
| `task fmt` / `task fmt:check` | Apply/check formatting | No |
| `task lint` | Clippy for all targets | No |
| `task check` | Formatting check → offline tests → Clippy → build | No |

Extra Cargo arguments can follow `--`, e.g. `task test -- --test github_live` or `task build -- --release`. Run `task setup` first if offline checks report missing dependencies. Live API verification is deliberately excluded from `task check`.

Final frozen-source gates passed **544 Rust / 95 Python tests**, formatting and strict Clippy; release/bundle builds, the **ten-run native suite (82 capture checks)** and isolated LaunchServices `--mock` smoke also passed; see [verification status](docs/e2e-verification.md) for evidence and historical results. Publishing and merge status are tracked in Git and PR #2. Prior approval is not standing permission for unrelated disruptive tests. `task test:ui` requires approval and `ALLOW_GUI=1` because it can disrupt the mouse. No watch/relaunch loop is configured.

With approval, use `python3 scripts/e2e_check.py --allow-gui` on macOS for repeatable native-window, HTTP, restart, budget, arrival and Settings checks; audio is intercepted unless you explicitly add `--allow-audio`. The harness uses an ephemeral fixture `.app` with the production bundle ID, fake `gh` and isolated data. See [results and limits](docs/e2e-verification.md).

## GitHub access

Install Rust 1.92+ and `gh`, and use a terminal where the existing `gh` login works. The app makes read-only requests to **github.com**; it never extracts tokens or runs an interactive login. For safe build identification, run the executable with exact `--version` (also available in Debug). This exits before profiles, archive, tray or services are initialized, even alongside `--gallery`/`--mock`. It prints package version, schema-v1 SHA-256 source fingerprint and build configuration, without runtime Git, private paths, usernames or timestamps. The fingerprint covers Cargo manifest/lock, build script, Rust sources, assets and fixtures—not binary bytes or reproducibility. Missing CLI, authentication/SSO, permissions, rate limits, and network failures appear in Settings. It does not fall back to mocks when live access fails.

Default behavior on the next app launch:

1. Read `GET /user` to identify the active account.
2. Discover accessible repositories through paginated `GET /user/repos` (owner, collaborator, and organization memberships).
3. Poll seven direct-resource families for participating, watched repositories using numeric repository-ID routes: branches, pull requests, issues, issue comments, inline review comments, workflow runs and releases.
4. Archive native responses, establish quiet baselines, and display durable resource observations after commit. Supplementary Events responses are raw-only; they do not create live rows, animation or sound.

Resource rows say **Observed** at response receipt time, not storage-retry time or occurrence time. They have no attributed action actor; authors and requested reviewers are not evidence of who caused the latest change. Legacy archived Events and offline examples retain their own occurrence times and actors.

Defaults include all activity. Participation, app-local watching and display are separate: disabling stops polling/hides activity while retaining history and watch preference; unwatching stops collection but preserves display/history; hiding changes display only. Re-enabling restores saved watching subject to parent/master gates. Type/person filters are display-only and do not reduce API usage or raw storage. People means **known actors in collected activity**, not account-wide subscriptions. Unattributed resource observations remain eligible when you hide a known actor.

No GitHub App installation or webhook setup is required. Visibility still follows the active token/account and organization policy. Enterprise hosts are not configured in this version.

## macOS bundle ID and Amethyst

The packaged app's bundle ID is **`dev.killallgit.gh-ticker`**. It deliberately matches the existing data-directory identifier; packaging does not move or reset preferences/archives. Bare `cargo run` / `task dev` processes are still unbundled: launch the `.app` for Amethyst to identify it reliably.

Build without launching anything:

```sh
task bundle:macos
```

The task prints the exact `GH Ticker.app` path under Cargo's target directory (`bundle/GH Ticker.app`), honoring custom target-directory configuration. It packages the executable reported by Cargo, including when a build target is configured, rather than guessing a release path. Alternatively, capture it and inspect the metadata:

```sh
APP="$(python3 scripts/bundle_macos.py)"
/usr/libexec/PlistBuddy -c 'Print :CFBundleIdentifier' "$APP/Contents/Info.plist"
```

For a later manual install/launch (not run by build or tests):

```sh
mkdir -p "$HOME/Applications"
ditto "$APP" "$HOME/Applications/GH Ticker.app"
open "$HOME/Applications/GH Ticker.app"
```

Append this ID to your existing `~/.amethyst.yml` floating list; do not replace other rules:

```yaml
floating:
  - "dev.killallgit.gh-ticker"
```

This assumes Amethyst's default blacklist-style floating rules (`floating-is-blacklist: true`). Reload Amethyst's configuration and use the bundled app instead of an already-running Cargo process. The bundle launcher preserves inherited PATH and adds standard Homebrew locations so Finder launches can find `gh`; it does not read shell profiles, extract credentials or replace existing authentication. The bundle is local/unsigned, not notarized or an installer. Metadata/layout and launcher forwarding have non-GUI coverage. Current native fixtures and a separate real-release LaunchServices `--mock` smoke passed; see [verification status](docs/e2e-verification.md). These checks do not establish the cause of earlier unbundled resizing. Read `scripts/native_bundle_check.py`, then run it with `--allow-gui` only after approval. Literal Finder/live-profile interaction is not claimed; the user canceled `.16`, not verified its OS-key/hover checks. Those unverified limits do not block review and commit of existing work.

## Non-UI verification

These checks do not launch windows or contact GitHub:

```sh
cargo fmt --check
cargo test --offline
cargo clippy --offline --all-targets -- -D warnings
cargo build --offline
PYTHONDONTWRITEBYTECODE=1 python3 -m unittest discover -s tests -p 'test_*.py'
```

Transport tests use temporary fake `gh` executables; scheduler tests use deterministic clocks and saved responses. They cover subprocess arguments, timeout cleanup, bounded output, pagination, conditional requests, backoff, rate budgets, source cancellation/stale replies, source isolation, settings, and preserved raw payloads.

An explicit real-API check is available **without launching any UI**:

```sh
cargo run --example github_check -- --live
```

It reads the account, a one-record repository page, and the public `iced-rs/iced` event feed. Output contains only status/counts—not identities, repository names, credentials, or payloads. It does not save responses or edit preferences, and stops if the available rate budget requires a long wait. It is not a full private-repository coverage test.

See [verification status](docs/e2e-verification.md) for current working-tree gates, native evidence and clearly scoped historical results. Actual OS key gestures/tooltip hover, native-picker automation, literal Finder/live-profile interaction and Windows playback are not established.

## App launch, when approved

```sh
cargo run
```

Live mode is enabled by default, including when loading older preferences without a mode field. Settings can switch between live GitHub and offline mocks; that choice persists. Turning live mode off cancels pending work and replaces live data with samples. Turning it on clears samples and restores recent live receipts from the archive before connecting. Refresh also cancels stale requests. Rate-limit deadlines survive refresh and mode switches.

For isolated offline development:

```sh
cargo run -- --mock
```

`--mock` starts in offline mode and uses a separate `mock-preferences.json` profile, so subscription/Settings/layout choices persist without overwriting the normal profile; feed navigation still resets on startup. It makes no GitHub calls unless you explicitly enable live mode in Settings; each `--mock` launch starts offline regardless of the saved source flag. Native fixtures cover restart restoration and minimum-width budget feedback; remaining OS integration limits are documented separately.

The macOS-first ticker stays above ordinary windows. Drag the **flush, full-width 28px top strip** (no outer/internal margin) or collapsed status text to move it. The minus control has a 28×28px hit target. Collapse is **44px total height**, showing only newly accepted live activity for **10 seconds** before clearing both event text and the native-title suffix. Loaded history/mock rows never supply a fallback. Budget wait remains available; plus restores the active view. The collapsed bar has no Settings cog. Content below the drag strip keeps 8px side/bottom breathing room; Debug keeps its 8px inset.

**Filters** and **Settings** replace Activity inside the **same primary window**. **Back to activity** restores the feed and ticker dimensions. Configuration defaults to **840×640px**, minimum **640×400px**, with independent sizing saved in `settings_window`. Dimensions clamp to the monitor dimensions reported by the window API, not a verified OS work area. Collapse/expand restores the active view and size. Actual-widget pointer tests and native **44px** collapse fixtures prove their tested paths only; the user's Collapse/Settings report remains **unreproduced** (reported build unknown), and no sluggishness root cause is claimed fixed. Menu-bar Settings selects/expands Settings; Show activity selects/expands the feed. Navigation leaves enabled collection, archiving and sounds running.

Ticker width remains **420px by default** (320–1600px). Automatic height follows measured content, capped at 640px and 85% of reported monitor height; long lists scroll. Manual edge/grip resizing persists independently of configuration size. The footer keeps leftmost **Error**→Debug, budget wait, settings cog and grip, but no Fit, counts or ordinary source label. Automatic fitting still works. Grouping buttons, pager and page labels are removed; archive restoration remains.

Windows tray/process code is included but unverified. Linux has overlay controls only; its tray is not implemented and Linux builds are unverified. Full-screen/system surfaces can appear above the overlay; Wayland can restrict positioning. An unsigned local macOS bundle is available as described below; signing/notarization and distribution are not configured.

## Activity and search

One contextual search stays in the common header. Activity search matches title, repository, actor, type or action; Filters searches its selected category. Queries restore independently across view/category switches. Activity search resets on startup and cannot bypass persistent filters. Settings search leaves **all controls visible**, highlights/scrolls to the first match, reports **No matching settings**, and clears marks on Clear without changing values. Source/Sound mode changes recalculate matches.

Activity defaults to the last **24 hours**. A small right-aligned **Show All / Hide Older** text button beneath search toggles only that age limit; search and subscription filters still apply. This session-only choice never changes collection or stored history, and resets on restart.

Activity sorts newest first by observation time for resources and source occurrence time for legacy Events. Non-clickable rows show a blue authored SVG, title, repository and local time with seconds/day labels. Resource rows explicitly label time **Observed**, preserve any source update time separately and do not invent an occurrence time or action actor. Hover preserves kind/action, exact timestamp and origin. Legacy PR synchronize says “push commits”; branch observations never imply PR activity.

Live arrivals reveal **one row per second with 900ms expansion/shimmer**. Pending cross-repository arrivals merge by activity sort time independently of search/facets. Raw storage is immediate; only exact observation IDs returned after durable commit can drive live reveal and optional sound. Quiet baselines, replay, startup/history/stale replies and supplementary Events never replay effects. Automatic fitting grows during reveals and delays shrinking until visible animation ends. History browsing redesign remains backlog `.8`; removed controls do not remove archive data.

## Subscriptions and Settings

At the top of Settings, **Activity enabled** is a master on/off switch. Off cancels pending requests, stops discovery/polling, and hides the stream in both live and mock modes. On resumes with your filters and retained rows intact. The choice is saved; older configurations default to enabled. It does not change GitHub watch settings or reset individual selections.

Inline **Filters** contains **Repositories**, **Event types**, and **People** categories. Compact 12px display checks use dim unchecked icons; unwatched owner/repository names are dimmed independently. Repository/org rows also have right-edge watch eyes with only **Watch / Don't watch** tooltips. Off controls stay interactive. Display checks retain Show/Hide activity semantics; keyboard focus/activation is implemented, not screen-reader semantics (`.17`).

- **Repositories:** searchable **owner/org → repository → event type** tree, initially owner-collapsed unless saved otherwise. Owners appear in **Watched / Unwatched** sections based on any watched child, with checked/mixed owners first; expanded children group **Shown / Hidden**. An expanded owner's watch section stays in place during watch edits until collapse or navigation, while preferences change immediately. Owner labels contain only the name; redundant help prose is removed. Owner controls remain owner-wide during search. Show/watch-on affects eligible enabled children; watch-on also requires shown children. Hide preserves watching; watch-off covers all children and sets a future-child unwatched baseline. Disabled children stay disabled. Stable repository IDs and normalized owner logins key selections.
- **Event types:** all 16 documented feed types plus any additional type encountered. Zero-count types can still be configured.
- **People:** actors seen in the current feed, keyed by account IDs; not cross-repository account subscriptions.

Inline **Settings** owns the Activity enabled master switch, live/mock source, minimum polling interval, authentication/account status, Refresh, source/archive errors, Sounds, Open Debug, filter/geometry reset, and Quit. App-menu **Open Debug…**, Settings **Open Debug** and the error footer open the same independent native Debug window; its native X closes only Debug. Collection/source status and session dispatched polling/discovery counts stay above scrollable details. A pinned latest-polling-dispatch sequence/age briefly highlights for 500ms at each actual app collection dispatch, not on discovery, replies or UI ticks. It persists through Clear log/Refresh and Debug reopening without a new pulse, and resets on restart. Fixed-height dispatch/in-flight areas prevent layout movement. The indicator is not proof of network success, observations or quota charges. HTTP 451 blocks explain repository suspension separately from rate waiting and offer Refresh to retry. Clear log/Refresh retain counts; restart resets them. Counts are dispatched requests, not charged quota. The latest 100 bounded metadata records never include tokens or response bodies.

Owner, repository, global type, per-repository type and actor display rules **intersect**; parent/global/master gates win. **Hide types** creates a per-repository all-off baseline with explicit exceptions, including future types; **Show types** restores global inheritance. `(global off)` remains authoritative.

**Actions** opens a vertical menu with keyboard-reachable actions. Show/Hide and repository Unwatch use all/matches scope. Hide preserves watch; Unwatch preserves display/history. Enable/Disable uses full-catalog repository full-name matches **including disabled rows**, and changes parent participation only when the owner name matches. To target one repository, search its full name and check the match count. A repository-only query cannot override a disabled parent; use an owner query or clear search to re-enable it. **Show disabled** only reveals rows. People/types never have watch actions. App selections never mutate GitHub watch/star settings.

Discovery inherits disabled/unpolled under disabled owners, watching under enabled watched owners, otherwise enabled/unwatched. The first complete catalog is silent. Later eligible discoveries show one sentence with **×** and optional **+** to start watching only. Already-watched items omit +; disabled-owner items have no notice. Plus does not show/enable/dismiss; × changes no preferences. Seen/dismissed IDs are session-only, preserved by Refresh and reset on source/accepted account changes.

For example: expand `owner/repo`, choose **Hide types**, then check `PushEvent` and `PullRequestReviewEvent`. That repo shows pushes/reviews only; other repos retain their own choices. Type filters do not reduce collection; hiding a repository also preserves watching. Use Unwatch or Disable to stop its polling. The Subscriptions search only finds tree rows and does not filter the event stream. It may narrow displayed children, but the owner checkbox always applies to the entire owner, not only those matches.

Changes apply immediately and persist with position, independent ticker/configuration dimensions, owner/repo expansion and `Preferences.subscriptions` queries/category. Serde aliases read legacy `settings`; the former App tab migrates to Repositories. Startup always opens expanded Activity with empty feed search and no temporary facets, even after quitting in configuration or collapsed. Settings search has no new restart persistence. Subscriptions, Activity enabled, source mode, interval, geometry and event history are not reset. Saved preferences include search text and numeric facet IDs; they are local configuration, not GitHub data exports. On macOS: `~/Library/Application Support/dev.killallgit.gh-ticker/preferences.json`. The new `live_github` flag and validated `poll_interval` (seconds) live here—not credentials or event bodies. Polling defaults to 60 seconds; the selector offers 30, 60, 120, and 300. Config values must be 15–86,400 seconds.

Persistence applies to both normal (`task dev`) and mock (`task dev:mock`) launches. Mock launches use `mock-preferences.json` beside the normal preferences file; the two profiles don't overwrite each other's choices. Switching source modes inside a normal launch keeps that normal profile. Settings must be readable/writable; the footer warns when saving is disabled or failing.

Saves replace the document only after writing a temporary file; failures retry. Unreadable/invalid existing settings disable saving for that session to preserve the original. Repair or move the file and restart to enable saving again.

## Sounds

Sounds are opt-in in Settings and default off. Choose **All Events** or **Per Event Type**, with local-file **Browse / Preview / Clear** controls; an unassigned type is silent. Preview works while sounds are disabled; disabling aborts playback. File paths are stored in preferences; clips have a 30-second limit. The bounded eight-item queue coalesces duplicate paths within each batch.

Automatic playback accepts only fresh LIVE resource observations returned by a successful archive commit, using those exact committed IDs and persistent subscription filters, not temporary search/view facets. Baselines, replayed commits and supplementary Events are silent. History, duplicates, stale replies, and malformed batches never trigger sound. macOS uses `afplay` for WAV/AIFF/MP3/M4A. Windows WAV support is code-tested only; Linux has no picker, but path input works. Native-picker automation, Windows playback, and all-OS operation are not verified.

## Polling bounds and limitations

- Sequential GETs, one in-flight request, and a one-second dispatch deadline preserved across cancellation; the UI thread never waits on `gh`. Manual Refresh is debounced by 500ms. Activity pause preserves retained data and selections.
- Per-repository/resource-job timing uses the slower of the configured minimum and GitHub's `X-Poll-Interval`.
- Primary-budget headers pace requests; exhausted budgets wait until reset. Known budget snapshots survive missing headers until their reset; headerless non-304 responses conservatively reduce the cached remaining count. `Retry-After` seconds/HTTP dates and exponential 60s–15min failure backoff are respected. Backoff is conservative across the source. An oversized branch inventory instead receives a stream-local 60-second cooldown plus the normal one-second yield, without pausing healthy streams. Short HTTP 5xx retries preserve the last durably committed comparison while dropping partial pages; an absolute first-retry cutoff also prevents suspension or repeated failures from renewing stale coverage; a dispatch-to-processing/backoff interval reaching 15 minutes, cold start, Refresh, pause, malformed reply or transport error still recovers quietly.
- During enforced waits, the expanded footer replaces its ordinary status and the collapsed bar adds status beside the event name: **Resuming in MM:SS** for a known next-attempt deadline, including a later repository/server interval, or **Waiting for GitHub** when reset/retry timing is unknown. This is not a guarantee that GitHub will accept the next request. The existing UI clock updates the text without extra API calls; pause/offline hides it, and refresh/mode changes cannot bypass waits. There is no budget popup or override.
- HTTP `451` suspends only the affected repository until explicit Refresh; it is not a rate limit. Blocked replies never leak into the stream or sounds.
- Resource jobs cache ETags per page; `304` reuses that page's native records and requires a cached page. Cache advancement waits for a complete cycle and durable snapshot commit. Supplementary Events retain first-page conditional requests and commit their ETag only after the cycle's pages succeed.
- Resource routes use `/repositories/{repository_id}/…`. Branch inventories follow at most three 100-record pages and reject an incomplete inventory. Non-branch families accept only the first recent 100 records and do not follow next-page links; requests for non-branch pages beyond page one are rejected. Discovery is capped at 100 repository pages; an incomplete catalog is not applied.
- `gh` requests time out after 30 seconds; stdout/stderr are bounded. Cancellation kills the subprocess. No shell or token extraction; received event objects are written only to the local SQLite archive below.
- Queues and large repository counts can make actual intervals much longer than N seconds. Nothing polls after the app exits.
- Initial resource polls establish quiet baselines, not an exhaustive history. A clock rollback quietly rebaselines until the retained completed-time high-water mark is reached. First-seen releases use non-draft publication time, not commit `created_at`, for arrival eligibility; draft/null-publication records seed quietly, while later tracked edits/publication transitions can appear as changes. See the [collection contract](PRODUCT.md#collection-archive-and-diagnostics). Submitted reviews and review-thread resolution are not collected. The recent workflow window can miss changes to older runs. No disappearance establishes deletion, and transitions between polls can be missed. Supplementary Events have GitHub's **30-second to 6-hour** latency and **30-day/300-event** cap; these are Events limits, not resource guarantees.
- Startup/live-mode entry restores the latest **100 mixed activity records** from resource observations and legacy indexed Events, using their respective sort times and stable tie-break keys, not repeated receipts. Search/display rules apply to the loaded page. The background live/subscription cache caps at 2,000 events. Pagination/index internals remain, but Newer/Older, page labels and grouping controls are no longer exposed; history UX redesign is backlog `.8`. Completed discovery hides inaccessible repositories, including an empty catalog, without deleting archive rows.

Direct-resource snapshots expose observed changes, not a complete mutation log. Authored-user feeds, webhooks and archive-wide search/export remain future work. See the [data inventory](docs/github-data-inventory.md) and [request-volume diagnosis](docs/github-request-diagnosis.md).

## SQLite event archive

Raw Events receipts and native resource responses persist in **`events.sqlite3`** in the native application data directory. On macOS: `~/Library/Application Support/dev.killallgit.gh-ticker/events.sqlite3`. `--mock` uses a separate **`mock-events.sqlite3`**. Neither is reset on startup; there is **no pruning, retention limit or automatic vacuum**. Raw Events keep duplicate receipts; resource request keys and snapshot tokens provide idempotent replay rather than duplicate live effects. SQLite is bundled with the Rust dependency.

`event_receipts` contains `id`, `received_at_unix_ms`, `source`, `origin` (`live`, `captured`, `synthetic`), and `event_json` (the original JSON value). Each received value gets a row, including duplicate source IDs, unknown types and malformed provider objects. Arrays from successful supplementary event-feed replies are archived **before typed parsing or display filtering**, with origin `supplementary-live`; they do not enter new live activity. Existing live/captured/synthetic receipts retain legacy history replay. Already-received stale replies are archived but never applied to the feed. Aborted requests with no received reply and `304` responses produce no receipts. Excluded/unpolled repositories and GitHub-unexposed activity cannot be captured.

Writes use atomic batch transactions, WAL and FULL synchronous durability. An unavailable archive pauses new live collection. Failed writes keep the batch in memory, pause new requests and retry every five seconds; errors appear in Settings. Retried resource samples retain their actual receipt/observation times. A storage acknowledgment more than 15 minutes after sampling makes the next fresh resource cycle a quiet rebaseline, not catch-up animation or sound. Keep the app open until the error clears to preserve a pending batch. Startup restores one mixed activity page, not the whole database. A GitHub-specific legacy Events index points to the latest valid replay-eligible receipt for each event (excluding `supplementary-live`); malformed raw receipts remain archived but do not consume page slots. On first history access, existing receipts are backfilled in 500-row transactions. A checkpoint makes retries incremental/idempotent and catches receipts from older app versions. The index adds per-unique-event storage overhead to the raw-archive estimate below. This is an additive schema change: raw tables/append behavior are unchanged, so older binaries can still read/write them. To rebuild only the derived index, both `github_event_history` and its `archive_index_state` checkpoint must be rebuilt together; never remove `event_receipts`. Existing `tmp/event.log` files are left untouched, are no longer written, and are not automatically imported.

Resource storage is additive: `resource_receipts` preserves byte-exact native response bodies and context; `resource_state` and `resource_stream_checkpoint` track meaningful versions and completed streams; `resource_observation_history` holds durable observations; `resource_committed_snapshots` supports idempotent replay. Meaningful versions hash selected canonical fields with versioned SHA-256, while replay fingerprints hash the entire serialized snapshot input. They serve different purposes. Replay accepts legacy full-snapshot JSON and embedded observations as well as compact fingerprints and ID references.

The additive nullable `baseline` column is backfilled only from an explicit legacy JSON boolean. Remaining NULL means unknown, never false or proven quiet. First-session, restart and Refresh baselines update state silently, including prototype version replacement. Existing `event_receipts` and legacy replay remain intact; no archive deletion, destructive rewrite or fabricated history is required. See [migration details](docs/subscription-preferences.md).

**The archive can contain private repository names, comments and other sensitive payload content.** Database/WAL/shared-memory files are owner-only on Unix and ignored by Git. Do not share them casually. No authentication headers or CLI credentials are added. The master switch stops new collection, not existing history.

Observe actual growth with read-only tools (macOS example; `sqlite3` CLI is optional):

```sh
DB="$HOME/Library/Application Support/dev.killallgit.gh-ticker/events.sqlite3"
ls -lh "$DB" "$DB-wal" "$DB-shm" 2>/dev/null
sqlite3 -readonly "$DB" 'SELECT origin, count(*) FROM event_receipts GROUP BY origin;'
```

An offline estimate using 20 bundled public captured payloads repeated into 10,000 receipts measured **1,616 bytes/receipt** including SQLite overhead (1,481 bytes mean JSON). At 1k / 10k / 100k receipts per day: approximately **0.05 / 0.45 / 4.52 GiB per 30 days**. Actual mix and repeated deliveries matter; active WAL/shared-memory files add space. Reproduce without network access or UI:

```sh
cargo run --locked --offline --example archive_size
```

The existing startup diagnosis found zero receipts in the actual running SQLite archive and the legacy log. The received-event/reopen regression passed; no history was fabricated or imported, and no startup code fix was needed. That historical diagnosis used no UI launches or screenshots. Current and historical restart/budget proof is scoped in [verification status](docs/e2e-verification.md). Further unrelated disruptive testing requires fresh approval.

## Offline mocks

Mock mode loads 20 [captured public events](fixtures/sources/github/captured/events.json) and five explicitly labeled [synthetic examples](fixtures/sources/github/events/) for pushes/PRs/comments/reviews missing from that snapshot. Rows say **Captured**, **Synthetic**, or **GitHub** according to their actual origin; modes never mix live events with examples.

The [public captured-fixture README](fixtures/sources/github/captured/README.md) inventories 11 API response bodies. Native resource parsing and archive/scheduler tests use public or synthetic fixtures without converting them into Events envelopes; live collection never overwrites the captures. No private account data or credentials are stored in fixtures. Mock counts mean saved samples; live counts mean retained session events, not GitHub totals.

## Component names

Use the [component glossary](docs/component-glossary.md) for shared terms: activity feed, context header, inline configuration, drag bar, status footer, display check, watch eye, Actions menu, inline notice, Debug window, event and receipt. UI anatomy lives there; visual/interaction rules live in [DESIGN.md](DESIGN.md).

## Module ownership

```text
src/
  app.rs                     # Messages, async task/cancellation wiring, window/tray state
  app/view.rs                # Primary Activity/Filters/Settings views and independent Debug
  app/components.rs          # Shared production/gallery search, table header and selection row
  app/gallery.rs             # Debug-only, memory-only component host
  app/inline_notice.rs       # Shared sentence/action/dismiss component
  preferences.rs             # Native settings storage and safe restore
  event_archive.rs           # Private, durable raw SQLite receipts; no pruning
  sources/github/
    client.rs                # Read-only bounded asynchronous gh API transport
    live.rs                  # Discovery, Events/resource jobs, rate-aware scheduling
    resources.rs             # Seven native resource families, ID routes, meaningful versions
    activity.rs              # ActivityRecord projection, optional actors/times, mixed cursor
    events.rs                # GitHub envelope, original JSON, display helpers
    feed.rs                  # Bounded GitHub feed, deduplication, catalogs/search
    drilldown.rs             # Temporary grouping/facets and latest-first group order
    filters.rs               # GitHub owner/repository/type/actor selections
    owners.rs                # Owner/org catalog grouping and search scope
    mocks.rs                 # Offline fixture loading and provenance
```

These remain GitHub-specific objects, not a universal cross-provider event interface. Additional providers should own sibling modules under `sources/`.
