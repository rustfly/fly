# ADR-0003: HTTP integration — hyper transport, runact-web semantics

- **Status:** proposed — **requires approval** (largest deviation from the brief)
- **Date:** 2026-12-02
- **Deciders:** FLY architect, project owner, runact-web maintainer (informational)
- **Related:** `RUNACT_WEB_INTEGRATION.md`

## Context

The brief says: "FLY should consume `runact-web` as its HTTP foundation" and
"do not duplicate functionality that already exists in `runact-web`."

Source inspection of `runact-web` v0.3.0 found:

| Need | runact-web today |
|---|---|
| HTTP listener / keep-alive | **absent** |
| Async handler | **absent** — `Handler::handle` is sync |
| Streaming response | **absent** — `Response.body: Vec<u8>` |
| Streaming request body | **absent** — `Request.body: Vec<u8>` |
| 405 with `Allow` | **absent** |
| Nested routers / groups | **absent** |
| Async middleware | **absent** — sync `Middleware` |
| Typed extractors | **absent** — raw bytes/strings |
| WebSocket | present, thread-per-connection, blocking I/O |

Building FLY literally on this surface would produce a synchronous, buffered
framework that blocks a thread per request and cannot satisfy async handlers,
streaming, cancellation, backpressure or a Runact-managed lifecycle. That
contradicts the central requirement.

At the same time, runact-web contains useful protocol semantics (path-parameter
convention, `Host` requirement, header handling, WebSocket frames) and any
existing users that FLY should not strand.

## Decision

1. **The HTTP wire layer is hyper 1.x + tokio + `http`/`http-body-util`/
   `bytes`.** hyper owns parsing, framing, keep-alive, chunked encoding,
   HTTP/1.1 and HTTP/2. FLY does not write an HTTP parser or server loop.
2. **FLY owns the request pipeline**: its own `Request`/`Response`/`Body`
   (streaming, `Bytes`, header map, extensions), router, handler, middleware,
   extractors and errors.
3. **runact-web is used for:**
   - semantic alignment (path params, `Host`, status reasons, header casing);
   - optional type adapters (`From<runact_web::request::Request>`,
     `Into<runact_web::response::Response>`) behind a `runact-web-compat`
     feature;
   - WebSocket frame codec reuse in Phase 2 **if** it can be separated from the
     thread-per-connection server;
   - interop mounting of existing runact-web handlers as FLY handlers.
4. **We do not extend runact-web with an async server** as part of FLY. That
   would change its purpose, require a parallel API, and risk two
   half-frameworks. If its maintainers want an async HTTP layer later, FLY
   should be a consumer, not the driver.
5. **No private runact-web internals** are used.

## Consequences

Positive:

- Production-grade HTTP from day one, with a small correctness surface.
- Async, streaming, backpressure, deadlines and HTTP/2 are achievable.
- runact-web keeps its focus and its users get a migration path.
- A future native Runact transport can implement the same `Server` contract.

Negative:

- Two HTTP type families and conversion code; must be tested for header/value
  fidelity.
- Less literal code reuse than the brief assumed; this ADR needs explicit
  approval.
- FLY depends on Tokio (transport only), which is a philosophical cost for a
  Runact-first framework.
- runact-web's router/extractors are not reused; that is deliberate
  duplication, justified below.

## Why the router duplication is justified

The existing router cannot meet four stated requirements without breaking its
API: async handlers, 405 + `Allow`, nesting/groups, and route metadata. A sync
router could still perform matching, but then FLY would maintain two routing
layers (matching + metadata/method dispatch) and inherit a first-match linear
scan. FLY's router is small, uses `matchit`, and is independently testable.
This is duplication of a solved problem, not of a feature that fits.

## Alternatives considered

| Option | Assessment |
|---|---|
| A. hyper transport + narrow runact-web reuse | **Chosen.** Meets requirements; keeps boundaries |
| B. Add async server/handler/router to runact-web | Rejected for FLY: scope change, parallel API, schedule risk |
| C. Literal runact-web sync pipeline | Rejected: fails async, streaming, cancellation, backpressure |
| D. Write a native HTTP/1.1 server on Runact now | Rejected for v0.1: months of work (framing, keep-alive, chunked, limits, TLS, HTTP/2); high security risk |

## Approval requested

Confirm that "consume runact-web as HTTP foundation" means **semantic and
interop reuse**, with hyper as the wire implementation and FLY owning the
pipeline. If not, the project must choose option B or D and accept the schedule
and risk consequences.

## Evidence

- `runact-web/src/router.rs`: sync `Handler`, flat `Vec`, first match.
- `runact-web/src/response.rs`: `body: Vec<u8>`, no streaming.
- `runact-web/src/websocket/*`: blocking `Read + Write`, reader/writer threads.
- File listing: no HTTP server module.
- `runact/README.md`: "stream I/O currently polls; reactor waits are not yet
  wired into the stream API."
