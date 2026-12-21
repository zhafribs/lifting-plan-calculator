# 0078 — Report layout, diagram labels and rigging factors

**Status:** accepted
**Date:** 2026-12-21
**Release:** next
**Change:** `src-tauri/src/report.rs`, `report_style.rs`, `report_capacity.rs`,
`report_nonuniform.rs`, `report_outrigger.rs`, `dto.rs`, `plan.rs`,
`commands.rs`, `src-tauri/Cargo.lock`, `ui/js/screens/graph.js`,
`ui/js/screens/report.js`, `ui/js/graph/diagram-scale.js` and its test,
`capture-cache.js`, `docs/adr/0012-safety-factor-choice.md`,
`docs/adr/0013-report-layout-and-signoff.md`, `docs/tutorial.md`,
`.github/workflows/ci.yml`, `AGENTS.md`, `CHANGELOG.md`
**Seats:** Safety & QA, Security & Build, Design & Steward. Bar 8/10 per seat.
The implementer did not score.

## Problem

The owner asked for a shorter, clearer printed plan:

- The working-range diagram labels were small and some were smaller than the
  rest; the printed size also changed with the diagram scale.
- Six metric cards made the plan head tall; three of them repeated the workings
  and diagram.
- The reference and sign-off lines sat at the top; the owner wanted the
  reference in the Plan Details heading, the issued date beside the crane name,
  and the sign-off at the bottom with an Operated by line.
- The Lift Input Parameters grid and the pad-thickness/ground row wasted
  vertical space.
- The uniform rigging section printed a "Tension in Each Effective Leg"
  working that duplicated or conflicted with Minimum WLL.

## Decision

- **Diagram labels:** one label size; printed labels are larger and keep the
  same printed size across the supported 50–100% diagram scale. The minimum is
  50% because fixed-size labels cannot fit below that; old plans saved at
  25–49% still open and clamp to 50%. X-axis ticks clear the hatch and skip
  overlaps; the radius pill collision-checks the boom angle label.
- **Plan head:** three compact single-line cards — Gross load at hook, Chart
  capacity and Crane rating; the chart note is removed. Boom, radius and angle
  print as a `plan-setup` line in the workings, even when the diagram is
  unticked.
- **Plan details and sign-off:** the heading carries the reference
  (`1. PLAN DETAILS (ROUTINE LIFT)`); Issued stays beside the crane name;
  Prepared by, Operated by, Checked by and Approved by print at the bottom.
  The last printed content and sign-off share a kept wrapper so WebKitGTK does
  not leave the sign-off alone on a final page. Nonuniform and tandem sections
  print as separate cards; the nonuniform closing Setup SWL block is its own
  card so the kept wrapper stays page-sized at every supported margin.
  The plan file moves to format version 3 so older builds refuse the new
  `operated_by` field by name instead of dropping it; version-1 and version-2
  plans open with that line blank.
- **Inputs and outrigger:** the Lift Input Parameters grid puts label and value
  on one line with tighter padding; the pad-thickness and ground columns use a
  balanced pair whose divider moves with the content.
- **Rigging Factors:** the uniform section prints the factors only; the
  "Tension in Each Effective Leg" working is removed at the owner's request.
  Minimum WLL remains in Final Capacity. The heading reads "Rigging Factors" in
  the uniform, nonuniform and tandem reports.
- **CI:** the new `diagram-scale` module and test are in the frontend test list.
- **Lockfile:** the yanked `serde`/`serde_core`/`serde_derive` 1.0.229 entries
  move to 1.0.230 so the dependency audit stays green.

## What the council saw

- **Safety & QA (9.0):** first pass blocked missing crane setup geometry and
  false tension wording. Fixed by the `plan-setup` line and honest changelog;
  Minimum WLL and utilisation formulas unchanged; format-3 checks cover v1/v2/v3;
  diagram edge geometry checked at 70–85°; 321 Rust tests, 96 frontend tests,
  clippy clean.
- **Security & Build (9.0):** first pass blocked the plan format still being 2
  for the persisted `operated_by` field. Fixed to format 3 with v2 compatibility
  and current-version missing-field refusal; escaping unchanged; no new
  dependency, network call, write, permission or CSP change; Nix package builds.
  Also replaces the yanked serde 1.0.229 lock entries with 1.0.230 so the audit
  gate stays green.
- **Design & Steward (8.0):** first passes blocked narrow-scale label
  collisions, an orphan sign-off page at larger margins, stale ADR/tutorial
  wording, changelog overclaims and low-contrast compact labels. Fixed by the
  50% minimum scale, tick/pill placement, contrast changes, ADR-0013 and
  tutorial updates, and the kept last-card wrapper; nonuniform/tandem sections
  were split into cards and the nonuniform Setup SWL block separated so the
  margin sweep 25.4–50 mm leaves no sign-off-only page.

## Evidence

- `cargo test --all-targets`: 321 passed, 0 failed.
- `cargo clippy --all-targets -- -D warnings`: clean.
- `cargo audit --file src-tauri/Cargo.lock --deny warnings`: clean.
- Frontend CI list: 96 passed, including `diagram-scale.test.mjs`; syntax check
  on 33 modules.
- `nix build --no-link .#default` and `nix flake check --no-build`: pass.
- `./packaging/check-vendored.sh`, `./packaging/check-release-notes.sh
  --self-test`, `./packaging/check-release-notes.sh`: pass.
- Rendered fixture PDF: 9 pages, last page has the Note card and sign-off;
  margin sweeps with the real `begin_print_with` path at 25.4–50 mm show no
  sign-off-only page for uniform, nonuniform or tandem; SVG renders at 50% and
  80° show clear radius pill and ticks.

## Scores

| Seat | Score | Why it passed |
| --- | --- | --- |
| Safety & QA | 9.0/10 | setup line, formulas and honest tension wording verified |
| Security & Build | 9.0/10 | format 3 guards `operated_by`; no new surface; Nix build passes |
| Design & Steward | 8.0/10 | layout, contrast, docs and margin sweeps verified |

**Mean 8.7/10** — above the bar.

## Decision

**Accepted.** The report layout, diagram labels, plan format 3 and rigging
factor wording land.

## Known limits

- The uniform report no longer prints applied tension per leg; Minimum WLL is
  the rating figure.
- Diagram scales below 50% are no longer offered; old plans open at 50%.
- At 44–45 mm margins the nonuniform closing Setup SWL card can share a mostly
  empty final page with the sign-off; the sign-off is not alone.
- The Cachix workflow still uses floating action tags; pinning it is a separate
  supply-chain change.
