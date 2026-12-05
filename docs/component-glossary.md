# Component glossary and shared language

This is our **ubiquitous language**: one agreed meaning per term. For the interface, it also describes the **UI anatomy**. A design system additionally covers visual tokens, component states and interaction rules; see [DESIGN.md](../DESIGN.md).

## Current implementation

The table below describes the existing build. Planned sections later in this document describe the agreed redesign, not shipped behavior; see [PRODUCT.md](../PRODUCT.md) and [DESIGN.md](../DESIGN.md) for its full scope.

| Term | Shared meaning | Code home |
| --- | --- | --- |
| Overlay | The whole always-on-top desktop window, expanded or collapsed. | `App::view` |
| Drag bar | The narrow top strip used to move the expanded overlay; ends with Collapse. | `drag_bar` in `App::view` |
| Activity feed | The main view: feed toolbar, event/group rows, and empty state. “Ticker” describes the product, not another component. | `activity_feed`, GitHub `Feed` |
| Feed toolbar | Filter SVG button left of Feed search opens Controls on Filters; padded search, right-aligned text tabs, view facets and history pager stay above scrolling rows with a bottom gap. | `feed_toolbar` in `activity_feed` |
| History pager | Page indicator plus Newer/Older controls. Each page has up to 100 unique archived events, not receipts. Live arrivals update page 1 only; filters/grouping apply to the loaded page. | `History`, `HistoryCursor`, `EventArchive::github_page` |
| Grouping tabs | All events / By repo / By type / By person. Change presentation, not subscriptions. Selecting a group creates a view facet. | `grouping_tabs`, `Grouping` |
| View facets / drill-down | Temporary repository, event-type or actor constraints on the feed. Search is a separate view constraint. They never enable excluded subscriptions. | `view_facets`, `Drilldown` |
| Event row | Blue authored canonical-metaphor SVG icon (hover exactly `Kind - action` slug), primary title, secondary repository, right-aligned local time (today: 12h AM/PM; yesterday; N days ago). Time hover shows exact source timestamp and origin. PR `synchronize` says “push commits” with a push icon; source kind/action tooltip stays unchanged. Never infer a PR from a branch push. No click action or unread status. | `Entry`, `FeedEvent` |
| Group row | A selectable aggregate with count and latest event time. Unlike an event row, it is interactive. | `groups`, `GroupKey` |
| Status footer | Count/source status, replaced during enforced waits by a next-attempt countdown or honest unknown-timing text; error access plus Fit, settings cog and resize grip. Error status opens the independent Debug window. | `status_footer`, `footer_label`, `LiveState::waiting_status` |
| Collapsed bar | A draggable, single-line latest-visible-event title with Expand and settings cog. Current filters apply; paused/empty/offline states remain explicit. Budget waiting text sits beside the name; the native window title also names the event. | `status_footer(true)`, `collapsed_event_label`, `App::title` |
| Controls window | Independent normal native window, default 840×640px with a 640px minimum. Filter and cog buttons reuse one window ID and select shared Filters / Settings top tabs. Native X closes only Controls; opening/closing never changes ticker content, collapse state or geometry. | `settings_window` |
| Settings tab | App-only master activity, source, polling, authentication, errors, Sounds, Open Debug, geometry and Quit controls within Controls. | `controls_view`, `application_settings` |
| Filters tab / Subscriptions | Repositories / Event types / People tables within Controls, with only Name, count and checkbox; no redundant On/Off labels. Owner mixed selections retain selected/total counts. | `SubscriptionTab`, `Preferences.subscriptions` |
| Controls geometry | Persisted `settings_window` is actual independent Controls geometry, distinct from ticker geometry. Visibility is not saved. | `settings_window` |
| Debug window | Independent native window opened by Settings Open Debug or error footer; native X closes only Debug. Status plus latest 100 bounded request-metadata records: endpoint, HTTP code, ETag, rate/backoff/blocked state. No tokens or bodies. | `debug_view`, `LiveState::debug_summary` |
| Sounds | Opt-in Settings controls, default off, All Events / Per Event Type with local-file Browse/Preview/Clear. Preview works while disabled; disable aborts. Silent unassigned types, 30-second clips, preference paths, eight-item queue coalescing duplicate paths per batch. Automatic sound only for accepted LIVE new unique database IDs passing persistent filters, not view facets; never history, duplicates, stale replies or malformed batches. | `SoundPreferences`, `sound_settings`, `sound.rs` |
| Empty state | Centered on both axes at natural height; measured for Fit. | `activity_feed` |
| Live arrival | Single authored 700ms expansion pushes old rows down; subtle shimmer on up to five new visible IDs. Never startup/history loads or older pinned pages; frame subscription only while animating, Fit after completion. | `activity_feed` |
| Subscription filters | Persistent owner/repository/type/actor rules. Owner/repo exclusions also affect polling; type/actor rules filter display only. Distinct from view facets. | `subscription_filters`, GitHub `Filters` |
| Repository tree | Owner → repository → event-type hierarchy. Expansion and selection are independent. | `owner_tree_row`, `repository_tree_row` |
| Actor | The source identity that performed an event; may be the user, a teammate, another person or a bot. “People” is the current UI tab label, not a promise of account-wide subscriptions. | `Actor` |
| Source | The provider of the event, currently GitHub. `gh` is its transport/authentication client, not a second source. | `sources/github` |
| Event | A source record identified by the provider's event ID. The feed deduplicates these IDs. Keep the original source-specific JSON shape. | `FeedEvent` |
| Receipt | One received payload, with local receipt ID, receive time, source and origin. Receiving the same event again creates another receipt. Source creation time and local receive time are different. | SQLite `event_receipts` |
| Event archive | Durable, append-only SQLite receipts. Not the bounded in-memory feed, a notification inbox, or a log reset on startup. | `EventArchive` |

