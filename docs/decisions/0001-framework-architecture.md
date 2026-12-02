# ADR-0001: Framework architecture and scope

- **Status:** proposed — requires approval
- **Date:** 2026-12-02
- **Deciders:** FLY architect, project owner
- **Supersedes:** none

## Context

FLY must support a lightweight API experience and a structured application
experience without becoming two frameworks. The brief proposes seven internal
crates (`fly`, `fly-core`, `fly-router`, `fly-http`, `fly-middleware`,
`fly-macros`, `fly-cli`) and a large integration surface.

Repository evidence shows that:

- `runact-web` has no HTTP server, no async handler trait, and buffered bodies
  (see `RUNACT_WEB_INTEGRATION.md`);
- Runact can execute arbitrary futures on its own worker pool, but needs a
  Tokio-context adapter for Tokio-based libraries (proven by spike);
- the hard problems are the execution lifecycle, not crate count.

A premature multi-crate split multiplies versioning and dependency edges
without adding isolation. Conversely, a single crate would force every user to
compile hyper, serde, macros and (later) integrations.

## Decision

1. **One core, two experiences.** Lightweight and application modes share one
   router, handler trait, middleware contract, context, response system and
   Runact integration. Application mode is sugar over the same registration
   APIs (ADR-0004).
2. **FLY owns the request pipeline.** Routing, extraction, middleware, error
   mapping and request context are FLY's responsibility. hyper owns HTTP wire
   behavior; Runact owns execution; runact-web provides semantics/compat only
   (ADR-0003).
3. **Phase 1 ships four crates:** `fly-core`, `fly-router`, `fly-http`, `fly`.
   - `fly-core` is transport-agnostic and owns the handler/context/error model.
   - `fly-router` is generic and depends only on `http` + `matchit`.
   - `fly-http` is the only crate that knows hyper/Tokio sockets.
   - `fly` is a thin facade and prelude.
4. **`fly-middleware` is deferred.** The middleware contract lives in
   `fly-core`; built-ins live in `fly-http`. Extract a crate when built-ins
   exceed ~1,500 lines or need optional dependencies (v0.2).
5. **`fly-macros` and `fly-cli` are Phase 2.** Proc macros must be a separate
   package; the CLI does not link the framework.
6. **Integrations are separate, optional crates** and depend only on
   `fly-core` plus their ecosystem library. No integration is a default
   feature.
7. **No new ORM, HTTP parser, TLS stack, async runtime or templating engine.**
   Reuse maintained ecosystem crates.

## Consequences

Positive:

- Small build for lightweight users; optional features stay optional.
- Core can be tested without sockets; router can be fuzzed in isolation.
- A future native Runact transport can replace `fly-http` without changing
  handlers.
- Versioning surface stays manageable before 1.0.

Negative:

- One more crate than a single-crate design, and two type families for HTTP
  (FLY's and runact-web's) with adapters.
- Middleware extraction later is a breaking-ish refactor (paths change);
  mitigated by re-exports.
- `fly-core` depends on Tokio for the runtime handle and oneshot, which slightly
  weakens the "Runact-only" story. Accepted: Tokio is transport infrastructure,
  not the application executor; core never calls `tokio::spawn`.

## Alternatives considered

| Alternative | Why rejected |
|---|---|
| Single crate with features | Forces hyper/serde on everyone; slow builds; unclear boundaries |
| Seven crates immediately | Versioning overhead with no isolation; middleware crate is too small |
| Thin Axum wrapper that spawns handlers on Runact | Axum owns routing/extraction/middleware; FLY would fight it for context, 405, groups; product becomes a bolt-on |
| Clone Loco's structure | Loco is a full-stack bet; FLY must be adoptable incrementally and has a different execution model |
| Separate lightweight and application frameworks | Violates the central product principle; duplicate pipelines diverge |

## Evidence

- `ARCHITECTURE.md` dependency graph.
- `WORKSPACE_DESIGN.md` deferral rationale.
- `RUNACT_CAPABILITY_ASSESSMENT.md` for what Runact can and cannot do.
- Spike `spikes/runact-lifecycle-bridge` for the execution path.

## Review trigger

Revisit if:

- `fly-router` falls below ~500 lines (fold into core), or
- middleware built-ins exceed ~1,500 lines (extract crate), or
- a native Runact transport becomes viable (replace `fly-http` internals).
