# ADR-0005: Naming and distribution

- **Status:** proposed — requires approval before any publish
- **Date:** 2026-12-02
- **Deciders:** project owner (legal/brand check), architect

## Context

The working name is **FLY**, tagline "Build freely. Fly further."

Distribution requires unique crates.io package names and a binary name that does
not collide catastrophically. Checks performed on 2026-12-02 via the crates.io
API:

| Name | Status | Details |
|---|---|---|
| `fly` | **taken** | v0.2.0, a CRDT crate created 2015-11-30, last updated 2015-12-12, 8,947 downloads, dormant, unrelated |
| `fly-framework` | available | 404 from crates.io |
| `fly-cli` | available | 404 from crates.io |
| `runact` | taken by Runact | 1.3.3 |
| `runact-web` | taken by Runact | 0.3.0 |

Other facts:

- Fly.io's CLI binary is `flyctl` (not `fly`), but a `fly` binary may exist via
  third-party aliases or future changes; a collision check on target systems is
  still required.
- The GitHub repository is **`rustfly/fly`** (verified accessible 2026-12-02;
  empty at setup). The `rustfly` organization aligns with the brand and leaves
  room for future `rustfly/*` packages, but it does not grant any crates.io
  name rights.
- Search results for "fly rust framework" are dominated by Fly.io. This is a
  discoverability problem, not only a legal one.
- No trademark clearance has been performed. Package availability is **not**
  trademark clearance.

## Decision

1. **Brand:** FLY (working name, uppercase in prose).
2. **Library package:** `fly-framework` on crates.io, with
   `[lib] name = "fly"`. Users write `use fly::prelude::*;` and put
   `fly-framework = "0.1"` in `Cargo.toml`.
3. **CLI package:** `fly-cli`, with `[[bin]] name = "fly"`. Install with
   `cargo install fly-cli`.
4. **Repository:** `rustfly/fly` (confirmed), containing the workspace.
   The Rust workspace package for the facade is `fly-framework` to match the
   published name.
5. **docs.rs:** the crate page is `fly-framework`; the library name in examples
   remains `fly`. Documentation must state the package name explicitly to avoid
   `cargo add fly` confusion.
6. **Disclaimer:** README and site state that FLY is not affiliated with
   Fly.io.
7. **No publish until:** ADR-0003/0001 approved, name available at publish time,
   a legal/trademark review is scheduled, and the v0.1 acceptance suite passes.
8. **Fallback names** (only if a conflict emerges): `soar`, `aviate`, `flyrs`,
   `volant`. Do not rename preemptively; churn costs more than a footnote.

## Consequences

Positive:

- No dependency on acquiring an abandoned 2015 crate.
- `use fly::...` keeps the ergonomic brand while the package name is unique.
- CLI install is explicit and independent of the framework build.

Negative:

- `cargo add fly` will install the unrelated CRDT crate; documentation and
  error messages must be explicit.
- Two names (package vs library) confuse some users; mitigate with a clear
  README banner and `cargo add fly-framework` snippets.
- Fly.io search confusion is likely to persist; SEO and naming disclaimers are
  a long-term cost.
- A `fly` binary may collide on machines with third-party Fly.io aliases.

## Alternatives considered

| Alternative | Assessment |
|---|---|
| Publish as `fly` | Impossible today; do not assume transfer |
| Rename the crate `flyrs` | Loses brand; still worth considering if legal review fails |
| Brand as "Runact Web" | Conflicts with runact-web's purpose; weak product identity |
| No CLI binary named `fly` | Hurts DX; only fall back if a real collision is found |

## Required checks before publish

- [ ] `cargo search fly` / crates.io API re-check on publish day
- [ ] `cargo install --dry-run fly-cli` and binary name check in a clean container
- [x] GitHub org/repo availability (`rustfly/fly`, 2026-12-02)
- [ ] Domain and social handles (human decision)
- [ ] Trademark search in relevant jurisdictions (human/legal)
- [ ] README disclaimer in place
- [ ] `cargo package` / `cargo publish --dry-run` for all publishable crates

## Evidence

- crates.io API responses recorded in the Phase 0 research log (2026-12-02):
  `fly` max_version 0.2.0, updated 2015-12-12; `fly-framework` and `fly-cli`
  HTTP 404.
