# runact-web Integration Assessment

**Status:** verified against `runact-web` v0.3.0 source.
**Bottom line:** `runact-web` is a protocol-types and WebSocket library, not an
HTTP server or an async web framework. FLY can reuse only a narrow part of it
directly. The integration plan below is the main deviation from the original
brief and needs explicit approval (ADR-0003).

## What actually exists

| Module | Contents | Usable by FLY? |
|---|---|---|
| `request` | `Method` (7 variants), `Request { method, path, version, headers, body: Vec<u8> }`, `parse`, `encode`, `param` | Types yes; buffered body limits streaming |
| `response` | `StatusCode` (15 variants + `Custom`), `Response { body: Vec<u8> }`, `parse`, `encode` | Types yes; buffered body limits streaming |
| `headers` | `Headers` (Vec of lowercase pairs), `HttpError`, header parsing | Reusable, but allocates per lookup |
| `router` | `Handler` = `Fn(Request) -> Response` (sync), first-match linear router, `:param` segments, `not_found`, sync `Middleware` | No — sync, no 405, no nesting, no metadata |
| `extract` | `Path`, `Query` (HashMap), `Json` (raw bytes), `Header` | No — no typed decoding, no percent-decoding, no body limits |
| `middleware` | `Middleware::handle(Request, Next) -> Response` (sync, boxed `FnOnce`) | No — sync and not cancellation-aware |
| `websocket` | RFC 6455 frame codec, handshake, thread-per-connection server, `AsyncWebSocket` | Frame codec maybe; server no |

**There is no HTTP listener.** No `TcpListener` accept loop, no keep-alive, no
chunked transfer encoding, no request-line/header limits, no graceful shutdown.
The only server in the crate is `websocket::server::WebSocketServer`, which
performs a WebSocket handshake over a blocking `Read + Write` stream and spawns
reader/writer threads (`async_ws.rs`). It is not an HTTP server.

**There is no async handler path.** `runact_web::router::Handler::handle` is
`fn handle(&self, req: Request) -> Response`. A middleware cannot yield, a body
cannot stream, and a handler cannot await a database. Any FLY pipeline built
literally on this trait would have to block a thread for the duration of every
request — incompatible with the async, Runact-managed execution requirement.

**Bodies are fully buffered.** `Request.body: Vec<u8>` and
`Response.body: Vec<u8>` make streaming responses and bounded uploads
impossible without changing the public types.

**Parsing is minimal.** `Request::parse` splits on `\r\n\r\n`, requires `Host`,
does not validate `Content-Length`, does not support chunked encoding, and does
not percent-decode path parameters or query values. `Response::encode` does not
add `Content-Length`. These are acceptable for a protocol teaching layer, not
for a production server; hyper covers all of it correctly.

## Integration map

| Capability | runact-web today | FLY v0.1 decision |
|---|---|---|
| HTTP/1.1 parse/serialize | Partial, buffered, no chunked | **hyper** (`http` types, `http-body-util`) |
| Listener/accept/keep-alive | Absent | **hyper-util + tokio** |
| Router | Sync, linear, first-match | **fly-router** (`matchit` + method table + metadata) |
| Handler trait | Sync boxed fn | **fly-core** async handler |
| Middleware | Sync | **fly-http** async middleware |
| Extractors | Raw helpers | **fly-http** typed extractors |
| Headers | Custom Vec map | **`http::HeaderMap`**; adapter to `runact_web::Headers` |
| Method/StatusCode | Limited enums | **`http::Method`/`StatusCode`**; adapters |
| WebSocket frames | RFC 6455 codec | Reuse codec if cheap; async transport in Phase 2 |
| WebSocket server | Thread-per-connection | Not used; hyper upgrade + async driver |
| Errors | `HttpError` | FLY error model; optional conversion |

## Why FLY must own the router

The existing router cannot satisfy four stated requirements:

1. **Async handlers** — its `Handler` is sync. Changing it would break
   runact-web's public API and purpose.
2. **405 Method Not Allowed** — it returns 404 when the path matches a
   different method; it never records allowed methods.
3. **Nesting and groups** — routes are a flat `Vec` with no prefix composition
   or per-group middleware.
