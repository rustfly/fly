# Runact Capability Assessment

**Status:** verified against source at `runact` v1.3.3, commit state
2026-11-18, rustc 1.97.1. Every "Verified" row was read in source or executed.
**Scope:** only public API. FLY must not depend on Runact internals.

## Status update — hardening branch (2026-12-02)

A local Runact branch `feature/runtime-hardening` implements the upstream
proposals below, without adding any web concepts:

| Item | Status |
|---|---|
| Wake-aware `CancellationToken` | implemented; `cancel()` wakes waiters |
| Async `TaskHandle` join | implemented; `TaskHandle: Future` + `join()` |
| Live task count / drain | `Runtime::live_task_count`, `Runtime::drain_tasks` |
| Clonable task spawner | `RuntimeHandle::spawn_task` |
| Configurable executor size | `RuntimeConfig::async_workers` |
| Single timer driver | `Runtime::sleep`/`timeout`, no thread-per-timer or busy-poll |
| Platform gating | `net` compiled only on Linux/Android; macOS all-targets check passes |

Versions on the branch: `runact` 1.4.0, `runact-web` 0.3.1. Verification:
237 lib/integration tests pass (was 199), doctests pass (1 ignored),
`clippy -D warnings` clean on Linux and `x86_64-apple-darwin --all-targets`.

This is **not merged or published**. FLY continues to target the published
1.3.3 until release; the migration is described in ADR-0002. Two things do not
change: `EnterTokio` is still required for Tokio-based handler code, and
`runact-web` still has no HTTP server. `TaskGroup::spawn` still panics on
cancellation (unchanged; use `CancellationToken` for cooperative request
cancellation).

## Summary

Runact is a real execution runtime and a viable foundation for FLY. It provides
what FLY needs most: a clonable-by-reference runtime that can spawn and drive
arbitrary `Future`s on its own worker pool, with completion results, shutdown
sweeping, and cooperative cancellation primitives.

It does **not** provide four things a web framework would otherwise assume:

1. async task join/abort (`TaskHandle` is blocking-only; no abort),
2. wake-on-cancel (`CancellationToken::cancelled()` never wakes),
3. efficient timers (`sleep`/`timeout` spawn a thread each and busy-poll),
4. async I/O integration (`net` polls; no reactor-driven wakers).

None of these blocks FLY v0.1, because FLY can supply the adapter and use the
Tokio transport for timers/IO. They are recorded as upstream opportunities, not
as demands.

## Capability table

| Capability | Existing API (verified) | FLY integration | Gap / consequence |
|---|---|---|---|
| Task execution | `Runtime::spawn_task(F) -> TaskHandle<T>`; dedicated executor pool | **Required** — every request pipeline is a task | No async join; handle blocking-only |
| Cancellation | `CancellationToken`, `TaskGroup` | **Required** — request token | No waker: `cancelled()` never resolves; `CancellableFuture` panics on cancel |
| Task groups | `TaskGroup::new/spawn/cancel` | Evaluate — streaming producers, WS | No join-all; cancel panics wrapped futures |
| Supervision | `Supervisor`, `ChildSpec`, `RestartPolicy`, `RestartStrategy` | Evaluate — job workers, WS registries | Actor-only; not applicable to request tasks |
| Scheduling | `schedule_timer`, `schedule_interval`, `Timer` | Optional — cron-ish jobs (Phase 3) | Delivers actor messages; no cron parser |
| Timers | `Runtime::sleep`, `Runtime::timeout` | **Avoid in v0.1** — use transport timers | Thread per timer + `wake_by_ref` busy loop |
| CPU computation | `ComputeScheduler`, `runtime.compute()` | Optional — CPU jobs | Blocking result retrieval; fine for jobs |
| Resources | `ResourceRegistry`, `Capability` | Optional — connection/config capabilities | No request-scoped integration needed |
| Actors | `Actor`, `ActorContext`, mailboxes, `request`/`send` | **Required for services only** | Not for per-request work |
| Networking | `net::tcp_api::{TcpListener, TcpStream}`, `Reactor` | **Not used for HTTP v0.1** | Linux epoll, polling; no waker integration |
| Hot code loading | feature `hot_code_loading` | Out of scope | Optional dependency `libloading` |
| Shutdown | `Runtime::shutdown(&mut self)` | **Required** — app shutdown | Sweeps tasks; no drain/wait per task |
| Runtime sharing | `Runtime: Send + Sync` (spike-verified) | **Required** — `Arc<Runtime>` | `shutdown` needs `&mut`, so ownership must be reclaimed |

