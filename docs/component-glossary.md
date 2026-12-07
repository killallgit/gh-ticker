# Component glossary and shared language

Use these terms for the current worktree's implemented UI. Product contracts live in [PRODUCT.md](../PRODUCT.md); visual rules live in [DESIGN.md](../DESIGN.md). The former separate Controls window and planned-redesign descriptions are superseded.

## UI anatomy

| Term | Meaning | Code home |
| --- | --- | --- |
| Overlay / ticker window | Always-on-top primary native window hosting Activity, Filters or Settings, expanded or collapsed. | `App::view`, `ticker_view` |
| Drag bar | Flush full-width 28px top strip, no outer/internal margin; Collapse has a 28×28px hit target. | `ticker_view` |
| Activity feed | Passive event rows and empty/paused state. Defaults to the last 24 hours; Show All / Hide Older beneath search toggles only age for this session. No grouping buttons or visible history pager. | `activity_feed`, `visible_events_at` |
| Context header | One common contextual search, Filters/Settings navigation and configuration-only Back to activity; Activity may also show a discovery notice. | `context_header` |
| Contextual search | Activity narrows loaded events; Filters narrows its selected category; Settings highlights/scrolls without hiding controls. Queries restore separately across switches. | `components::search`, `settings_search` |
| Settings search feedback | Matching rows remain visible and highlighted; first match scrolls into view. No matching settings reports zero matches; Clear removes marks. Source/Sound mode changes invalidate matching layout. | `settings_search`, `context_header` |
| Inline configuration | Filters and Settings replace the feed in the same primary window; Back restores ticker dimensions. No production Controls window. | `Page`, `controls_page`, `context_header` |
| Configuration geometry | Independently saved 840×640 default / 640×400 minimum dimensions in `settings_window`; clamped to API-reported monitor dimensions, not a verified work area. | `configuration_size`, `Preferences.settings_window` |
| Status footer | Leftmost Error opens Debug; optional budget waiting text, settings cog and expanded resize grip. No Fit, counts or ordinary GitHub/source label. | `status_footer` |
| Collapsed bar | 44px total native height; latest newly accepted live activity for 10 seconds, then no event text/title suffix. No historical/mock fallback or Settings cog. Budget wait and Expand remain; preserves active view. | `status_footer(true)`, `collapsed_event_label`, `collapsed_notice` |
| Activity row | Non-clickable source-kind SVG, title, repository and local time including seconds/day labels. Resources explicitly say Observed; legacy Events use occurrence time. Hover preserves kind/action, timestamp and origin. No unread state. | `Entry`, `ActivityRecord` |
| Live arrival | One row/sec, 900ms expansion/shimmer; pending cross-repository rows merge by activity sort time independently of view filters. Effects use exact committed observation IDs; no baseline/replay/startup/history/stale or supplementary Events effects. Automatic fit grows during reveal and delays shrinking. | `arrival`, `activity_feed` |
| Empty state | Naturally sized, centered no-activity/reset or paused/resume content. No manual Fit control. | `activity_feed` |
| Filters / Subscriptions | Repositories, Event types and People categories with independent queries; persistent app-local participation/display/watch choices. | `SubscriptionTab`, `Preferences.subscriptions` |
| Repository tree | Owner → repository → event-type hierarchy under Watched / Unwatched owner sections; checked/mixed owners first, expanded children Shown / Hidden. Expanded watch placement stays fixed through watch edits until collapse/navigation. Owner controls apply owner-wide even during search. | `owner_tree_row`, `repository_tree_row`, `StableColumn` |
| Display check | Compact check icon: shown/filtered out, not enabled/disabled. Off stays interactive. Show can start watching an enabled repository; hide preserves watching. | `subscription_control::check` |
| Watch eye | Right-edge open/closed eye for app-local background collection; only Watch / Don't watch tooltip. Unwatched remains operable; unwatched row names are dimmed. Not GitHub's watch setting. | `subscription_control::eye` |
| Actions menu | Keyboard-reachable Actions button opens individually focus-wrapped vertical actions. Category/query scopes bulk display actions; repository actions also include Unwatch, Enable/Disable and Show disabled. | `subscription_actions`, `FilterAction` |
| Inline notice | Shared nonmodal sentence with optional action and dismiss control. Budget waiting is not a notice/modal. | `inline_notice` |
| Discovery notice | First eligible later discovery below Activity search; + starts watching only when unwatched, × dismisses with no preference changes. First complete catalog is silent. | `DiscoveryNotices`, `context_header` |
| Settings | Master activity, source, polling, authentication, Refresh, errors, Sounds, Debug, reset and Quit; centered 760px-max grouped column. | `application_settings` |
| Debug window | App-menu Open Debug…, Settings/Error open the same independent native window. Pinned statuses and session dispatched polling/discovery counts; latest polling sequence/age with 500ms dispatch-only highlight, retained through Clear/Refresh/reopen; fixed-height dispatch/in-flight areas; clear HTTP 451 block/retry state. Bounded metadata, never tokens/bodies. Native independence is checked directly, not inferred from requested size. | `debug_view`, `LiveState::polling_diagnostics` |
| Sounds | Opt-in/off by default, All Events / Per Event Type; file Browse/Preview/Clear, silent unassigned types. Only fresh accepted LIVE observations with exact post-commit IDs passing persistent filters sound automatically. | `SoundPreferences`, `sound_settings`, `sound.rs` |
| Component gallery | Separate debug-only memory host using production search, table header/selection row, check/eye, notices and standard buttons. Launch with task dev:gallery; no everyday entry point. | `gallery`, `components` |

