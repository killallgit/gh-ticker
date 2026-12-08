# Native windows and event-delivery verification

## Filters expansion and development launch tasks (2026-12-07)

Current non-GUI gates pass **623 all-target Rust tests, 108 Python tests**, formatting and warnings-denied Clippy, plus a debug build. A fresh independent local review found no scoped Filters findings. The production-root CPU pointer regression failed before the fix and passes after it: owner/repository names and their broad padded targets expand/collapse children, icon-only checks change display independently, and watch eyes retain their own behavior through owner/repository reordering using the same widget tree. Hidden checks now draw an empty outline instead of a dim checkmark; keyboard/focus coverage remains green. This fixes the source interaction mismatch, not an unidentified running build or the separate missing-data incident.

Full-branch review additionally found GraphQL `RATE_LIMITED` primary exhaustion incorrectly imposing shared REST backoff. A failing-before/passing-after regression now verifies `remaining=0` with a known reset gates GraphQL only; explicit secondary/abuse and valid Retry-After signals retain shared limits even alongside exhaustion. Budget classification does not mistake positive points below query cost for primary exhaustion. This is a source-proven pacing fix, not attribution of the missing-recent-data incident.

Final gates exposed a shutdown-test race: an interrupted malformed request may never create its log. The test now establishes a healthy authenticated loopback request and waits for its deadline cleanup before the disruptive client. Shutdown/thread/listener/redaction assertions remain; the focused test passed twenty consecutive runs, and all 108 Python tests pass.

The existing Taskfile also loads optional `.env` only for `task dev` and mirrors each development mode's combined stdout/stderr to its own overwritten `tmp/*.log`, retaining terminal output and pipeline failure status. Four isolated fake-credential/fake-Cargo checks cover dotenv loading, exported precedence, absent files and task scoping. Six synthetic launch checks cover both output streams, overwrite, terminal mirroring, failure propagation and restrictive log permissions across dev/mock/gallery. No real `.env`, credentials, private archive, GitHub API, native window or audio was accessed for these follow-ups. Finder/direct executable launches do not gain Taskfile dotenv or logging. See [development tasks](../README.md#development-tasks) and [credentials](github-http-collection.md#credentials).

## Isolated HTTP fixture integration (2026-12-07)

Final non-GUI gates pass: **617 all-target Rust tests, 108 Python tests**, formatting (including included App test modules), warnings-denied Clippy, debug build and release-example `cargo check`. The explicit ignored local Python-server/real-App integration test also passes; the other ignored network test was not rerun and no configured credential was read for this fixture work.

The live harness now uses its owned loopback HTTP server, not `gh` interception. The debug example validates a paired literal loopback address and injects a fixed-fake-token client before boot tasks; invalid/unpaired settings fail before archive/window access. Production has no fixture environment override; release examples reject live fixtures. Both proxies and redirects are disabled. Actual boot and completed debounced Refresh/cancellation dispatch to the injected client without replacing its cache.

The explicit headless cross-language test drives the real Rust App against the Python burst server: mixed REST/GraphQL collection, two byte-exact physical GraphQL receipts/four logical branch samples, all fourteen quiet first stream snapshots, six `b`-SHA observations, matching per-repository durable change commits and final state, no audio. A realistic one-hour primary reset permits ordinary revisits. Separate protocol/negative validator tests cover normal/restart counters, partial aliases, REST fallback/304, malformed requests, bounded reads/cleanup and archive corruption. Five actual-example headless guard invocations pass without creating the supplied archive. This is not rendered/native timing proof; the integration check advances dispatch time rather than sleeping.

