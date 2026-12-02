# Security Strategy

**Status:** proposed. Security is a design constraint, not a v1.0 checklist.

## Threat model

FLY assumes:

- the network is hostile; every byte from a client is untrusted;
- TLS terminates at FLY (direct) or at a trusted reverse proxy (configured);
- application handlers can contain bugs, including panics and unbounded work;
- dependencies can have vulnerabilities;
- operators can misconfigure, so defaults must be safe and misconfiguration
  must fail closed where possible.

Out of scope: WAF behavior, DDoS scrubbing at the edge, secret storage,
certificate issuance, OS hardening.

## Secure defaults

| Setting | Default | Rationale |
|---|---|---|
| `expose_errors` | `false` | never leak internals in production |
| `max_body_bytes` | 8 MiB | bounded memory; 413 beyond |
| `max_headers` | 100 | hyper HTTP/1 limit |
| header size | 16 KiB | hyper read-buffer limit + FLY check; 431/400 |
| `request_timeout` | 30 s | bounds slow handlers |
| `header_read_timeout` | 10 s | slowloris |
| `body_read_timeout` | 30 s | slow upload |
| `keep_alive_timeout` | 60 s | idle connection reaping |
| `drain_timeout` | 30 s | graceful shutdown bound |
| `max_concurrent_requests` | 1024 (tunable) | hard admission bound |
| `max_connections` | OS/runtime limit, documented | avoid fd exhaustion |
| CORS | no headers | opt-in, explicit origins |
| `SecurityHeaders` | on (nosniff, frame DENY, referrer policy) | safe, non-breaking |
| HSTS | off | only valid with HTTPS; opt-in |
| CSP | off | app-specific; opt-in with docs |
| Cookies (from integrations) | `HttpOnly; Secure; SameSite=Lax` | secure baseline |
| Session store | server-side | no sensitive data in cookies |
| `trust_forwarded_headers` | `false` | spoofing prevention |

Defaults are visible in `ServerConfig::default()` and printed at startup in
debug mode. A production startup without TLS and without an explicit
`trust_proxy` setting logs a warning (not a hard failure, to support sidecars).

## Request handling

### Framing and smuggling

- hyper owns HTTP/1.1 and HTTP/2 parsing. FLY does not parse the wire.
- Reject requests with conflicting `Content-Length` and `Transfer-Encoding`
  (hyper behavior; must be covered by tests).
- Reject multiple `Content-Length` values that disagree.
- Normalize header names case-insensitively; never trust duplicates for
  security decisions (e.g. two `Authorization` headers → 400).
- HTTP/2: limit concurrent streams; disable server push.

### Limits before work

1. Header limits enforced by hyper.
2. `Content-Length` checked against `max_body_bytes` before reading; if absent,
   the body is read through a counting reader that aborts at the limit.
3. Admission acquired before body read, so slow uploads cannot consume
   unbounded tasks.
4. Timeouts start at accept, not after headers.

### Path and query

- Match on the raw path. Decode **individual path parameters** after matching;
  do not decode `%2F` into `/` before routing.
- Reject NUL, invalid UTF-8, and `.`/`..` segments in parameters used for file
  paths.
- Query parsing is form-urlencoded with a size limit; invalid pairs are a 400,
  not silently ignored (configurable for compatibility).
- Never build filesystem paths from raw request data without canonicalization
  and a root check.

### Methods

- `TRACE` is not routed; respond 405.
- `CONNECT` is not supported.
- `HEAD` runs the `GET` handler and discards the body (hyper/framework
  behavior); `Content-Length` must still be correct.
- `OPTIONS` is handled by CORS middleware when enabled, otherwise 405/204.

## Response handling

- Buffered responses set `Content-Length`; streaming uses chunked encoding.
- No response splitting: header values are validated by `http::HeaderValue`.
- Security headers applied by middleware, but a handler can override them
  explicitly.
- Error responses never include stack traces, SQL, file paths, tokens or
  internal identifiers. They include a request id for correlation.

## CORS

- Disabled by default: no `Access-Control-Allow-Origin`.
- Configuration requires explicit origins (no `*` with credentials).
- `Vary: Origin` always.
- Preflight is answered before auth and before body parsing.
- Wildcard methods/headers are opt-in and documented.
- Tests cover: allowed origin, disallowed origin, credentials, preflight,
  `Vary`, and header injection attempts.

## Cookies and sessions (v0.3)

- Cookie name prefix `__Host-` when possible; `Path=/`; `Secure`; `HttpOnly`.
- `SameSite=Lax` default; `None` requires `Secure` and is explicit.
- Session id: at least 128 bits from a CSPRNG; rotate on privilege change.
- Server-side sessions by default; cookie carries only an opaque id.
- Idle and absolute timeouts; logout invalidates server-side.
- Signed cookies (if offered) use a key with rotation support; encryption keys
  never live in source.
- Session fixation: regenerate id on login; reject client-supplied ids that do
  not exist.