## Evidence per capability

### Task execution — usable, with a sharp edge

`Runtime::spawn_task` submits to `task::Executor`, a dedicated worker pool
sized by `available_parallelism()` (`src/task/executor.rs`). Each task is a
`TaskCell` with wake deduplication; workers `recv_timeout(10ms)` from a
crossbeam channel. Completion is delivered over a bounded channel and cached by
`TaskHandle`.

```rust
pub fn spawn_task<F, T>(&self, future: F) -> Result<TaskHandle<T>, TaskError>
where F: Future<Output = T> + Send + 'static, T: Send + 'static
```

FLY needs exactly this. The spike proved a request pipeline future lands on a
`runact-async-worker` thread while the transport awaits a `oneshot`.

**Sharp edge:** Runact workers do not run inside a Tokio runtime context.
A future that calls `tokio::time::sleep` or a Tokio-based DB driver panics:

```
thread 'runact-async-worker' panicked at ...:
there is no reactor running, must be called from the context of a Tokio 1.x runtime
```

This is not a Runact defect; it is an adapter boundary that ADR-0003 of Runact
anticipates ("Runact provides execution, libraries provide networking"). FLY's
`EnterTokio` wrapper enters the Tokio context on every poll (see
`spikes/runact-lifecycle-bridge`). This is the single most important
integration detail in the whole design.

### TaskHandle — blocking only

`TaskHandle<T>` exposes `recv()`, `try_recv()` and `recv_timeout()`. All block
the calling thread. There is no `Future` impl, no `join().await`, no `abort()`.
`#[must_use]`; dropping it detaches the task, which keeps running.

Consequence: the transport must **never** call `recv()` on a Runact task from a
Tokio worker. FLY uses a `oneshot` sent by the task itself. Dropping the
receiver (client disconnect) does not stop the task.

### Cancellation — cooperative in name, incomplete in mechanism

`CancellationToken` stores an `AtomicBool`, parent and children. `cancel()`
sets the flag and recursively cancels children. `cancelled()` returns a future
that checks the flag when polled:

```rust
fn poll(...) -> Poll<()> {
    if self.token.is_cancelled() { Poll::Ready(()) } else { Poll::Pending }
}
```

No waker is registered. If a task awaits `cancelled()`, it is never polled
again on cancel. Cancellation is therefore only observable by code that polls
`is_cancelled()` at its own await points. `TaskGroup::spawn` wraps the future in
`CancellableFuture`, whose `poll` **panics** with `"task cancelled"` — unusable
as a request-cancellation mechanism.

FLY semantics (documented, not assumed):
- The transport cancels the token on deadline or disconnect.
- Handlers observe `ctx.is_cancelled()` / `ctx.remaining()` at await points.
- FLY never promises forcible termination. A handler that ignores the token
  runs to completion in the background.
- Admission bounds the number of such tasks, so ignoring cancellation cannot
  grow without limit.

### Timers — correct API, unsuitable implementation

`Runtime::sleep` and `Runtime::timeout` spawn an OS thread per future and, when
pending, call `cx.waker().wake_by_ref()` and return `Pending`
(`src/runtime.rs`, `SleepFuture::poll`, `TimeoutFuture::poll`). That is a busy
loop: every timer pins a thread and burns a core while waiting. `timeout` also
polls the inner future after a wake-by-ref, so it is not a real timer wheel.

FLY v0.1 uses transport timers (`tokio::time::timeout`) for deadlines and uses
`ctx.remaining()` for cooperative checks. Runact timers may be used for actor
scheduling in Phase 3, not for per-request deadlines.

### Supervision — actors only, correctly so

