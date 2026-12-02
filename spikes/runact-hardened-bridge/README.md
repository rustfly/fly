# Spike: Runact 1.4 hardened request bridge

**Status:** verified 2026-12-02 on Linux against the local
`runact` branch `feature/runtime-hardening` (1.4.0).

This spike exercises the upstream changes FLY asked for. It is not FLY
implementation, and it does not remove the `EnterTokio` adapter: Runact workers
still have no Tokio runtime context, so Tokio-based handlers still need a
per-poll context.

What it proves:

1. `RuntimeHandle::spawn_task` works from independent Tokio tasks, so the
   transport no longer needs `Arc<Runtime>`.
2. `TaskHandle::await` works across executors, replacing the `oneshot` bridge.
3. `CancellationToken::cancelled()` wakes a Runact task from a Tokio thread.
4. `RuntimeConfig::async_workers` is observable and bounded.
5. `live_task_count`/`drain_tasks` expose and bound in-flight work.
6. `Runtime::sleep` uses the single timer driver and works under `EnterTokio`.
7. Shutdown rejects new work through cloned handles.

Run:

```sh
cd spikes/runact-hardened-bridge
cargo run
```
