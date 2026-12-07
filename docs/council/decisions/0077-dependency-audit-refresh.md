# 0077 — The dependency audit is clean again

**Status:** accepted
**Date:** 2026-12-08
**Release:** next
**Change:** `src-tauri/Cargo.toml` (`calamine`), `src-tauri/Cargo.lock`
(`calamine`, `serde_json`, `pin-project-lite`, `cfb`), `CHANGELOG.md`
**Seats:** Application Security Engineer, Build & Platform Engineer, QA & Test
Engineer, Domain Safety Engineer (consulted). Bar 8/10 per seat.

## Problem

`cargo audit --deny warnings` went red on `main` for the first time since
2.19.2. The job reads the live RustSec database, so the failure was a new
advisory, not a change to the tree:

- `calamine` 0.38.0 — RUSTSEC-2026-0628 (high): crafted `.xls`, `.xlsb` or
  `.ods` files can panic or allocate without bound. Fixed in 0.39.0.
- `serde_json` 1.0.154 — RUSTSEC-2026-0649 and RUSTSEC-2026-0650: `RawValue`
  can skip validation, and parsing `Value` from untrusted input can overflow
  the stack. Fixed in 1.0.157.
- `pin-project-lite` 0.2.17 is yanked; `--deny warnings` treats that as a
  failure.

## Decision

Take the three fixes only, at the smallest versions that close them:
`calamine` 0.39.0 (the line Dependabot already proposed), `serde_json`
1.0.157, `pin-project-lite` 0.2.19. No other dependency moves, and no
application code changes. The rest of the open Dependabot group is left alone:
its Windows `cargo check` is red for unrelated reasons and mixing it in would
hide a real failure behind a six-crate update.

## What the council saw

- **Application Security Engineer (8.5):** each advisory is closed at the
  stated minimum and the audit is re-run against the live database, both for
  the app and for `tools/sign-manifest`. The workbook path is the changelog's
  privacy boundary — an imported chart is the one file format this app parses
  — so the calamine DoS is reachable and worth taking now.
- **Build & Platform Engineer (8.0):** the lockfile update adds one new crate
  (`cfb`, via calamine), and the Nix package reads the same lockfile, so it
  rebuilds from the same revision with no hash to update. The `serde_json` and
  `pin-project-lite` moves stay inside their existing `^1` and `^0.2`
  constraints.
- **QA & Test Engineer (8.0):** `cargo test --all-targets` is 317 passed,
  including the Excel tests over the two example workbooks; clippy
  `-D warnings` and both audits pass. The frontend is untouched.
- **Domain Safety Engineer (consulted, 8.0):** no figure, verdict, limit or
  formula changed. The chart reader's tests carry the same expected values, so
  a behaviour drift in calamine would fail rather than pass silently.

## Evidence

- `cargo test --all-targets`: 317 passed, 0 failed.
- `cargo clippy --all-targets -- -D warnings`: clean.
- `cargo audit --file src-tauri/Cargo.lock --deny warnings`: 0 vulnerabilities,
  521 dependencies scanned.
- `(cd tools/sign-manifest && cargo audit --deny warnings)`: 0 vulnerabilities.
- `nix build .#default`: builds and runs the same test suite.

## Scores

| Seat | Score | Why it passed |
| --- | --- | --- |
| Application Security | 8.5/10 | three advisories closed at their minimum; both lockfiles audited |
| Build & Platform | 8.0/10 | one new transitive crate; Nix lockfile path unchanged; no constraint widened |
| QA & Test | 8.0/10 | 317 tests, clippy and both audits green |
| Domain Safety | 8.0/10 | no figure changed; existing chart tests guard the reader |

**Mean 8.1/10** — above the bar.

## Decision

**Accepted.** The three patched versions land, no application code changes, and
the dependency audit is green again.

## Known limits

- `calamine` stays on 0.39.0, not the 0.40.0 line; 0.39 is the patched version
  this change needs. A later refresh can take 0.40 on its own evidence.
- `pin-project-lite` is transitive (tokio); nothing in this repo selects it
  directly, so a future bump comes with the dependency that pulls it.
- The Windows `cargo check` in the open Dependabot group is still red and is
  not addressed here.