`Supervisor` supervises actors with restart policies/strategies. It is the right
tool for long-lived services (job workers, connection coordinators) and the
wrong tool for requests. FLY keeps it in the "services" toolbox. No change
requested.

### Networking — present, polling, Linux/Android only

`src/net/reactor.rs` wraps `epoll`; `TcpListener::accept` loops with
`thread::sleep(1ms)` on `WouldBlock`; `read_exact` does the same. Runact's
README states: "stream I/O currently polls; reactor waits are not yet wired into
the stream API." There is no waker integration, so these types cannot be
awaited in a future without blocking a worker.

In the published 1.3.3, `reactor.rs` uses `libc::epoll_*` without `cfg` gating,
so Runact does not compile for macOS/Windows. The hardening branch gates the
`net` module to Linux/Android; other platforms build without it (FLY uses hyper
for HTTP, so it does not need Runact's TCP layer). Most production
deployments are Linux, but local macOS development would fail. This is a
portability decision for Runact, not something FLY should patch.

FLY v0.1 uses hyper/Tokio for HTTP. Runact networking remains available for
actor-oriented integrations and future native transports.

### Shutdown — sweeps, does not drain

`Runtime::shutdown` sets `stop`, calls `Executor::shutdown` (which rejects new
work, drains the registry, sweeps every live task so handles resolve to
`ExecutorShutdown`, then joins workers), waits for actors up to
`shutdown_timeout` (default 5s), and clears senders/actors.

It does not wait for in-flight application requests. FLY must track in-flight
requests itself (admission counter/guard) and drain them before dropping the
runtime. That is cheap and keeps Runact unchanged.

### Runtime sharing — works with `Arc<Runtime>`

The spike asserted `Runtime: Send + Sync` and shared it across Tokio threads.
`spawn_task` takes `&self`. `shutdown` takes `&mut self`, so FLY's owner must
reclaim the last `Arc` (`Arc::try_unwrap`) after in-flight work drains. `Drop`
calls `shutdown` automatically.

## Proposed Runact changes (optional, additive, not prerequisites)

These are concrete gaps, but each has a FLY-side workaround. They should be
discussed with Runact's maintainers on their own merits, in this order:

1. **Wake-aware `CancellationToken`.** Store an `AtomicWaker` (or a small
   waker list) and wake on `cancel()`. Backwards compatible; makes
   `cancelled().await` and `select!` work. *Why it matters:* correct request
   cancellation without polling.
2. **Async join on `TaskHandle`.** A `Future` impl or `join(&self)` that awaits
   completion and yields `Result<T, TaskError>`. *Why it matters:* removes the
   oneshot bridge and makes structured concurrency natural.
3. **Real timer driver.** Replace thread-per-sleep + `wake_by_ref` with a
   priority queue and a driver thread that wakes tasks at expiry. API unchanged.
   *Why it matters:* both correctness (CPU burn) and scale.
4. **Task accounting/drain.** `Executor::live_task_count()` and
   `drain(deadline)`; `Runtime::drain_tasks(deadline)`. *Why it matters:*
   graceful shutdown without FLY-side counters (FLY will still track request
   admission independently).
5. **Clonable `RuntimeHandle`** exposing `spawn_task` (like `RuntimeSender`).
   *Why it matters:* avoids sharing `Arc<Runtime>` and the `try_unwrap` dance.
6. **Platform gating for `net`.** `cfg(target_os = "linux")` + a feature, or a
   kqueue backend. *Why it matters:* developer machines and CI on macOS.

Items 1–3 would let FLY delete its adapter and its transport-timer dependency
for deadlines; none are required to start Phase 1. FLY will not fork Runact and
will not use private APIs.

## What FLY must not do

- Add HTTP types, controllers, sessions or ORM concerns to Runact.
- Use Runact's `CancellableFuture` for requests (it panics).
- Rely on `TaskHandle::recv()` inside async code.
- Use `Runtime::sleep` for per-request deadlines.
- Create an actor per request.
- Depend on `task::cell`, `mailbox` internals or anything not re-exported from
  `runact`'s public modules.
