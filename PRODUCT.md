# Product

<!-- impeccable:product-schema 1 -->

## Platform

Native desktop (Rust / Iced).

## Stack

Rust and Iced, explicitly requested. macOS-first validation; other desktop platforms are not yet verified.

## Product purpose

A passive, always-on-top repository activity ticker alongside your main workspace. GitHub is the first source. No inbox/unread state, desktop notifications or event-row click actions.

## Current runtime

The current worktree implements the active minimal-ticker implementation scope of epic **`gh-ticker-7rs`**; the unrequested `.16` native integration checks were canceled by the user, not passed. The rules below describe implemented behavior, not a future redesign.

Live mode uses your existing `gh` login: identify the account, discover accessible repositories and poll seven direct-resource families for participating, watched repositories: branches, pull requests, issues, issue comments, inline review comments, workflow runs and releases. Supplementary Events responses are raw-only, not live rows or effects. No token form, credential copying, GitHub App installation or webhook setup. Access remains subject to account/organization policy. Live failures appear as errors, never sample activity. `--mock` starts offline with 20 captured public events and five labeled synthetic examples, using separate preferences and archive files.

### Ticker and inline configuration

- The ticker defaults to **420px wide**, resizable from 320–1600px. Automatic height follows measured content, up to 640px and 85% of the reported monitor height where available; overflow scrolls. Manual resizing persists. Coalesced/no-op programmatic resize timeouts that already match the desired geometry preserve automatic height.
- The expanded **28px drag bar is flush and full-width**, with no outer or internal margin. Its minus button has a 28×28px hit target. Content retains 8px side/bottom breathing room; Debug retains its 8px inset. Collapse remains **44px total height**.
- Filters and Settings replace Activity in the **same native window**. There is no production Controls window. **Back to activity** restores the feed and its prior dimensions. Configuration defaults to **840×640px**, minimum **640×400px**, with independent saved sizing in `settings_window`. Dimensions clamp to the monitor dimensions returned by the window API, not a verified OS work area.
- Collapse/expand preserves the active view and restores its size. Menu-bar Settings selects and expands Settings; Show activity selects and expands the feed at ticker dimensions. Startup always returns to expanded Activity with empty feed search and no temporary facets. Navigation does not pause enabled collection, archiving or optional sounds.
- Grouping buttons, Newer/Older, page metadata, footer item counts, ordinary GitHub/source footer text and the manual **Fit** button are removed. Automatic fitting and archive internals remain. Footer **Error** is leftmost and opens Debug; budget waiting text, settings cog and resize grip remain.

### Contextual search

One common header search serves Activity, Filters and Settings, with separate queries restored across view switches. Filters remembers a query for each Repositories / Event types / People category. Existing subscription query persistence remains; this does not add Settings-query restart persistence.

Activity defaults to the last **24 hours**, using the same occurrence/observation timestamp as feed ordering. A small right-aligned **Show All** text button below the search field removes only that age limit; it becomes **Hide Older** to restore it. Existing search, display filters and loaded-history limits still apply. This is session-only display state (restart returns to 24 hours), never a collection, storage or subscription change. The boundary is inclusive; unknown timestamps are not assumed old.

Activity search narrows loaded events. Filters search narrows its category and scopes bulk actions. Settings search **keeps all controls visible**, highlights matching rows and scrolls to the first; **No matching settings** reports no matches. Clear removes highlights. Matching is recalculated when live-source or Sound mode changes alter the available controls. Search never changes preferences or watching by itself.

### Participation, watching and display

These are separate app-local concepts, never GitHub's own watch setting:

| State | Effect |
| --- | --- |
| Enabled / disabled | Persistent participation gate. Disabling stops polling, hides activity and removes the normal subscription row without deleting history or its saved watch preference. Show disabled only reveals rows. Re-enabling restores the saved watch preference subject to parent/master gates. |
| Watching / unwatched | Background repository polling and storage. Turning watch off retains history and display selections. The right-edge eye indicates watching. |
| Shown / filtered out | Compact check-icon display selection. Hiding leaves watching intact; showing an enabled unwatched repository also starts watching. Other display filters still apply. |

