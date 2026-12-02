# Risks and Open Questions

**Status:** living document. Items marked **[APPROVAL]** block Phase 1.

## Risk register

| ID | Risk | Likelihood | Impact | Mitigation | Trigger / signal |
|---|---|---|---|---|---|
| R1 | `runact-web` cannot serve as the HTTP foundation as briefed | certain | high | ADR-0003: hyper transport, narrow compat layer | approved or rejected |
| R2 | Runact/Tokio context adapter breaks for some I/O pattern | medium | high | test matrix: timers, TCP, SQLx, reqwest, spawn_blocking; document escape hatch | a library panics on a Runact worker |
| R3 | Cancellation semantics mislead users | high | high | wake-aware token on branch; still cooperative-only; admission bound; measured test | a timed-out handler keeps consuming resources |
| R4 | Runact timers busy-spin and pin threads | certain if used | high | never use `Runtime::sleep/timeout` per request | CPU burn under timeouts |
| R5 | Thread oversubscription (Tokio + Runact + actors + compute) | medium | medium | `RuntimeConfig::async_workers` on branch; explicit Tokio worker config; benchmark | CPU saturation at low load |
| R6 | Runact networking is Linux-only (`epoll`, no cfg) | addressed on branch | medium | `net` is cfg-gated to Linux/Android; macOS all-targets check passes; document that HTTP transport is FLY's, not Runact's | compile failure on dev machines |
| R7 | Cross-executor overhead unacceptable | medium | high | benchmark early; optimize hops; upstream async join | plaintext gap > 10% |
| R8 | Two-executor debugging is hard | medium | medium | request id + spans across both; instrument spawn/completion | hard-to-reproduce stalls |
| R9 | `fly` crate name taken | certain | medium | `fly-framework` package, `fly` lib | publish blocked otherwise |
| R10 | Fly.io brand confusion / trademark | medium | high | neutral package naming, explicit disclaimer, legal review | search confusion, takedown |
| R11 | Proc macros produce unreadable output | medium | medium | expand tests, minimal expansion, public APIs only | user complaints |
| R12 | WebSocket reuse from runact-web is impractical | high | medium | Phase 2 spike; fall back to tokio-tungstenite + own session task | blocking/thread model mismatch |
| R13 | Dependency churn (hyper/sqlx/serde) | low | medium | pinned versions, MSRV CI, dependabot | breaking release |
| R14 | Scope creep before core is reliable | high | high | phase gates, explicit out-of-scope lists, no integrations in v0.1 | PRs adding features early |
| R15 | Insecure defaults | medium | high | defaults table, security tests, review | a permissive CORS default ships |
| R16 | Runact upstream changes needed but unavailable | medium | medium | FLY-local adapter; no fork; document | adapter cost grows |
| R17 | Users confused about "where does my code run" | medium | medium | docs, `ctx.task_id()`, tracing, debug endpoint | support questions |
| R18 | Panic payloads are swallowed by Runact | high | low | catch panics inside the managed task for logging; Runact as backstop | 500 without logs |
| R19 | Buffered request bodies enable memory DoS | low with limits | high | hard `max_body_bytes`, admission, tests | RSS growth under upload |
| R20 | MSRV drift between FLY and Runact | low | medium | pin MSRV 1.85, CI job | build failure on MSRV |

## Open questions

### Q1. HTTP transport **[APPROVAL]**

- **Options:** (A) hyper/Tokio transport with Runact executing application work;
  (B) native HTTP server on Runact TCP; (C) literal runact-web sync pipeline.
- **Recommendation:** A. It is production-grade today, keeps Runact
  protocol-agnostic, and is the only option that meets async/streaming/
  cancellation requirements without months of HTTP engineering.
- **Cost of A:** two executors, a Tokio dependency in the transport, and a
  compatibility layer instead of direct reuse.
- **Blocks:** everything in Phase 1.

### Q2. The role of runact-web **[APPROVAL]**

- **Options:** (A) narrow reuse (semantics, WS codec, interop adapters);
  (B) extend runact-web with an async API and build FLY on it; (C) literal use.
- **Recommendation:** A. B risks turning runact-web into a second framework and
  delays FLY; C cannot work.
- **Needs:** explicit acceptance that "consume runact-web as HTTP foundation"
  means semantic/interop reuse, not its router/handler.
- **Blocks:** ADR-0003 and the `fly-http` design.

### Q3. Naming and distribution **[APPROVAL]**

- Facts: `fly` 0.2.0 is taken (2015 CRDT crate, 8,947 downloads, dormant).
  `fly-framework` and `fly-cli` are unclaimed on crates.io. The Fly.io CLI
  binary is `flyctl`, so a `fly` binary is likely available, but must be
  checked on target systems.
- **Recommendation:** package `fly-framework`, lib `fly`, CLI package
  `fly-cli`, binary `fly`; add a disclaimer that FLY is not affiliated with
  Fly.io. Do not claim trademark clearance.
- **Needs:** human check of domains/handles, legal review before public launch.
- **Blocks:** any publish, not local development.

### Q4. Cancellation policy

