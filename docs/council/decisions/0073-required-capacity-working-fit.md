# 0073 — The required-capacity working fits the plan column

**Status:** accepted
**Date:** 2026-11-29
**Release:** v2.18.1
**Change:** `src-tauri/src/report.rs` (the working and its tests), `CHANGELOG.md`,
`docs/releases/v2.18.1.md`, the version files
**Seats:** Safety & QA, Security & Build, Design & Steward. Bar 8/10 per seat.
The implementer did not score.

## Problem

The 2.18.0 rule made the crane working `W = Gross load at hook × 1.25 = …`, and
the longer inline product ran past the right edge of the plan details. In the
reported PDF (gross 1,580 kg, chart 2,000 kg, required 1,975 kg) the equation
was clipped mid-`kg` at the page edge.

## Decision

- The working is set on two aligned lines:
  `W = Gross load at hook × 1.25` / `= 1,580.00 × 1.25 = 1,975.00 kg`.
- The values, label, wording and rule are unchanged; only the line break and
  alignment are new.
- The explicit split is deliberate: `split_long_equation`'s 120-character
  threshold did not catch this working (the 2.18.0 render clipped), so the block
  is split at the source.

## What the council saw

- **Safety & QA (8.5):** no figure, verdict or limit changed; stripping the
  alignment markup returns exactly the previous single-line formula, so the
  "every figure is the formula that produced it" property holds; the widest line
  clears the card's right edge by about 49 pt (it previously ran past the page);
  the card height is set by the diagram, so the added line does not repaginate.
- **Security & Build (9.0):** no new dependency, network call, write, permission
  or CSP change; the report's escaping is untouched; the version is 2.18.1 in
  the three places; the formula test still pins the gross, the margin and the
  result.
- **Design & Steward (8.8):** measured the before and after ink bounds — the
  widest line is 115 pt in the 209 pt aside column, the `=` signs align, the
  block is centred under its label, the adjacent Usage working and the load
  items are unchanged, and the card grew about 1 pt because the diagram sets the
  row height. It rejected a shorter single line: the two-line form matches the
  Usage working's grammar and keeps the `gross × 1.25` phrase the release notes
  promise.

## Evidence

- Before: `/tmp/opencode/user-crop.png` (clipped at "1,975.00 k…"). After, with
  the reported head figures: `/tmp/opencode/fix2-crop.png` and
  `/tmp/opencode/fix-check2.pdf` (two lines, inside the card).
- The rendered PDF text extracts the two lines; the KaTeX output is real, not a
  fallback.
- `cargo test --all-targets`: 307 passed; `node --test`: 93 passed; clippy
  `-D warnings`, the syntax loop and `check-vendored.sh` pass.

## Scores

| Seat | Score | Why it passed |
| --- | --- | --- |
| Safety & QA | 8.5/10 | figures and verdicts untouched; formula property; fit measured |
| Security & Build | 9.0/10 | no new surface; escaping and tests intact; version correct |
| Design & Steward | 8.8/10 | measured fit and alignment; no crowding; honest copy |

**Mean 8.8/10** — above the bar.

## Decision

**Accepted.** The required-capacity working prints on two aligned lines inside
the plan column, and no figure or rule changed.

## Known limits

- The aside column is about 10 pt above its diagram at the reported values; a
  third working line there would start to grow the card, and at some value a
  long enough line would still clip.
- The report's diagram is the Graph tab's own drawing state, independent of the
  crane head's radius, boom and angle; the verification fixture used the
  reported head figures and a graph state set to the reported boom and angle,
  and the diagram's tip remains the graph's own. This is pre-existing behaviour,
  not part of the layout fix.
- The change is a layout fix; the 25% margin rule, the bands and every figure
  are as 2.18.0 shipped.
