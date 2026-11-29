# 0072 — The crane capacity rule is a 25% margin

**Status:** accepted
**Date:** 2026-11-29
**Release:** v2.18.0
**Change:** `calc.rs`, `crane.rs`, `model.rs`, `excel.rs`, `dto.rs`, `report.rs`,
`report_nonuniform.rs`, `nonuniform.rs` (doc), `sling.rs` (doc), the crane,
overall, tandem and report UI, tests, ADR-0011 (amending ADR-0005), README,
AGENTS, tutorial, CHANGELOG, release notes
**Seats:** Safety & QA, Security & Build, Design & Steward. Bar 8/10 per seat.
The implementer did not score. The domain owner confirmed the rule.

## Proposal

- The chart capacity must be at least **1.25 × the gross load** (a 25% margin),
  replacing the source's `gross / 0.75`.
- The allowable usage is **80%** of the chart, derived as `1 / 1.25`, with bands
  ≤80% WITHIN LIMIT, above 80% and up to 100% CAUTION, >100% WARNING.
- Every surface follows: the plan prints "Required capacity at 125% of gross",
  `W = gross × 1.25` and "past the 80% allowable"; the chip and card say
  "(125% of gross)"; the meter says "80% allowable"; the tandem section says
  "(25% Margin)".
- The tests that carried the source's 75% literals were changed as part of the
  rule, not to make a failing test pass. ADR-0005 is amended by ADR-0011.

## What the council saw

- **Safety & QA (9.0):** the arithmetic is right on every surface; the boundary
  at exactly 80% reads WITHIN (pinned in `calc.rs` and end-to-end at 12,800 kg
  against a 16,000 kg chart); the sling and outrigger sections are untouched;
  saved plans keep their inputs and are recomputed; the live governance docs
  and the ADR links were corrected after its first pass.
- **Security & Build (9.0):** no new dependency, network call, write, permission
  or CSP change; the plan format is unchanged (a 2.17.24 file opens and only the
  figures recompute); no test or fixture weakened; the margin guard is bounded.
- **Design & Steward (8.7):** the labels tell one story, the ratio is qualified
  as "of gross" wherever it stands alone, the band sentence is identical on all
  six surfaces, the ADR amendment is linked both ways, and the stale screenshots
  were removed rather than left contradicting the text.

## Evidence

- **Arithmetic:** 20,350 × 1.25 = 25,437.50; the old figure 27,133.33; the drop
  is 6.25% (1.25 / 1.3333 = 0.9375). 2,000 → 2,500.00.
- **Boundary:** 79.99/80.0 → Within, 80.1 → Caution, 100.0 → Caution, 100.1 →
  Over; a 12,800 kg case against 16,000 kg (exactly 80%) prints WITHIN LIMIT.
- **Radius advice:** the matrix chart now suggests 10 m where it suggested 5 m;
  the column chart 15 m where it suggested 10 m — both forced by the lower
  required capacity. The TL-200M overload fallback stays 5 m / 6,000 kg / OVER.
- **Saved plans:** the plan carries inputs and report settings only; opening one
  recomputes under the opening app's rule.
- **Gates:** 307 Rust tests, 93 frontend tests, clippy `-D warnings`, the ES
  syntax loop, `check-vendored.sh` and the audits pass.

## Scores

| Seat | Score | Why it passed |
| --- | --- | --- |
| Safety & QA | 9.0/10 | arithmetic and boundary correct; docs and ADR links fixed; tests deliberate |
| Security & Build | 9.0/10 | no new surface; plan format unchanged; guard bounded |
| Design & Steward | 8.7/10 | one vocabulary; identical band sentence; amended records; stale images removed |

**Mean 8.9/10** — above the bar.

## Decision

**Accepted.** The crane capacity rule is a 25% margin (80% allowable), and every
figure, label, record and test follows it.

## Known limits

- The rule **relaxes** the required capacity by 6.25%; every plan, including a
  saved one, should be re-checked after the update.
- The screenshots are removed from the README and tutorial until they are
  regenerated for this rule; the tutorial video predates it.
- The UI prints the numeric labels as literals; the catalog's `usage_ratio`
  (0.8) is shipped but not consumed. A future rule change must update the labels
  with the engine.
- `LiftTotals.over_limit` remains always false under this rule, as it was under
  the old one; the source's flag is kept.
- The printed plan does not carry the app or rule version, so a 2.17.24 PDF and
  a 2.18.0 reprint cannot be told apart on paper.
