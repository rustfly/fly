# Performance Strategy

**Status:** plan and cost model. **No FLY benchmark numbers exist.** Any number
published before the methodology below is executed would be fabrication.

## Position

FLY is not trying to win a microbenchmark against Axum. It adds work Axum does
not do: admission, a request context, a scheduling hop to Runact, and a
completion channel. The performance goal is:

> Add a small, measured, documented overhead for a large gain in lifecycle
> control — and never regress asymptotically (no unbounded queues, no
> per-request threads, no full-body copies where streaming is possible).

If FLY is materially slower than Axum on plaintext in the same setup, that is a
bug or an unacceptable trade-off, not a marketing footnote.

## Cost model (per request)

| Step | Expected cost | Notes |
|---|---|---|
| hyper parse + write | baseline | identical to Axum-class servers |
| Admission CAS | ~1 atomic RMW | one counter, no lock |
| Request id | ~20–100 ns | only when `RequestId` is enabled |
| Context construction | a few allocations | token `Arc`, extensions map (lazy), span |
| `spawn_task` | 1 channel send + 2 `Arc` | crossbeam + TaskCell |
| `EnterTokio` per poll | thread-local set/restore | must be measured, expected low ns |
| Router match | matchit | static/param segments, no regex |
| Extraction | serde-dependent | typed, no intermediate `HashMap` for structs |
| oneshot completion | ~100 ns | cross-thread wake of the connection task |
| Deadline timer | Tokio timer registration | one per request |
| Thread hop | cache effects | handler runs on a Runact worker, not the connection thread |

The thread hop is the honest cost. Under low concurrency it can add latency
(the connection thread must be woken); under high concurrency it isolates
application work from I/O. Measure both.

### Thread oversubscription (known risk)

Runact's async executor is sized by `available_parallelism()` with no public
configuration (`src/task/executor.rs`). Tokio's runtime is also sized by cores
by default. A FLY process therefore tends toward:

```text
Tokio workers (N) + Runact async workers (N) + actor scheduler + compute pool
```

That is oversubscription on CPU-bound handlers and on small machines. Options:

1. Configure Tokio `worker_threads` explicitly in `fly` (documented default:
   `max(2, cores/2)` for transport, leaving cores for application work).
2. Propose an additive `RuntimeConfig::async_workers` to Runact (preferred
   long-term; see capability assessment).
3. Keep handlers I/O-bound, as web handlers usually are.

This must be benchmarked, not guessed. Phase 1 ships a documented default and
a warning when the process detects more worker threads than cores.

## Allocation budget (targets to verify, not claims)

| Path | Budget |
|---|---|
| Empty response, no middleware | ≤ 2 heap allocations beyond hyper's |
| JSON response | + serialization buffer |
| Path extraction | no `HashMap`; typed deserialize only |
| Query extraction | parse once, typed; no clone of the raw query |
| One request id | one 16-byte id, formatted lazily |
| Context extensions | zero allocations until first insert |
| Streaming body | bounded channel (capacity 4–16), no full buffering |

Use `dhat` or a counting global allocator in tests to assert budgets. Budgets
are enforced in CI for the hot paths (with generous headroom to avoid noise).

## Design choices that protect performance

- **`Bytes` everywhere.** No `Vec<u8>` copies between hyper, extractors and
  responses.
- **Buffered bodies are bounded**, so an attacker cannot turn memory into the
  bottleneck; streaming is the escape hatch.
- **One boxed future per handler call.** Middleware layers add one box each in
  v0.1; this is measured and can be replaced by a generic stack later.
- **No regex routing.** matchit's segment tree.
- **No actor per request.** No mailbox allocation, no supervision.
- **Bounded admission.** Latency under overload is a 503, not an ever-growing
  queue.
- **Static dispatch for extractors**, dynamic only at the handler boundary.
- **Tracing is optional in cost.** Use `tracing::enabled!` guards for expensive
  fields; the `Trace` middleware is opt-in, not default, in v0.1.

## Benchmark plan

### Environment (must be recorded in every report)

- CPU model, physical/logical cores, RAM, kernel, governor setting.
- rustc version, profile (`release`, `lto = "thin"`, `codegen-units = 1`),
  target.
- Loopback vs external client; client machine; NIC.
- Connection model: keep-alive, N connections, HTTP/1.1 vs HTTP/2.
- Payload sizes; JSON schema; DB schema and seed data.
- Exact commands and commit hashes; raw result files published.