## CSRF

`SameSite` helps but is not sufficient. For cookie-authenticated,
state-changing requests (POST/PUT/PATCH/DELETE):

- default: require a synchronizer token (per-session, constant-time compare) or
  a signed double-submit token;
- `Origin`/`Referer` checked as defense in depth when present;
- tokens are bound to the session and rotated on login;
- APIs using `Authorization: Bearer` (not cookies) are exempt, documented;
- CORS preflight is not a CSRF defense.

The CSRF middleware belongs to `fly-auth`/`fly-session`, not core, but the
security tests live in the workspace.

## Authentication and authorization (v0.3)

- Password hashing: Argon2id with current recommended parameters; never
  SHA-256/MD5/bcrypt with low cost.
- JWT: explicit algorithm allowlist (reject `none`), validate `exp`, `nbf`,
  `iss`, `aud`, clock skew, and key id; support rotation; never accept a token
  whose algorithm differs from configuration.
- Basic auth only over TLS, and only for tooling.
- Authorization is policy-based at the service/handler boundary; `Auth<User>`
  establishes identity, `Require<Policy>` enforces it. Do not rely on route
  naming for authorization.
- Auth failures return 401 with `WWW-Authenticate` where appropriate; 403 for
  authenticated-but-forbidden. Do not distinguish "user not found" from "wrong
  password" in login responses.

## Multipart and uploads (v0.3)

- Total request limit and per-field limits; per-file streaming to a temp file
  or object store.
- Reject path separators and control characters in filenames; never trust
  `Content-Type`; sniff if serving back.
- Store outside the web root; serve through an authorized handler.
- Limit field count, header size per part, and nesting.
- Clean up partial files on error and disconnect.

## Compression

- Compression is opt-in and never applied to responses containing secrets
  (e.g. auth tokens) unless the app opts in.
- Decompression of request bodies (if supported) is bounded to prevent
  decompression bombs; default: reject compressed request bodies.
- BREACH/CRIME: do not compress responses that reflect attacker-controlled
  input alongside secrets without explicit configuration.

## Denial of service

- Admission bound (hard).
- Body/header limits (hard).
- Timeouts for headers, body, total request, streaming writes.
- No unbounded queues.
- Per-connection request limits for HTTP/1 keep-alive (configurable).
- HTTP/2 stream limits.
- Slow-client protection: write timeouts and bounded body channels; a slow
  reader backpressures the producer instead of buffering.
- Optional rate limiting is a middleware with an explicit store (memory or
  Redis), not a hidden global.
- `X-Forwarded-For` used only when `trust_proxy` is configured; otherwise the
  socket peer is authoritative.
- Panics are caught and do not poison workers.

## Error disclosure and logging

- Production: generic error body + request id.
- Development: source chain in the response, gated by `expose_errors`.
- Logs: method, path, status, latency, request id, peer; never `Authorization`,
  `Cookie`, `Set-Cookie`, or body contents by default.
- SQL parameters are not logged.
- Tracing fields are reviewed for secret leakage.

## Graceful shutdown

- Stop accepting; mark 503 for new requests.
- Drain in-flight to a deadline; then cancel tokens and close connections.
- Do not drop Runact before the transport stops submitting.
- Log unflushed telemetry failures; never block shutdown indefinitely.

## Security tests

| Area | Test |
|---|---|
| Framing | CL+TE conflict rejected; duplicate CL rejected |
| Limits | 413 at limit+1; 431 for oversized headers; body timeout 408 |
| Path | `%2e%2e`, encoded slash, NUL, invalid UTF-8 |
| Errors | production body has no source/path/SQL; request id present |
| Panics | handler panic → 500, worker survives, next request succeeds |
| CORS | origin allow/deny, credentials, Vary, preflight |
| Cookies | flags, prefix, rotation, fixation |
| CSRF | missing/invalid token rejected; valid token accepted |
| Auth | alg confusion, expired token, wrong audience, timing-safe compare |
| Uploads | filename traversal, size/count limits, cleanup on abort |
| Overload | 503, no task growth, RSS stable |
| Slowloris | header/body timeouts close connection |
| Shutdown | in-flight completes or is cancelled within drain deadline |
| Dependencies | `cargo deny` advisories and licenses in CI |

## Supply chain

- Minimal dependency set; every dependency justified in the workspace docs.
- `Cargo.lock` committed for applications and CI; published libraries use
  version requirements.
- `cargo deny check` (advisories, bans, licenses, sources) in CI from v0.2.
- No `unsafe` in FLY crates without an ADR and a safety comment. Runact's
  `unsafe` is reviewed separately.
- Release artifacts built from a clean checkout; checksums published.

## What FLY will not claim

- It will not claim "secure by default" as a substitute for configuration.
- It will not claim immunity to request smuggling, SSRF, XSS or CSRF; it
  provides primitives and safe defaults, and documents the boundaries.
- It will not implement its own TLS or cryptography.
