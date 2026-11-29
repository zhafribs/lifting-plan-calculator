# 0074 — The safety factor is a per-plan choice

**Status:** accepted
**Date:** 2026-11-30
**Release:** v2.19.0
**Change:** `calc.rs`, `crane.rs`, `model.rs`, `nonuniform.rs`, `excel.rs`,
`dto.rs`, `commands.rs`, `report.rs`, `report_nonuniform.rs`, `plan.rs` (format
2), `examples/dump_fixtures.rs`, the Overall Weight, crane and tandem screens,
`app.js`, `store.js`, `components.js`, `app.css`, ADR-0012 (amending ADR-0011 and
ADR-0005), README, AGENTS, tutorial, roadmap, product decisions, ROLES, CHANGELOG,
release notes, the version files
**Seats:** Safety & QA, Security & Build, Design & Steward. Bar 8/10 per seat.
The implementer did not score. The domain owner asked for the choice.

## Problem

ADR-0011 fixed the crane rule at `gross × 1.25` (80% of the chart). The owner's
work is checked under more than one recognised rule: a telescopic boom carries
the full 25% dynamic allowance, a lattice boom 15%, and some client
specifications cap crane utilisation at 75% of the chart instead. One hard-coded
rule cannot print a plan that matches the specification the plan is submitted
under.

The owner also asked for the required-capacity label to be shorter, and for the
chosen factor to appear beside the gross load and required capacity at the top of
the app.

## Decision

- Three named rules in `calc::SafetyRule`; the default stays the 2.18.0 rule:

  | Rule | Required chart capacity | Allowable usage |
  | --- | --- | --- |
  | Telescopic boom — 1.25 (default) | `gross × 1.25` | 80% |
  | Lattice boom — 1.15 | `gross × 1.15` | 86.95% (exactly 86.9565%) |
  | 75% of load chart | `gross / 0.75` | 75% |

- The rule is stored on the plan (`AppState.safety`) and follows the totals, the
  crane band, the tandem bands, the report's working and caution, and the radius
  and jib suggestion made when a chart is imported.
- The Overall Weight tab opens with a **Safety factor** card; the top bar
  carries **Gross load**, **Required capacity** and **Safety factor**. The
  plan's metric card is **Required capacity** with the factor printed beside it
  (`gross × 1.25`), and the working uses that factor.
- Bands keep their meaning against the chosen window: at or below it **WITHIN
  LIMIT**, above it and up to 100% **CAUTION**, above 100% **WARNING**.
- The plan file moves to **format version 2**, because a 2.19.0 plan opened by a
  build that does not know `safety` would be silently re-checked at 1.25. A
  version-1 plan still opens and is written as version 2; a version-2 plan with
  the rule missing is refused as damaged.

## What the council saw

- **Safety & QA (8.5, after 6.5):** the first pass blocked three things. The
  meter's allowable mark was pinned at 80% in CSS while its text said 86.95%;
  the JS rounded the window to 86.96% while the report printed 86.95%; and a
  chart exactly at `gross × 1.15` computed 86.956521739130**45**% against a
  limit of 86.956521739130**44**%, so an exact-compliance plan read CAUTION.
  Fixed by carrying `usage_limit_percent` and `usage_label` on the results,
  positioning the mark inline, and comparing with `+1e-9`. The re-check scanned
  200,000 values per rule: no exact-at-required plan misbanded, no plan 1 ppm
  under the required capacity wrongly WITHIN, and 100.0% still CAUTION. The
  telescopic figures are bit-identical to 2.18.0 apart from the shortened label.
- **Security & Build (9.0, after 7.0):** the first pass blocked the missing plan
  format bump: a 2.19.0 plan under a non-default rule would open in 2.18.x
  without complaint and print the 1.25 figures, and a re-save would drop the
  rule. Version 2 closes it in the safe direction, with a test that a version-1
  body opens as version 2 under the default and a version-2 body without the
  rule is refused. Re-checked: no new dependency, network call, write,
  permission or CSP; the rule is an enum of three fixed values; the printed
  factor is a `&'static str`; `chart_update` keeps its serde default; the
  version is 2.19.0 in the three places.
