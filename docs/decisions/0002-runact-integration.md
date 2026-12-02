# ADR-0002: Runact integration and request execution

- **Status:** proposed — technical decision, requires visibility
- **Date:** 2026-12-02
- **Deciders:** FLY architect, Runact maintainer (for upstream items)
- **Related:** Runact ADR-0003 (native async runtime), Runact ADR-0002 (dual scheduler)

## Context

FLY's defining requirement: every incoming application request must execute
through Runact-managed execution, without the user initializing Runact,
spawning tasks, propagating cancellation or cleaning up.

Verified facts (see `RUNACT_CAPABILITY_ASSESSMENT.md`):

- `Runtime::spawn_task` runs arbitrary `Send + 'static` futures on a dedicated
  worker pool; completion is delivered to a blocking `TaskHandle`.
- `Runtime` is `Send + Sync`; `spawn_task` takes `&self`.
- Runact workers are not inside a Tokio runtime context; Tokio-based code
  panics there.
- `CancellationToken` has no waker; `cancelled()` never resolves on cancel.
- `TaskHandle` has no async join or abort.
- `Runtime::sleep/timeout` spawn a thread and busy-poll.
- `Runtime::shutdown` sweeps live tasks; it does not drain them.

FLY also needs hyper/Tokio for HTTP, and handlers will use Tokio-based libraries
(SQLx, reqwest, redis).

## Decision

1. **Each request pipeline is one Runact task.** The pipeline covers middleware,
   routing, extraction, handler and response conversion.
2. **The transport never blocks on Runact.** The task sends its result through
   a `tokio::sync::oneshot`; the connection task awaits it with a deadline.
3. **`EnterTokio` wraps every pipeline future.** On each poll it enters the
   Tokio runtime handle, so Tokio-based I/O and timers work while the future is
   still executed on a Runact worker. This is the adapter boundary anticipated
   by Runact ADR-0003.
4. **No actor per request.** Actors are reserved for long-lived services with
   independent lifecycle/supervision (job queues, caches, session/WS
   coordinators).
5. **Runtime sharing:** the application holds `Arc<Runtime>` for spawning;
   shutdown stops admission, drains in-flight requests, then reclaims the last
   `Arc` (`try_unwrap`) and calls `shutdown`. The runtime's `Drop` is a
   backstop.
6. **Cancellation is cooperative and documented as such.** Deadline and
   disconnect cancel the token; handlers observe `ctx.is_cancelled()`. FLY does
   not claim forced termination. Admission bounds orphaned work.
7. **Do not use** `CancellableFuture` (panics on cancel), `TaskHandle::recv` in
   async code, or `Runtime::sleep/timeout` for request deadlines.
8. **FLY tracks in-flight work itself** (admission guard) rather than relying on
   Runact for drain accounting.

## Consequences

Positive:

- The defining requirement is met with public Runact APIs only.
- No fork, no private API, no change to Runact's product focus.
- Handler code is ordinary async Rust; SQLx/reqwest work.
- Runact remains independently useful.

Negative:

- Two executors coexist; debugging requires cross-executor tracing.
- `EnterTokio` adds a per-poll thread-local set/restore; must be measured.
- Cooperative cancellation means a timed-out handler may keep running.
- Thread oversubscription is possible (Tokio + Runact workers).
- `Arc<Runtime>` + `try_unwrap` shutdown is slightly awkward.

## Alternatives considered

| Alternative | Why rejected |
|---|---|
| `tokio::spawn` per request, "Runact" only nominally | Violates the core product requirement |
| Run all application work on Tokio, use Runact only for actors | Same violation; actors are not the differentiator |
| Blocking `TaskHandle::recv` from the connection task | Blocks a Tokio worker; deadlock under load |
| Actor per request | Cost with no benefit; requests are short-lived |
| Require Runact async join/waker before starting | Blocks FLY on upstream work that has workarounds |
| Fork Runact to add a Tokio context to workers | Unmaintainable coupling; violates project boundaries |

## Upstream proposals — implemented on a branch (2026-12-02)

A local `feature/runtime-hardening` branch (runact 1.4.0, runact-web 0.3.1)
implements all six proposals:

1. Wake-aware `CancellationToken`.
2. `TaskHandle: Future` + `join()`.
3. Single timer driver (no thread-per-sleep, no busy poll).
4. `RuntimeHandle`, `live_task_count`, `drain_tasks`.
5. `RuntimeConfig::async_workers`.
6. Linux/Android `net` gating (macOS all-targets check passes).

They are not merged or published yet. FLY keeps the 1.3.3-compatible oneshot
bridge until then.

### Migration after release

- **Keep `EnterTokio`.** Runact workers still have no Tokio context; this is
  independent of the new APIs.
- Replace the oneshot with `TaskHandle::await` (or `join()`), removing one
  allocation and one wake per request.
- Replace `Arc<Runtime>` with `RuntimeHandle` for transport-side spawning.
- Use `drain_tasks(deadline)` before `shutdown()` instead of relying only on
  the admission counter.
- Set `async_workers` to avoid oversubscription with Tokio.
- Keep `CancellationToken` checks in handlers; wake-on-cancel improves
  `cancelled().await` and `select!`, but termination is still cooperative.
- `TaskGroup::spawn` still panics on cancel; do not use it for requests.

## Evidence

- `spikes/runact-lifecycle-bridge` output:
  - `pipeline result=ok, ran on thread=runact-async-worker`
  - `timeout: 504 then cooperative cancel observed (no forced abort)`
  - `admission: bounded OK`
- Negative control: without `EnterTokio`, `tokio::time::sleep` panics with
  "there is no reactor running".

## Review trigger

- Runact adds async join/waker/timer improvements → simplify FLY internals.
- Measured overhead of the hop exceeds the performance budget.
- A request pattern emerges that cannot run under `EnterTokio`.
