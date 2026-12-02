# FLY Architecture

**Status:** proposed. Feasibility of the critical path is proven by the spike in
`spikes/runact-lifecycle-bridge`; nothing described here is implemented yet.

## System context

```text
                        ┌──────────────────────────────┐
   HTTP clients ───────▶│  hyper (Tokio) — wire layer  │
                        └───────────────┬──────────────┘
                                        │ admission
                                        ▼
                        ┌──────────────────────────────┐
                        │  FLY transport (fly-http)    │
                        │  request parse, limits,      │
                        │  response encoding, bodies   │
                        └───────────────┬──────────────┘
                                        │ spawn pipeline
                                        ▼
                        ┌──────────────────────────────┐
                        │  Runact executor             │
                        │  (application work)          │
                        │  middleware → router →       │
                        │  extractors → handler        │
                        └───────────────┬──────────────┘
                                        │ oneshot
                                        ▼
                        ┌──────────────────────────────┐
                        │  hyper writes response       │
                        └──────────────────────────────┘

   Runact actors / compute / supervision are available to services,
   never to individual request handling.
```

## Two lanes, one framework

| | Transport lane | Application lane |
|---|---|---|
| Executor | Tokio (hyper) | Runact executor |
| Owns | sockets, TLS, HTTP framing, keep-alive, body I/O, timers | middleware, routing, extraction, handler, response conversion |
| Lifetime | connection | request (and, for `runact_stream`, the produced body) |
| Scaling | Tokio workers | Runact workers |
| Cancellation | drops the connection future, cancels the request token | cooperative checks (`ctx.is_cancelled()`) |
| Never does | run user handlers | block on sockets or `TaskHandle::recv()` |

The split follows Runact ADR-0003: "Runact provides execution, libraries provide
networking." It is also what makes the framework adoptable: hyper is the most
battle-tested HTTP implementation in Rust, and FLY does not pretend otherwise.

## Why the application lane needs an adapter

Runact workers do not run inside a Tokio runtime context. A handler that awaits
`sqlx`, `reqwest`, `tokio::time::sleep` or any Tokio-based library panics with
`there is no reactor running` (reproduced; see spike). FLY wraps each request
pipeline in `EnterTokio`, which enters the Tokio handle for the duration of
every poll:

```rust
impl<F: Future> Future for EnterTokio<F> {
    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<F::Output> {
        let _guard = self.handle.enter();   // thread-local context, not a thread move
        self.inner.as_mut().poll(cx)
    }
}
```

This works because the waker passed to the inner future is Runact's task waker:
Tokio's reactor registers it, and readiness re-schedules the Runact task. The
handler still executes on a Runact worker; only the I/O driver is Tokio's.

**Rule:** FLY never calls `tokio::spawn` for application work. It may call it
for transport work (accept loop, connection tasks). A handler that calls
`tokio::spawn` escapes the lifecycle and is documented as unsupported; FLY
offers `ctx.spawn()` (Runact) for background work.

## Layers and crates

```text
fly                     facade, prelude, Fly builder, feature aggregation
 ├── fly-http           hyper transport, extractors, responders, built-ins
 │    ├── fly-core      Request/Response/Body, Handler, Context, Error, State,
 │    │   │             Runact bridge, AppCore
 │    │   └── fly-router (generic matching, methods, groups, metadata)
 │    └── runact-web    optional compat: WS frame codec, type adapters
 ├── fly-core
 └── fly-macros         (v0.2) route/controller/main attributes
```

`fly-router` is generic over the handler type and depends only on `http` +
`matchit`. `fly-core` owns the handler trait and instantiates
`Router<Arc<dyn Handler>>`. This keeps the graph acyclic without a second
"types" crate.

### Dependency graph

```mermaid
graph TD
  app[Application code] --> fly[fly]
  fly --> flyhttp[fly-http]
  fly --> flycore[fly-core]
  fly --> macros[fly-macros<br/>v0.2, optional]
  flyhttp --> flycore
  flyhttp --> runactweb[runact-web<br/>optional compat]
  flyhttp --> hyper[hyper / hyper-util]
  flyhttp --> http[http / http-body-util / bytes]
  flyhttp --> tokio[tokio]
  flycore --> flyrouter[fly-router]
  flycore --> runact[runact]
  flycore --> http
  flycore --> tokio
  flyrouter --> matchit[matchit]
  flyrouter --> http
  macros -. expands to .-> flycore
  macros -. expands to .-> flyhttp
  cli[fly-cli<br/>v0.2] -. generates .-> app
```

Rules:
- Arrows point down only; no cycles.
- `fly-core` never depends on hyper or on integrations.
- `fly-router` never depends on `fly-core`.
- `fly-macros` is a proc-macro crate with no runtime dependency on FLY.
- `fly-cli` does not link the framework; it writes files and shells out to
  cargo, keeping CLI builds fast and independent of framework features.

## Core types and ownership

