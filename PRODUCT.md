# Product

<!-- impeccable:product-schema 1 -->

## Platform

Native desktop (Rust / Iced).

## Stack

Rust and Iced, explicitly requested. macOS-first validation inferred from the development machine; other desktop platforms are not yet verified.

## Product Purpose

A passive event-stream ticker that shows activity in repositories and from teammates the user follows. GitHub is the first source; future sources must have clear ownership boundaries. The small always-on-top overlay stays where the user puts it and collapses into a bar.

## Capabilities and Constraints

Current build: a live GitHub repository-event ticker via the existing gh login, with a separate offline mock mode (20 captured + 5 labeled synthetic examples). Live startup checks the account, discovers accessible repositories, and polls enabled repository Events feeds with bounded asynchronous requests, rate-aware scheduling, pagination, conditional caching, and deduplication. Non-clickable rows show a blue authored canonical-metaphor SVG icon (hover: exact `Kind - action` slug), primary title, secondary repository, and right-aligned local time: today in 12-hour AM/PM, yesterday, or N days ago. Time hover preserves the exact source timestamp and origin. PR `synchronize` says “push commits” with a push icon; source kind/action tooltip stays unchanged. Never infer PR activity from a branch push. Dark mode, All/Repos/Event types/People group views, reset-on-startup feed navigation, persisted repository/global-type/per-repository-type/actor filters, an expandable owner/org→repository→event-type Subscriptions tree, a master Activity enabled switch, interval/source controls, content-fitting height, persisted manual resizing, compact footer controls, draggable positioning, collapse/expand, and menu-bar Settings/Quit are implemented. Events and groups are newest source event first. No webhook receiver or dedicated resource collectors yet.

Current-build direction (the planned redesign below supersedes conflicting UI and subscription rules once implemented):

- Collect as much accessible activity as possible: pushes, PRs, comments, reviews, and other supported types. Include self, bots, drafts, and all types by default.
- The ticker always remains the stream. Collapsing shows the latest event name matching the current feed filters on one clipped line; the native collapsed window title also names it. Paused/empty/offline states remain explicit, and budget feedback sits alongside the name. The filter button and cog reuse one independent normal native Controls window ID, selecting shared top-level Filters or Settings tabs. Controls defaults to 840×640px, with a 640px minimum; its native X closes it independently. Opening/closing Controls never replaces, expands/collapses, or resizes the ticker. Filters owns repository/type/people subscriptions, which are app-local preferences, not GitHub watch settings. Settings owns master activity, source, polling, authentication, errors, Sounds, Open Debug, geometry and Quit. Open Debug and the error footer open an independent native Debug window.
- Reuse the existing GitHub CLI (`gh`) login rather than adding a separate token form or credential store. No GitHub App installation in the organization. Access remains subject to organization/token policies. An unsigned local macOS `.app` uses bundle ID `dev.killallgit.gh-ticker` for Amethyst targeting, with a Finder-friendly launcher preserving PATH plus standard Homebrew locations. Build does not install/launch it, and existing preferences/archive paths stay unchanged; signing/notarization and runtime Amethyst verification remain out of scope.
- Live GitHub calls are now authorized and wired in. Default mode is live; Settings can switch modes, and --mock provides isolated offline development with its own saved preferences profile. Live errors never silently substitute sample events. `fixtures/sources/github/captured/` remains public mock material, not a destination for private responses.
- Poll only while the app runs, within API/server limits. Delay is acceptable; completeness is not guaranteed. Future webhook transports remain possible.
- A ticker only: no unread inbox semantics, system notifications, or click actions. A single authored 700ms live-arrival expansion pushes old rows down with subtle shimmer on up to five new visible IDs; never on startup/history loads or older pinned pages. Frame subscriptions run only while animating; Fit waits for completion.
- Inspect source-specific payloads before choosing a common interface. Preserve original shapes and collection context; don't force providers into a notification model.

`docs/github-data-inventory.md` and `fixtures/sources/github/` document the source shapes. The captured feed/repository lists and supplemental synthetic feed events are wired into the UI; richer resource-response mocks remain inspection material. Original event JSON stays intact, including unknown fields/types.

