# FLY — Vision

**Status:** proposed product definition. Working name subject to ADR-0005.

## One sentence

FLY is a Rust web and application framework that runs every application
request through Runact-managed execution, and lets a project grow from six
lines of routing to a structured application without changing its foundation.

## The problem

Rust's web ecosystem has solved HTTP very well and application structure less
well.

- **Axum** gives you a small, excellent router/extractor core on Tokio, hyper
  and tower. It deliberately stops there: no CLI, no project conventions, no
  database layer, no jobs, no auth. Teams assemble those themselves.
- **Loco** gives you the application layer — CLI, generators, SeaORM, jobs,
  mailers, storage — but it is a different, larger bet, built on Axum, and it
  does not offer a distinct execution model.
- **Actix Web**, **Rocket**, **Poem** and **Salvo** each occupy a point on the
  same "HTTP framework" spectrum.

Meanwhile, Runact exists as an independent runtime with a distinctive property:
it owns execution. Actors, supervised services, cooperative tasks, compute
pools and resource capabilities are already there. A web framework built on it
can give application work a lifecycle that outlives a single `await` chain and
is observable, bounded and cancellable.

Two experiences are usually sold as a binary choice:

1. a tiny, composable HTTP library, or
2. a full-stack application framework with conventions.

FLY refuses the binary. **One core, two entry points.**

## Product principle

> **Simple when you need it. Powerful when you grow.**

- A lightweight user writes handlers and routes. They never see controllers,
  services, a database module, or a CLI.
- An application user registers controllers, services and configuration. Those
  are conveniences over the *same* router, handler, middleware, context and
  response pipeline.
- Nothing in Mode B changes the execution semantics of Mode A. There is no
  "fast path" and "framework path".

## The distinctive claim

> Every incoming application request automatically executes as a
> Runact-managed task — without the developer initializing Runact, spawning a
> task, propagating cancellation, or cleaning up.

This is the one thing FLY offers that Axum does not offer out of the box, and
that Loco does not offer at all. It must remain true at every layer, including
streaming and long-lived connections, or the product loses its reason to exist.

What that buys, concretely:

- **One place to bound work.** Admission, concurrency and queueing are
  framework concepts, not per-handler folklore.
- **One place to observe work.** A request has an id, a deadline, a
  cancellation token and a task identity from the first byte.
- **One place to stop work.** Shutdown and overload have defined semantics.
- **Actors when they help, not by default.** Long-lived services (job queues,
  caches, session registries, WebSocket session coordinators) can use Runact
  actors. An ordinary request must not pay for an actor it does not need.

## What FLY is not

- **Not a new HTTP implementation.** HTTP/1.1 and HTTP/2 wire behavior is
  hyper's job. Reinventing it would be irresponsible.
- **Not an ORM.** Database integration wraps a maintained ecosystem crate
  (SQLx is the leading candidate), and stays optional.
- **Not a Tokio replacement.** Runact provides execution; libraries provide
  networking. FLY lives at the seam and makes that seam invisible to users.
- **Not Runact.** No HTTP types, controllers, sessions or ORM concepts enter
  Runact core. Runact stays useful without FLY.
- **Not a clone of Loco.** FLY borrows conventions from Loco where they are
  proven, and rejects Rails-style magic where it hides control flow.
- **Not "faster than Axum" as a marketing claim.** FLY adds a scheduling hop.
  It must be measured, disclosed and optimized, never asserted.

## Audience

1. **Rust teams building APIs** who want Axum-level clarity plus a defined
   request lifecycle and operational behavior.
2. **Teams outgrowing a single `main.rs`** who want controllers, services,
   configuration and generators without adopting a different HTTP stack.
3. **Runact users** who need an HTTP surface and do not want to build routing,
   extraction and middleware from scratch.
4. **Teams with mixed workloads** (HTTP + background jobs + long-lived actors)
   who want one execution model instead of two.

## Experience targets

### Mode A — lightweight (v0.1)

```rust
use fly::prelude::*;

async fn hello() -> &'static str { "Hello from FLY!" }

#[tokio::main]
async fn main() -> FlyResult<()> {
    Fly::new()
        .route("/", get(hello))
        .listen("127.0.0.1:3000")
        .await
}
```

Only `fly` is a direct dependency. Tokio appears only because the transport
needs an async I/O driver; it is re-exported so users need not pin it.

### Mode B — application (v0.2)

```rust
#[controller("/users")]
impl UserController {
    #[get("/")]
    async fn index(users: Service<UserService>) -> FlyResult<Json<Vec<User>>> { … }

    #[post("/")]
    async fn create(users: Service<UserService>, Json(input): Json<CreateUser>)
        -> FlyResult<Json<User>> { … }
}

#[fly::main]
async fn main() -> FlyResult<()> {
    Application::configure()
        .routes(routes::web::register)
        .run()
        .await
}
```

Mode B is sugar. The generated code registers the same `Handler` values in the
same router.

## Success criteria

- **v0.1:** a developer builds a working REST API without touching Runact, and
  a test proves handlers run on Runact workers.
- **v0.2:** a developer builds a structured app with controllers, services and
  config, and the lightweight API still works unchanged.
- **v1.0:** security review, published benchmarks with methodology, stable API,
  documented cancellation and shutdown semantics, and no unbounded request
  accumulation under overload.

## Naming

`fly` is memorable but collides with Fly.io in search and with an existing
crates.io package. The package will be `fly-framework`, the library target
`fly`, and the CLI package `fly-cli` with a `fly` binary, subject to the checks
in ADR-0005. Trademark clearance is explicitly **not** claimed.