### Scenarios

| # | Scenario | Measures |
|---|---|---|
| 1 | Plaintext `GET /` | RPS, p50/p95/p99 |
| 2 | JSON serialization | RPS, allocations |
| 3 | Path extraction (`/users/:id`) | RPS, latency |
| 4 | Query extraction (3 fields) | RPS, latency |
| 5 | 3 middleware (id, trace, timeout) | overhead vs #1 |
| 6 | Application state lookup | overhead |
| 7 | DB-backed handler (SQLx, same query) | RPS, p99, pool saturation |
| 8 | Concurrent requests (1/10/100/1000 connections) | scaling curve |
| 9 | Slow clients (1 KB/s) | memory, connection count |
| 10 | Streaming response (1 MB in 16 KB chunks) | throughput, RSS |
| 11 | Client disconnect mid-stream | producer stops, memory freed |
| 12 | Cancellation latency | time to observe token |
| 13 | Graceful shutdown with 100 in-flight | drain time, error rate |
| 14 | Overload at 2× admission limit | 503 rate, p99, RSS |

Comparisons:

- **Axum** with equivalent routes, extractors, state and middleware.
- **Actix Web** where practical (different execution model; disclose).
- FLY with admission disabled vs enabled, to isolate its cost.

No comparison is valid unless the work performed is equivalent. A FLY JSON
handler must not skip serialization that the Axum baseline performs.

### Tooling

- Load: `oha` or `wrk2` (constant-rate mode for latency); record both.
- In-process microbench: `criterion` for router, extractors, context, error
  mapping.
- Allocations: `dhat` / counting allocator.
- CPU: `perf stat`, flamegraphs (`cargo flamegraph`).
- Async: `tokio-console` for transport; Runact has no equivalent yet, so add
  tracing spans around spawn/completion.
- Memory: RSS sampling, `/proc/<pid>/status`, `heaptrack` for leaks.

### Cancellation measurement

A test handler loops on `ctx.is_cancelled()` with a short sleep and records the
timestamp when observed. The client disconnects at T0. Report p50/p99 of
`observed - T0`, and explicitly report the percentage of handlers that never
observe it (they must be bounded by admission). This turns the cancellation
limitation into a measured property.

### Overload measurement

Run at 2× `max_concurrent_requests` with a slow downstream. Expected shape:
latency stays near the service time for admitted requests, 503 rate rises,
RSS stays flat. If RSS grows, admission or body limits are broken.

## Optimization order (do not invert)

1. Measure the baseline and publish it.
2. Remove allocations and copies.
3. Reduce the number of polls/hops (e.g. oneshot → Runact async join if
   upstream adds it).
4. Tune thread counts and admission.
5. Only then consider `unsafe`, custom allocators or SIMD.

`unsafe` is not planned in FLY. Runact already contains the necessary
`unsafe`; FLY should stay safe code unless a measured, reviewed need appears.

## Hypotheses (to be confirmed or falsified)

| ID | Hypothesis | Falsification |
|---|---|---|
| H1 | Plaintext RPS within 10% of Axum on identical hardware | publish gap and investigate |
| H2 | p99 under overload bounded by admission, no queue growth | RSS/latency curve |
| H3 | Streaming memory independent of body size | 1 MB vs 100 MB RSS |
| H4 | Cancellation observed within one scheduling quantum for cooperative handlers | measured distribution |
| H5 | Request context adds < 1 µs p50 | criterion/A-B run |

These are hypotheses, not results. Any document that presents them as results
is wrong.

## Performance risks

| Risk | Impact | Mitigation |
|---|---|---|
| Cross-executor hop costs more than expected | throughput/latency | measure; consider batching or Runact async join |
| Thread oversubscription | CPU contention | configure Tokio workers; propose Runact worker config |
| `EnterTokio` per poll | synthetic overhead | measure; optimize to enter once per task if Tokio context can be guaranteed |
| Tracing span cost | p99 | opt-in, `enabled!` guards, sampling |
| Tokio timer registration per request | p99 | one deadline timer; reuse for timeout middleware |
| Buffered request bodies | memory under upload | strict limits; streaming uploads in Phase 3 |
| Middleware boxing per layer | allocations | startup-composed chain, measure |
