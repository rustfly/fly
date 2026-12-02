# Phase 0 Report

**Date:** 2026-12-02
**Status:** research complete; **no framework implementation started**
**Baseline:** runact 1.3.3, runact-web 0.3.0, rustc 1.97.1, Linux

## What was done

- Read Runact's public modules, runtime, task executor, cancellation, timers,
  supervision, networking, compute and docs/ADRs.
- Read all of runact-web's source: request, response, headers, router,
  middleware, extractors, WebSocket.
- Built and ran the Runact/runact-web test suite and recorded the baseline.
- Verified current versions of six competitor frameworks and the crates FLY
  intends to reuse.
- Checked crates.io availability of the working name.
- Built a compiling feasibility spike for the critical path.
- Produced 12 architecture documents and 5 ADRs.

## The five discoveries that matter

1. **runact-web is not an HTTP server.** It has HTTP/1.1 *types*, a synchronous
   first-match router, and a thread-per-connection WebSocket server. There is no
   listener, no async handler, no streaming, no 405, no nesting. Building FLY
   literally on it would fail the async/streaming/cancellation requirements.
   → ADR-0003 (approval required).

2. **Runact can execute the request pipeline, but Tokio-based code panics on
   its workers.** `tokio::time::sleep` fails with "there is no reactor running"
   unless each poll enters a Tokio context. A small `EnterTokio` wrapper fixes
   it while keeping execution on Runact. Proven by the spike, including a
   negative control. → ADR-0002.

3. **Runact's cancellation and timers are not production-grade for requests.**
   `CancellationToken` never wakes waiters; `TaskHandle` has no async join or
   abort; `Runtime::sleep/timeout` spawns a thread and busy-polls. FLY must not
   use them for deadlines, and must document cancellation as cooperative.
   Upstream improvements are proposed but not required.

4. **The `fly` crate name is taken** (dormant 2015 CRDT crate). `fly-framework`
   and `fly-cli` are free. Plan: package `fly-framework`, library `fly`, CLI
   package `fly-cli`, binary `fly`, with an explicit "not affiliated with
   Fly.io" disclaimer. → ADR-0005 (approval required).

5. **Runact is Linux-only in the published 1.3.3** because its `net` reactor uses
   `libc::epoll` without platform gating. FLY's hyper transport is portable, but
   FLY depends on Runact, so macOS/Windows builds failed until that module was
   gated. The hardening branch now cfg-gates `net` to Linux/Android; see the
   post-review update below.

## What is technically feasible

| Capability | Verdict | Basis |
|---|---|---|
| Every request pipeline runs on Runact | **Yes** | spike, thread-name proof |
| Tokio-based libraries inside handlers | **Yes, with adapter** | spike + negative control |
| Async middleware/router/extractors | **Yes** | design; hyper transport |
| Bounded admission / overload 503 | **Yes** | spike counter |
| Deadline + cooperative cancellation | **Yes, with limits** | spike timeout/cancel |
| Graceful drain | **Yes** | FLY-owned in-flight counter |
| Streaming responses with backpressure | **Yes** | bounded channel design |
| WebSockets (Phase 2) | **Likely** | needs an async WS spike; runact-web server not reusable |
| Controllers/macros (Phase 2) | **Yes** | attribute macro over public APIs |
| CLI/generators (Phase 2) | **Yes** | independent binary crate |
| Native Runact HTTP server | **Not in v0.1** | months of HTTP work; rejected |

## What is not proven yet

- SQLx/reqwest work under `EnterTokio` (only `tokio::time` was proven). This is
  the first Phase 1 integration test.
- Performance overhead of the cross-executor hop. No FLY benchmark exists.
- WebSocket reuse from runact-web.
- Client-disconnect detection for buffered handlers (likely best-effort).
- Any trademark/legal clearance.
- That the proposed API compiles: examples are contracts, not code.

## Proposed changes to the original architecture

| Original proposal | Change | Why |
|---|---|---|
| runact-web as HTTP foundation | hyper transport + narrow reuse/compat | runact-web has no server/async/streaming (ADR-0003) |
| 7 crates from the start | 4 crates in v0.1 | avoid premature micro-crates; middleware is small (ADR-0001) |
| `fly-middleware` crate | contract in core, built-ins in http | ~30-line trait + 4 middleware; split later |
| `fly-core` includes Application | yes as `AppCore`; `Application` builder lives in the facade | keeps core free of hyper and avoids a core → http edge |
| Tokio optional | Tokio required in the transport lane | async I/O driver; application execution stays Runact |
| `fly` package name | `fly-framework` package, `fly` lib | name conflict (ADR-0005) |
| Actor-based request handling | tasks for requests, actors for services | cost/benefit; explicit invariant |
| Full roadmap implementation | Phase 1 limited to REST core | reliability before surface area |

