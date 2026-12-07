# Direct GitHub HTTP collection

The app no longer invokes or depends on `gh`. A pooled asynchronous `reqwest` client sends bearer-authenticated requests only to `https://api.github.com`, verifies TLS, disables redirects, times out after 30 seconds and bounds delivered bodies to 16 MiB. Transport errors and credential `Debug` output are sanitized. Cancellation drops the request future, not a subprocess.

## Credentials

`GH_TICKER_TOKEN` takes precedence over the OS credential-store entry (service `dev.killallgit.gh-ticker`, account `github.com`). macOS uses Keychain, Windows Credential Manager, and Linux the synchronous Secret Service backend (building there requires `pkg-config` and the libdbus development package, e.g. `libdbus-1-dev`; runtime needs a session D-Bus/Secret Service). An unavailable store is an error, never a plaintext-file fallback. Successful clients are cached for connection reuse; transient credential-load failures can retry. Replacing a successful credential requires restarting the app, which re-establishes quiet baselines.

For local development, `task dev` loads an optional repository-root `.env` containing `GH_TICKER_TOKEN=your_actual_token` (a value, not a shell command). This explicitly bypasses the OS store; the app itself does not read `.env`. Local `.env` files are git-ignored but contain plaintext credentials: restrict access with `chmod 600 .env`, never paste their contents into logs, and do not commit them. An already-exported `GH_TICKER_TOKEN` takes precedence over the file. Other tasks and Finder-launched bundles do not load it. An absent file preserves normal OS-store behavior.

Explicit one-time import, with the app stopped:

```sh
gh auth token --hostname github.com | cargo run --locked --offline -- --import-token
```

`gh` is used only by the external provisioning command. The app reads bounded stdin, validates the credential, and writes it to the OS store without echoing it. No token is placed in argv, preferences, SQLite, source or diagnostics. This replaces the app's stored token, not `gh`'s credential. `gh auth token` may return an OAuth token rather than a PAT; no new PAT is minted. A PAT can instead be supplied through the same stdin import by a trusted secret source, or injected as `GH_TICKER_TOKEN`. Avoid putting secrets in shell history. `--version` still takes precedence over import and never accesses stdin/keyring/data.

The token's permissions, resource-owner restrictions, SSO grants, organization approval and expiration still apply. There is no GitHub App installation, webhook relay or interactive login in this migration. OS-store import/access has been exercised on macOS; Windows/Linux runtime credential handling has not been exercised here.

## Coverage and scheduling

| Resource | Transport | Preservation rule |
| --- | --- | --- |
| Account/repository discovery | REST | Existing complete paginated accessible-repository catalog and numeric IDs |
| Branch inventories | Batched GraphQL `repository.refs` | Up to eight due repositories per physical request, first 100 heads each, numeric identity verified |
| Larger/incompatible/errored branch aliases | REST | No partial GraphQL snapshot; existing up-to-three-page inventory, including over-cap rejection |
| PRs/issues | REST | Preserve full selected-field fingerprints, including nested metadata |
| Repository-wide issue/inline comments | REST | Parent-scoped GraphQL connections are not equivalent to recent repository-wide updated windows |
| Workflow runs | REST | Check suites/runs are not equivalent workflow-run coverage |
| Releases | REST | Preserve publication, draft and asset projections |
| Supplementary Events | REST | Existing raw-only, slow-cadence conditional collection |

Branch aliases are selected only from due, watched, unblocked jobs; continuation-page priority and other stream timing remain. Branch queries use validated names, but never trust names for durable identity: returned `databaseId` must match the expected repository. Unknown, malformed, errored or truncated aliases cannot advance a snapshot. A large valid inventory switches to complete REST without resetting the committed comparison. Other invalid aliases rebaseline on REST; HTTP 5xx retains the existing bounded warm-recovery policy. Failures are isolated per alias; a global GraphQL error rejects all aliases. REST fallback remains in effect until explicit Refresh/re-discovery.

An adapter produces the **same branch keys, labels and v1 meaningful fingerprints** as REST. Adapted records retain the GraphQL node under `_graphql`; they are not called original response bytes. Source snapshots remain observations, not event/actor/occurrence claims. No deletion is inferred from absent refs. Quiet startup/restart/manual-Refresh baselines are unchanged.

