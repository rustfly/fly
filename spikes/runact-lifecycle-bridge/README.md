# Spike: Runact request-execution bridge

**Status:** verified 2026-12-02 on Linux, rustc 1.97.1, runact 1.3.3.

This is a Phase 0 feasibility spike, not FLY implementation. Run `cargo run`.

It proves five things the FLY architecture depends on:

1. A request pipeline future is polled on a Runact executor worker
   (`runact-async-worker`), not on the Tokio connection task.
2. Futures that use Tokio I/O/timers do **not** work on Runact workers by
   default — `tokio::time::sleep` panics with "there is no reactor running".
   Wrapping the future in `EnterTokio` (enters the Tokio runtime context on
   every poll) makes it work.
3. Completion crosses back to the transport through a `oneshot` channel, so the
   Tokio connection task never blocks on `TaskHandle::recv()`.
4. Admission is bounded with an atomic counter; excess requests are rejected.
5. A transport timeout returns early (504), cancels a token, and the Runact
   task finishes later only if it observes the token. Rust futures cannot be
   force-aborted safely, and Runact's public API exposes no abort.

For the hardened 1.4 bridge (TaskHandle::await, RuntimeHandle, drain,
cross-executor cancellation), see `spikes/runact-hardened-bridge`.