Owner watch-off unwatches all children and establishes an unwatched baseline for future children. Owner watch-on watches only enabled, shown children. Owner display-show shows and watches enabled children; display-hide leaves watch preferences unchanged. Disabled children remain disabled. Owner controls are owner-wide even during search; parent/master gates remain authoritative. The Repos filter list separates Watched and Unwatched owner groups using effective child watch state, not just the future-child owner default. A watched child stays under its owner in the first section. Checked/mixed owners sort first within sections; expanded repositories are grouped Shown then Hidden. Primary owner labels show only the name, with activity counts retained in their own column. Row identity preserves keyboard focus as toggles reorder items. While an owner is expanded, watch edits keep its current section placement until collapse or reopening Filters; state changes still take effect immediately. Compact 12px labels dim when unwatched, independently of display selection. The list omits explanatory prose above the table and footer/help text below it.

Repository, owner, global-type, per-repository-type and actor display rules intersect. Stable repository/account IDs and source type strings key selections; owners use normalized logins. Per-repository **Hide types** creates an all-off baseline with explicit exceptions, including for future types; **Show types** restores inheritance. Global/parent/master exclusions win. People means known actors in collected activity, not account-wide teammate subscriptions. Resource observations have no attributed action actor; hiding known actors does not exclude unattributed observations. **People and event-type filters are display-only:** no watch eyes, collectors, reduced API usage or prevention of raw storage.

### Subscription actions

A keyboard-reachable **Actions** button opens a vertical action menu; each action participates in focus traversal. Show/Hide and repository Unwatch use all/matches labels according to the category query. Hide changes display only; Unwatch changes collection only, preserving display/history. People/types have no watch actions.

Repository Enable/Disable targets **full-catalog full-name matches, including disabled repositories**, not just rendered or expanded rows. It also changes parent participation only when the owner name matches the query (all owners with an empty query). To target one repository, search its full name. A repository-only query cannot override a disabled parent: search the owner or clear the query to re-enable it. **Show disabled** is read-only visibility, not enable or watch.

### Discovery and notices

New repositories inherit participation/watch state after complete catalog reconciliation:

| Owner state | New repository |
| --- | --- |
| Disabled | Disabled and unpolled; accessible through Show disabled; no notice |
| Enabled and watched | Enabled and watching automatically |
| Otherwise | Enabled and listed, but unwatched/unpolled |

The first successful **complete** catalog, including an empty one, is silent: no initial bulk notices. Later eligible discoveries appear one at a time below Activity search, using the shared inline notice: one sentence, **×** to dismiss and optional **+** to start watching. Already-watched repositories show only the sentence and ×. Plus does not enable/show a repository or dismiss the notice, and never overrides a disabled parent. Dismissal changes no preferences.

Seen IDs and dismissal are session-only, survive Refresh, and reset on source or accepted account-ID changes. Partial, failed and stale catalogs do not establish the baseline. No Review screen or approval gate delays inherited watching.

### Event presentation

Rows remain non-clickable: blue authored source-kind SVG, primary title, repository metadata and right-aligned local time including seconds/day labels. Resource rows explicitly say **Observed**, use actual response receipt time even after storage retries and keep source update time separately; they do not invent occurrence times or action actors from authors/reviewers. Legacy Events retain occurrence time and actor. Hover preserves kind/action, timestamp and origin. Legacy PR `synchronize` says “push commits”; branch observations never imply PR activity.

Live batches reveal one row per second with a 900ms expansion/shimmer. Pending arrivals merge across repositories by activity sort time independently of search/facets: resource observation time or legacy Event occurrence time, newest first. Raw storage is immediate; animation and optional sound require the exact IDs returned after durable observation commit. Baselines, replay and supplementary Events are quiet. Startup/history, stale replies and older pinned pages never replay animation. Automatic fitting grows during reveals and defers shrinking until visible animation finishes.

## Collection, archive and diagnostics

