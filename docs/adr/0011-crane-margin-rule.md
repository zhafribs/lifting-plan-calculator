# ADR-0011 — The crane capacity rule is a 25% margin, not 75% of the chart

- **Status:** accepted, 2026-11-29
- **Owners:** Maintainer (domain rule), Safety & QA
- **Amends:** [ADR-0005](0005-chart-is-the-only-check.md) (the design load and its label)
- **Applies to:** `calc.rs`, `crane.rs`, `model.rs`, `excel.rs`, `report*.rs`, the
  crane and tandem screens, the printable plan

> **Amended by ADR-0012 (2026-11-29):** the 1.25 margin is now the default of a
> per-plan choice (1.25, 1.15 or `gross / 0.75`), not the only rule. The
> arithmetic and bands recorded here still describe the default.

## Context

The app carried the source's rule: the chart capacity must be at least
`gross / 0.75`, so the crane uses at most 75% of the chart. The owner's field
rule is different: **add 25% to the gross load**, i.e. the chart capacity must
be at least `gross × 1.25`. The two are not the same:

| Rule | Required chart capacity for 20,350 kg | Usage at that rating |
| --- | --- | --- |
| `gross / 0.75` | 27,133.33 kg | 75% |
| `gross × 1.25` | 25,437.50 kg | **80%** |

A 25% margin is an **80% chart limit**. The previous “75% rule” treated a margin
of 25% as if it were a chart fraction of 75%, which it is not.

## Decision

- `required_chart_capacity(gross, margin) = gross × margin`, with the shipped
  `CRANE_LOAD_MARGIN = 1.25`.
- The usage limit is derived, not a second constant:
  `CRANE_USAGE_LIMIT = 1 / CRANE_LOAD_MARGIN` (0.8).
- Bands: **≤ 80% WITHIN LIMIT**, **above 80% and up to 100% CAUTION**, **> 100%
  WARNING**.
- The plan and the cards print the ratio against the gross: “Required capacity
  at 125% of gross” and “Min. crane rating (125% of gross)”. The meter and the
  caution say “80% allowable”, and the rule is called the “25% margin”. The
  report's working is `W = gross × 1.25`.
- The change is a deliberate departure from the source's “arithmetic is the
  source's” rule (recorded in `calc.rs`). The tests that carried the source's
  literals were updated as part of the rule change, not to make a failing test
  pass.

## Consequences

- Every plan's required capacity drops by 6.25% (1.25 / 1.3333 = 0.9375). A plan
  whose usage was between 75% and 80% moves from **CAUTION** to **WITHIN LIMIT**
  under the new rule.
- The suggested working radius may be farther, because the lower required
  capacity can be met at a farther charted radius.
- A saved plan keeps its inputs; opening it recomputes under the rule of the app
  that opens it. Plans saved before 2.18.0 need re-checking after the update.
- The sling and outrigger sections are untouched. The 0.75 in the sling's
  choke `base_reeve_factor` is the separate choker-derate, not this rule.

## Risks

- This **relaxes** the capacity requirement for every plan. The owner confirms
  the field practice is 1.25× the gross; the Safety seat must accept the change
  and the release notes must say it plainly.
- A reader who remembers “75%” may misread the new bands; the labels print the
  rule and the usage percentage together.
- The tutorial video predates the change and shows the earlier figures; the
  screenshots are being refreshed and are no longer shown in the docs until
  then.

## Alternatives rejected

- **Keep `gross / 0.75`.** The owner's rule is a 25% margin, and the app would
  keep over-sizing every lift by 6.25%.
- **Use `gross × 1.25` but keep the 75/100 bands.** A plan at exactly the
  required capacity would be 80% used and still read CAUTION, contradicting the
  requirement it meets.