## Subscription and collection terms

| Term | Meaning |
| --- | --- |
| Enabled / disabled | Persistent participation gate. Disabled repositories stop polling, disappear from normal rows/activity and retain watch preference/history. Parent/master gates still win. |
| Show disabled | Read-only row visibility; does not enable or watch anything. |
| Watching / unwatched | Background repository polling/storage on/off. Unwatch preserves history and display selections. Owner watch-off also establishes the future-child baseline; watch-on affects enabled, shown children only. |
| Shown / filtered out | Display selection after intersecting persistent filters. Owner show affects enabled children and starts watching; owner hide preserves watch. |
| Search-scoped actions | All/matches labels follow category/query. Enable/Disable uses full-catalog repository full-name matches including disabled, and changes parent participation only for matching owner names. Check the match count when targeting one full repository name; owner/empty query is needed to re-enable a disabled parent. |
| Person / event-type filter | Display-only, no watch control or reduction in repository requests/raw storage. People means actors seen in collected activity, not account-wide subscriptions. |
| Actor | Optional source identity performing an action: person or bot. Legacy Events supply one; resource observations do not infer an action actor from authors or reviewers. Known-actor exclusions leave unattributed observations eligible. |
| Source | GitHub is the provider; gh is its transport/authentication client, not another source. |
| Event | Legacy/mock Events API record keyed by source event ID. Supplementary live Events are raw-only and create no live rows/effects. |
| Resource observation | Durable observed appearance/change in one of seven native resource families, not a fabricated Event. Initial/restart/Refresh baselines are quiet; missing records never prove deletion. |
| Activity projection | `ActivityRecord::Event` or `ActivityRecord::Resource` in `sources/github/activity.rs`; optional actor/occurrence time, separate source update time and mixed-history cursor. |
| Observed time | Local collection time of a resource snapshot, explicitly labeled Observed. Not the time a GitHub mutation occurred. Mixed activity sorts by this time or legacy Event occurrence time. |
| Meaningful version | Versioned SHA-256 hash of selected canonical resource fields in `resources.rs`; detects meaningful changes, not every raw-field change. |
| Replay fingerprint | Versioned SHA-256 hash of the entire serialized snapshot input; checks idempotent token reuse, not meaningful-version equality. Legacy full JSON replay remains supported. |
| Receipt | One received raw value with local ID, receive time, source and origin; repeat source IDs still produce receipts. Occurrence and receipt time differ. |
| Event archive | Private append-only SQLite receipts, no pruning or startup reset. Startup restores the latest 100 mixed resource/legacy activity records; hidden pagination/index internals are not exposed history UX. |
| Budget waiting | Read-only Resuming in MM:SS for a known next permitted attempt, or Waiting for GitHub for unknown timing. Countdown is not guaranteed recovery or an API probe; Refresh cannot bypass limits. |

## Lifecycle boundaries

- **Startup:** expanded Activity, latest mixed activity page, empty Activity search and no temporary facets; never restore configuration navigation or collapse state.
- **Keep:** archive, subscriptions/expansions/category queries, sounds, master activity/source/interval, position and independent ticker/configuration sizes. Legacy settings aliases and former App-tab migration remain supported. Mock mode uses its own profile/archive and starts offline.
- **Discovery:** first successful complete catalog (even empty) is silent. Later eligible IDs queue one notice at a time; disabled-owner discoveries remain silent. Seen/dismissed IDs are session-only, survive Refresh, and reset on source/accepted account-ID change. Plus starts watch without showing/enabling/dismissing; × changes no preferences.
- **Search:** preserve separate queries on view/category switches. Clearing Settings search removes highlights; it changes no values and adds no new restart persistence.
- **Removed UI:** grouping buttons, Newer/Older, page metadata, ordinary footer counts/source label and Fit. Automatic fitting/archive integrity remain. History redesign is backlog `.8`; screen-reader semantics are backlog `.17`, distinct from implemented keyboard focus/operation and tooltip text.

For pending current verification, historical native proof and remaining OS/Finder limits, see [verification status](e2e-verification.md). `.16` remains blocked for OS keyboard/hover (`CGPreflightPostEventAccess=false`); `.8` history redesign and `.17` screen-reader semantics remain deferred.
