# Desktop overlay design

## Purpose and scope

Scan/filter repository activity while another app remains your primary workspace. Preserve the compact dark-navy ticker: no unread state, desktop notifications or event-row actions. This document describes the current worktree's implemented minimal-ticker design, not the superseded separate-Controls proposal. Product semantics live in [PRODUCT.md](PRODUCT.md); component names live in the [glossary](docs/component-glossary.md).

## Layout and navigation

- Default ticker width **420px**, resizable from 320–1600px. Measured content determines automatic height, including wrapping; cap at 640px and 85% of reported monitor height where available. Overflow scrolls; minimum expanded ticker height is 160px. Manual geometry persists.
- The expanded **28px drag bar is flush, full-width and margin-free**, including no internal inset. Its minus hit target is **28×28px**. Keep 8px side/bottom breathing room around the content below it; other surfaces such as Debug retain their 8px inset. This supersedes the earlier all-surfaces header inset. Collapsed height stays **44px**, including its inset.
- One native primary window hosts Activity, Filters and Settings. Filters/Settings replace the feed, with **Back to activity**, not a separate production Controls window. Configuration defaults to **840×640px**, minimum **640×400px**; save its resizing independently in `settings_window`. Returning restores ticker dimensions. Clamp against monitor dimensions from the window API, not a claimed work-area inset.
- Collapse/expand retains the active view and its dimensions. Menu-bar Settings selects/expands inline Settings; Show activity selects/expands the feed at ticker size. Startup opens expanded Activity with empty search and no temporary facets. Navigation leaves enabled polling, archiving and sounds running.
- The footer keeps **Error leftmost** (opens Debug), budget waiting feedback, settings cog and expanded resize grip. Remove Fit, item counts and ordinary GitHub/source labels. Remove grouping buttons, history pager and page metadata, with no empty toolbar band. Automatic fitting, raw archives and latest-page restoration remain unchanged.
- Collapsed status is a clipped single-line latest-visible-event name with plus and cog; paused/empty/offline states remain explicit. The native title also names the event. Waiting text sits beside the name, never replaces it.

## Shared contextual search

Keep one search field at the common header position, above navigation. Activity narrows loaded events; Filters narrows the selected Repos / Event types / People category; Settings highlights matching rows and scrolls to the first while **all controls stay visible**. Show **No matching settings** for zero matches. Clear removes highlights. Recalculate matches when source or Sound mode changes introduce/remove controls; searching changes no values.

Remember independent main-view queries across switches and separate Filters category queries. Preserve existing subscription-query persistence and Activity startup reset; do not imply new Settings-query restart persistence. Right-aligned text tabs use transparent inactive and navy hover/selected backgrounds. Scrollbars reserve a gutter.

## Subscription interactions

- **Display check:** compact authored check icon, bright when shown and dim when filtered out. Unchecked is still interactive, not disabled. Show/hide tooltips describe the next display action. Showing an enabled unwatched repository also starts watching; hiding leaves watch intact.
- **Watch eye:** right edge, open/bright when watched, closed/dim when unwatched. Reduced row opacity remains readable and operable. Hover describes starting/stopping app-local collection, not GitHub watch-setting mutation.
- **Participation:** persistent Enable/Disable is separate. Disabled rows disappear unless Show disabled is active. Revealing them changes no state; re-enabling restores saved watching subject to parent/master gates.
- Owner controls are owner-wide even during search. Watch-on affects only enabled, shown children; show affects enabled children and starts watching them. Watch-off unwatches all children and sets the future-child baseline; hide leaves watch preferences intact. Disabled children remain untouched by show/watch-on. Mixed eye activates watch-off; mixed display offers show.
- **Actions** opens a vertical menu of individually focus-wrapped actions. Hide/Unwatch use all/matches scope; search scope is the complete catalog, not rendered rows. Enable/Disable includes disabled repository full-name matches and changes owner participation only when the owner name matches. Show the match count and targeting help. A full repository-name query targets a child but cannot override a disabled parent; an owner/empty query can re-enable that parent.
- People and event types have display-only check controls and clear help, never watch eyes or API-saving claims.

Visible keyboard focus/activation is implemented, not an added acceptance requirement. Off and genuinely noninteractive states remain distinct. Screen-reader checked-state semantics are not implemented by the Iced 0.14 backend, tracked in `.17`.