Repository/global-type/per-repository-type/person filters intersect. Stable GitHub repo/account IDs and source type strings key selections. Missing local overrides default to all types included. Per-repo Hide types creates an all-off baseline with explicitly selected exceptions, including future types; Show types restores inheritance. Parent/global/master exclusions always win. Owners start collapsed by default. Owner checkbox changes affect all children, not only search matches; disabling an owner also excludes future repos unless a child is explicitly selected. Mixed selections show enabled counts. Owner/repo expansion, subscriptions, geometry, last `SubscriptionTab` and per-tab queries restore between runs in `Preferences.subscriptions`. Serde aliases accept legacy `settings`; the former App tab migrates to Repositories. `settings_window` now persists actual Controls geometry independently of ticker geometry; Controls visibility is not saved. Filter tables contain only Name, event count and checkbox, without redundant On/Off labels; owner mixed selections retain selected/total counts. Text tabs are right-aligned, transparent when inactive and navy on hover/selection; Feed search has more padding and a bottom gap. The empty state is centered on both axes at natural height measured for Fit. Startup opens the expanded activity feed with empty search, All events grouping and no view facets, never restoring Controls visibility or collapsed navigation. Owner filters use normalized owner logins; repo filters retain stable numeric IDs. Bulk actions affect only the current category's search matches. People filters cover actors seen in the current feed; account-wide teammate subscriptions are not implemented. Owner and repository exclusions affect polling; type/person filters remain local so collection stays broad.

## Redesign — agreed, partially implemented

Tracked by epic **`gh-ticker-7rs`**. Budget pacing/footer feedback (`gh-ticker-7rs.2`) is implemented; the remaining subscription/navigation/notice changes below are still the agreed target, not claims about shipped behavior. Existing collection limits, raw-receipt durability, authentication and privacy contracts remain in force. Implementation tasks live in Beads, not this document.

### Participation, collection and display

Three separate concepts govern repository activity:

- **Enabled / disabled:** persistent participation gate. Disabling stops polling, hides activity and removes the repository from the normal subscription list, without deleting history. **Show disabled** reveals it for re-enabling. Preserve its saved watch preference; re-enabling restores that preference subject to parent/master gates.
- **Watching / unwatched:** background repository polling and storage of newly received activity. Unwatching leaves existing history and display selections intact. This is app-local, not GitHub's watch setting.
- **Shown / filtered out:** checked means activity shown; unchecked filters it out without changing watching. Checking an enabled unwatched repository also starts watching. Other active display filters still apply.

Owner/org rows have both display and watch controls. Owner watch-off unwatches all children and sets an unwatched baseline for new children. Owner watch-on watches only enabled, checked/shown children, leaving disabled or filtered-out children untouched. Owner display-show shows and watches enabled children only; display-hide leaves watch preferences unchanged. Disabled parent and master gates remain authoritative.

Newly discovered repositories inherit as follows:

| Organization state | New repository state |
| --- | --- |
| Disabled | Disabled; no polling; available through Show disabled |
| Enabled and watched | Enabled and watching; polling begins automatically |
| Otherwise | Enabled and listed, but unwatched/unpolled |

People and event-type choices remain **display-only**. They do not reduce repository requests or prevent storage of received raw events. No actor/type collectors or account-wide people subscriptions are added in this slice.

### Minimal navigation and contextual search

Filters and Settings replace the feed inside the main window. **Back to activity** restores the feed and its prior dimensions. Configuration defaults to **840×640 logical pixels**, clamped to the available screen, with resizing remembered independently of ticker size. Collapse/expand preserves the active view and its dimensions; startup still opens the expanded activity feed. Menu-bar Settings selects and expands Settings; Show activity selects and expands the feed at ticker dimensions. Enabled polling, archiving and optional sounds continue throughout.

One search bar remains at the top across views, with contextual labels and independent remembered queries when switching:

- **Activity:** narrow events; the existing startup search reset remains.
- **Filters:** search the selected Repositories / Event types / People category; each category remembers its own query. Bulk actions follow that category/search scope.
- **Settings:** leave all settings visible, highlight matches and scroll to the first match without changing values.

Remove feed grouping buttons, Newer/Older controls, page metadata and footer item counts. Preserve archive data and latest-page restoration; history navigation redesign is iceboxed. Keep error status left-aligned and diagnostics accessible.

### Actions, notices and budget feedback

Use one subscription actions dropdown for Enable/Disable, Show disabled and bulk actions. Without search, **Hide all / Unwatch all** affect all applicable repositories; during search, **Hide matches / Unwatch matches** affect matching repositories only. Hiding changes display, unwatching changes collection, neither deletes history. Owner controls retain explicit owner-wide scope rather than becoming search-scoped bulk actions.