| Type | Owner | Notes |
|---|---|---|
| `Request` | `fly-core` | `http::Method`, URI, `HeaderMap`, `Bytes` body (v0.1 buffered, bounded), extensions |
| `Response` | `fly-core` | `http::StatusCode`, `HeaderMap`, `Body` |
| `Body` | `fly-core` | `Empty`, `Once(Bytes)`, `Stream(...)`, `RunactStream(...)` |
| `Handler` | `fly-core` | `Arc<dyn Handler>`, boxed future per request |
| `RequestContext` | `fly-core` | id, span, deadline, token, state, extensions, optional `TaskId` |
| `Router<H>` | `fly-router` | matchit-based, method table, 405 set, group stack, metadata |
| `Middleware` | `fly-core` | contract; built-ins in `fly-http` |
| `AppCore` | `fly-core` | router + middleware + state + runtime; no transport |
| `Server` | `fly-http` | binds, accepts, graceful shutdown |
| `Fly` / `Application` | `fly` | builders joining `AppCore` and `Server` |

`AppCore` is transport-agnostic so a future native Runact transport can be
added without touching the core. `Server` is the only type that knows hyper.
`Application` lives in the facade because `run()`/`listen()` need the
transport; putting it in `fly-core` would force a core → `fly-http` edge.

## Execution and thread model

```text
Tokio runtime
  ├── accept loop (1 task)
  ├── connection task per connection (hyper)
  │     └── request → admission → spawn on Runact → await oneshot (with deadline)
  └── timer + I/O drivers

Runact runtime (one per Application, shared via Arc)
  ├── async executor workers   ← application pipelines
  ├── actor scheduler          ← only if services/actors are registered
  └── compute pool             ← CPU jobs

Admission
  └── atomic in-flight counter + configured limit (no unbounded spawn)
```

- Request pipelines are **tasks**, not actors. No mailbox, no supervision tree
  per request, no actor lifecycle cost.
- Actors are registered explicitly as services with independent lifecycle.
- `spawn_blocking` is not used for handlers; CPU work belongs to
  `runtime.compute()` or a job service.

## State model

| Kind | Scope | Access | Example |
|---|---|---|---|
| Application state | whole app | `State<T>` / `AppState` | config, pool, registry |
| Service | whole app, explicit | `Service<T>` | `UserService`, `Mailer` |
| Request-scoped | one request | `ctx.extensions` | authenticated user, tenant |
| Extracted value | handler args | extractors | `Path`, `Json`, `Auth` |
| Runtime handle | whole app | internal | `Arc<Runtime>`, `Handle` |

No global mutable statics. No reflection-based container. Registration is
explicit; missing state fails with a clear 500 during development and a
redacted error in production.

## Error model

```text
FlyError
 ├── Http(StatusCode, public: Option<String>)      // explicit responses
 ├── Rejection(ExtractorError)                     // 400/413/415/422
 ├── Unauthorized / Forbidden                      // auth boundary
 ├── NotFound
 ├── Internal { source, opaque_in_production }     // 500
 └── Unavailable { retry_after }                   // 503 overload
```

- `IntoResponse` is the single conversion point.
- Every error carries the request id in logs, never in the public body unless
  explicitly opted in.
- `Debug` is for developers; `Display` is safe for logs.
- Panics in handlers are caught at the Runact task boundary (the future is
  polled inside a `catch_unwind`-style guard) and converted to 500 with a
  `tracing::error!`. Panic behavior must be tested.

## Middleware model

- Order: application middleware (outermost) → group → route → handler.
- Short-circuit by returning a response without calling `next`.
- After-processing by awaiting `next` and mutating the response.
- Errors propagate as `Result`; `?` is the normal style.
- Middleware sees `&mut RequestContext` and can cancel the token, but cannot
  force-abort the handler.
- Streaming responses are returned as `Body`; middleware that buffers must opt
  in and is documented as such (e.g. compression buffers only below a
  threshold, then passes through).

## Invariants (must be enforced by tests)

1. Every request pipeline runs on a Runact executor worker.
2. Tokio workers never block on Runact handles.
3. No actor is created per request.
4. Request bodies are bounded before extraction.
5. Admission is bounded; overload returns 503 without spawning.
6. Middleware order is deterministic and documented.
7. Exactly one body consumer per handler signature.
8. Timeouts never claim to have stopped a handler; they cancel cooperatively.
9. Shutdown stops admission, drains in-flight work to a deadline, then shuts
   Runact down.
10. No hidden global state; all state is registered on the application.

## Decisions

| ADR | Decision |
|---|---|
| [0001](decisions/0001-framework-architecture.md) | Hybrid framework on one core; FLY owns the pipeline |
| [0002](decisions/0002-runact-integration.md) | Runact-managed request tasks via `EnterTokio`, no per-request actors |
| [0003](decisions/0003-http-integration.md) | hyper transport; runact-web for semantics/compat, not server/router |
| [0004](decisions/0004-hybrid-developer-experience.md) | Two DX modes, one architecture; explicit services, no DI container |
| [0005](decisions/0005-naming-and-distribution.md) | `fly-framework` package, `fly` lib, `fly-cli` binary |