## Planned inline configuration (not yet implemented)

Tracked by `gh-ticker-7rs.9`: Filters and Settings replace the feed inside the main window. A small **Back to activity** control sits at the top. Configuration temporarily enlarges that same window; returning restores the prior ticker dimensions without overwriting saved ticker geometry. Enabled background polling, archiving and optional sounds continue. Collapsing from Filters/Settings shows the normal collapsed bar; expanding returns to the same configuration view. Back to activity restores the prior ticker dimensions. Startup still resets to the expanded activity feed. Configuration defaults to 840×640 logical pixels, fitted to the current screen's available area. User configuration resizing is remembered independently of ticker sizing, despite sharing one native window. Collapse/expand restores the active view's dimensions. Menu-bar Settings selects inline Settings and expands if collapsed; Show activity selects the feed, expands if collapsed and restores ticker dimensions. Neither action changes subscriptions or collection state. This supersedes the separate Controls-window direction for the planned redesign, not the current implementation described above.

## Planned contextual search (not yet implemented)

Tracked by `gh-ticker-7rs.14`: one consistently positioned search bar stays at the top across Activity, Filters and Settings. Activity search narrows events; Filters search narrows subscription items; Settings search highlights matching settings. Contextual labels/placeholders explain the active scope. Search does not change enabled/watch state. Each main view remembers its own query when switching views; text is not carried into unrelated contexts. This does not change the Activity startup-search reset or establish new restart persistence. Settings search keeps all controls visible, highlights matches and scrolls to the first match without changing values; clearing search removes highlights. Filters search applies to the selected category—Repositories, Event types or People—with a separate remembered query for each. Bulk actions follow the active category/search scope; watching actions remain repository-specific.

## Planned component gallery (not yet implemented)

Tracked by `gh-ticker-7rs.11`: a development-only, separate native window opened through a dedicated launch command. It demonstrates production tables, search inputs, buttons and their interaction states using shared production components. It adds no everyday Settings or menu control.

## Planned subscription language (not yet implemented)

These terms describe the redesign tracked by `gh-ticker-7rs`, not the current controls above. Watch, enabled and shown are separate concepts; do not use them interchangeably.

