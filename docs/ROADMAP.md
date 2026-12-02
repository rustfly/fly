# Roadmap

**Status:** proposed. Phase 0 (this package) is complete pending review. No
Phase 1 code has been written.

## Principles

- One coherent milestone at a time. No scaffolding for future phases.
- Acceptance tests before implementation; they must fail first.
- A phase exits on evidence, not on a feature checklist.
- Optional features never enter the core to satisfy a demo.

## Phase 0 — Research and architecture (this package)

**Deliverables:** the `docs/` set, ADR-0001…0005, dependency graph, lifecycle
design, API proposal, risk register, feasibility spike.

**Exit criteria (all met or explicitly flagged):**

| Criterion | Evidence | Status |
|---|---|---|
| Runact capabilities verified in source | `RUNACT_CAPABILITY_ASSESSMENT.md` | ✓ |
| runact-web APIs verified in source | `RUNACT_WEB_INTEGRATION.md` | ✓ |
| Integration technically feasible | spike compiles and runs | ✓ |
| No unnecessary Runact changes | proposals are optional/additive | ✓ |
| FLY vs runact-web responsibilities clear | ADR-0003 | ✓ (needs approval) |
| Lightweight and application modes share one core | ADR-0001/0004 | ✓ |
| Runact-managed request execution specified | `REQUEST_LIFECYCLE.md`, spike | ✓ |
| Cancellation and streaming addressed | lifecycle + capability docs | ✓ |
| Dependency graph acyclic | `ARCHITECTURE.md`, `WORKSPACE_DESIGN.md` | ✓ |
| APIs idiomatic and realistic | `API_DESIGN.md` (not compiled) | ✓ proposal |
| Risks and open decisions documented | `RISKS_AND_OPEN_QUESTIONS.md` | ✓ |
| No large-scale implementation started | repository contains docs + spike only | ✓ |

**Approvals required before Phase 1:** ADR-0001 (scope), ADR-0003 (transport),
ADR-0005 (naming). ADR-0002 and ADR-0004 are technical and can be accepted by
the architect, but are listed for visibility.

## Phase 1 — Foundation (v0.1)

**Goal:** a working REST API whose handlers provably run on Runact, with
bounded admission, deadlines and graceful shutdown.

### Scope (in)

- Workspace with `fly-core`, `fly-router`, `fly-http`, `fly`.
- `Fly::new().route(...).listen(...)`.
- Async handler trait, arities 0–4.
- Extractors: `Path`, `Query`, `Json`, `Form`, `Header`, `State`.
- Responders: text, JSON, HTML, status, redirect, tuple, `Result`.
- Error model with production redaction.
- Router: static/param, nesting, 404, 405 + `Allow`.
- Middleware: request id, trace, timeout, security headers, panic catch.
- Admission, body/header limits, deadlines.
- Hyper server + graceful shutdown.
- Streaming responses (`Body::runact_stream`).
- Acceptance, unit and runtime-proof tests.
- Minimal docs: quick start, lifecycle, limits, cancellation semantics.

### Scope (out)

Controllers, macros, CLI, templates, database, auth, sessions, jobs, cache,
mail, OpenAPI, WebSockets, TLS, HTTP/2-specific tuning, rate limiting.

### Work breakdown (ordered)

| # | Task | Depends on | Verification |
|---|---|---|---|
| 1 | Workspace skeleton, CI, lint/format/test gates | — | `cargo test` on empty crates |
| 2 | Acceptance test harness + failing hello-world test | 1 | test fails for the right reason |
| 3 | `fly-core`: Request/Response/Body, error, context | 1 | unit tests |
| 4 | Runtime bridge (`Arc<Runtime>`, `EnterTokio`, oneshot) | 3 | spike ported as a test |
| 5 | `fly-router`: matchit, methods, 405, nest | 1 | table-driven unit tests |
| 6 | Handler trait + arity impls + extractors | 3,5 | unit + compile-fail tests |
| 7 | `fly-http`: hyper server, admission, limits | 4,6 | integration tests |
| 8 | Middleware chain + built-ins | 6,7 | order/timeout/panic tests |
| 9 | `fly` facade + prelude + example | 7,8 | example runs, curl works |
| 10 | Graceful shutdown + drain | 7 | in-flight test |
| 11 | Full acceptance suite green | all | red→green evidence |
| 12 | v0.1 docs + `cargo publish --dry-run` | 11 | package check |

### Phase 1 acceptance criteria

A developer can:

1. create a project depending only on `fly` (plus a Tokio main) and serve
   `GET /` returning text;
