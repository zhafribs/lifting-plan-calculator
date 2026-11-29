# 0076 — Larger diagram labels and a narrower Plan details tick

**Status:** accepted
**Date:** 2026-11-30
**Release:** v2.19.2
**Change:** `ui/js/screens/graph.js` (the label scales and the pill box),
`src-tauri/src/report.rs` (the `details` flag, the test, the comments),
`ui/js/screens/report.js` (the tick description and comment), `docs/tutorial.md`,
`CHANGELOG.md`, `docs/releases/v2.19.2.md`, the version files
**Seats:** Safety & QA, Security & Build, Design & Steward. Bar 8/10 per seat.
The implementer did not score.
**Supersedes:** the “Plan details carries the figures” and “blank plan” rules of
[record 0055](0055-plan-sections.md). 0055 is left as history.

## Problem

Two reading faults in one release:

- The working range diagram's labels were sized for the screen. In the printed
  plan the diagram sits beside the workings at about half the page width, so its
  axis ticks printed at about 5.1 pt and the angle and dimension labels were
  smaller still.
- The Summary screen's **Plan details** tick hid the whole plan head — title,
  figures, diagram, workings and line lists — even though its label promised the
  reference and sign-off. Unticking it to drop the sign-off block also dropped
  the figures, which is not what the operator asked for.

## Decision

- On screen the diagram's labels are 15% larger (`SCREEN_LABEL_SCALE = 1.15`).
  The print capture uses `PRINT_LABEL_SCALE = 1.8`, about 45% larger than the
  previous capture and 1.57× the on-screen label. The pill box is sized from the
  same scaled height, so the larger print text no longer spills out of its pill.
  No plotted value, tick step, radius, angle or coordinate changed.
- **Plan details** now hides only the “Plan Details” heading and the Reference,
  Issued, Prepared by, Checked by and Approved by row. The plan head — title,
  six metric cards, diagram, workings and line lists — always prints.
- The page-break path for the line lists is unchanged. The reference still prints
  in the page footer; that is a separate line and stays.
- The `parts.len() == 3` blank-page fallback is removed: the head always prints,
  so the body can no longer be empty. A test now pins the fully unticked
  document as non-empty.

## What the council saw

- **Safety & QA (8.5):** built the full example report both ways and compared —
  65 equations, 35 metric values, the diagram, both load names and the tackle
  line are identical; the only missing heading is “PLAN DETAILS”, and the
  following sections renumber without a gap. The line-break path still prints
  the lists once. The graph change moves type only; the pill text fits its box at
  both scales and no labels collide. The empty-body cause is removed and the
  bare `["no-plan","no-lines"]` document is pinned.
- **Security & Build (8.5):** every value in the details table is still escaped,
  the diagram source is still prefix-allowlisted, and the CSS variable sink is
  untouched. The removed fallback cannot reach an empty PDF: the head always
  emits a title, and the print pipeline rejects an empty file loudly. No new
  dependency, call, write, permission or CSP change; version 2.19.2 in the three
  places.
- **Design & Steward (8.5, after 7.5):** measured the screen at the 720 px
  minimum (11.5 px labels, no collision) and the print at 300 dpi (tick 7.34 pt,
  angle/coordinate 6.60 pt against 8.27 pt body). The first pass blocked the
  release copy: “45% larger than the screen” had the wrong denominator (the
  correct figure is 45% over the previous capture, 1.57× the screen), and “page
  count unchanged” was only true with the tick on. Both are corrected, the test
  now pins all five fields including Issued, and the tick description names the
  issued date.

## Evidence

- Graph tab at 720×540: `/tmp/opencode/graph-font-720.png` (the 1.15 scale).
- Print at 300 dpi: `/tmp/opencode/plan-diagram-18-1.png`,
  `/tmp/opencode/plan-off-18.pdf`. The previous capture measured 5.91 pt at the
  1.45 intermediate, so the shipped 1.25 would have printed about 5.10 pt; the
  new capture measures 7.34 pt.
- The tick off: `/tmp/opencode/plan-off-18.pdf` page 1 — title, six metric cards,
  diagram, two workings, load list, then “1. OUTRIGGER PAD SIZE”; footer intact;
  no sign-off row.
- `cargo test --all-targets`: 317 passed; `node --test`: 94 passed; clippy
  `-D warnings`, the syntax loop, `check-vendored.sh` and
  `check-release-notes.sh --tag v2.19.2` pass.

## Scores

| Seat | Score | Why it passed |
| --- | --- | --- |
| Safety & QA | 8.5/10 | figures, verdicts, formula count, diagram and lists identical; graph is type-only; bare plan pinned |
| Security & Build | 8.5/10 | escaping and allowlist untouched; no empty document; no new surface; version correct |
| Design & Steward | 8.5/10 | measured screen and print legibility; release arithmetic and page-count claim corrected |

**Mean 8.5/10** — above the bar.

## Decision

**Accepted.** The diagram's labels read at page size, and “Plan details” hides
only the reference and sign-off row.

## Known limits

- The reference still prints in the page footer when the details row is hidden.
  That is a separate footer line, not part of the tick.
- With the tick off the head prints without the meta row, so a plan that sat just
  under a page break can gain a page. With the tick on the report is unchanged.
- The print scale was measured on the two-column diagram layout (about 85 mm).
  A full-width wrap keeps the same label size and is relatively smaller.
- The screen and print label scales have no DOM-level automated test; the
  evidence is the captured images and the printed page.
- A plan with the tick off is a complete plan without a Prepared/Checked/Approved
  block. That is the operator's explicit choice; the tick says what it hides.