New-repository notices are minimal: one descriptive sentence, **×** to dismiss and **+** to start watching only when not already watched. Already-watched repositories have no +. Repositories under disabled orgs produce no notice. Dismissal changes no repository state. Use a reusable inline notice, not a modal or Review workflow.

Implemented in `gh-ticker-7rs.2`, following the [request-volume diagnosis](docs/github-request-diagnosis.md): existing scheduling slows requests as available budget falls and waits for reset when exhausted. Budget snapshots survive missing headers until reset; headerless non-304 responses conservatively spend the cached remaining count. The expanded footer replaces its ordinary count/source label during waits; the collapsed bar keeps the latest visible event name and adds waiting feedback beside it: **Resuming in MM:SS** for a known next-attempt deadline, respecting later repository/server timing, or **Waiting for GitHub** when rate-limit timing is unknown. A countdown predicts the next permitted attempt, not guaranteed API recovery. The read-only status uses the existing UI clock, never a budget probe. Pause/offline hides waiting feedback; refresh and source changes retain enforced waits. No blocking budget alert, override of GitHub limits or separately stored credentials. Separate watch controls remain planned in `gh-ticker-7rs.3`.

A **development-only component gallery**, launched by a dedicated command in a separate native window, demonstrates shared production components and states. No everyday gallery control is added.

### Remaining implementation details

Resolve within the relevant beads before relying on assumptions: preference migration; exact default ticker-width adjustment; menu targeting for individual Enable/Disable actions; notice dismissal persistence and initial-catalog handling; Settings no-match feedback; exact gallery launch command. Do not expand this slice into new collectors or history UX.

## Existing archive and deferred decisions

Account-wide people subscriptions, archive-wide search/export and resource-snapshot change rules remain undecided. Startup loads the latest 100 unique archived GitHub events, with Newer/Older keyset pagination and a pinned older page during live arrivals. Search/grouping/subscription filters apply to the loaded page. The background live/subscription cache still retains up to 2,000 events. An additive, incrementally backfilled GitHub index supports bounded page reads without discarding duplicate/raw receipts. Every received raw event value, including duplicates, persists before parsing/display filtering in a private SQLite event archive with no pruning. It lives in the native data directory, separate from fixtures; --mock uses its own database. No archive is reset on startup. Failed writes pause new requests and retry the in-memory pending batch. The previous per-run JSON log is retired, left untouched and not imported. The startup diagnosis found zero receipts in the actual running SQLite archive and legacy log; the received-event/reopen regression passed without fabricated history, imports or a startup code fix. The master switch pauses new collection/display without clearing filters or history. View navigation resets on startup while subscriptions and layout persist. Shared component/domain terms are documented in docs/component-glossary.md. Credentials remain managed by gh; the app must not copy them into preferences or fixtures. Shipping platforms beyond macOS remain unverified.

## Runtime and sound contracts

GETs are sequential with one in flight; a one-second dispatch deadline survives cancellation. Manual Refresh is debounced by 500ms. Activity pause preserves data/selections. HTTP 451 suspends only the affected repository until explicit Refresh, not rate-limit reset; blocked replies cannot leak into display or sound. Conditional caching preserves events on 304 and has been exercised with actual conditional replies. Debug exposes status plus at most 100 recent request-metadata records (endpoints, HTTP codes, ETags, rate/backoff/blocked state), never tokens or bodies.

Opt-in Sounds defaults off: All Events or Per Event Type, local-file Browse/Preview/Clear, silent unassigned types. Paths persist in preferences; clips are limited to 30 seconds. Preview works while disabled; disabling aborts playback. An eight-item bounded queue coalesces duplicate paths per batch. Automatic sound requires accepted LIVE events with new unique database IDs passing persistent filters, not temporary view facets/search. History, duplicates, stale replies and malformed batches are silent. macOS uses afplay for WAV/AIFF/MP3/M4A; Windows WAV is code-tested only. Linux has no picker; path input works. Native-picker automation and all-OS playback are not verified.

## Verification

Earlier native Controls/Debug independence, conditional 304, 451 suspension, greater-than-one-second dispatch spacing, coalesced sound, silent archive restoration, and natural short-ticker height passed the repeatable macOS harness. Budget-footer changes have non-UI regression coverage, but current UI testing is deferred by user instruction; obtain fresh approval before any native verification. See docs/e2e-verification.md for proof and limits; Windows and native file-picker interactions were not exercised.