One physical request is in flight, with the existing shared one-second dispatch floor and secondary/backoff deadline. REST-core and GraphQL primary-budget deadlines are distinct, so exhaustion of one does not prohibit eligible work on the other. GraphQL requests ask for actual `rateLimit { cost remaining resetAt }`; dispatch counts are not cost. Debug records physical method/status, member count, cost and rate metadata, never headers/tokens/bodies. Missing/unknown metadata is not a promise of available quota.

This first compatible slice batches **branches only**, not all seven families. Ignoring pagination, retries, Events and discovery, N repositories require approximately `6*N + ceil(N/8)` requests per complete round instead of `7*N`. This is not an eightfold overall reduction. Large catalogs can still exceed their configured revisit interval; polling can miss intermediate transitions. More aggressive GraphQL coverage requires proof of field/window equivalence, not silently dropping metadata.

## Archive and rollback

`github_graphql_receipts` is additive. It stores one byte-exact BLOB per physical response with credential-free query/scope metadata and a body digest for conflict-detecting idempotency. The body is not also expanded into a JSON integer array. Alias order links a physical response to its logical members. The entire response is durable before any alias is applied; each stream still requires its own transactional snapshot commit and acknowledgement before its cache/effects advance. A failed receipt or member commit pauses further dispatch, retains queued samples and retries without changing receipt timestamps. Cancellation preserves already-received raw envelopes but prevents stale live effects.

No existing archive, preferences, meaningful-version schema or observation data is deleted or rewritten. Older binaries ignore the new receipt table and retain existing history access; their first session quietly baselines resource state. Rolling back to the prior binary also restores its `gh` runtime requirement. Import does not modify or revoke `gh` credentials. Raw archive growth remains unbounded and can contain private data; existing local file protection still applies.

## Verification

Offline coverage includes loopback HTTP headers/statuses/304, redirects, timeout/body bounds, token parsing/redaction, multi-repository batching and identity, per-alias/global errors, REST projection parity, overflow fallback, independent primary budgets, unwatch/cancellation, short-5xx recovery, byte-exact/idempotent receipts and actual-App receipt/member commit failures with quiet/changed/unchanged samples.

Explicit public-network smoke (not part of offline gates):

```sh
cargo test --locked --offline --test github_graphql configured_http_client_public_graphql_and_conditional_rest_smoke -- --ignored --nocapture
```

This reads the configured credential, queries two public repositories through the actual Rust client/keyring path, and checks direct REST plus conditional 304. It logs only metadata. The two-repository live query returned HTTP 200, cost 1; this is a measurement of that sample, not a batch-size/cost guarantee.

## Isolated live-fixture harness

`scripts/e2e_check.py` now owns a temporary HTTP server on literal `127.0.0.1:0`; only audio retains a PATH interceptor. The debug `visual_check` example requires paired `GH_TICKER_UI_LIVE_FIXTURES` and `GH_TICKER_UI_HTTP_ADDR` (literal loopback IP and nonzero port), rejects invalid/unpaired inputs before archives/windows, and injects the client **before boot polling**. The fixture client uses only a fixed fake token, disables proxies and redirects, and never reads the environment credential or OS store. Production ignores these fixture inputs and retains its fixed GitHub origin; release examples reject live fixtures. Inline mock scenarios remove both fixture inputs.

The HTTP adapter serves native REST/304, branch GraphQL/partial errors and legal/budget failures. Request logs record one physical dispatch, with logical aliases separately identified; archive checks compare exact physical response bytes, branch payloads, independent durable change commits and final per-stream state. Per-launch quiet-baseline/restart checks, raw-only Events, sound counts, geometry and process guards remain intact. Server reads and shutdown are bounded; public fixture logs never contain authorization headers.

Non-GUI protocol and validator coverage runs with the ordinary Python suite. An additional explicit **local-only** integration check runs the real Rust App against that same Python server, verifies mixed REST/GraphQL collection, two physical envelopes/four logical samples, quiet first snapshots, six durable changes and no audio:

```sh
cargo test --locked --offline --example visual_check python_fixture_http_drives_real_app -- --ignored --nocapture
```

This requires `python3`, not a credential. It advances the scheduler's dispatch clock to avoid sleeps; it is **not** wall-clock native pacing, rendered-window or audio proof. Normal Rust gates skip it and never require Python. Native GUI execution still requires fresh coordinated approval (`python3 scripts/e2e_check.py --allow-gui`; optional `--allow-audio` is a separate opt-in). Historical native evidence predates this transport migration; no fresh GUI run is claimed.