## Feedback and notices

Budget waiting remains quiet 10px footer feedback: **Resuming in MM:SS** for the next permitted attempt, including later repository/server gates, or **Waiting for GitHub** for unknown timing. The UI clock adds no API probes; pause/offline hides it and Refresh cannot bypass limits. No modal or override.

Discovery reuses the shared inline notice below Activity search: one sentence, optional **+** to start watching, and **×** to dismiss. Already-watched repositories omit +; disabled-owner discoveries produce no notice. Plus neither enables/shows nor dismisses; × changes no preferences. The first complete catalog is silent. Later eligible stable IDs queue one notice at a time. Seen/dismissed IDs are session-only, survive Refresh and reset on source/account change. No Review flow.

## Rows, motion and visual tokens

System sans-serif: 13px event titles, 12–13px primary controls, 10–11px metadata/footer. Typical row padding is 8px vertical / 12px horizontal with full-width separators, not cards. Ground RGB 17/25/35; header 27/43/64; primary ink 231/237/245; secondary ink 164/180/200; blue 130/184/248. Blue identifies type/selection, never unread state. Preserve these tokens, authored local SVG assets and the macOS template tray icon.

Activity rows use a blue canonical-metaphor SVG, full-width title, then repository and right-aligned local time with seconds/day labels. Native resource observations explicitly label actual response receipt time **Observed**, retaining it through storage retries; source update time is separate metadata, not occurrence time. Do not attribute the latest change to an author or requested reviewer. Legacy Events retain occurrence times and actors. Hover preserves kind/action, timestamp and origin. Legacy PR synchronize uses “push commits”; never infer a PR from a branch observation. Sort newest first using resource observation time or legacy Event occurrence time. App-rendered tooltips use explicit **11px text / 8px padding**; OS tray hover is separate.

Live batches reveal one row per second with **900ms** expansion/shimmer. Pending cross-repository arrivals merge by activity sort time independently of search/facets. Only exact observation IDs returned after durable commit can drive live animation and optional sound. Quiet baselines, replay, startup/history/stale replies and raw-only supplementary Events never replay effects. Automatic fitting grows during reveals, delays shrinking until visible animation ends, and keeps the first pending fit deadline despite new measurements. Empty/paused content stays naturally sized and centered. No other decorative motion.

Settings retains a centered **760px-max** column, aligned controls and restrained separators: Activity & GitHub, Sounds, Overlay, Diagnostics & storage, then understated Quit. Long settings scroll. Debug remains a separate native window, showing at most 100 metadata records and no tokens/bodies. Sound and collection contracts are defined in [PRODUCT.md](PRODUCT.md).

## Development component gallery

`task dev:gallery` opens an independent debug-only, memory-only native gallery. Share production search, table headers, selection rows, check/eye controls, notices and standard buttons; demonstrate applicable selected/off/mixed/focus/hover/pressed/error/noninteractive states without lookalikes. There is no everyday menu entry. `--gallery` routes before user-data/services startup; release rejects it. Top/bottom native captures were inspected, not OS-hover automation.

## Proof and limits

See [verification status](docs/e2e-verification.md) for passing working-tree Rust/Python gates, release/native/LaunchServices evidence and separately scoped historical UI evidence. Debug independence is checked using distinct visible NSWindows, no native tabs and disabled automatic tabbing—not a 760×460 size heuristic. Historical pre-resource passes do not establish current collector verification.

Actual-widget pointer tests and native configuration collapse/expand fixtures (920×44 → 920×720) prove their tested paths only. The user's Collapse/Settings report remains **unreproduced** (reported build unknown); neither that issue nor a sluggishness root cause is claimed fixed. A new debug polling overlay is not implemented and is outside this landing.

Current and historical fixture-bundle and real-release LaunchServices results are scoped in the verification document. Neither check proves the external cause of earlier unbundled resizing, literal Finder/live-profile interaction, actual OS key gestures, tooltip hover, native file pickers or Windows behavior. `CGPreflightPostEventAccess=false`; no prompts/posting were attempted. The user canceled `.16`, not verified it; OS-key/hover limits are nonblockers for review and commit of existing work. History redesign `.8` and screen-reader semantics `.17` remain explicit backlog. Preserve the existing design world; no platform-schema repair is part of this pass.
