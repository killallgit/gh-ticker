# Component glossary and shared language

This is our **ubiquitous language**: one agreed meaning per term. For the interface, it also describes the **UI anatomy**. A design system additionally covers visual tokens, component states and interaction rules; see [DESIGN.md](../DESIGN.md).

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
| Status footer | Count/source/error status plus Fit, settings cog and resize grip. Error status opens the independent Debug window. | `status_footer` |
| Collapsed bar | The compact alternative to the expanded overlay, with draggable status, Expand and settings cog. | `status_footer(true)` |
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

## Reset boundaries

- **Startup:** open page 1 of the expanded activity feed (latest 100 unique archived events), empty feed search, All events grouping, no view facets. Do not restore Controls visibility or collapsed navigation.
- **Keep:** archive, subscriptions, sound assignments/mode/enabled state, Activity enabled, source mode, polling interval, window position/sizes, repository-tree expansions, last `SubscriptionTab` and each subscription query in `Preferences.subscriptions`. Serde aliases read legacy `settings`; the former App tab migrates to Repositories. `--mock` still intentionally starts offline in its separate profile/archive.
- **Reset view:** clear only feed search/grouping/facets. **Reset drill-down:** preserve search. **Reset filters:** restore subscription rules. **Fit:** restore automatic ticker height, preserving width and filters.
