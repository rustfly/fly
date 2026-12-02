# ADR-0004: Hybrid developer experience on one architecture

- **Status:** proposed
- **Date:** 2026-12-02
- **Deciders:** FLY architect

## Context

FLY promises two experiences:

- **Mode A:** a small API with routes and handlers, no controllers, no CLI, no
  database opinions.
- **Mode B:** a structured application with controllers, services,
  configuration and generators.

Most frameworks choose one and bolt on the other, which creates two execution
paths, inconsistent error handling and duplicated middleware. FLY cannot afford
that: the Runact lifecycle must be identical in both modes.

There is also a temptation to copy Loco's full-stack surface (ORM, auth, jobs,
mailers, storage, assets) at the start. That would delay the core and blur the
differentiation.

## Decision

1. **One architecture.** Both modes compile to the same `Router`,
   `Arc<dyn Handler>`, middleware chain, `RequestContext`, `Response` and
   Runact task. There is no "application runtime".
2. **Mode B is sugar.** Controllers are stateless namespaces; route attributes
   expand to `Router::route` calls; `Application::configure()` configures the
   same `Fly` builder. Generated code is inspectable with `cargo expand`.
3. **Explicit services, no DI container.** State is registered with
   `manage(T)`; services are `Service<T>` extractors over `Arc<T>`.
   No reflection, no hidden constructor injection, no runtime resolution
   failures beyond a missing registration (clear 500 + startup check when
   possible).
4. **Controllers are stateless.** Methods are associated functions, not
   `&self`. Per-application state lives in services/state. This avoids a second
   state model and keeps handlers `Send + Sync`.
5. **Macros come in v0.2, after the traits are stable.** The lightweight API and
   the underlying registration APIs must work without macros first. Macros are
   tested with `trybuild` (positive and negative cases).
6. **No implicit configuration.** `Fly::new()` uses documented defaults and does
   not read files. `Config::load()` is explicit.
7. **The CLI is optional and not linked into applications.** It generates
   conventional code; the generated project is a normal Cargo project.

## Consequences

Positive:

- One lifecycle to test, document and secure.
- A lightweight user can adopt controllers later without a rewrite.
- Compile errors stay in normal Rust code because macros expand to public APIs.
- Services are easy to reason about and test (plain `Arc<T>`).

Negative:

- Controllers without `&self` feel different from some MVC frameworks; document
  the rationale.
- `Service<T>` is a thin alias and may look redundant next to `State<T>`;
  naming is a DX risk to validate with examples.
- No DI container means more explicit wiring; accepted as a feature.
- Macro design must wait, delaying the "wow" of Mode B.

## Alternatives considered

| Alternative | Why rejected |
|---|---|
| Two frameworks (light and full) | Divergent pipelines; violates the product principle |
| Runtime DI container | Hidden resolution, lifetime complexity, poor compile errors |
| Controllers with `&self` and per-controller state | Second state model; sharing/locking complexity |
| Macro-first API | Unreadable errors, harder debugging, locks the design too early |
| Copy Loco's surface in v0.1 | Delays the lifecycle core; scope creep |

## Evidence / validation plan

- Phase 1 proves Mode A end to end.
- Phase 2 turns the same handlers into a generated application and compares
  behavior with the hand-written version in tests.
- A "same behavior" test suite runs both registrations against identical
  requests and asserts identical responses (status, headers, body).

## Review trigger

Revisit if:

- users consistently need per-controller state (then add an explicit
  `Controller::new(state)` pattern, not implicit DI);
- a DI container can be added without affecting the core (unlikely);
- macro expansion proves unreadable in real applications.
