# Remaining work

**Status:** 28 November 2026 · v2.17.24.

Verification log: the Windows 11 (VM) smoke pass passed all five checks on
26 November 2026. The headless-Edge engine check now runs on every CI push
(`windows-check`, "Print the diagram probe with Edge").

## Landed in 2.17.23

| Roadmap item | What landed | Where |
| --- | --- | --- |
| 1.1 Two notices in one frame | Live-region writes are serialised with a gap, so both are written; a burst is de-duplicated and bounded | `ui/js/live-announcer.js`, test |
| 1.2 A fifth error evicts an unread one | A repeated message is counted on its existing notice (`×2`) instead of adding one, so a repeating failure evicts nothing; distinct failures are still capped at four | `ui/js/app.js`, toast count |
| 1.3 A hung PDF parse | The page render has a 15 s deadline and falls back to Live with a message | `ui/js/async.js`, `report.js` |
| 1.4 Chart tick contrast | Closed without a code change: keep the printed page's grey so screen and paper match. The decision was recorded in 2.17.22 | ADR-0009, `0069` |
| 2. PDF text layer | The subset is not the cause: the full Inter face drops `=`, `(`, `)` on both engines. Recorded as a Type 3 text-mapping limit (both emit Type 3 for SVG webfont text); experiment below | this file, `0067` limit |
| 4. Housekeeping | `check-vendored.sh` now fails on an unlisted file; the signer audits against its own empty allowlist; the embedded Inter subset is hash-pinned; the unused `paint` default and event detail are gone | `packaging/`, `tools/sign-manifest/.cargo/audit.toml`, `diagram-font.test.mjs`, `graph.js`, `app.js` |
| 5. Durable Windows check | CI prints a diagram probe through Edge and fails if it is rasterised or the label face is dropped | `packaging/windows-diagram-probe.mjs`, `.github/workflows/ci.yml` |
| 6. Product questions | Written as decision briefs with options and recommendations; nothing implemented | `docs/product-decisions.md` |

### The full-face experiment

The same label (`R = 21.21 m (45°) - test`) drawn in an SVG with the embedded
subset, then with the full `ui/fonts/InterVariable.woff2`, printed by Chromium
158 and by the app's WebKit path, then `pdftotext`:

| Face | Engine | Extracted |
| --- | --- | --- |
| subset | Chromium | `R  21.21 m 45° - test` |
| full | Chromium | `R  21.21 m 45° - test` |
| full | WebKit | `R  21.21 m 45° - test` |

All three lose `=`, `(`, `)`. The full face shows the subset is not the cause;
both engines write the SVG text as Type 3 fonts, and that text layer is where the
punctuation goes missing.

## Deferred

- **The screen-reader pass.** On 28 November 2026 the maintainer reviewed the
  code audit and chose to defer the listening pass. `docs/narrator-pass.md`
  remains for when it is wanted; the audit in `docs/accessibility.md` is the
  evidence that stands today.

## Landed in 2.19.0

- **The safety factor is a per-plan choice.** Telescopic 1.25 (80%), lattice
  1.15 (86.95%), or 75% of the load chart, chosen on Overall Weight and printed
  with the plan (ADR-0012). The default stays the 2.18.0 rule.

## Landed in 2.18.0

- **The crane capacity rule is a 25% margin.** Required = gross × 1.25, the
  allowable usage is 80%, and the bands are 80/100 (ADR-0011). The report, the
  crane/tandem screens and the docs follow the rule.

## Landed in 2.17.24

- **Saving a plan.** Explicit Save and Open on the Summary, a versioned JSON file
  with Rust validation at the trust boundary, the issue date kept with the plan,
  and no auto-save (ADR-0010, spec `2026-11-28-plan-file.md`).

## Still open

- **Product decisions.** Several lifts per report, and language and units — see
  `docs/product-decisions.md`.

## Limits still accepted

- The chart's tick grey is 3.77:1 on the light chart: it is the printed page's
  own value, kept so the screen matches the paper (`0069`).
- PDF text extraction drops a few punctuation glyphs in diagram labels; the
  printed page is correct, and the full-font experiment shows the engine, not
  the subset, is the cause (`0067`).
- Low-alpha overlaps in the printed diagram are the approximation recorded in
  ADR-0007.
- The page-1 preview briefly shows report content that the print may push whole
  onto page 2 (`0068`).

## Picking this up

```bash
cd src-tauri
cargo test --all-targets
cargo clippy --all-targets -- -D warnings

cd ..
./packaging/check-vendored.sh
./packaging/check-release-notes.sh --self-test
# frontend: the list in AGENTS.md, then the ES-module syntax loop
```

A release still needs `docs/releases/<tag>.md` naming the version and an accepted
`docs/council/decisions/NNNN-*.md` naming the tag. The last records are `0067`
(notices and Inter), `0068` (page-1 preview), `0069` (chart palette) and `0070`
(written with this release).
