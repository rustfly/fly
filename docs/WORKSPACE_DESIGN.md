# Workspace Design

**Status:** proposed. Phase 1 uses four crates, not seven. Each deferral is
justified; none is a permanent rejection.

## Layout

```text
fly/
├── Cargo.toml                 # workspace, shared metadata, version
├── rust-toolchain.toml        # pin stable; MSRV checked in CI
├── crates/
│   ├── fly/                   # facade: prelude, Fly builder, re-exports
│   ├── fly-core/              # request/response/body, handler, ctx, error,
│   │                          # state, middleware contract, Runact bridge,
│   │                          # AppCore
│   ├── fly-router/            # generic matching, methods, groups, metadata
│   └── fly-http/              # hyper transport, extractors, responders,
│                              # built-in middleware, graceful shutdown
├── integrations/              # v0.3+, each optional and independently usable
│   ├── fly-db/
│   ├── fly-auth/
│   ├── fly-session/
│   ├── fly-jobs/
│   ├── fly-cache/
│   ├── fly-template/
│   ├── fly-mail/
│   └── fly-openapi/
├── crates/
│   ├── fly-macros/            # v0.2, proc-macro
│   └── fly-cli/               # v0.2, binary; not linked into apps
├── templates/                 # v0.2: minimal, api, fullstack
├── examples/
├── benches/
├── tests/acceptance/          # workspace-level acceptance tests
├── spikes/                    # research evidence, never published
└── docs/
```

## Why these crates, and why not more

### `fly-core`

Owns the concepts that must be shared by every mode:

- `Request`, `Response`, `Body`
- `Handler`, `IntoHandler` (arity impls)
- `RequestContext`, `RequestId`
- `FlyError`, `IntoResponse`
- `AppState` and typed service registration
- `Middleware` contract
- `AppCore` (transport-agnostic application: routes, middleware, state, runtime)
- `RunactBridge` (`Arc<Runtime>` + Tokio `Handle` + `EnterTokio`)

It does **not** depend on hyper, TLS, databases or the CLI.

### `fly-router`

Kept separate because it is pure, generic and heavily unit-tested:

- `matchit` matching, method table, 405 `Allow` sets, groups, metadata.
- Generic over handler type, so it has no dependency on `fly-core`.
- Can be fuzzed and benchmarked in isolation.

A separate crate is justified by test surface, not by ideology. If it shrinks
below ~500 lines, it can be folded into `fly-core` in v1.0.

### `fly-http`

The only crate that knows hyper and Tokio sockets:

- accept loop, connection tasks, graceful shutdown;
- body limits and timeouts;
- extractors and responders that need transport details;
- built-in middleware (request id, trace, timeout, security headers);
- `runact-web` compatibility adapter (feature-gated).

### `fly`

A thin facade:

- `pub use` of the public API and prelude;
- `Fly`/`Application` builders joining `AppCore` + `Server`;
- feature aggregation;
- `tokio` re-export.

No logic beyond wiring. This keeps `use fly::prelude::*` stable while internals
move.

### Deferred: `fly-middleware`

The brief proposes a dedicated crate. In Phase 1 the middleware trait is ~30
lines and there are four built-ins. A crate boundary would add a versioning
unit and a dependency edge for no isolation. The contract lives in `fly-core`;
built-ins live in `fly-http`. When built-ins exceed roughly 1,500 lines or need
optional dependencies (compression, CORS stores, rate limiting), extract
`fly-middleware` in v0.2. This is recorded in ADR-0001 as a deliberate
deviation.

### Deferred: `fly-macros`

Proc-macro crates must be their own package. It appears in v0.2, when
`#[controller]` and `#[fly::main]` exist. It depends only on `syn`/`quote`/
`proc-macro2`; it never depends on `fly-core` at runtime. The expansion targets
public APIs so `cargo expand` is readable.

### Deferred: `fly-cli`

The CLI writes projects and runs cargo; it does not need to link the framework.
Keeping it separate means `cargo install fly-cli` does not compile hyper, Tokio
and SQLx. It may share a small `fly-template` data crate later if templates need
to be embedded and tested.

### Integrations

Each is optional, independently versioned, and only depends on `fly-core`
(plus the relevant ecosystem crate):

```text
fly-db        -> fly-core, sqlx
fly-auth      -> fly-core, fly-session?, argon2/jsonwebtoken
fly-session   -> fly-core, cookie/tower-sessions? (decide in v0.3)
fly-jobs      -> fly-core, runact
fly-cache     -> fly-core, redis/moka
fly-template  -> fly-core, askama/minijinja
fly-mail      -> fly-core, lettre
fly-openapi   -> fly-core, utoipa
```