- **Options:** (A) cooperative-only with admission bounds and clear docs;
  (B) wait for a wake-aware `CancellationToken` in Runact; (C) FLY-local
  cancellation primitive with wakers.
- **Recommendation:** A now. The hardening branch implements (B): a wake-aware
  token, so `cancelled().await` and `select!` work. Termination is still
  cooperative; do not claim forced abort.
- **Blocks:** timeout middleware semantics (not implementation).

### Q5. Tokio worker configuration

- **Question:** default `worker_threads` for the transport, given Runact also
  uses `available_parallelism()`.
- **Recommendation:** default to `max(2, cores - 1)` for transport, leaving one
  core for application work; document override; measure. Avoid a magic
  half-cores default until benchmarked.
- **Blocks:** server config defaults.

### Q6. Request body model in v0.1

- **Options:** (A) buffer up to a limit; (B) stream from day one.
- **Recommendation:** A. Simpler extractors, predictable limits, fewer
  cross-executor hazards. Add streaming uploads in Phase 3 with an explicit API.
- **Blocks:** extractor implementation.

### Q7. WebSocket strategy (Phase 2)

- **Options:** (A) reuse `runact_web::websocket::frame` over hyper upgrade;
  (B) tokio-tungstenite; (C) defer indefinitely.
- **Recommendation:** investigate A first (less duplication), fall back to B if
  the frame API is not separable from the thread server. Do not use
  runact-web's `WebSocketServer`.
- **Blocks:** Phase 2 scope, not Phase 1.

### Q8. Controller and service ergonomics

- **Question:** should `Service<T>` be a distinct extractor or just
  `State<Arc<T>>`? Should controllers allow `&self` state?
- **Recommendation:** `Service<T>` as a named alias; controllers are stateless
  namespaces; state lives in services. Revisit after real examples.
- **Blocks:** macro design in v0.2.

### Q9. Configuration format (v0.2)

- **Options:** env-only; TOML; both.
- **Recommendation:** typed config with env overrides and an optional TOML file;
  no implicit file discovery in `Fly::new()`. `Config::load()` is explicit.
- **Blocks:** v0.2 CLI templates.

### Q10. Overload behavior

- **Options:** fail fast 503; bounded queue with timeout.
- **Recommendation:** fail fast in v0.1; add an opt-in bounded queue in v0.2
  only with measurements showing it helps.
- **Blocks:** admission configuration.

### Q11. Database integration (v0.3)

- **Options:** SQLx (explicit SQL, async, migrations) vs SeaORM (Loco's choice,
  entity model).
- **Recommendation:** SQLx for control and performance; offer a SeaORM example
  rather than a second ORM integration. Revisit if the target audience is
  Rails-style CRUD.
- **Blocks:** `fly-db` design.

### Q12. Authentication scope (v0.3)

- **Question:** how much auth ships in the framework vs examples?
- **Recommendation:** ship password hashing, JWT validation, session
  middleware, and CSRF; do not ship an OAuth provider or user management UI.
- **Blocks:** `fly-auth` API.

### Q13. Testing transport

- **Question:** should acceptance tests use real sockets, in-process services,
  or both?
- **Recommendation:** both. `TestApp` for fast handler/pipeline tests; one real
  socket test per transport behavior (limits, shutdown, streaming, disconnect).
- **Blocks:** test harness design.

### Q14. Performance gate

- **Question:** is a benchmark regression a CI failure?
- **Recommendation:** no for wall-clock noise; yes for allocation budgets and
  pathological behavior (unbounded memory). Publish benchmarks per release on a
  pinned machine.
- **Blocks:** CI policy.

### Q15. Repository and release logistics

- **Question:** GitHub org/repo, domain, CI provider, release automation.
- **Recommendation:** keep the working name; create the repo only after Q3.
  Use GitHub Actions with Linux + macOS build checks; publish from tags.
- **Blocks:** publishing.

### Q16. Client-disconnect fidelity

- **Question:** is best-effort detection acceptable for buffered handlers?
- **Recommendation:** yes for v0.1, documented; add an optional socket
  read-half watcher in Phase 2 if measurements show a need.
- **Blocks:** cancellation guarantees wording.

## Assumptions to validate in Phase 1

| Assumption | How |
|---|---|
| `EnterTokio` works for SQLx and reqwest, not just timers | integration test with a real DB and HTTP client |
| hyper's body can be collected without an extra copy | allocation test with `Bytes` |
| Runact worker count can be left at default without saturation | CPU profile under load |
| `catch_unwind` inside the task does not mask non-unwind-safe state bugs | panic tests with mutexes and assertions |
| Graceful shutdown drains without deadlock | 100 in-flight requests, slow handler |
| 405 and path decoding behave correctly for encoded input | table-driven router tests |
| A `fly` binary does not collide on target systems | install test in CI container |

## Sign-off checklist

- [ ] ADR-0001 accepted
- [ ] ADR-0002 accepted
- [ ] ADR-0003 accepted (transport + runact-web role)
- [ ] ADR-0004 accepted
- [ ] ADR-0005 accepted (naming; legal review scheduled)
- [ ] Phase 1 scope confirmed (no controllers/CLI/DB)
- [ ] Cancellation wording approved
- [ ] Security defaults approved
