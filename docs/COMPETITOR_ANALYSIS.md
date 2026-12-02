# Competitor Analysis

**Status:** research, verified 2026-12-02. Versions from crates.io metadata;
architecture claims from primary documentation and source where cited.
**Rule:** no performance ranking is asserted here. All frameworks below are
production-capable; FLY has no measured comparison yet.

## Versions inspected

| Framework | Latest | Updated | Notes |
|---|---|---|---|
| Axum | 0.8.9 | 2026-04-14 | router/extractor library on hyper + tower |
| Actix Web | 4.20.0 | 2026-11-17 | actor-adjacent server framework |
| Rocket | 0.6.0-rc.1 | 2026-11-21 | still pre-release after long RC period |
| Loco | 1.4.0 | 2026-11-30 | "Rust on Rails", built on Axum |
| Poem | 3.1.12 | 2025-07-28 | endpoint-based framework |
| Salvo | 1.2.1 | 2026-11-17 | handler + middleware framework |
| **FLY** | — | — | proposed, nothing published |

Supporting crates relevant to FLY: `hyper` 1.13.0, `http` 1.6.0,
`http-body-util` 0.1.5, `hyper-util` 0.1.21, `bytes` 1.12.2, `matchit` 0.9.2,
`tokio` 1.54.1, `tower-http` 0.7.1, `sqlx` 0.9.1.

## Capability matrix

Legend: **✓** first-class, **~** possible via ecosystem/feature, **—** absent.

| Capability | Axum | Actix Web | Rocket | Loco | Poem | Salvo | FLY (proposed) |
|---|---|---|---|---|---|---|---|
| HTTP server | ✓ hyper | ✓ own | ✓ own | ✓ Axum | ✓ hyper | ✓ hyper | ✓ hyper (v0.1) |
| Async handlers | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ |
| Routing | ✓ matchit | ✓ | ✓ | ✓ Axum | ✓ | ✓ | ✓ + 405 + groups |
| Path/query/body extractors | ✓ | ✓ | ✓ guards | ✓ | ✓ | ✓ | ✓ |
| Middleware | ✓ tower Layer | ✓ Transform | ✓ Fairings | ✓ | ✓ | ✓ hoops | ✓ native |
| App state | ✓ `State` | ✓ `Data` | ✓ managed state | ✓ | ✓ | ✓ | ✓ typed registry |
| DI container | — | — | — | ~ services | — | — | — (explicit services) |
| Controllers/macros | — | — | — | ✓ | — | — | ✓ (v0.2) |
| Database integration | — | ~ | ~ `rocket_db_pools` | ✓ SeaORM | — | — | ✓ SQLx (v0.3, optional) |
| Auth | — | ~ | — | ✓ generators | — | ~ | ✓ (v0.3, optional) |
| Background jobs | — | — | — | ✓ Redis/threads | — | — | ✓ Runact (v0.3) |
| Sessions | — | ✓ | ~ | ✓ | ~ | ~ | ✓ (v0.3) |
| WebSockets | ✓ feature | ✓ | ~ community | ~ | ✓ | ✓ | ~ Phase 2 |
| Streaming bodies | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ |
| Testing utilities | ✓ `oneshot` | ✓ test helpers | ✓ local client | ✓ | ✓ | ✓ TestClient | ✓ (v0.2) |
| CLI / generators | — | — | — | ✓ | — | — | ✓ (v0.2) |
| Execution ownership | Tokio task | Actix worker | Tokio task | Tokio task | Tokio task | Tokio task | **Runact task** |
| Bounded admission | tower limits | ~ | ~ | ~ | ~ | ~ | ✓ built-in |
| Structured cancellation | tower timeout | ~ | ~ | ~ | ~ | ~ | ✓ context + token |

## What each framework actually is

### Axum 0.8

A routing and request-extraction library, not an application framework. It sits
on hyper (HTTP), tower (middleware/services) and Tokio (execution). State is a
single `State<S>` extractor or request extensions. There is no ORM, auth, jobs,
CLI, config conventions or project generator. Its testing story is excellent
because a `Router` is a `tower::Service`, so `oneshot` drives it without a
socket.

**Lesson for FLY:** the handler/extractor ergonomics and the "library, not
empire" discipline are the benchmark. FLY must not be worse at the small case.
**Gap FLY can fill:** lifecycle, admission, execution ownership, and an
optional application layer.

### Actix Web 4.20

A mature, very fast server framework built on `actix-rt` and `actix-service`.
It historically shares a name with the Actix actor framework, but Actix Web
does not require an actor per request; actors are an optional tool. It has
extractors, `Transform` middleware, WebSockets and strong production usage.

**Lesson:** performance discipline and a coherent worker model matter.
**Avoid:** carrying two mental models (actors + web) without a clear boundary.
FLY makes the boundary explicit: actors are services, requests are tasks.

### Rocket 0.6

The ergonomics pioneer: route attributes, request guards, responders, fairings.
Built on Tokio today. Database, templating and WebSockets live in contrib or
community crates. It remains at release-candidate status, which affects
adoption confidence.

**Lesson:** declarative route attributes and typed guards are good DX when
compile errors stay readable. FLY's macros must generate code users can read
with `cargo expand`.

### Loco 1.4

