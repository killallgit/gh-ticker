# Overlay

Mode: Operate. Native Rust/Iced live GitHub ticker with isolated offline mocks; macOS-first. Preserve the compact design world. The current worktree implements the active minimal-ticker scope. See docs/e2e-verification.md for passing working-tree gates, current native evidence and scoped historical results; do not treat the pre-resource suite as current collector proof. Prior GUI approval is not standing approval for unrelated disruptive testing.

## Direction contract

THESIS: A small, readable activity ticker alongside real work, not an inbox or miniature dashboard.

OWN-WORLD: Dark navy header/ground, pale text, readable muted blue-gray metadata, soft blue active controls, system sans, compact rows and full-width separators. Blue identifies source type/selection, never unread state. Preserve authored local assets and existing tokens.

STORY: Scan type, title, repository and local time (explicitly Observed for resource observations; occurrence time for legacy Events); narrow Activity with search or persistent Filters. Enabled participation, app-local watching and display checks are distinct. People/types filter display only, not API usage/storage. Collapse without losing the active view. No row actions or notifications.

FIRST VIEWPORT: Ticker default 420px, minimum width 320px; automatic measured height caps at 640px/85% reported monitor height. Expanded 28px drag bar is flush/full-width with NO outer/internal margin; minus hit target 28×28px. Content below retains 8px side/bottom inset; Debug retains 8px. Collapsed total stays 44px, with latest-visible-event name, optional budget text, plus and cog. Footer keeps leftmost Error→Debug, budget wait, cog and grip; no Fit, item counts or ordinary source label. No grouping buttons, pager or page metadata. Archive/latest-page restoration and automatic fitting remain.

NAVIGATION: Activity, Filters and Settings share the primary native window and one contextual search header. Filters/Settings replace the feed; Back to activity restores ticker dimensions. Configuration default 840×640/minimum 640×400, independently saved in settings_window; clamp uses reported monitor dimensions, not verified work area. Collapse/expand restores active-view size; menu Settings/Show activity selects and expands the right view. Startup resets to expanded Activity with empty feed search. No production Controls window. Navigation does not pause enabled collection/sounds.

SEARCH: Separate queries across view switches and Filters categories. Settings keeps all controls visible, highlights/scrolls to first match, reports No matching settings, and clears marks on Clear. Dynamic source/Sound mode changes recalculate matches. Search alone changes no state; no new Settings-query restart persistence.

FILTERS: Compact display check and right-edge watch eye remain interactive when off. Owner controls stay owner-wide; Actions opens a keyboard-reachable vertical menu. Hide affects display, Unwatch collection. Enable/Disable uses complete full-name catalog matches including disabled; parent changes require an owner-name match. Show disabled only reveals. Show match count and single-full-name targeting help. No person/type watch controls. Visible keyboard focus/activation is implemented; screen-reader semantics remain backlog (.17).

FEEDBACK: Shared discovery inline notice below Activity search: sentence, optional + starts watching only, × dismisses without preference changes. First complete catalog silent; later eligible IDs one at a time; disabled-parent discoveries suppressed. Seen/dismissed IDs session-only, preserved on Refresh, reset on source/account change. Budget waits stay in footer: Resuming in MM:SS or Waiting for GitHub, without probes/overrides.

ROWS: Full-width title over repository/time metadata, seconds/day labels and exact timestamp/origin hover. Resource rows label actual response receipt time Observed, retain it through storage retries and keep source update time separate; no invented occurrence time or action actor. Blue authored kind SVG exposes kind/action. Legacy PR synchronize says push commits; branch observations never imply PR. Sort newest first by resource observation time or legacy occurrence time. Live reveal one row/sec, 900ms expansion/shimmer, cross-repository activity-time queue independent of search. Only exact durable post-commit observation IDs drive effects. Baselines, replay, startup/history/stale replies and raw-only supplementary Events are quiet. Auto-fit grows during reveal and delays shrinking. Tooltips 11px text/8px padding.

SETTINGS/DEBUG: Settings retains centered 760px-max grouped column: Activity & GitHub, Sounds, Overlay, Diagnostics & storage. Debug is independent, directly proven distinct/visible/no native tabs; metadata only, bounded to 100 records, no tokens/bodies. Collection/archive/sound contracts remain in PRODUCT.md.

GALLERY: task dev:gallery opens a separate debug-only memory host sharing production check/eye, row/search/table-header/notice/standard-button components. No everyday entry point or profile/archive/tray/API startup. Release rejects --gallery; main records final guard proof.

LIMITS: Working-tree Rust/Python gates, release/ten-run native suite and isolated LaunchServices checks passed; docs/e2e-verification.md is authoritative for updates and historical evidence. Actual-widget pointer and native 44px-collapse fixture proof do not reproduce the user's Collapse/Settings report (reported build unknown) or establish a sluggishness root cause as fixed. A new debug polling overlay is not implemented/out of this landing. Literal Finder/live-profile interaction and earlier resize cause are not claimed. No actual OS key/tooltip-hover, picker or Windows claim. CGPreflightPostEventAccess=false; no prompts/posting. The user canceled native follow-up .16, not verified it; OS-key/hover limits are nonblockers for review and commit of existing work. History redesign .8 and screen-reader .17 stay deferred.

FORM: Compact correspondence list; autonomous utility interpretation of candidate 5. seed:0658273eedeeb50b. Familiar controls and restrained density take priority over decorative catalog-world motifs.

FINISH: unreviewed and undocumented is unfinished; this build ends with the finish review, the verdict, DESIGN.md, and every shipping raster carrying its provenance
