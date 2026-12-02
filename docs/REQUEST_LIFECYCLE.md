# Request Lifecycle

**Status:** proposed, with the critical admission/execution/completion path
proven by `spikes/runact-lifecycle-bridge`.

## The flow

```text
 1  TCP accept (Tokio)
 2  hyper parses request line + headers, enforces header limits
 3  ADMISSION ── full? ──▶ 503 Service Unavailable, Connection: close
 4  Body read (bounded, timed out)  ── too large? ──▶ 413
 5  Build Request + RequestContext (id, span, deadline, token)
 6  spawn_task(EnterTokio(pipeline)) on Runact      ── rejected? ──▶ 503
 7  Runact worker: middleware → router → extractors → handler → response
 8  oneshot completion ──▶ Tokio connection task
 9  hyper writes response (buffered or streamed)
10  Cleanup: extensions, admission guard, metrics, span
```

The transport task never blocks on Runact. The Runact task never writes to a
socket. They meet at exactly one `oneshot` and one admission counter.

## Stages in detail

### 1–2. Transport

hyper owns:

- HTTP/1.1 and HTTP/2 framing, keep-alive, chunked encoding;
- request-line and header limits (count, buffer size, read timeout);
- header read timeouts;
- TLS (Phase 3, rustls).

FLY wraps body collection in its own read timeout and size limit; hyper does
not provide a body timeout. This removes an entire class of request-smuggling
and framing bugs from FLY's threat surface.

### 3. Admission

```rust
pub struct Admission {
    limit: usize,
    inflight: AtomicUsize,
}

impl Admission {
    pub fn try_acquire(self: &Arc<Self>) -> Option<AdmissionGuard> {
        let mut cur = self.inflight.load(Ordering::Acquire);
        loop {
            if cur >= self.limit { return None; }
            match self.inflight.compare_exchange_weak(
                cur, cur + 1, Ordering::AcqRel, Ordering::Acquire) {
                Ok(_) => return Some(AdmissionGuard { admission: self.clone() }),
                Err(actual) => cur = actual,
            }
        }
    }
}
```

- No unbounded queue in v0.1. Overload fails fast with 503 and
  `Retry-After`. A bounded queue with a wait timeout is a Phase 2 experiment.
- The guard is moved into the Runact task, so the counter is released even on
  panic or timeout (drop).
- `Connection: close` on 503 avoids leaving an unread request body on a
  keep-alive connection.
- A separate per-IP limit is **not** a framework primitive in v0.1; it belongs
  in front (proxy) or in a middleware with an explicit store.

### 4. Body

v0.1 buffers request bodies before dispatch:

| Limit | Default | On violation |
|---|---|---|
| `max_body_bytes` | 8 MiB | 413 |
| body read timeout | 30 s | 408 |
| header bytes | hyper default, configurable | 431/400 |

Buffering is a deliberate Phase 1 constraint. It makes extractors simple and
keeps hyper's `Incoming` body on the Tokio side. Streaming uploads (multipart,
file storage) get an explicit streaming API in Phase 3; they will not silently
bypass the limit.

### 5. Context

```rust
pub struct RequestContext {
    pub id: RequestId,              // ULID/UUID, also in response header
    pub span: tracing::Span,
    pub deadline: Instant,
    pub token: CancellationToken,   // Runact
    state: AppState,
    extensions: Extensions,         // typed per-request values
    task_id: OnceLock<TaskId>,      // set right after spawn
}

impl RequestContext {
    pub fn is_cancelled(&self) -> bool;
    pub fn remaining(&self) -> Duration;
    pub fn check_deadline(&self) -> Result<(), FlyError>;
    pub fn cancel(&self);
    pub fn insert<T: Send + Sync + 'static>(&mut self, value: T);
    pub fn get<T: Send + Sync + 'static>(&self) -> Option<&T>;

    /// Owned, cheap handle for the transport and for body producers. The task
    /// itself owns the full context; the transport must not.
    pub fn cancel_handle(&self) -> CancelHandle;
    pub fn stream_context(&self) -> StreamContext;
}

pub struct CancelHandle { /* id, token, deadline */ }
impl CancelHandle {
    pub fn id(&self) -> &RequestId;
    pub fn cancel(&self);
    pub fn remaining(&self) -> Duration;
}
```

Context lives in the Runact task, never in a thread-local. Async tasks move
between workers; anything thread-local is a bug.

### 6. Spawn

```rust
let cancel = ctx.cancel_handle();       // survives the move into the task
let (tx, rx) = oneshot::channel();
let handle = runtime.spawn_task(EnterTokio::new(async move {
    let _guard = admission_guard;
    let mut ctx = ctx;
    let outcome = futures_util::FutureExt::catch_unwind(
        AssertUnwindSafe(pipeline(&mut ctx, req)),
    ).await;
    let _ = tx.send(outcome.unwrap_or_else(|_| Err(FlyError::internal("panic"))));
}, tokio_handle))?;
```

- `spawn_task` failure (executor shutting down) maps to 503, and the admission
  guard is dropped.
- The future is `Send + 'static`: request bodies are owned `Bytes`, state is
  `Arc`, extractors produce owned values.
- `TaskId` is set into the context after spawn returns; handlers see
  `Option<TaskId>` (it may be absent for a few microseconds).
- Dropping the `TaskHandle` detaches; the task keeps running. That is what we
  want for a request already admitted. Shutdown is handled separately.

### 7. Pipeline (inside Runact)