The closest product analogue to FLY Mode B. "Rust on Rails": CLI with
generators, MVC-ish controllers, SeaORM models, background workers (Redis or
in-process threads), mailers, storage, cache, scheduler. It is built on Axum,
so its HTTP behavior is Axum's.

**Lesson:** one-command project creation and a documented convention set are
what turn a library into a framework. FLY should match the onboarding, not the
magic.
**Difference:** Loco's execution model is Tokio tasks; FLY's is Runact-managed
execution with admission, deadlines and cancellation as framework primitives.
Loco is a full-stack bet; FLY is adoptable incrementally.

### Poem 3.1

Endpoint-centric: a handler is an `Endpoint`, middleware composes with
`EndpointExt`, and `poem-openapi` is a strong differentiator. hyper/Tokio based,
no application layer.

**Lesson:** typed OpenAPI generation is a real adoption driver; FLY should
integrate rather than invent (v0.3+).
**Avoid:** an endpoint trait hierarchy that is hard to read in compiler errors.

### Salvo 1.2

Handler + `Handler`/`hoop` middleware model on hyper/Tokio, with OpenAPI,
static files and a test client. Pragmatic and feature-rich, with a smaller
ecosystem than Axum.

**Lesson:** bundled conveniences (OpenAPI, static serving) reduce assembly.
**Avoid:** growing into a bundle of unrelated features without a lifecycle
story.

## Actor systems, and why they are not web frameworks

| System | Model | Relevance to FLY |
|---|---|---|
| Actix (actor crate) | Single-threaded actors, mailbox, supervision | Mature; Actix Web is separate |
| Ractor | Erlang-style actors on Tokio | Similar actor semantics to Runact, Tokio-bound |
| Kameo | Actors with remote messaging, WASM-friendly | Shows actor ergonomics and distribution |
| **Runact** | BEAM-style actors + native async executor + compute pool + supervision | FLY's execution foundation |

An actor per HTTP request is a throughput anti-pattern: mailboxes, scheduling
and lifecycle cost more than a task, and request state is short-lived. FLY uses
**managed tasks for requests** and **actors for services** (ADR-0002). This is
the same distinction Actix Web makes in practice, but FLY states it as an
invariant.

## Where FLY differs

### Versus Axum

| Dimension | Axum | FLY |
|---|---|---|
| Scope | HTTP library | HTTP + optional application framework |
| Execution | `tokio::spawn` per connection/task | Runact-managed task per request |
| Admission/backpressure | tower layers, assembled by user | built-in, configured once |
| Request identity | user middleware | context with id, deadline, token |
| Cancellation | tower timeout + drop | deadline + token + documented semantics |
| App structure | user's choice | optional controllers/services/CLI |
| Ecosystem | enormous | initially small; reuses hyper/http/sqlx |
| Risk | low | young; must earn trust with tests and benchmarks |

FLY is not trying to beat Axum at raw HTTP. It is trying to make the *lifecycle
of application work* a first-class framework concern, and to make the step from
API to application incremental.

### Versus Loco

Loco is a convention-driven full-stack framework on Axum. FLY starts at the
lightweight end and grows toward Loco's productivity, without requiring the
full stack on day one and with a different execution substrate. If a user wants
Rails-in-Rust today, Loco is the safer answer; FLY must earn that user later.

## What to reuse, what to avoid reinventing

**Reuse (do not rebuild):**
- HTTP wire protocol: hyper, `http`, `http-body-util`, `bytes`.
- Path matching: `matchit` (or a small trie if metadata needs it).
- Serialization: serde/serde_json.
- TLS: rustls (Phase 3).
- Database: SQLx (Phase 3).
- Compression: an async compression crate, not a hand-rolled codec.
- Tracing: `tracing` + `tracing-subscriber`.
- WebSocket framing: reuse `runact-web`'s frame codec where the transport
  adapter allows; otherwise tokio-tungstenite.

**Build (because it is the differentiator):**
- Runact execution bridge and admission.
- Request context, deadline and cancellation semantics.
- Router metadata (405, groups, named routes) on top of matching.
- Handler/extractor contracts tuned to the Runact boundary.
- Middleware contract and built-ins that need request context.
- Application mode: controllers, services, config, CLI, templates.

**Avoid:**
- A new ORM, a new TLS stack, a new HTTP parser, a new async runtime.
- A general DI container (explicit registration is enough).
- Macro-only features that cannot be understood without expansion.
- Copying Loco's entire surface before the core is reliable.

## Sources

- crates.io API metadata for all versions above (accessed 2026-12-02).
- Axum documentation and repository (`tokio-rs/axum`), especially
  `Router`/`Handler`/`FromRequestParts` and the tower integration.
- Actix Web documentation (`actix/actix-web`), `actix-rt`, `actix-service`.
- Rocket documentation (`rwf2/Rocket`), fairings/guards/responders.
- Loco README and documentation (`loco-rs/loco`), including the statement that
  controllers use Axum and the feature list (ORM, jobs, mailers, storage,
  cache, CLI).
- Poem (`poem-web/poem`) and Salvo (`salvo-rs/salvo`) documentation.
- Runact `README.md`, `docs/architecture.md`, `docs/adr/0002`, `docs/adr/0003`.

Where a claim could not be verified from primary material, it is marked with
`~` in the matrix rather than asserted.