| Term | Planned meaning |
| --- | --- |
| Watch / unwatched | Background repository polling and storage of newly received activity. Open, bright eye means watching; closed, dim eye means unwatched. Unwatched rows also use reduced opacity while retaining readable text. Turning watch off never deletes history. |
| Enabled / disabled | Persistent participation gate, distinct from watching and temporary filtering. Disabling a repository stops polling, hides its activity and removes its row from the normal repository list without deleting history. Show disabled reveals the row for re-enabling; revealing alone changes no enabled/watch state. Disabling preserves the saved watch preference. Re-enabling restores it: previously watched repositories resume polling; previously unwatched repositories remain idle, subject to parent/master gates. Persistent Enable/Disable actions live in the subscription actions menu, not the display toggle. |
| Shown / filtered out | Whether activity is currently visible after applicable display filters. The compact check-icon toggle is checked for shown and unchecked for filtered out. Unchecking leaves watching unchanged; checking an enabled unwatched repository also starts watching. Use an icon with on/off opacity treatment, not a traditional boxed checkbox widget, to fit narrow rows. Off remains interactive; preserve keyboard access, accessible checked state and discernible focus. Visual toggle-off must not be called repository disabled. |
| Person / event-type filters | Display-only for this redesign. Repository/org watching determines polling; filtering actors or types does not reduce requests or prevent raw receipt storage. No person/type watch controls or new collectors are introduced (`gh-ticker-7rs.5`). |
| Subscription actions menu | One dropdown for bulk actions and Show disabled, avoiding a row of permanent buttons. Hide all / Unwatch all become Hide matches / Unwatch matches during repository search and affect matching repositories only. |
| Inline notice | Reusable, nonmodal component with a message, optional action and dismiss button. First consumer is repository discovery; demonstrate its states in the development gallery. Rate-limit waiting remains footer feedback, not a popup (`gh-ticker-7rs.12`). |
| Repository discovery notice | Planned minimal row in the feed header, below search and above events: one descriptive sentence, X to close, and + to add only if the repository is not already active. Already-active repositories show the sentence and X only. No aggregated Review flow or separate review screen. Newly discovered repositories inherit a disabled organization's disabled state and do not poll; they are available through Show disabled. Otherwise they start enabled and appear in the repository list: under an already-watched organization they also inherit watching and begin polling automatically; otherwise they remain unwatched and unpolled. Disabled-parent inheritance takes precedence over watching. The notice does not gate inherited watching. X dismisses without changing repository state. Active means watching; + starts watching/polling that repository and is omitted when already watching. Repositories inheriting a disabled organization's state produce no discovery notice and remain accessible through Show disabled; the notice never overrides a disabled parent (`gh-ticker-7rs.13`). |

Owner/org rows also have watch eyes. Owner watch-off covers all children and establishes an unwatched baseline for future children; individual repositories may be re-enabled for watching. Owner watch-on starts watching only enabled, checked/shown children; disabled and filtered-out children remain untouched. This differs from owner display-show, which changes display selections as well. Checking/showing an owner shows and starts watching its enabled children only; disabled children stay disabled, hidden and unpolled. Unchecking an owner filters activity out without changing watch preferences. Parent/master gates still apply.

## Budget feedback (implemented) and planned feed simplification

`gh-ticker-7rs.2` implements automatic budget pacing and footer feedback (alongside the event name when collapsed): **Resuming in MM:SS** names the known next permitted attempt (not guaranteed server recovery); **Waiting for GitHub** avoids inventing reset/retry timing. The read-only countdown uses the existing UI clock, accounts for later repository/server intervals and never probes the API. Pause/offline hides it. Refresh and mode changes preserve enforced waits. Missing headers do not erase a known budget before reset. No blocking budget popup or override of GitHub limits.

Still planned: remove grouping buttons, Newer/Older controls, page metadata and ordinary footer item counts without deleting archive data or latest-page restoration. History UX redesign remains iceboxed. Error status will move to the footer's left edge and continue to open Debug.

## Current reset boundaries

- **Startup:** open page 1 of the expanded activity feed (latest 100 unique archived events), empty feed search, All events grouping, no view facets. Do not restore Controls visibility or collapsed navigation.
- **Keep:** archive, subscriptions, sound assignments/mode/enabled state, Activity enabled, source mode, polling interval, window position/sizes, repository-tree expansions, last `SubscriptionTab` and each subscription query in `Preferences.subscriptions`. Serde aliases read legacy `settings`; the former App tab migrates to Repositories. `--mock` still intentionally starts offline in its separate profile/archive.
- **Reset view:** clear only feed search/grouping/facets. **Reset drill-down:** preserve search. **Reset filters:** restore subscription rules. **Fit:** restore automatic ticker height, preserving width and filters.