4. **Metadata** — no route names, methods set, OpenAPI metadata, or per-route
   middleware.

A sync router *could* be used for matching before an async dispatch (matching
is CPU-only), but its trait shape and lack of 405/nesting make that a net loss.
FLY's router will be small, tested, and independent. This is deliberate,
justified duplication, not accidental.

## Why FLY must own request/response types

FLY needs:

- streaming response bodies (`Body::Stream`), not `Vec<u8>`;
- request bodies with size limits and, later, streaming uploads;
- request extensions (typed per-request values) and a request context;
- standard `http::Method`/`StatusCode` semantics (e.g. `CONNECT`, 422, 429);
- zero-copy `Bytes` bodies and header maps that do not allocate on lookup.

`runact_web::Request` has private params and a buffered body; extending it
would either break its API or create two parallel types inside one crate. FLY
defines its own request/response types and offers conversions.

## Is the dependency still meaningful?

Yes, in two concrete ways, plus an interop path:

1. **Semantic alignment.** FLY uses the same path-parameter convention,
   `Host` requirement, status reason phrases and header casing rules, so a
   handler written against runact-web concepts ports cleanly.
2. **WebSocket codec reuse (Phase 2).** `runact_web::websocket::frame` implements
   RFC 6455 framing, masking, fragmentation and close codes. If its API is
   usable over an async byte stream, FLY reuses it rather than reimplementing
   framing. The thread-based server is not reused.
3. **Interop adapter.** `fly-http` exposes `From<runact_web::request::Request>`
   and `Into<runact_web::response::Response>` so existing runact-web handlers
   can be mounted as FLY handlers in a compatibility module (Phase 2). This
   keeps runact-web users from being stranded and gives FLY a migration story.

This is a thinner dependency than the brief envisioned. The alternative is to
extend runact-web with a parallel async API, which would either bloat its scope
or create a second framework inside it. The brief explicitly forbids the
latter, so the recommended path is the narrow integration above.

## Options considered

### Option A — hyper transport + runact-web semantic/interop reuse (recommended)

- **Pros:** production-grade HTTP immediately; async/streaming; keeps
  runact-web focused; no breaking changes; clear ownership.
- **Cons:** less literal code reuse than the brief assumed; two HTTP type
  families (with adapters).
- **Risk:** medium — must keep conversions honest and tested.

### Option B — add an async server to runact-web, FLY builds on it

- **Pros:** one HTTP family; literal fulfillment of "runact-web as foundation".
- **Cons:** changes runact-web's purpose and public surface; needs a parallel
  async router/handler/middleware API; delays FLY; risks two half-frameworks.
- **Verdict:** reject for v0.1; revisit only if runact-web maintainers choose to
  become an async HTTP layer.

### Option C — build FLY literally on the sync router/handler

- **Pros:** maximum reuse; smallest dependency set.
- **Cons:** cannot await, cannot stream, blocks a thread per request, no 405,
  no cancellation, no backpressure. Fails the core product requirement.
- **Verdict:** reject.

## Possible additive runact-web proposals (not prerequisites)

Only if maintainers want convergence later:

1. `StatusCode`: add missing common codes (202, 206, 422, 429) or an
   `impl From<http::StatusCode>` behind a feature. Low value for FLY (uses
   `http`), some value for runact-web users.
2. `Headers`: add a borrowed lookup path that avoids lowercasing on every call,
   or expose `http::HeaderMap` behind a feature. Performance only.
3. `Request::parse`: validate `Content-Length` and reject conflicting framing
   headers. Security hardening, independent of FLY.
4. `websocket`: expose the frame codec without the server/thread model.
   Enables async reuse.

None of these should be done as part of FLY without the maintainer's agreement.

## Integration invariants

- FLY never depends on `runact-web` private items.
- A `runact_web::Request` never crosses the async boundary; conversion happens
  at the edge.
- FLY's `Request` owns `http::HeaderMap`, `Bytes` body and typed extensions.
- Response conversion sets `Content-Length` explicitly for buffered bodies;
  streaming responses use chunked encoding via hyper.
- The interop adapter is feature-gated (`runact-web-compat`) so lightweight
  users do not pay for it.
