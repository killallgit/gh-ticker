# Subscription preferences and migration

Repository subscriptions have three independent choices:

- **Enabled**: participation in display and collection. Disabling a repository or owner gates both without changing saved display or watch choices.
- **Shown**: display eligibility, subject to owner, event-type, and actor filters. Hiding does not unwatch.
- **Watched**: collection preference. Unwatching changes the saved watch choice; disabling only suspends it. Re-enabling restores the saved choice.

Owner watch state is the baseline for newly discovered repositories, not an aggregate or a gate on existing children's saved watch choices. Discovery under a disabled owner explicitly disables new children too; enabling the owner later does not automatically enable those children.

## People and event types are display-only

Person (actor) selections and event-type selections only decide which collected events appear. This includes global type filters, repository-specific type filters, and hiding all types for a repository. They do not disable participation, unwatch repositories, cancel in-flight replies, change request scheduling or conditional polling, or exclude raw receipts from the archive. Saved filters retain this distinction after restart; resetting display filters does not start or stop watching.

The seven direct-resource families and supplementary repository Events requests are not narrowed by actor or event-type display selections. Hiding a person or type therefore does **not** reduce API usage. Use repository/owner watching controls to change collection, subject to participation and the master activity/live switches. Owner watch-off unwatches its children and changes the future-child baseline; watch-on watches only enabled, shown children. Existing saved history is retained either way.

For example, hide PushEvent or a person to remove matching rows while a watched repository continues polling and archiving its received events. Show them again to make matching loaded history eligible for display without a new collector or subscription.

There are no per-person/type watch controls or account-wide people subscriptions. Seven resource collectors run independently of display type selections. A person filter applies to known actors in collected activity; it does not follow that person's activity elsewhere. Resource observations have no attributed action actor and remain eligible when a known actor is hidden. Legacy type preferences map to corresponding resource kinds where available; workflow observations have no legacy Events-kind alias.

## Additive preference migration

Startup reconciles the mock or discovered repository catalog by stable repository ID and saves the resulting watch defaults in the existing preference file (`preferences.json`, or `mock-preferences.json` for mocks). Existing recognized preference keys and legacy display filters are retained; this is not a replacement or deletion of settings.

For legacy files without explicit subscription state:

- Excluded repositories (hidden locally or excluded by an owner whitelist) remain enabled, but hidden and unwatched.
- Included repositories remain enabled, shown, and watched. Other display filters still apply.
- A legacy owner whitelist gives future discoveries an unwatched baseline, while its included existing children retain their prior polling eligibility.

Reconciliation freezes these choices as saved per-repository watch overrides. Repeated reconciliation does not reset them. New state also records disabled repositories and owners, explicit owner watch baselines, and known repository IDs independently of the old display fields. Resetting display filters does not reset participation or collection choices.

Preferences use full-document temporary-file writes followed by replacement. A failed temporary write preserves the previous preference file. An unreadable preference file disables saving rather than overwriting it with defaults.

## History and in-flight replies

The preference migration does not delete history. The resource transition adds tables to the same archive: `resource_receipts`, `resource_state`, `resource_stream_checkpoint`, `resource_committed_snapshots` and `resource_observation_history`. Existing `event_receipts` and legacy Events replay remain intact. Supplementary live Events are raw-only and excluded from new live activity.

`resource_committed_snapshots.baseline` is additive and nullable. Only an explicit legacy JSON boolean supplies backfilled metadata; remaining NULL means unknown, not false or proven quiet. Meaningful resource versions use SHA-256 over selected canonical fields; replay fingerprints use SHA-256 over the full serialized snapshot input. Replay still accepts legacy full-snapshot JSON and embedded observations, alongside fingerprints and ID references. First-session/restart/Refresh baselines quietly replace prototype versions without fabricated changes. No destructive rewrite, archive deletion or manual import is required. The clock-rollback quiet rebaseline and release-publication eligibility fixes require no further schema, serialization or preference migration; existing raw `created_at` metadata and history remain intact. See the [collection contract](../PRODUCT.md#collection-archive-and-diagnostics) for their behavior.

Delivered raw responses are archived even when stale. If participation/watch/source changes invalidate a pending reply, it cannot trigger live animation or sound. Resource state and observations commit transactionally; only the exact committed observation IDs may drive fresh live effects. Baselines and replay are quiet. Resource rows label actual response receipt time as observation time, not storage-retry time or an invented occurrence time, and do not invent action actors; legacy Events keep their original actors/times. Storage retries preserve that sampled checkpoint time. If storage acknowledgment arrives more than 15 minutes after sampling, the next fresh resource cycle quietly rebaselines without catch-up effects. These retry fixes require no schema or preference migration.

## Downgrades and concurrency

Mixed-version concurrent writers are not supported. An old binary understands only the old display fields, ignores the new subscription state, and can discard new fields when it saves. Its polling behavior therefore need not match the new saved watch choices.

Before downgrading, stop the app and back up its preference file. To return to the new version with the same choices, stop the app and restore that backup before restarting. Do not delete the archive. Additive storage preserves legacy raw Events and replay; an older binary does not understand resource observations or guarantee current collection behavior. These preferences contain no credentials; do not put credentials in them or in migration examples.

## Scope and verification

The current UI implements inline Filters with separate display checks, watch eyes, participation actions and a keyboard-reachable Actions menu. Filters and Settings share the primary window; no production Controls window or visible history pager remains. History redesign `.8` and screen-reader semantics `.17` remain deferred. Actual OS keyboard/hover behavior remains unverified (`CGPreflightPostEventAccess=false`); the user canceled `.16`, not passed it, and these limits do not block review and commit of existing work.

Disk-backed preference tests exercise legacy migration, retained keys and history, restart behavior, and failed writes. Run `cargo test --lib preferences`.

Focused display-only regression checks:

- `cargo test --test github_participation`: actor, global type, repository type, all-repository-types, and combined exclusions preserve participation/watch choices through preference round-trips and display reset, for both watched and unwatched repositories.
- `cargo test --test github_live`: each exclusion leaves the watched repository's request trace unchanged, including in-flight response acceptance, pagination, dispatch spacing, server polling interval, and conditional ETag reuse. The regression also verifies duplicate raw receipts survive archive reopen even though live events are deduplicated and display-filtered. This archive-boundary test uses the public archive API; it does not instantiate the app.
- `cargo test --bin gh-ticker raw_received_events_are_archived_before_deduplication_and_filters`: existing app-level proof that successful raw replies are archived before display filtering/deduplication, including stale replies and restart. It uses a repository display exclusion; actor/type independence is covered by the focused domain/live tests above.

These test descriptions identify non-native coverage, not fresh execution or rendered UI proof. Resource coverage lives in `tests/github_resources.rs`, `tests/github_resource_archive.rs` and `tests/github_resource_live.rs`. Passing working-tree gates, current native evidence and historical results are scoped separately in [verification status](e2e-verification.md); they do not establish approval or landing of the published PR.