No integration may be required by `fly`'s default features.

## Dependency rules

| Rule | Rationale |
|---|---|
| Arrows only point toward `fly-core` or external crates | Acyclic graph |
| `fly-router` has no FLY dependencies | Pure matching, fuzzable |
| `fly-core` has no hyper dependency | Transport-independent core |
| `fly-http` is the only hyper/Tokio-socket crate | Swappable transport later |
| `fly` has no logic beyond wiring | Stable facade |
| Integrations depend only on `fly-core` | Optional, composable |
| No integration is a dependency of another integration unless stated | Avoid a hidden monolith |
| No proc-macro crate is a runtime dependency | Compile-time only |

Forbidden edges:

```text
fly-core      -> fly-http        ✗
fly-core      -> any integration ✗
fly-router    -> fly-core        ✗
fly-http      -> fly-cli         ✗
fly-macros    -> fly-cli         ✗
runact        -> anything FLY    ✗  (Runact stays independent)
```

## Features

`fly`:

| Feature | Default | Enables |
|---|---|---|
| `server` | ✓ | `fly-http`, hyper, Tokio net |
| `json` | ✓ | serde_json responders/extractors |
| `form` | ✓ | urlencoded forms |
| `macros` | — | `fly-macros` (v0.2) |
| `runact-web-compat` | — | type adapters and WS codec reuse |
| `full` | — | all stable optional features |

`fly-core` has no optional features in v0.1: it depends on `runact`, `http`,
`bytes`, `serde` and Tokio's `rt`/`sync` features for the runtime bridge.
`tracing` is non-optional because request context depends on spans.

`fly-http`: `tls` (v0.3, rustls), `compression` (v0.2), `websocket` (v0.2).

Integrations always opt-in via their own crate, never via a `fly` feature
(e.g. `fly = { version = "0.3", features = ["db"] }` would pull SQLx for
everyone who enables a meta-feature; depend on `fly-db` directly instead).

## Versions and MSRV

- Workspace version starts at `0.1.0`; pre-1.0 minor versions may break.
- Edition 2024, MSRV **1.85**, matching Runact's `rust-version`.
- `runact`/`runact-web` are path dependencies during development and published
  version dependencies at release (`1.3`, `0.3`). Never a git dependency in a
  published crate.
- `Cargo.lock` is committed for the workspace (applications) but not for
  published library consumption.

## CI

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --lib --tests
cargo test --workspace --doc
cargo test -p fly --no-default-features
cargo test -p fly --all-features
cargo doc --workspace --no-deps
cargo deny check          # licenses, advisories (v0.2)
cargo msrv verify         # MSRV job
```

Plus:

- a job that builds with `--no-default-features` to catch accidental hyper/Tokio
  leakage into core;
- a job that runs the acceptance tests with `RUSTFLAGS=-D warnings`;
- a benchmark job on a pinned machine, never as a pass/fail gate (noise).

## Testing layout

| Level | Location | Purpose |
|---|---|---|
| Unit | `crates/*/src` `#[cfg(test)]` | matching, extractors, errors, config |
| Integration | `crates/*/tests` | transport + pipeline |
| Acceptance | `tests/acceptance` | product criteria, real sockets |
| Runtime proof | `tests/acceptance/runact_execution.rs` | handlers run on Runact workers |
| Compile-fail | `tests/ui` (v0.2) | multiple body extractors, bad routes |
| Bench | `benches/` | see performance strategy |

## What is intentionally not in the workspace

- A forked Runact or runact-web.
- A hand-written HTTP parser.
- TLS implementation.
- ORM.
- An async runtime.
- A templating engine.
- A Docker/Kubernetes deployment generator (document, don't generate).

## First implementation milestone (v0.1)

```text
crates/fly-core
  runtime bridge (Arc<Runtime>, EnterTokio, oneshot)
  Request/Response/Body
  Handler + arity 0..=4
  RequestContext, FlyError
  minimal AppCore + state
crates/fly-router
  matchit matching, method table, 405, nest
crates/fly-http
  hyper server, admission, body limits, deadlines
  Path/Query/Json/State extractors
  IntoResponse for core types
  RequestId + Trace + Timeout middleware
crates/fly
  prelude, Fly builder, listen/serve
tests/acceptance
  hello, json, path, query, 404, 405, 413, 503, timeout,
  runact-execution proof, graceful shutdown
```

No controllers, CLI, database or macros in v0.1. Those are earned after the
core is reliable.
