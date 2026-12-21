# ADR-0012 — The safety factor is a per-plan choice

- **Status:** accepted, 2026-11-29
- **Owners:** Maintainer (domain rule), Safety & QA
- **Amends:** [ADR-0011](0011-crane-margin-rule.md) (the default rule and its
  labels); extends [ADR-0005](0005-chart-is-the-only-check.md)
- **Applies to:** `calc.rs`, `crane.rs`, `model.rs`, `excel.rs`, `dto.rs`,
  `report*.rs`, the Overall Weight, crane and tandem screens, the plan file

> **Amended by ADR-0013 (2026-12-21):** the plan's metric cards are now Gross
> load at hook, Chart capacity and Crane rating; the required capacity and its
> factor stay in the working beside the diagram. The safety-factor rules
> recorded here still apply.

## Context

ADR-0011 fixed the crane rule at `gross × 1.25`. The field practice it recorded
is still the default, but the owner's work is checked under more than one
recognised rule:

- BS 7121-style dynamic factors differ by boom: a telescopic boom carries the
  full 25% allowance, a lattice boom a lower 15%.
- Client specifications (utility, oil and gas, main-contractor permits) often
  cap crane utilisation instead: the crane may use at most 75% (sometimes 80%)
  of the charted capacity.

A hard-coded rule cannot print a plan that matches the specification the plan is
submitted under. The owner asked for the rule to be a per-plan choice.

## Decision

- Three named rules, in `calc::SafetyRule`:

  | Rule | Required chart capacity | Allowable usage |
  | --- | --- | --- |
  | Telescopic boom — 1.25 (default) | `gross × 1.25` | 80% |
  | Lattice boom — 1.15 | `gross × 1.15` | 86.95% |
  | 75% of load chart | `gross / 0.75` | 75% |

- The default stays the 1.25 margin, so an unchanged plan prints the figures
  2.18.0 shipped. A plan saved before this change carries no rule and opens
  under the default.
- The rule is stored with the plan (`AppState.safety`) and follows every crane
  figure: the totals, the crane band, the tandem bands, the report's label, its
  working and its caution wording, and the radius/jib suggestion made when a
  chart is imported.
- The Overall Weight tab gets a **Safety factor** card above the load lines, and
  the top bar carries a third chip: **Gross load**, **Required capacity**,
  **Safety factor**. The plan's metric card is labelled **Required capacity**
  with the factor printed beside it (`gross × 1.25`), so the short label does
  not hide which rule produced the figure.
- Bands keep their meaning under every rule: at or below the rule's allowable
  usage **WITHIN LIMIT**, above it and up to 100% **CAUTION**, above 100%
  **WARNING**.

## Consequences

- The required capacity moves with the rule: for a 20,350 kg lift, 25,437.50 kg
  (telescopic), 23,402.50 kg (lattice) or 27,133.33 kg (75% of chart). The
  lattice rule is 8% below the default; the 75% rule is 6.67% above it.
- A plan checked at 84% of the chart reads **CAUTION** under the default and
  **WITHIN LIMIT** under the lattice rule, because the lattice window is 86.95%.
  That is the point of the choice, not a rounding difference.
- The suggested working radius and jib angle follow the rule, so importing a
  chart under the 75% rule suggests a nearer radius than under 1.25. Changing
  the rule later re-runs that suggestion **only while the radius (or jib angle)
  is still the previous suggestion**: a value the operator chose is an input,
  and a rule change re-bands the check rather than moving the crane. If the new
  rule has no charted row that carries the lift, the radius (or angle) stays
  where it was and the check reports the overload.
- Saved plans record the rule. The plan file is raised to **format version 2**
  (`plan.rs`), because a 2.19.0 plan opened by an older build would otherwise be
  checked under the 1.25 default without saying so. A 2.18.x build refuses a
  version-2 plan by name; a version-1 plan still opens here, takes the
  telescopic default and is written as version 2.

## Risks

- **Choosing a rule the project does not accept.** The app cannot know which
  rule a site's permit requires. The card says to check the project's own
  specification, and the printed plan names the rule in the metric note and in
  the working's factor, so a reviewer can see which one produced the figure.
- **1.15 is less conservative than 1.25.** It is offered for a lattice boom's
  lower dynamic allowance; using it for a telescopic boom understates the
  required capacity by 8%. The option's label names the boom type to make the
  choice deliberate.
- **Not a compliance claim.** The app prints the factor and its arithmetic. It
  does not assert that any named regulation prescribes or accepts one of them.
- The tutorial video and the README screenshots predate both this change and
  2.18.0; they are not shown until regenerated.

## Alternatives rejected

- **A free-text factor field.** Any number could be typed, and a printed plan
  could then carry arithmetic no reviewer can reproduce from a named rule.
  Three fixed rules keep the arithmetic and the bands reproducible.
- **Keep 1.25 only and let the client override it on paper.** The plan would
  print figures the project rejects, and the operator would have to redo the
  check outside the app.
- **Drop the factor from the label only.** The factor is printed beside the short
  label and inside the working, so shortening the heading does not remove it
  from the record.