- **Design & Steward (8.8, after 8.5):** the three chips fit at the 720 px minimum window
  with the value fully drawn (third chip ends 1 px inside the bar); the report's
  metric note ends at 185.06 pt with the next cell's label at 230.15 pt, and the
  widest working line ends at 472.74 pt against a 514.3 pt card edge. The radios
  are native inputs with a labelled group, the tick survives a change without
  losing focus, and the card says to check the project's specification. The
  small copy moved from `--faint` (3.29:1 on the default dark palette) to
  `--muted` (~5.7:1). No user-facing copy claims a regulator endorses a rule.

## The user-reported sync defect

The owner changed the safety factor and the Crane tab did not look updated. The
engine and the screens re-render correctly: with a manually charted 13,000 kg
lift on a 16,000 kg chart, selecting lattice moved the Crane badge from CAUTION
to **Within limit** and the meter to **86.95% allowable** (81.25% usage). What
was stale was the meter itself — the hardcoded 80% tick and the JS-rounded
label, the first two Safety blockers above. The rule also reaches the Summary
because the report's build key includes the whole state; a test now pins that a
changed rule changes the key. Radio handlers ignore the `change` event on a
radio that was cleared, so a browser that fires on both cannot revert the
selection.

## Evidence

- App at the 720 px minimum: `/tmp/opencode/final-overall.png` (Version
  2.19.0; three chips, the safety card with Telescopic selected).
- Report under the 75% rule at 1,580 kg: `/tmp/opencode/chart75-report.pdf` and
  `/tmp/opencode/chart75-1.png` — required 2,106.67 kg, metric note
  `gross ÷ 0.75`, working `= 1,580.00 ÷ 0.75 = 2,106.67 kg` on two lines.
- Live rule-change probe: selecting lattice logged `safety=lattice_1_15`, and
  the Crane tab read `Within limit` / `86.95% allowable`.
- `cargo test --all-targets`: 313 passed; `node --test`: 94 passed; clippy
  `-D warnings`, the syntax loop, `check-vendored.sh` and
  `check-release-notes.sh --tag v2.19.0` pass.

## Scores

| Seat | Score | Why it passed |
| --- | --- | --- |
| Safety & QA | 8.5/10 | arithmetic and bands exact; boundary tolerance proved over 200,000 values; report keeps the formula; default unchanged |
| Security & Build | 9.0/10 | format 2 closes the silent downgrade; no new surface; escaping and version intact |
| Design & Steward | 8.8/10 | chips fit; report fits; radios keyboard-safe; honest copy; contrast fixed |

**Mean 8.8/10** — above the bar.

## Decision

**Accepted.** A plan is checked under one of three named safety factors, printed
with its factor, and a plan cannot be silently re-checked under a rule it did
not choose.

## Known limits

- The chart-import radius and jib suggestion runs when the chart is imported or
  the boom/jib changes; it does **not** re-run when the safety factor changes.
  The working radius is an operator input, and the app does not move the crane
  when a rule is switched. The check then shows the honest band at that radius.
- The lattice rule is less conservative than the default (8% lower required
  capacity); it is offered for a lattice boom's lower allowance. The option
  names the boom type and the release notes state the hazard.
- The printed plan names the **factor** (`gross ÷ 0.75`), not the boom type. The
  card names the boom type.
- The meter's geometry and label have no DOM-level automated test; the engine
  boundary is pinned in Rust and the report key in JS.
- A plan saved by 2.19.0 cannot be opened by 2.18.x; that build refuses it with
  a message. Version-1 plans open here.
- The tutorial video predates both the 2.18.0 rule and this choice and is not
  shown as current.