GETs are sequential, one in flight, with a one-second dispatch deadline preserved across cancellation. Refresh is debounced by 500ms. Polling defaults to 60 seconds; repository/server intervals, budgets and backoff can delay it. Collection runs only while the app runs; completeness is not guaranteed. Resource requests use numeric repository-ID routes. A transient HTTP 5xx retry discards incomplete pages but retains the last durably committed comparison only when the combined dispatch-to-processing/backoff interval is under 15 minutes; the original absolute recovery cutoff is also checked at actual retry dispatch and final sample receipt, and never renewed by repeated failures. A valid earlier receipt is not retroactively invalidated by later storage queuing. Cold starts, manual Refresh, pause, malformed responses, transport errors and long interruptions retain quiet-baseline recovery. Branch inventories follow at most three 100-record pages and reject incomplete inventories. An over-cap inventory cools down only its branch stream for 60 seconds plus the normal one-second yield; it does not impose global transport backoff on healthy streams. Other families accept only a recent first-100 window without following next-page links and reject requests for pages beyond page one. Submitted reviews and review-thread resolution are absent; older workflow-run changes can be missed. Missing records never prove deletion.

For each resource stream, a snapshot completed before its retained completed-time high-water mark commits as a quiet rebaseline: state advances without observations, animation or sound, and the checkpoint never moves backwards. Quiet handling lasts only while the clock remains behind that mark; normal change detection resumes on catch-up against the rebaselined state, without replaying suppressed changes. Actual observed timestamps are retained, not clamped or fabricated.

Outside quiet baselines, a previously unknown non-branch resource appears only when its birth time is strictly later than the prior completed checkpoint. Releases use `published_at` only when `draft=false`: GitHub's release `created_at` is the associated commit date, not release creation. Unknown drafts (even with a publication timestamp), null-publication records and older publications seed state quietly. Once tracked, meaningful draft edits and publication transitions produce **Changed**, not a fabricated creation event. Raw metadata, including `created_at`, is preserved; publication eligibility does not supply an occurrence time or action actor.

Budget pacing slows requests as available budget falls and waits when exhausted. Known budgets survive missing headers until reset; headerless non-304 replies conservatively spend the cached remaining count. Footer feedback says **Resuming in MM:SS** for a known next permitted attempt, respecting later server/repository timing, or **Waiting for GitHub** when timing is unknown. Collapsed feedback sits beside an optional new-activity notice. Only genuinely new accepted live observations populate that notice, independently of the selected archive page; show the newest eligible arrival for ten seconds, replacing/restarting on another arrival, then clear the event text and native-title suffix. Never fall back to older feed/history/mock rows, baseline/replay/304 responses or supplementary Events. The collapsed bar has Expand and optional Error/waiting feedback but no Settings cog/link; expanded chrome and the app menu retain Settings. The UI clock updates it without API probes. Pause/offline hides it; Refresh/source changes cannot bypass enforced waits. No budget popup or override.

HTTP 451 suspends only its repository until explicit Refresh, not rate reset, without leaking blocked events into display/sound. Conditional 304 preserves cached events. The app menu **Open Debug…**, Settings Open Debug and footer Error open the same independent native Debug window. Collection/source status and session-local dispatched request counts (polling versus account/discovery) stay above the scrollable diagnostics. The in-flight request occupies a fixed-height area; long endpoints scroll without moving the content below. A pinned latest-polling-dispatch indicator advances only when the app dispatches a collection request: its session sequence and elapsed seconds remain visible after a 500ms highlight. Account/discovery requests, UI ticks, replies, Clear log, Refresh and Debug reopening never create a polling pulse. It uses the existing independent Debug window, not the main ticker or another window. Clear log and Refresh preserve totals/last-dispatch state; restarting resets them. Request counts are not charged quota or proof of transport success. Diagnostics show timing, archive backlog, sound state and explicit HTTP 451 repository suspensions with a Refresh retry action, followed by geometry and at most 100 recent request-metadata records, never tokens or bodies. Scrollable Debug details also show the same compile-time build identity as exact `--version`: package version, schema-v1 SHA-256 source fingerprint, target and build configuration. Version routing exits before profile/archive/services/tray setup, including when combined with `--gallery`/`--mock`. Identity contains no runtime checkout paths, usernames or timestamps and requires no Git access. It covers Cargo manifest/lock, build script, recursive Rust sources, assets and fixtures; it is not a binary checksum or a reproducibility claim.

