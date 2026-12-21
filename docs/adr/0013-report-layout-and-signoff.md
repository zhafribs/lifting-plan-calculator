# ADR-0013 — The report head, setup line and sign-off layout

- **Status:** accepted, 2026-12-21
- **Owners:** Maintainer (report layout), Safety & QA
- **Amends:** [ADR-0012](0012-safety-factor-choice.md) (the plan's metric cards
  no longer include a Required capacity card; the factor stays in the working
  and the calculation beside the diagram)
- **Applies to:** `src-tauri/src/report.rs`, `report_style.rs`,
  `report_outrigger.rs`, `report_capacity.rs`, `report_nonuniform.rs`,
  `dto.rs`, `plan.rs`, `ui/js/screens/report.js`, `ui/js/screens/graph.js`,
  `ui/js/graph/diagram-scale.js`

## Context

The printed plan had six metric cards, the plan reference and sign-off row at
the top, a wide Lift Input Parameters grid, and a fixed-size working-range
diagram whose labels shrank with the chosen width. The owner asked for a
shorter plan head, the sign-off at the bottom, the reference in the Plan Details
heading, the issued date beside the crane name, larger diagram labels that keep
one printed size, compact input sections, balanced outrigger text columns, and
removal of the duplicate uniform tension working.

## Decision

- **Plan head.** The plan prints three compact single-line figures above the
  diagram: Gross load at hook, Chart capacity and Crane rating. The Chart
  capacity note is gone. The boom, radius and angle print as a setup line in the
  workings, so they remain on the plan even when the diagram is unticked.
- **Plan Details and sign-off.** The heading carries the plan reference:
  `1. PLAN DETAILS (ROUTINE LIFT)`. The Issued date sits beside the crane name
  in the title. Prepared by, Operated by, Checked by and Approved by print at
  the bottom of the report. Unticking Plan details hides the heading and the
  bottom block only; the issued date stays in the title.
- **Plan file format 3.** `operated_by` is stored in the plan sign-off. Older
  builds refuse format-3 plans by name instead of silently dropping the line;
  version-1 and version-2 plans still open with that line blank.
- **Working range diagram.** All diagram labels use one size; the printed label
  size is larger and stays fixed as the report's diagram scale changes. The
  supported scale is 50–100%; an older saved plan below 50% opens at 50%. X-axis
  ticks clear the ground hatch, and the radius pill moves clear of the boom
  angle label.
- **Input sections.** Labels and values share one line in the three-column Lift
  Input Parameters grid with tighter padding. Nonuniform and tandem sections
  print as separate cards like the uniform sections, with the nonuniform
  closing Setup SWL block as its own card so the kept sign-off wrapper stays
  page-sized.
- **Outrigger pad and ground.** The two text columns share a balanced row: the
  divider moves with the content so both sides end at about the same height.
- **Rigging Factors.** The uniform section prints the factors only; the
  "Tension in Each Effective Leg" working is removed at the owner's request.
  Minimum WLL remains in Final Capacity. The heading is "Rigging Factors" in the
  uniform, nonuniform and tandem reports.

## Consequences

- The plan head is shorter and the sign-off is at the foot of the plan, so the
  plan reads from the figures and diagram to the signature lines.
- The setup line keeps the boom, radius and angle on the record without a
  metric card.
- Diagram labels stay readable at 50–100% width; narrow scales below 50% are no
  longer offered because fixed-size labels cannot fit there.
- The uniform report no longer prints applied tension per leg; Minimum WLL is
  the single rating figure for that section.