Commands and safety boundary: [HTTP fixture verification](github-http-collection.md#isolated-live-fixture-harness). Evidence: `/tmp/gh-ticker-fixture-cross-language.log`, `/tmp/gh-ticker-fixture-refresh.log`, `/tmp/gh-ticker-fixture-rust.log`, `/tmp/gh-ticker-fixture-python.log`, `/tmp/gh-ticker-fixture-clippy.log`, `/tmp/gh-ticker-fixture-build.log`, `/tmp/gh-ticker-fixture-release.log`. Native windows, captures and audio were **not run**; existing native geometry/process guards and per-launch baseline requirements remain unchanged. Historical native evidence below is still historical.

## Direct HTTP/token and bounded GraphQL branch collection (2026-12-07)

HTTP migration gates at completion: **612 all-target Rust tests, 95 Python tests**, formatting (including the included App test module), warnings-denied Clippy and debug build pass. The explicit ignored public-network Rust-client/keyring smoke also passes: two public GraphQL repositories at measured cost 1, native REST and conditional 304. The existing `gh` credential was imported to the OS store without echoing/storing it in project files; this does not mint a PAT or change its permissions. New coverage includes alias identity/errors, GraphQL/core budget separation and measured query-cost pacing, HTTP-200 application-level throttle backoff, cancellation/unwatch, short-5xx recovery, physical receipt retries, independent durable member commits and quiet/changed/unchanged App effects. Two independent read-only review passes found four issues; all were corrected with regression coverage where applicable.

Evidence logs: `/tmp/gh-ticker-http-final-rust.log`, `/tmp/gh-ticker-http-final-python.log`, `/tmp/gh-ticker-http-final-clippy.log`, `/tmp/gh-ticker-http-final-build.log`, `/tmp/gh-ticker-public-http-smoke.log`. The fixture guard was exercised headlessly (`/tmp/gh-ticker-http-fixture-guard.log`, expected exit 2); exact `--version --import-token` exits with build identity before importer startup. Windows cross-check was attempted offline but blocked by an uncached `wgpu-core-deps-windows-linux-android v27.0.0`; no Windows credential/runtime proof is claimed. No GUI, native audio, LaunchServices or private-profile API inspection was performed.

At that migration's completion, the old native live harness intercepted `gh`, not HTTPS, so live-fixture mode was temporarily guarded fail-closed under follow-up **gh-ticker-7rs.41**. The isolated HTTP integration above replaces that guard with explicit validated injection; it does not renew historical native proof. Earlier native results below are historical, not proof of this transport. See [coverage, credentials, limits and rollback](github-http-collection.md). Branches are the only GraphQL family in this slice; the six other resource families intentionally retain REST.

## Source-proven recovery/resize fixes and safe build identity (2026-12-07)

Historical pre-HTTP offline gates: **598 all-target Rust tests, 95 Python tests, formatting, warnings-denied Clippy and diff checks**. Debug/release builds pass. No native GUI, LaunchServices, live API, audio or private-profile inspection was performed for this slice. All-target counts include repeated app suites in example hosts.

- **gh-ticker-7rs.22.4.1:** Settings → Back with unacknowledged/coalesced resize requests now retains automatic height when actual geometry already matches the target. The regression failed before the fix; a separate mismatched-geometry test preserves acceptance of compositor constraints. This source-level defect does not identify or reproduce the original reported build.
- **gh-ticker-7rs.25.1:** an oversized third branch page still rejects its incomplete inventory/cache, but imposes only a branch-stream-local 60-second cooldown plus one-second yield. Healthy streams dispatch after normal pacing; no global coverage-cap backoff.
- **gh-ticker-7rs.25.2:** short HTTP 500/502/503/504 retries discard staging while retaining a durably acknowledged comparison. Durable changed recovery emits once, replay and unchanged 304 emit nothing, and partial ETags remain uncommitted. Initial/Refresh/pause/parser/transport/long-gap quiet behavior remains. Independent review caught delayed queued-503 processing hiding a gap; a failing-before/passing-after regression now includes processing delays 0/800/840/901/2000 seconds and the total dispatch-to-retry 900-second boundary. Component re-review found that queued-processing issue closed. Fresh full-branch review then caught suspension after a failure concealing actual retry age, plus the Windows GUI-subsystem stdout gap. A non-renewable per-stream recovery cutoff now survives both suspension and repeated failures, with two more failing-before/passing-after regressions. The second full review found expiry during a successful in-flight retry; snapshot construction now checks final sample receipt too. A further failing-before regression covers one/two-page completion before/after cutoff and earlier valid receipts queued for later processing. Two full review rounds were followed by a focused independent closure check of that final change: P2 resolved, no remaining scoped issues, 46 scheduler tests passed.
- **gh-ticker-7rs.31:** existing Debug scrollable details and exact early `--version` share package version, schema-v1 SHA-256 source fingerprint, target and build configuration. Identity tests cover relocation/no-Git, traversal order/mtime stability, required inputs, names/content/additions/deletions, embedded assets/fixtures, directory watch coverage, missing inputs and symlink rejection. Headless Debug layout wraps identity at minimum/default widths; argument tests preserve ordinary routing and give exact `--version` precedence. The Windows version-only path preserves any valid inherited/redirected stdout, otherwise attaches the parent console and rechecks stdout; unavailable output exits nonzero instead of silently succeeding. The exact helper compiles to metadata for x86_64/aarch64 Windows MSVC targets. This is not a link/runtime test: interactive Windows and redirected file/pipe execution remain unverified on this macOS host.

Incremental Cargo checks against a disposable source copy verified nine states without cleaning: initial/no-change, unrelated documentation, Rust edit/restoration, nested Rust addition/deletion, embedded-asset addition/deletion. No `.git` or private data was needed; documentation does not affect identity. Only temporary source copies were edited. Proof summary: `/tmp/gh-ticker-incremental-identity-proof.json`.

Final external CLI proof: **27/27** direct debug/release/isolated bundled-launcher invocations containing exact `--version`, including all permutations with `--gallery`/`--mock`, exited zero within a four-second timeout. All had empty stderr, zero fake-`gh` calls and unchanged isolated HOME/XDG/TMP trees. Bundle output exactly matched release; debug/release source fingerprints matched while build profiles differed. Packaging used a fresh `/tmp` bundle, not the shared release bundle or LaunchServices. Final report: `/tmp/gh-ticker-final-cli-proof-202kb23s/report.json`; source fingerprint `ea74918c9bdfde8b115f01dfe2b13f6780e06c899be703455691732265c4dc9c`. This identifies selected source inputs, not binary bytes, reproducibility, or an already-running older executable. Historical frozen-artifact/native verification below remains separate.

The original missing-update and Collapse/Settings reports still need identified-build runtime evidence. Existing display-check versus participation semantics are unchanged; `.27`'s inline enable/disable clarification and explicitly deferred history/accessibility work are not claimed complete.

## Actual polling-dispatch indicator (gh-ticker-7rs.23)

Offline gates: **578 all-target Rust tests, 95 Python tests, formatting and warnings-denied Clippy**. Existing independent Debug gains one pinned 32px latest-polling-dispatch sequence/age line. Its blue highlight lasts 500ms after an app collection dispatch; the identity/age remain afterward. No additional window, main-ticker chrome, setting or persistence. Discovery, replies and UI ticks cannot create a polling pulse. Clear log, Refresh scheduling and Debug close/reopen retain state without restarting it; app restart resets it. This indicates application dispatch, not confirmed network transport, successful response, activity observation or quota charging.

Deterministic tests cover empty/fresh/exact-expiry/later-dispatch states, constant indicator height at minimum/default Debug widths including a saturated sequence and aged timestamp, and the actual collection-dispatch hook with dropped transport tasks. An in-flight attempt, Clear log, Debug reopening, Refresh scheduling and later discovery do not advance the polling identity or reset its age. Existing response/window/privacy suites remain in the all-target gate. No native GUI/hover, live API or audio run was performed for this slice.

Separately, the new actual-App quiet-Refresh proof for gh-ticker-7rs.25 verifies two changed Refresh baselines advance durable branch state without observations/effects, an unchanged ordinary sample stays quiet, and a later ordinary change produces exactly one observation/arrival. This documents current policy, not a fix for the unidentified user-runtime incident; see [current diagnosis](github-request-diagnosis.md#current-investigation-gh-ticker-7rs25-2026-12-07).

## Activity age window (gh-ticker-7rs.30)

Offline gates: **570 all-target Rust tests, 95 Python tests, formatting and warnings-denied Clippy**. Activity defaults to the last 24 hours; a small right-aligned Show All / Hide Older text button beneath the filter input toggles only the age limit. Existing search/display filters still apply; storage, collection, arrivals and saved preferences are unchanged. Session-only (restart restores 24h). Ordering timestamp is authoritative for legacy events and resource observations; boundary inclusive, unknown age not assumed old.

Deterministic tests cover exact 24h, one millisecond older, timezone equivalence, future/unknown timestamp policy, default recent-only feed, both toggle directions, search retention, and unchanged data/preferences/collection epoch/arrival state. Startup navigation regression explicitly proves the recent-only default before opting into timeless fixtures. Actual production-widget CPU layout/pointer tests cover both button states at 320/420/840px: below-search placement, right alignment, center/padded-edge activation, and no activation from adjacent blank space. Independent review found no functional defect; requested pointer coverage was added. No new native visual/hover capture, API or audio run.

## Compact filters and transient collapsed bar (gh-ticker-7rs.28 / .29)

Offline gates: **564 all-target Rust tests, 95 Python tests, formatting and warnings-denied Clippy**. Filter labels are 12px; unwatched names dim independently of their display check. Expanded owners retain their current watch section during eye edits, regrouping on collapse or reopening Filters. Actual-widget geometry regression compares all focusable control rectangles across repeated repository watch toggles in both directions; controls stay in place without a speculative minimum-height spacer.

Collapsed chrome keeps Expand and optional Error/waiting status, without Settings. Event text/native-title suffix only comes from exact genuinely new accepted live observation IDs, for ten seconds; another eligible new arrival restarts the deadline. Expiry leaves no historical fallback. Deterministic tests cover 9.999s/10s boundaries, replacement, pause, hidden notices, old loaded rows, independent reveal pruning, and new activity while an older archive page is selected. Production resource fixture asserts silent boot baseline, exact new notice ID, and no timer restart from 304 or supplementary old Events. Updated actual-widget pointer tests cover collapsed Expand and retained expanded Settings at three widths/on every inline page. Independent review identified a history-page dependency in the first implementation; selection/resolution now use the live feed with display filters, covered by the older-page regression.

No fresh native visual/hover capture, API or audio run was performed. Earlier screenshots below predate these changes.

## Filter usability refinement (gh-ticker-7rs.26 / .27)

Offline gates passed: **562 all-target Rust tests, 95 Python tests, formatting and warnings-denied Clippy**. Coverage includes a single Watch/Don't watch eye tooltip, 50% unchecked check-icon opacity, watched-first owner grouping even when only a child is watched, checked-first child sections, full-catalog state during search/disabled visibility, and actual-widget-tree focus preservation when rows move between sections. Owner labels contain only names; activity counts remain in the separate column. Top explanatory prose and footer/help text are removed. Existing owner/repository expansion and filter action semantics are retained.

Independent review found positional focus transfer in the first grouping implementation. Fixed with identity-preserving row reconciliation (canonical owner keys and stable repository IDs); actual view-diff regression passes. The helper also ignores void children to match Iced Column behavior, with regression coverage. No fresh native visual/hover capture or live API/audio run was performed. Whether checkmarks should change from display selection to participation enable/disable remains a user clarification, not an implemented behavior change.

## Debug usability refinement (gh-ticker-7rs.24)

Offline gates passed: **550 all-target Rust tests, 95 Python tests, formatting and warnings-denied Clippy**. New coverage checks menu-to-Debug reuse without changing the active page, dispatch counting versus blocked/idle calls, Clear log/Refresh preserving totals, read-only metadata diagnostics, all seven streams counted as suspended after repository HTTP 451, and stable 64px in-flight layout for idle/long endpoints at minimum/default Debug widths. Independent review identified the parent-suspension count omission; it was corrected with regression coverage.

No native GUI, live API or audio was launched for this refinement. The prior Debug capture was inspected as the incumbent reference; the new layout has not been visually captured. Native and release evidence below applies to the prior resource implementation, not this UI change.

## Prior direct-resource verification: passed

Final frozen-source gates passed: **544 all-target Rust tests, 95 Python tests, formatting and warnings-denied Clippy**. Release build, macOS bundle packaging, the full **ten-run guarded native fixture suite (82 capture checks)** and isolated release-bundle **LaunchServices `--mock` smoke** also passed. Regression coverage includes duplicate branch inventories rejected before the durable retry queue, conditional-response pagination metadata, clock-rollback quiet rebaselines with a retained checkpoint high-water mark, and release publication/draft eligibility. The latter two contracts have offline regression proof; native fixture success does not independently exercise those edge cases.

Fresh independent core and UI reviews covered the complete implementation diff and reported no findings; the separate final DevOps verification passed all gates. These results bind to the tested source and artifacts below, not an earlier published PR head. Subsequent documentation-only edits record that proof; publishing and merge status are tracked in Git and PR #2 rather than frozen here. Storage/scheduler/integration `.21.2`/`.21.3`/`.21.4` also passed their separate audits. Deferred product work and the unreproduced user report below remain separate from this implementation's verification.

Current native evidence:

- Normal/restart runs dispatched 41 and 34 requests respectively; minimum dispatch gaps were **1.09s** and **1.05s**; checked resource-cycle gaps were at least **15s**. Native branch changes, conditional **304**, repository-local **451** and explicit Refresh passed.
- Across restart, **four raw Events receipts / two unique Event IDs / one durable branch observation / one intercepted sound** were retained. Startup, restart, additional Refresh baselines, Events supplementation and archive restoration remained quiet.
- Known/unknown budget cases made exactly one request each and passed expanded/collapsed geometry. The branch burst revealed **1 → 2 → 3 → 4 → 6** observations progressively, retained all six changes, played no audio and settled at **420×459**.
- Inline navigation, separate saved ticker/configuration sizes, default/minimum Settings, and minimum-size Actions captures passed. Configuration collapsed to **920×44** and expanded to **920×720**. Actual-widget pointer tests and this native fixture prove only their tested paths: the user's Collapse/Settings report remains **unreproduced**, with the reported build unknown; neither that issue nor a sluggishness root cause is established as fixed. Native Debug independence and production fixture bundle identity remained asserted.
- The real release bundle launched through LaunchServices with an isolated HOME and mock data; no application `gh` or audio calls occurred. Only owned processes were cleaned up. Physical OS keyboard/hover checks and literal Finder/live-profile interaction remain outside this proof.

Final evidence is saved under `/tmp/gh-ticker-finish-ready-JrtQwaRI/`: `commands.json` records exact commands and successful exits; `01-fmt.log` through `10-native-bundle.log`, `verification.log`, `gui-verification.log` and `run-logs/` record the gates. `capture-provenance.json` maps the **82** public capture copies in `captures/`; all copy hashes match. `evidence-sha256.json` inventories evidence hashes, and `integrity-summary.json` records the final PASS.

The explicit `cargo build --locked --offline --example visual_check` ran **before** the prepared hash baseline and both GUI phases. All **five artifacts**—debug example, release binary, bundled native binary, launcher and `Info.plist`—matched that baseline after **each** GUI phase, with no GUI-phase Cargo rebuilds. Source remained unchanged, the release and bundled native binaries matched, and the final census recorded zero owned ticker/test PIDs and zero LaunchServices apps. This fixes verification ordering; an earlier example-artifact rebuild did not change the release binary and does not establish why Cargo rebuilt it. These local diagnostic artifacts are not checked-in or immutable evidence. No fresh GUI or API run is part of this documentation refresh.

Earlier direct-resource gates recorded **521 Rust / 95 Python** in `/tmp/gh-ticker-bead-21-8-{fmt,rust-tests,clippy,python-tests,diff-check}.log`. The earlier native suite in `/tmp/gh-ticker-bead-21-5-native-ajGT1oMY/` measured dispatch gaps of **1.07s / 1.18s** and recorded **139 tracked file hashes unchanged**. Those measurements remain historical, not the final frozen-source proof.

The validator captures `resource_committed_snapshots` ROWID boundaries before launch and after exit and checks only that run's `(start, end]` commits. Each expected repository/family stream must first establish an explicit quiet baseline. Additional Refresh baselines are allowed, but every `baseline=1` commit must have an empty observation list. `baseline=NULL` is unknown legacy metadata, not proof of quietness; `snapshot_json` is an opaque replay fingerprint, not JSON baseline metadata. The prior failed full-suite attempt used an incorrect aggregate baseline count; offline actual-app/SQLite reproduction proved that legitimate silent Refresh baselines broke it and could also mask a missing restart. Per-run negative regressions now cover that gap. A subsequent clean rebuild removed obsolete compiled diagnostic instrumentation; no such test remains in the source or current passing test binary.

In the prior resource-only run, after explicit approval for **one guarded burst test**, the resource scenario passed: **1 → 2 → 3 → 4 → 6** visible observations, all six changes durable, quiet initial baselines and raw-only old Events, no audio, final native size **420×459** matching its fitted target. The completed capture was inspected. The test exited and the following process census found **zero ticker/test instances**. Evidence: `/tmp/gh-ticker-resource-burst.log`, `/tmp/gh-ticker-e2e-run6.log` and `/tmp/gh-ticker-visual/burst-complete.ppm`.

The earlier post-exit failure came from decoding compact snapshot fingerprints as JSON; the verifier now checks explicit durable baseline metadata and passed this approved native rerun. It was not evidence of an app crash or a proved source of the multiple instances reported by the user. The complete resource restart/native suite was unverified at that point; approval for that single run did not authorize further GUI launches.

At the user's request all ticker/test instances were stopped or confirmed absent. That pause is historical; the separately authorized full verification completed as described above. It grants no standing permission for unrelated GUI launches. The native harnesses now share a per-user session lock and refuse pre-existing ticker instances without signalling them. Owned process groups are cleaned on every exit path, including surviving descendants; LaunchServices cleanup reconciles late registration by exact new-PID/bundle identity. Unconfirmed cleanup preserves temporary workspaces and fails rather than claiming success. Mocked and harmless non-GUI subprocess regressions pass; independent cleanup re-review found no remaining scoped findings. Both that historical census and the current verification's final census found zero ticker/test apps.

The complete ten-run proof below predates direct-resource collection and must not be represented as verification of the new collector. Reused log/capture paths below may now contain the newer run rather than their historical contents.

## Historical pre-resource worktree: approved native proof

The pre-resource **ten-run macOS fixture suite passed**. These results supersede the older separate-Controls-window evidence below:

- Restart/HTTP: conditional **304** preserved events; **451** remained repository-local until explicit Refresh; observed dispatch gaps were **at least 1.05s**. Across restart, **four raw receipts / two unique IDs / one intercepted sound** were preserved, with silent archive restoration.
- Budget: **320px-wide** expanded and **44px-high** collapsed known/unknown-wait fixtures passed without requests bypassing the budget.
- Arrival/fit: a **six-event, two-repository** burst revealed gradually and settled at its measured fitted height; archive storage remained immediate.
- Navigation: Activity, Filters and Settings use the **same primary window ID**, with separate saved ticker/configuration dimensions. Configuration default **840×640** and minimum **640×400**, collapse/expand and activity restoration passed. Settings search match/no-match/clear kept all controls visible; switching All events → Per event type → All events with a `PushEvent` query correctly added/removed matches and no-match feedback. The open Actions menu was also inspected at **640×400**: all six choices and the footer remain visible.
- Debug: direct native checks require visible, distinct owning **NSWindows**, no grouped native tabs and automatic window tabbing disabled. A requested **760×460** Debug size is not used as proof of independence.
- Chrome: the expanded **28px** drag/minimize bar is flush/full-width with no outer/internal margin; minus has a **28×28px** hit target. Content below keeps 8px side/bottom breathing room; Debug keeps its inset. Collapsed total stays **44px**. Group buttons, pager/page labels, footer counts/ordinary source label and Fit are absent; leftmost Error, waiting feedback, cog and grip remain.

The development gallery's native top and bottom captures were inspected at `/tmp/gh-ticker-gallery.ppm` and `/tmp/gh-ticker-gallery.bottom.ppm`. It reuses production check/eye controls, selection rows, search, table headers, inline notices and standard buttons in a memory-only host. `--gallery` dispatches before profiles/archive/services/tray; release rejects it with exit 2. The release-flag check used an empty temporary HOME and confirmed that rejection created no user-data files. Final gates passed: **405 all-target Rust tests, 48 Python tests, formatting, warnings-denied Clippy and release build**. Independent review findings were fixed and re-reviewed.

### Fixture identity and geometry

On macOS the harness now builds a **private ephemeral `.app`** using production bundle ID **`dev.killallgit.gh-ticker`**, preserving the fake `gh`, intercepted audio and fixture environment. The app directly verified that identity; strict geometry and the complete suite passed without global configuration changes. This identity matches the workstation's existing Amethyst floating rule.

An earlier **unbundled** run 8 measured **1600×1040** instead of **840×640**. The bundled rerun establishes the new fixture identity and passing geometry, **not conclusive external root-cause proof**. A separate **real-release LaunchServices `--mock` smoke passed** after `task bundle:macos`: exact bundle URL/new-PID ownership, a disposable HOME containing archived mock receipts, zero `gh`/audio calls and cleanup of only the owned process. Reproduce with `python3 scripts/native_bundle_check.py --allow-gui` after reading its guard and obtaining GUI approval. This does not exercise a literal Finder double-click/live profile or prove all Amethyst/OS integration.

### Remaining limits and backlog

The user canceled `gh-ticker-7rs.16` as unrequested scope, not as passed verification. Tab/Shift-Tab scrolling and Space/Enter activation were never acceptance requirements; no polling-overlay feature is part of this landing. Physical OS-key/tooltip-hover limits remain unverified nonblockers. `CGPreflightPostEventAccess` is false; no permission prompts or event posting were attempted. App-message/native-rendering checks and unit focus/activation tests do **not** establish actual OS keyboard gestures or tooltip-hover behavior. Native file pickers, Windows UI/playback and literal Finder/live-profile interaction remain unverified. History redesign `.8` and screen-reader semantics `.17` are explicit backlog, not claims of this completion.

Implementation beads `.4–.7`, `.9–.14` are complete; `.16` was canceled by the user, not verified. Fixture verification performed no real application API calls, credential access, saved-user-state edits or audible playback.

## Repeat the current end-to-end check (macOS)

```sh
python3 scripts/e2e_check.py --allow-gui
```

This opens native fixture windows and captures their content; playback is intercepted by default. Add `--allow-audio` only with audio approval to play the quiet generated 0.1-second WAV. The explicit GUI guard remains. The user explicitly approved native testing for the Settings cleanup and this verification pass. Do not treat this as standing approval for unrelated disruptive GUI work.

The harness uses temporary, public fixtures and a fake `gh` executable: no network, real preferences, user archive, or credentials. It runs the real Iced app state, native windows, CLI transport, scheduler, SQLite and sound helper. Temporary fixture files/database are removed; diagnostic logs and public captures remain under `/tmp/gh-ticker-*`.

## Historical evidence — before inline configuration and flush chrome

The sections below preserve earlier results and test totals, **not current UI descriptions or final gate counts**. Their separate Controls window, Fit/pager/grouping UI and all-surfaces header inset are superseded. Older `/tmp` logs/captures may have been overwritten by later runs.

### Historical outer inset and paced arrival verification (gh-ticker-7rs.19)

All surfaces now have an **8px outer inset**, including the header/footer, configuration views and Debug. The drag bar also has internal padding. The collapsed window is **44px** tall (28px content plus top/bottom inset), and auto-fit includes the inset exactly once. Repository/time metadata sits below full-width titles; occurrence time includes seconds and a day label where needed.

Run the isolated six-event, two-repository native scenario:

```sh
python3 scripts/e2e_check.py --allow-gui --burst-only
```

Observed presentation counts across captures: **1, 2, 3, 4, 6**. Rows arrived one at a time on a one-second schedule with a 900ms reveal; source times interleave repository names in the final newest-event-first timeline. Actual native heights grew **257 → 300 → 352 → 405 → 509px**, and the final 509px window matched its measured target. All six raw receipts were durable; no audio was played. `/tmp/gh-ticker-e2e-run6.log` and `/tmp/gh-ticker-visual/burst-{early,middle,progress,later,complete}.ppm` retain the public evidence. PNG previews were also generated for early/middle/complete.

The burst validator requires successive single-row progression, growth before the queue drains, and settled geometry matching the target; pure Python regressions reject instant-batch and fit-starvation false positives. Unit coverage includes six-plus arrivals, overlapping repository batches, search/drill independence, background reload preservation, stale/history exclusion, minimum cadence, fit growth/shrink and a non-resetting measurement deadline.

Default/minimum Settings margin captures passed. The complete five-run restart/304/451/budget suite passed again, including the 320px expanded and 44px collapsed views. One preceding attempt reproduced the existing Controls geometry assertion (1600×1008 instead of 840×640 after Debug closed); the next full run passed unchanged. Its cause remains unproven and was tracked in `.16` (since canceled by the user); do not claim this intermittent native/compositor behavior was fixed.

Latest gates: **305 all-target Rust tests, 12 Python tests, formatting, warnings-denied Clippy, release build**, plus independent application review. No archive schema/order migration, saved-user-state edits, live API calls or audible playback.

### Historical Settings and subscription verification

Settings now groups Activity & GitHub, Sounds, Overlay, and Diagnostics & storage, with consistent toggles, aligned actions, restrained separators and a 760px content limit. The existing Controls-window navigation and all setting behaviors remain unchanged.

Native fixture captures were inspected at **840×640** and the minimum **640×400**, including per-event-type sounds and the scrolled bottom. Both size runs exited successfully. New opt-in, offline capture scenarios (no saved user preferences or credentials):

```sh
GH_TICKER_UI_SETTINGS_CHECK=default cargo run --locked --offline --example visual_check -- --allow-gui
GH_TICKER_UI_SETTINGS_CHECK=minimum cargo run --locked --offline --example visual_check -- --allow-gui
GH_TICKER_UI_SUBSCRIPTIONS_CHECK=1 cargo run --locked --offline --example visual_check -- --allow-gui
```

The subscription scenario rendered shown/unwatched, hidden/watched, disabled/removed, Show disabled, re-enabled, and owner watch-off/on states. These drive real application messages and native rendering, not OS pointer/keyboard gestures. Captures remain under `/tmp/gh-ticker-visual/`; representative files are `settings-default.png`, `settings-minimum.png`, `settings-bottom.png`, `watch-off-shown.png`, `watch-on-hidden.png` and `show-disabled.png`. Logs are `/tmp/gh-ticker-settings-{default,minimum}.log` and `/tmp/gh-ticker-subscriptions-native.log`.

Independent Settings code review found no actionable issues. Non-UI gates passed: **287 all-target Rust tests, 8 Python tests, formatting, Clippy with warnings denied, and release build**.

### Remaining native limits

Native keyboard-event posting permission is unavailable (`CGPreflightPostEventAccess` returned false). No OS permission prompt was requested. Keyboard activation/focus/reveal retain unit coverage, but actual native key gestures are not claimed verified. Tooltip hover, OS file pickers, bundled Finder launch and Amethyst floating behavior remained unverified in this historical pass; `gh-ticker-7rs.16` held that follow-up at the time and has since been canceled by the user, not verified. OS-key/hover limits are nonblockers for this landing. Screen-reader semantics remain explicitly backlogged in `gh-ticker-7rs.17`.

### Historical budget-feedback validation (gh-ticker-7rs.2)

Non-UI regression coverage verifies cached-budget retention/expiry, known/unknown waiting text, countdown rounding, no countdown-driven requests, repository/server gates, and preserved waits across refresh/pause/source changes. The optional harness now includes minimum-width (320px) expanded/collapsed known/unknown-budget fixtures and checks that waiting does not dispatch beyond the account request. These native scenarios now pass and their minimum-width expanded/collapsed captures were visually inspected.

The earlier native abort was an assertion mismatch: Controls measured 1600×1008 after closing Debug rather than the expected 840×640. The log establishes an unexpected external/native resize, not its cause. After fresh approval, the complete five-run suite passed without reproducing it; Controls remained 840×640 after Debug closed. `/tmp/gh-ticker-e2e-run{1,2,3,4,5}.log` now contain the successful rerun, replacing the older log.

Tooltip typography (11px text / 8px padding), collapsed latest-event labels/native titles, and unsigned macOS bundle packaging were added afterward. The collapsed label has non-UI filter/empty/paused regressions; packaging has stdlib Python tests for metadata/layout, safe reruns, argument forwarding and PATH. The app bundle ID is `dev.killallgit.gh-ticker`. Collapsed latest-event labels and known/unknown waiting feedback were inspected in the approved native pass. Hover-specific tooltip and bundled launch/Amethyst behavior remain unverified.

### Historical observed end-to-end proof

- Controls opens at 840×640; Filters/Settings reuse it. Closing it leaves the ticker running, including its collapsed state.
- Debug stays a separate 760×460 native window; closing it leaves Controls at 840×640. macOS automatic native tab grouping is disabled for this process.
- Checkbox + name + event count replaces redundant On/Off table text. Expanded hierarchy, searches, selection rules, both sound modes, empty state, and window-close paths are captured.
- Two launches each issued eight fixture requests. Each included one fresh event response and one conditional **304**. Dispatch gaps exceeded **1.04 seconds** in the earlier pass and **1.05 seconds** in the latest approved rerun. The latest known/unknown budget runs each dispatched exactly one account request and captured expanded, later-countdown and collapsed states.
- A **451** repository was requested once initially and once after the explicit debounced refresh—not repeatedly between those actions. This tests suspension, not the cause of a real GitHub legal restriction.
- Two new events sharing a sound invoked playback once. In the latest approved run, playback was intercepted rather than made audible. A restart restored the same events silently. Four raw receipts remained archived as two unique events.
- A short final launch asserted the two-event ticker fits below 400px rather than retaining the initial viewport height (299px in the earlier pass; the latest run also passed the bound).
- The synchronized PR fixture renders “pushed commits to PR” with the push icon. Original GitHub kind/action stay intact.

A separate bounded `cargo run --locked --offline --example github_check -- --live` also verified real existing-auth account access, repository discovery, public events, and an available ETag without saving account payloads.

### Historical verification limits

The GUI harness drives application messages and native lifecycle/rendering; it does not automate OS file-picker interaction or every pointer gesture. The native file-picker path was code-reviewed, not automated; sound selection, validation and resolution have focused tests. Windows/Linux UI/audio behavior was not exercised on this macOS host.
