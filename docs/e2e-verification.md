# Native windows and event-delivery verification

## Repeat the end-to-end check (macOS)

```sh
python3 scripts/e2e_check.py --allow-gui --allow-audio
```

This opens native windows, captures their content, and plays one quiet generated 0.1-second WAV. Omit `--allow-audio` to intercept playback instead. The explicit GUI guard remains. **Do not run now: the user has deferred UI testing. Obtain fresh approval before repeating it.** Earlier GUI approval does not override that instruction.

The harness uses temporary, public fixtures and a fake `gh` executable: no network, real preferences, user archive, or credentials. It runs the real Iced app state, native windows, CLI transport, scheduler, SQLite and sound helper. Temporary fixture files/database are removed; diagnostic logs and public captures remain under `/tmp/gh-ticker-*`.

## Current budget-feedback validation (gh-ticker-7rs.2)

Non-UI regression coverage verifies cached-budget retention/expiry, known/unknown waiting text, countdown rounding, no countdown-driven requests, repository/server gates, and preserved waits across refresh/pause/source changes. The optional harness now includes minimum-width (320px) expanded/collapsed known/unknown-budget fixtures and checks that waiting does not dispatch beyond the account request. These new native scenarios are **not visually verified**.

One attempted full native run aborted in run 1 (exit -6; `/tmp/gh-ticker-e2e-run1.log`); it did not reach the new budget scenarios. The user then instructed no UI testing, so no further native runs were made. Do not treat the earlier proof below as validation of this change.

Tooltip typography (11px text / 8px padding), collapsed latest-event labels/native titles, and unsigned macOS bundle packaging were added afterward. The collapsed label has non-UI filter/empty/paused regressions; packaging has stdlib Python tests for metadata/layout, safe reruns, argument forwarding and PATH. The app bundle ID is `dev.killallgit.gh-ticker`. None of those additions has native/UI or Amethyst integration verification; that remains deferred pending fresh approval.

## Earlier observed proof

- Controls opens at 840×640; Filters/Settings reuse it. Closing it leaves the ticker running, including its collapsed state.
- Debug stays a separate 760×460 native window; closing it leaves Controls at 840×640. macOS automatic native tab grouping is disabled for this process.
- Checkbox + name + event count replaces redundant On/Off table text. Expanded hierarchy, searches, selection rules, both sound modes, empty state, and window-close paths are captured.
- Two launches each issued eight fixture requests. Each included one fresh event response and one conditional **304**. Dispatch gaps exceeded **1.04 seconds**.
- A **451** repository was requested once initially and once after the explicit debounced refresh—not repeatedly between those actions. This tests suspension, not the cause of a real GitHub legal restriction.
- Two new events sharing a sound invoked playback once. A restart restored the same events silently. Four raw receipts remained archived as two unique events.
- A short final launch asserted the two-event ticker fits below 400px; its observed natural height was **299px**, rather than retaining the initial viewport height.
- The synchronized PR fixture renders “pushed commits to PR” with the push icon. Original GitHub kind/action stay intact.

A separate bounded `cargo run --locked --offline --example github_check -- --live` also verified real existing-auth account access, repository discovery, public events, and an available ETag without saving account payloads.

## Limits

The GUI harness drives application messages and native lifecycle/rendering; it does not automate OS file-picker interaction or every pointer gesture. The native file-picker path was code-reviewed, not automated; sound selection, validation and resolution have focused tests. Windows/Linux UI/audio behavior was not exercised on this macOS host.