2. add JSON, path, query and state handlers without touching Runact;
3. see 404, 405 + `Allow`, 413, 503, 504 with correct status codes;
4. run a test proving handlers execute on `runact-async-worker`;
5. disconnect a client and see cooperative cancellation observed;
6. stop the process and see in-flight requests drain or terminate within the
   deadline.

### Acceptance tests to write first

```text
tests/acceptance/
  hello_world.rs          GET / -> 200 text
  json_path_query.rs      typed extraction + JSON response
  state_service.rs        State<T> resolution
  routing_errors.rs       404, 405 + Allow, nested routes
  body_limits.rs          413 at limit+1, 400 malformed JSON
  admission_overload.rs   503 beyond limit, no task growth
  timeout_cancel.rs       504, token observed, no forced abort claim
  runact_execution.rs     handler thread is a Runact worker
  middleware_order.rs     before/after order and short-circuit
  panic_isolation.rs      panic -> 500, next request succeeds
  graceful_shutdown.rs    drain deadline and post-shutdown 503
  streaming.rs            chunked response, disconnect stops producer
```

Each test drives a real socket (or `TestApp` plus one real-socket test per
path). The runtime-proof test must not rely on a private API: it records
`std::thread::current().name()` inside a handler.

## Phase 2 — Developer experience (v0.2)

**Goal:** structured applications without losing the lightweight path.

- Route groups and per-group middleware polish.
- Named routes and URL generation.
- `#[controller]`, `#[get]`, `#[fly::main]`.
- `Application::configure()` and config loading.
- `Service<T>` conventions and lifecycle hooks.
- Testing utilities (`TestApp`).
- CLI: `fly new`, `fly routes`, `fly generate controller|middleware|job`.
- Templates: minimal, api, fullstack.
- CORS, compression, rate limiting middleware.
- WebSocket design spike and, if feasible, implementation.
- Extractors: `Cookie`, `Extension`, typed headers, multipart limits.

**Exit:** a generated project builds, tests and serves; the same handlers also
work in a hand-written minimal app; `cargo expand` output is readable.

## Phase 3 — Application ecosystem (v0.3)

Each integration is independent and optional:

- `fly-db`: SQLx pool, transactions, migrations integration.
- `fly-auth`: sessions, Argon2id, JWT, policies.
- `fly-session`: cookie + server-side store (memory/Redis).
- `fly-jobs`: Runact-backed workers, retries with idempotency rules, scheduling.
- `fly-cache`, `fly-mail`, `fly-template`, `fly-openapi`.
- Multipart uploads and file storage.
- WebSockets with a Runact-managed session lifecycle.

**Exit:** a realistic application (auth + DB + jobs + templates) can be built
from documented modules, with security tests for each boundary.

## Phase 4 — Production readiness (v1.0)

- API stabilization and SemVer policy.
- Security review (internal + external if possible).
- Published benchmarks with reproducible harness.
- Observability: metrics, tracing, request ids, slow-request logs.
- Resource limits and overload behavior verified.
- Compatibility matrix (Rust versions, OS, proxies).
- Deployment guide, migration guide, upgrade policy.
- Release automation and supply-chain checks.
- Incident/runbook documentation.

**Exit:** not "all features exist" but "the core is reliable, measured and
documented." A missing integration does not block v1.0; a broken lifecycle does.

## Prioritized risks to retire early

| Order | Risk | Retire by |
|---|---|---|
| 1 | Runact/Tokio adapter is fragile | Phase 1 test suite (many I/O patterns) |
| 2 | Admission/backpressure leaks | overload + disconnect tests |
| 3 | Cancellation semantics mislead users | documented + measured cancellation test |
| 4 | Performance overhead unacceptable | Phase 1 benchmark harness |
| 5 | runact-web integration expectations | ADR-0003 approval + compat tests |
| 6 | Thread oversubscription | benchmark + config decision |
| 7 | Name conflict | ADR-0005 before any publish |

## Explicit non-goals for the next 12 months

- A new HTTP implementation.
- A new ORM.
- A GUI/admin generator.
- A PaaS or deployment platform.
- WASM targets.
- Windows support for Runact networking (blocked upstream).

## What "done" means for each PR

- Tests written first and failing for the right reason.
- Full suite green, including doctests for touched crates.
- `cargo fmt` and `clippy -D warnings` clean.
- No new dependency without a note in the PR.
- Public API changes documented in the relevant doc and, if structural, an ADR.
- No change to Runact or runact-web without explicit approval.
