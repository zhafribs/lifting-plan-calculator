# 0075 — The chart suggestion follows a safety-factor change

**Status:** accepted
**Date:** 2026-11-30
**Release:** v2.19.1
**Change:** `src-tauri/src/excel.rs` (`resuggested`, tests), `src-tauri/src/commands.rs`
(the action and its serde test), `ui/js/store.js` (`setSafety`), `ui/js/screens/overall.js`
(the radio), `ui/js/screens/crane.js` (the trigger note), ADR-0012, the tutorial,
`CHANGELOG.md`, `docs/releases/v2.19.1.md`, the version files
**Seats:** Safety & QA, Security & Build, Design & Steward. Bar 8/10 per seat.
The implementer did not score.

## Problem

2.19.0 made the crane rule a per-plan choice. Changing the factor re-banded the
crane check and the report, but the working radius suggested from an imported
chart stayed at the value the previous rule produced. The owner reported the
gap and asked for the chart suggestion to sync too.

## Decision

- `excel::resuggested(inputs, chart, gross, previous, next)` re-runs the chart's
  suggestion under the new rule. It applies the move only while the current
  working radius (or, on a jib, the boom angle) still equals the previous
  rule's suggestion. A value the operator chose is an input: the rule change
  re-bands the check and leaves the crane where they put it.
- A manual entry (`chart_source != "excel"`) never moves. If the new rule has no
  charted row that carries the lift, the value stays and the check reports the
  overload rather than moving the crane.
- The old suggestion is recomputed with the same function that made it; there
  is no stored "was suggested" flag.
- The Crane screen's note lists the triggers: chart import, boom-length change,
  or a safety-factor change while the value is still the suggestion.
- The store applies the rule and the moved value in one update, drops a stale
  response when the operator switches again, and does not overwrite a radius or
  angle edited during the request.

## What the council saw

- **Safety & QA (8.5, after 7.5):** the guard recomputes the old suggestion from
  the same chart, boom and gross and compares at 1e-9; a declared suggestion
  that fell back to the shortest radius cannot match, so a rule change cannot
  move it. Only the radius and its mirrored row (or the jib angle) move; gross
  is the solved figure, and a zero or negative gross suggests nothing. The
  blocker was `setSafety` returning on "already this rule" before bumping the
  token, so a lattice → telescopic double-click could be overwritten by the
  older response; the token now bumps on that path too. The four orderings were
  traced, and a chosen jib angle now has its own test (90° stays).
- **Security & Build (8.5, after 8.0):** one existing command, one enum variant
  with two fixed rules and an `f64`, no new surface, dependency, write or
  permission; a serde test refuses a missing or unknown rule. Two reproduced
  state bugs were fixed: the stale-response race above, and the success path
  replacing the whole crane from the request snapshot — it now copies only the
  fields the suggestion can move, and only if the radius/angle did not change
  while the request was out.
- **Design & Steward (8.5, after 7.0):** the UI now states the trigger where
  the value is shown (the Crane screen's note) and the docs say the same thing;
  "the boom changes" was corrected to "the boom length changes" because the
  boom angle does not re-run the suggestion. No visual, layout or contrast
  change.

## Evidence

- Live, with the real TL-200M workbook at 4,000 kg: the import suggested 9 m
  under 1.25; selecting Lattice logged `radius 9 -> 10`; after choosing 16 m,
  selecting 75% logged `radius 16 -> 16`.
- Unit tests: a suggested radius follows (5 m → 10 m at 2,100 kg on the matrix
  fixture), a chosen radius stays (16 m), a manual entry stays, a suggested jib
  angle follows (45° → 83° at 460 kg on the TR350M fixture), a chosen jib angle
  stays (90°). A serde test covers the action's two rules.
- `cargo test --all-targets`: 317 passed; `node --test`: 94 passed; clippy
  `-D warnings`, the syntax loop, `check-vendored.sh` and
  `check-release-notes.sh --tag v2.19.1` pass.

## Scores

| Seat | Score | Why it passed |
| --- | --- | --- |
| Safety & QA | 8.5/10 | guard recomputed, not stored; only the suggestion moves; fallback and jib angle covered |
| Security & Build | 8.5/10 | enum-only arguments; no new surface; stale response and in-flight edit races closed |
| Design & Steward | 8.5/10 | trigger stated where the value is shown; boom-length wording corrected; no visual change |

**Mean 8.5/10** — above the bar.

## Decision

**Accepted.** The imported chart's suggestion follows the chosen safety factor
while it is still the suggestion, and a radius or angle the operator chose is
left alone.

## Known limits

- The suggestion still does not re-run on a load change; it runs on a chart
  import, a boom-length change, or a safety-factor change while the value is
  untouched.
- A plan opened without its workbook keeps `chart_source == "excel"`, so the
  first rule change after opening toasts "No workbook is loaded." and applies
  the rule only. Pre-existing behaviour of the chart buttons.
- The Graph tab publishes a reach rounded to two decimals; a derived radius can
  coincide with the old suggestion and move with it. It was not typed by the
  operator, so the guard treats it as a suggestion.
- `store.setSafety` has no node-level test; the token, merge and failure paths
  rest on the live probe and the review.
- A boom-length change fired while a rule change is in flight carries the rule
  the form held when it was called; the later response wins. The window is one
  local IPC round trip and the result is consistent, but it is a race.