Raw Events values and byte-exact native resource responses persist before application in a private SQLite archive with no pruning. Resource state, checkpoints and observations commit transactionally. Initial/restart/Refresh baselines are quiet; only exact newly committed observation IDs drive live effects. Startup restores the latest 100 mixed resource/legacy records; hidden pagination/index internals and the separate 2,000-record background cache remain. Removing history controls does not delete history or add archive-wide search. Failed writes pause requests and retry the pending in-memory batch. Storage retry does not move the sampled observation/checkpoint time; acknowledgment more than 15 minutes after sampling makes the next fresh resource cycle a quiet rebaseline without catch-up effects. Normal/mock archives are separate; legacy per-run logs remain untouched and are not imported. Resource storage is additive: raw Events receipts and legacy replay remain intact. Selected-field meaningful versions and full-snapshot replay fingerprints use separate versioned SHA-256 hashes. Replay accepts prototype full JSON/embedded observations and compact fingerprints/ID references. The nullable baseline column backfills explicit legacy JSON booleans only; NULL remains unknown. Quiet baselines replace prototype versions without notifications. Credentials stay with `gh`; private responses never belong in public fixtures.

Subscription selections, expansions, last category/query, sounds and geometry persist in the active profile. Legacy `settings` aliases and former App-tab migration remain supported. See [subscription migration](docs/subscription-preferences.md), [data inventory](docs/github-data-inventory.md), [request diagnosis](docs/github-request-diagnosis.md) and [component glossary](docs/component-glossary.md).

## Sounds

Opt-in, default off: All Events / Per Event Type with local-file Browse/Preview/Clear; unassigned types are silent. Paths persist, clips stop at 30 seconds, and an eight-item queue coalesces duplicate paths per batch. Preview works while disabled; disabling aborts playback. Automatic sound requires fresh accepted LIVE observations with the exact IDs returned after successful archive commit, passing persistent filters, not temporary search/facets. Baselines, replay and supplementary Events are silent. History, duplicates, stale replies and malformed batches are silent. macOS uses `afplay` for WAV/AIFF/MP3/M4A; Windows WAV is code-tested only. Linux has path input without a picker.

## Development gallery

`task dev:gallery` (or `cargo run --locked --offline -- --gallery`) opens a separate debug-only, memory-only gallery using production check/eye controls, selection rows, search, table headers, inline notices and standard buttons. Routing occurs before preferences, archive, services or tray access; no everyday entry point is added. Release builds reject the flag with exit 2 before user-data access; an empty-temporary-HOME check confirmed no files were created.

## Verification and explicit backlog

Final frozen-source proof passed **544 Rust / 95 Python tests**, formatting, strict Clippy, release/bundle builds, **ten native runs / 82 capture checks** and isolated LaunchServices `--mock` smoke. Fresh independent core/UI reviews reported no findings; separate final DevOps verification passed all gates. See [verification status](docs/e2e-verification.md) for evidence integrity, separately from published PR status and historical results. Earlier pre-resource results do not verify the current collector.

The user's Collapse/Settings report remains **unreproduced** (reported build unknown). Actual-widget pointer and native 44px-collapse fixture proof do not establish that user issue or a sluggishness root cause as fixed. A new debug polling overlay is **not implemented** and is outside this landing. History UX redesign (`gh-ticker-7rs.8`) and screen-reader semantics (`.17`) are explicit backlog. Keyboard focus/operation and hover text are implemented, but actual OS key gestures and tooltip hover remain unverified: `CGPreflightPostEventAccess=false`, with no prompts or event posting attempted. Native OS-key/hover follow-up (`.16`) was canceled by the user, not verified; these limits are nonblockers for review and commit of the existing work. Current fixture-bundle and LaunchServices evidence is scoped in the verification document; it does not close these OS integration limits. Literal Finder/live-profile interaction and the cause of earlier unbundled resizing are not established. Windows, native file pickers, signing/notarization, account-wide people feeds and archive-wide search/export remain unverified or out of scope.
