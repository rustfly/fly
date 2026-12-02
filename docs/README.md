# FLY — Architecture & Feasibility Package (Phase 0)

**Status:** research complete, awaiting review. No framework implementation has started.
**Date:** 2026-12-02
**Baseline verified against:** `runact` v1.3.3, `runact-web` v0.3.0 (workspace at
`/home/azhar/Workspace/rust/runact`), rustc 1.97.1, Linux.
**Upstream branch:** `feature/runtime-hardening` (runact 1.4.0 / runact-web
0.3.1, local, pending merge) implements the seven runtime upgrades; see
[RUNACT_CAPABILITY_ASSESSMENT.md](RUNACT_CAPABILITY_ASSESSMENT.md#status-update--hardening-branch-2026-12-02).

> Build freely. Fly further.

## Read in this order

| # | Document | Answers |
|---|---|---|
| 1 | [VISION.md](VISION.md) | What FLY is, who it is for, what it refuses to be |
| 2 | [COMPETITOR_ANALYSIS.md](COMPETITOR_ANALYSIS.md) | What Axum, Actix Web, Rocket, Loco, Poem and Salvo actually provide |
| 3 | [RUNACT_CAPABILITY_ASSESSMENT.md](RUNACT_CAPABILITY_ASSESSMENT.md) | What Runact really exposes, verified in source |
| 4 | [RUNACT_WEB_INTEGRATION.md](RUNACT_WEB_INTEGRATION.md) | What `runact-web` really is, and what can be reused |
| 5 | [ARCHITECTURE.md](ARCHITECTURE.md) | System design, dependency graph, invariants |
| 6 | [REQUEST_LIFECYCLE.md](REQUEST_LIFECYCLE.md) | Admission → Runact task → response → cleanup, including failure paths |
| 7 | [API_DESIGN.md](API_DESIGN.md) | Proposed public API for both modes |
| 8 | [WORKSPACE_DESIGN.md](WORKSPACE_DESIGN.md) | Crate layout and why it is smaller than proposed |
| 9 | [PERFORMANCE_STRATEGY.md](PERFORMANCE_STRATEGY.md) | Cost model and honest benchmark plan |
| 10 | [SECURITY_STRATEGY.md](SECURITY_STRATEGY.md) | Threat model and secure defaults |
| 11 | [ROADMAP.md](ROADMAP.md) | Phases, exit criteria, first milestone |
| 12 | [RISKS_AND_OPEN_QUESTIONS.md](RISKS_AND_OPEN_QUESTIONS.md) | Risk register and decisions needing approval |
| 13 | [PHASE0_REPORT.md](PHASE0_REPORT.md) | Executive summary and acceptance-criteria mapping |
| 14 | [decisions/](decisions/) | ADR-0001 … ADR-0005 |

## The three findings that shape everything

1. **`runact-web` is not an HTTP server.** It has HTTP/1.1 request/response
   *types*, a synchronous first-match router, and a thread-per-connection
   WebSocket server. It has no HTTP listener, no async handler trait, no
   streaming bodies. FLY must own the HTTP transport. (→ ADR-0003)
2. **Runact executes futures on its own workers, but Tokio-backed I/O panics
   there.** A per-poll "enter Tokio context" adapter is mandatory and
   sufficient. This was proven by a compiling spike in
   [`../spikes/runact-lifecycle-bridge`](../spikes/runact-lifecycle-bridge).
   (→ ADR-0002)
3. **The `fly` crate name is taken** on crates.io since 2015 (`fly` 0.2.0, a
   dormant CRDT crate). `fly-framework` and `fly-cli` are free. Publish the
   package as `fly-framework` with `[lib] name = "fly"`. (→ ADR-0005)

## Reproduce the evidence

```sh
# Runact / runact-web baseline (pre-existing doctest failures, see below)
cd /home/azhar/Workspace/rust/runact
cargo test --workspace --lib --tests     # 199 passed, 0 failed
cargo test --workspace --doc             # 3 failed (pre-existing, runact-web)

# Feasibility spike
cd /home/azhar/Workspace/rust/fly/spikes/runact-lifecycle-bridge
cargo run
```

The doctest failures are in `runact-web/src/websocket/server.rs` and predate this
work; they are not caused by FLY and must not be "fixed" as part of FLY.

## Conventions used in these documents

- **Verified** — read in source or executed.
- **Proposed** — design decision, not implemented.
- **Open** — needs a decision or evidence before implementation.
- **Rejected** — considered and deliberately not chosen.