```text
ctx + req
   │
   ├─ middleware[0] ─ before ─┐
   │   ├─ middleware[1] ──────┤
   │   │    ├─ router.match ──┤
   │   │    │    ├─ 404 / 405 ┤
   │   │    │    └─ extractors┤
   │   │    │         └─ handler ──▶ Result<Response>
   │   │    └─ after ◀────────┘
   │   └─ after ◀──────────────┘
   └─ into_response / error map
```

- 405 is produced by the router with an `Allow` header listing methods for a
  matched path.
- Extractors run in signature order; exactly the final argument may consume the
  body. Multiple body extractors are a compile error, not a runtime ambiguity.
- Handler output goes through `IntoResponse`; `Result<T, E>` maps `E:
  IntoResponse`.
- Panics are caught inside the task (and again by Runact as a backstop), logged
  with the request id, and become a 500. The client never sees a panic payload.

### 8–9. Completion and response

The connection task awaits `rx` with the remaining deadline:

```rust
match tokio::time::timeout(cancel.remaining(), rx).await {
    Ok(Ok(Ok(resp))) => write(resp).await,
    Ok(Ok(Err(err))) => write(err.into_response()).await,
    Ok(Err(_recv))   => write(internal_error(cancel.id())).await, // panic/shutdown
    Err(_elapsed)    => { cancel.cancel(); write(gateway_timeout(cancel.id())).await }
}
```

- Buffered responses set `Content-Length`.
- Streaming responses use hyper's chunked encoding; the head is written as soon
  as the handler returns, then frames flow.
- A write error cancels the token and closes the connection.

### 10. Cleanup

Guaranteed by RAII, not by handler discipline:

- admission guard drop → in-flight decremented;
- context drop → extensions and request-scoped values dropped;
- response body drop → stream producer sees a closed channel;
- span closed → latency/status recorded.

## Cancellation semantics

| Trigger | Mechanism | Guarantee |
|---|---|---|
| Deadline | Tokio timeout → `token.cancel()` → 504 | Response is timely; handler stops only if it checks |
| Client disconnect (buffered) | hyper connection error/drop → `token.cancel()` | Best effort; detection may lag until write |
| Client disconnect (streaming) | body channel send fails → producer cancels | Reliable at the next frame |
| Server shutdown | stop admission → cancel tokens → drain deadline | In-flight requests get the drain window |
| Explicit app cancel | `ctx.cancel()` | Cooperative |
| Overload | rejected before spawn | No task exists |

**What FLY does not promise:** forcible termination of arbitrary Rust code.
Rust futures are dropped, not killed; a future that never yields cannot be
preempted on its worker. `CancellationToken` in Runact has no wake mechanism
today (see capability assessment), so `ctx.is_cancelled()` is only observed when
the handler polls. Handlers doing long CPU work must use `runtime.compute()`;
handlers doing long I/O must rely on the library's own cancellation/timeout.

**Overload safety:** because a timed-out task may keep running, admission is the
hard bound on how many such tasks can exist. This is why admission is mandatory
and not a plugin.

## Streaming

Two ways to produce a body:

```rust
// 1. Buffered
Ok(Response::new(Body::from(bytes)))

// 2. Managed producer (recommended)
let (body, producer) = Body::runact_stream(ctx.stream_context(), 8);
ctx.spawn(producer);            // Runact task, bounded channel
Ok(Response::new(body))
```

- The channel is bounded (capacity configurable). A slow client backpressures
  the producer; it does not buffer without limit.
- Disconnect drops the receiver; the next `send` fails; the producer returns
  and the managed task ends.
- The producer's lifetime is part of the request lifecycle: cancellation and
  metrics cover it.
- A developer can return `Body::from_stream(foreign_stream)`. That stream is
  polled by hyper on Tokio; only the handler call is Runact-managed. This is
  documented, not hidden, and is acceptable for stateless transforms.

## WebSockets (Phase 2)

- Handshake on the Tokio connection; upgrade via hyper.
- The session loop runs as a Runact task, not a thread per connection.
- Optional per-connection actor only when coordination/state is needed (e.g. a
  chat room registry); the socket I/O still lives on Tokio.
- Heartbeats and close handshake have their own deadlines.
- Shutdown sends close frames, waits, then cancels the session token.

`runact-web`'s WebSocket server is thread-per-connection and cannot be reused
for this; its frame codec may be (see runact-web assessment).

## Shutdown sequence

```text
SIGTERM / ctrl-c
  │
  ├─ stop accepting (drop listener)
  ├─ mark shutting down (new requests → 503)
  ├─ hyper graceful_shutdown on live connections
  ├─ wait for inflight == 0, up to drain_deadline (default 30 s)
  │    └─ deadline hit → cancel tokens, close connections
  ├─ drop last Arc<Runtime> (or try_unwrap) → Runtime::shutdown
  │    └─ Runact sweeps any remaining tasks (hard stop)
  └─ flush telemetry
```

Order matters: Runact must not be shut down before the transport stops
submitting work, or admitted requests would be swept before they can respond.

## Failure paths

| Failure | Result | Notes |
|---|---|---|
| Malformed request | 400 | hyper, before FLY |
| Header too large | 431/400 | hyper |
| Body too large | 413 | FLY limit |
| Body read timeout | 408 | FLY limit |
| No route | 404 | router fallback |
| Path exists, wrong method | 405 + `Allow` | router |
| Extractor rejection | 400/415/422 | extractor |
| Auth failure | 401/403 | auth integration |
| Handler error | mapped | `IntoResponse` |
| Panic | 500 | caught, logged, redacted |
| Deadline | 504 | token cancelled, task may continue |
| Overload | 503 + `Retry-After` | no task spawned |
| Runact spawn rejected | 503 | shutting down |
| Client gone | cleanup only | no response |