## Decisions requiring approval

1. **ADR-0003** — hyper as wire layer; runact-web for semantics/interop, not
   server/router. *This is the largest deviation and blocks `fly-http`.*
2. **ADR-0005** — `fly-framework` package, `fly` lib, `fly-cli` binary, plus
   legal/trademark review before launch.
3. **ADR-0001** — four crates in v0.1; `fly-middleware` deferred.

For visibility (technical, not blocking): ADR-0002 (Runact integration) and
ADR-0004 (hybrid DX).

## First implementation milestone (v0.1)

**Goal:** a working REST API whose handlers provably run on Runact.

Contents:

- workspace (`fly-core`, `fly-router`, `fly-http`, `fly`) + CI;
- `EnterTokio` bridge, `Arc<Runtime>`, oneshot completion, drain;
- `Request`/`Response`/`Body`, `RequestContext`, `FlyError`;
- async handler arities 0–4; `Path`, `Query`, `Json`, `Form`, `Header`, `State`;
- router with nesting, 404, 405 + `Allow`;
- hyper server with admission, body/header limits, deadlines;
- request-id, trace, timeout, security-headers middleware;
- streaming responses with a bounded Runact producer;
- acceptance tests (red first), including the Runact execution proof and
  graceful shutdown;
- quick-start docs and cancellation semantics.

Explicitly excluded: controllers, macros, CLI, templates, DB, auth, sessions,
jobs, cache, mail, OpenAPI, WebSockets, TLS.

**Exit:** all Phase 1 acceptance tests green, 199+ baseline tests unaffected,
and a `cargo run` example serving a REST API with no manual Runact code.

## Baseline test evidence

```sh
cd /home/azhar/Workspace/rust/runact
cargo test --workspace --lib --tests
# 199 passed, 0 failed

cargo test --workspace --doc
# 3 failed — pre-existing doctests in runact-web/src/websocket/server.rs
```

The doctest failures are unrelated to FLY and were not modified.

## Spike evidence

```sh
cd /home/azhar/Workspace/rust/fly/spikes/runact-lifecycle-bridge
cargo run
# admission: bounded OK
# pipeline result=ok, ran on thread=runact-async-worker
# timeout: 504 then cooperative cancel observed (no forced abort)
# spike OK
```

Negative control: without `EnterTokio`, a Runact task using
`tokio::time::sleep` panics with `there is no reactor running`.

## Recommendation

Approve ADR-0001, ADR-0003 and ADR-0005, then start Phase 1 with the
acceptance-test harness and the SQLx/reqwest adapter proof before writing the
server. The architecture is feasible, but its two load-bearing risks —
cross-executor library compatibility and cancellation semantics — must be
retired with tests in the first week, not at the end of the phase.

## Post-review update — upstream hardening branch (2026-12-02)

The full runtime upgrade set requested after review is implemented on a local
`runact` branch `feature/runtime-hardening`:

- wake-aware `CancellationToken`;
- `TaskHandle` as a `Future` with `join()`;
- `RuntimeHandle`, `live_task_count`, `drain_tasks`;
- `RuntimeConfig::async_workers`;
- single timer driver (no thread-per-timer, no busy-poll);
- `net` gated to Linux/Android, so macOS builds pass.

Versions: runact 1.4.0, runact-web 0.3.1 (not yet merged or published).
Verification on the branch: **237 tests pass** (was 199), doctests pass
(1 ignored), and `clippy -D warnings` is clean on Linux and
`x86_64-apple-darwin --all-targets`. An independent review returned **ship**
after the four initial findings were fixed.

A second spike, `spikes/runact-hardened-bridge`, proves the new APIs under
Tokio: `RuntimeHandle` spawn, `handle.await`, cross-executor cancellation,
timer driver, drain, and shutdown rejection.

The boundary holds: no HTTP, controller, ORM or FLY type entered Runact.
`EnterTokio` remains necessary, and `runact-web` still has no HTTP server.
