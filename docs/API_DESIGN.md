# API Design

**Status:** proposed. Examples are not compiled yet except where noted; the
execution bridge they rely on is proven by the spike. APIs below are labeled
`v0.1`, `v0.2`, `v0.3`, or `experimental`.

Design rules:

- Idiomatic Rust; no hidden globals; ownership visible in signatures.
- Macros are sugar over public traits, never a separate execution path.
- One body consumer; enforced by trait bounds, not runtime errors.
- Errors are values; `?` is the normal control flow.
- Compile errors should point at the offending extractor or handler argument.

## Mode A — lightweight (v0.1)

```rust
use fly::prelude::*;

async fn hello() -> &'static str {
    "Hello from FLY!"
}

#[tokio::main]
async fn main() -> FlyResult<()> {
    Fly::new()
        .route("/", get(hello))
        .listen("127.0.0.1:3000")
        .await
}
```

`fly` re-exports `tokio` (feature `tokio-reexport`) so users need one direct
dependency. `#[fly::main]` (v0.2) removes even that.

More realistic:

```rust
use fly::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Serialize)]
struct User { id: u64, name: String }

#[derive(Deserialize)]
struct CreateUser { name: String }

async fn show(Path(id): Path<u64>) -> Json<User> {
    Json(User { id, name: "Ada".into() })
}

async fn create(Json(input): Json<CreateUser>) -> Result<(StatusCode, Json<User>), FlyError> {
    if input.name.is_empty() {
        return Err(FlyError::unprocessable("name is required"));
    }
    Ok((StatusCode::CREATED, Json(User { id: 1, name: input.name })))
}

#[tokio::main]
async fn main() -> FlyResult<()> {
    Fly::new()
        .route("/users/:id", get(show))
        .route("/users", post(create))
        .listen("0.0.0.0:3000")
        .await
}
```

## The builder

```rust
impl Fly {
    pub fn new() -> Self;
    pub fn manage<T: Send + Sync + 'static>(self, value: T) -> Self;   // AppState
    pub fn middleware<M: Middleware>(self, mw: M) -> Self;
    pub fn route(self, path: &str, route: Route) -> Self;
    pub fn nest(self, prefix: &str, router: Router) -> Self;
    pub fn fallback<H, Args>(self, handler: H) -> Self where H: IntoHandler<Args>;
    pub fn config(self, config: ServerConfig) -> Self;
    pub fn application(self) -> AppCore;                 // transport-agnostic
    pub async fn listen<A: ToSocketAddrs>(self, addr: A) -> FlyResult<()>;
    pub async fn serve(self, listener: TcpListener) -> FlyResult<()>; // tests / custom accept
}
```

`Fly` is a thin builder over `AppCore` (core) + `Server` (http). Everything
it does is available without it, so tests and custom transports can use the
parts. `Application::configure()` is a second constructor on the same builder,
used by Mode B; it exists in the `fly` facade, not in `fly-core`, so the core
stays free of transport decisions.

## Handlers

```rust
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

pub trait Handler: Send + Sync + 'static {
    fn call<'a>(
        &'a self,
        ctx: &'a RequestContext,
        req: Request,
    ) -> BoxFuture<'a, Result<Response, FlyError>>;
}
```

- The handler borrows the context; the pipeline owns it. This lets middleware
  take `&mut RequestContext` before and after the handler without cloning or
  moving it through every layer.
- Handlers are stored as `Arc<dyn Handler>` in the router.
- One boxed future per handler call. Each middleware layer adds one box in
  v0.1 (measured; generic composition is a later optimization, not a v0.1
  requirement).
- Function handlers are adapted by arity. A marker type in the argument tuple
  keeps the impls from overlapping (the same technique Axum uses):

```rust
pub trait IntoHandler<Args>: Send + Sync + 'static {
    fn into_handler(self) -> Arc<dyn Handler>;
}

// Generated for arities 0..=8. Earlier arguments are parts-only; the final
// argument may consume the body.
impl<F, Fut, R> IntoHandler<()> for F
where F: Fn() -> Fut + Send + Sync + 'static,
      Fut: Future<Output = R> + Send + 'static, R: IntoResponse { … }

impl<F, Fut, A, M, R> IntoHandler<(M, A)> for F
where F: Fn(A) -> Fut + Send + Sync + 'static,
      A: FromRequest<M>,
      Fut: Future<Output = R> + Send + 'static, R: IntoResponse { … }

impl<F, Fut, A, B, M, R> IntoHandler<(M, A, B)> for F
where F: Fn(A, B) -> Fut + Send + Sync + 'static,
      A: FromRequestParts,
      B: FromRequest<M>,
      Fut: Future<Output = R> + Send + 'static, R: IntoResponse { … }
```

Registration is `fn get<H, Args>(handler: H) -> Route where H: IntoHandler<Args>`.
Inference resolves `Args` from the function signature.

`FromRequest` carries a marker parameter (defined under Extractors), defaulting
to `ViaRequest`. Parts-only extractors are valid final arguments through a
blanket impl `impl<T: FromRequestParts> FromRequest<ViaParts> for T`. Body
extractors implement `FromRequest<ViaRequest>` directly, so a single-argument
handler accepts either kind while the marker keeps the arity impls distinct.

The arity impls are mechanical and live in one module. They are not a macro
users see, and they do not affect runtime dispatch.

### Handler dispatch trade-off

| Approach | Assessment |
|---|---|
| Generic `Router<H>` per handler | Cannot store heterogeneous routes without an enum per application |
| Enum of concrete handler types | Monomorphized and fast, but app-specific, macro-heavy, poor compile times, hostile to plugins |
| `Arc<dyn Handler>` + one boxed future | **Chosen.** One allocation per request, stable API, extensible |
| `tower::Service` as the handler | Powerful, but leaks tower types into every signature and does not carry FLY's context |

The box is a deliberate, measured cost. It happens once per request, not once
per middleware layer; the router lookup and extraction remain static. If
benchmarks show the box is material, the fallback is a generated enum for
applications that opt in, not a change to the public trait.

## Extractors

```rust
pub trait FromRequestParts: Sized {
    fn from_request_parts(
        parts: &mut Parts,
        ctx: &RequestContext,
    ) -> impl Future<Output = Result<Self, Rejection>> + Send;
}

pub trait FromRequest<M = ViaRequest>: Sized {
    fn from_request(
        req: Request,
        ctx: &RequestContext,
    ) -> impl Future<Output = Result<Self, Rejection>> + Send;
}
```

The explicit `impl Future + Send` (rather than `async fn` in the trait) is
required so a handler's boxed future is provably `Send`; `async fn` in traits
does not expose that bound.

| Extractor | Kind | v0.1 | Notes |
|---|---|---|---|
| `Path<T>` | parts | ✓ | serde or tuple; percent-decoded |
| `Query<T>` | parts | ✓ | serde_urlencoded; repeated keys → Vec |
| `Json<T>` | body | ✓ | Content-Type checked; 8 MiB default |
| `Form<T>` | body | ✓ | urlencoded; multipart later |
| `Header<T>` | parts | ✓ | `FromStr`, case-insensitive |
| `State<T>` | parts | ✓ | registered state, wraps `Arc<T>` and derefs to `T` |
| `Service<T>` | parts | ✓ | named alias over `State<T>` for service intent |
| `Extension<T>` | parts | ✓ | request-scoped |
| `Cookie<T>` | parts | v0.2 | signed/unsigned later |
| `Auth<T>` | parts | v0.3 | auth integration |
| `Multipart` | body | v0.3 | streaming, limits |

Rules:

- `FromRequestParts` never touches the body.
- Only the final handler argument may be `FromRequest`; the arity impls enforce
  this at compile time.
- Rejections are values (`Rejection { status, code, message }`) with safe
  messages. A JSON extractor error returns 400/415/422, never a panic.
- Extraction order is left-to-right in the signature. Parts extractors cannot
  observe each other's mutations; use `ctx.extensions` for that.

## Responders

```rust
pub trait IntoResponse {
    fn into_response(self) -> Response;
}
```

| Value | Result |
|---|---|
| `&'static str`, `String` | 200, `text/plain; charset=utf-8` |
| `Json<T>` | 200, `application/json` |
| `Html<T>` | 200, `text/html; charset=utf-8` |
| `StatusCode` | empty body, given status |
| `Redirect` | 303/301 with `Location` |
| `(StatusCode, T)` | status + body |
| `(HeaderMap, T)` | headers + body |
| `Result<T, E: IntoResponse>` | `Ok` or error response |
| `Response` | as-is |
| `Body` | 200 with body |

Not implemented: implicit serialization of arbitrary `T` (too magical). Wrap it
in `Json`.

## Errors

```rust
#[derive(Debug)]
pub enum FlyError {
    Http { status: StatusCode, public: Option<String> },
    Rejection(Rejection),
    Unauthorized,
    Forbidden,
    NotFound,
    Internal { source: Box<dyn Error + Send + Sync>, expose: bool },
    Unavailable { retry_after: Option<Duration> },
}

pub type FlyResult<T> = Result<T, FlyError>;

impl IntoResponse for FlyError { … }
```

- `Internal` renders `{"error":"internal_error","request_id":"…"}` in production
  and includes `source` only when `config.expose_errors` is true (development).
- `From<sqlx::Error>`, `From<serde_json::Error>` etc. are feature-gated impls
  that log the source and return 500. Applications can implement `From` for
  their own error types.
- No `anyhow::Error` in the public signature: it erases status semantics.
  Applications may use `anyhow` internally and convert at the boundary.

## Middleware

```rust
// A cursor into the startup-built chain: router + index. Owned and 'static,
// so it can be moved into the boxed continuation future.
pub struct Next { /* Arc<Router>, index */ }

impl Next {
    pub async fn run(
        self,
        ctx: &mut RequestContext,
        req: Request,
    ) -> Result<Response, FlyError>;
}

#[async_trait::async_trait]
pub trait Middleware: Send + Sync + 'static {
    async fn handle(
        &self,
        ctx: &mut RequestContext,
        req: Request,
        next: Next,
    ) -> Result<Response, FlyError>;
}
```

Order: first registered is outermost. A short-circuit returns without calling
`next`. After-processing awaits `next` and mutates the response.

Built-ins (v0.1, only these):

| Middleware | Behavior |
|---|---|
| `RequestId` | generates/propagates id, response header |
| `Trace` | span with method, path, status, latency |
| `Timeout` | per-route deadline, cancels token, 504 |
| `CatchPanic` | converts panics to 500 (defense in depth) |
| `SecurityHeaders` | conservative defaults, opt-out |

CORS, compression and rate limiting are v0.2; they need careful defaults and
their own tests. Do not ship a permissive CORS default.

## State and services

```rust
#[derive(Clone)]
struct AppState { db: PgPool, config: Arc<Config> }

Fly::new()
    .manage(AppState { … })
    .route("/", get(index));

async fn index(State(state): State<AppState>) -> String { … }
```

- `manage` stores `Arc<T>` in a `TypeId` map; one registration per type.
- Duplicate registration is a startup error, not last-write-wins.
- `State<T>` wraps that `Arc<T>` and derefs to `T`; `Service<T>` is a named
  alias with the same representation, used when the value is a domain service.
- No constructor injection, no lifetimes in the container, no global registry.

## Router

```rust
pub fn get<H, Args>(h: H) -> Route where H: IntoHandler<Args>;
pub fn post<H, Args>(h: H) -> Route where H: IntoHandler<Args>;
// put, patch, delete, head, options
pub fn on<H, Args>(methods: &[Method], h: H) -> Route where H: IntoHandler<Args>;

Router::new()
    .route("/", get(index))
    .nest("/api", api_routes())
    .group("/admin", |g| g.middleware(RequireAdmin).route("/", get(admin)))
    .fallback(not_found)
```

- Matching: static > param > wildcard; `matchit` under the hood.
- A path that matches but not the method returns 405 with `Allow`.
- `nest` composes prefixes and preserves group middleware.
- Named routes (`RouteName`) are v0.2, for URL generation.
- Route metadata is stored for the CLI (`fly routes`) and future OpenAPI.

## Application mode (v0.2)

```rust
pub struct UserController;

#[controller("/users")]
impl UserController {
    #[get("/")]
    async fn index(users: Service<UserService>) -> FlyResult<Json<Vec<User>>> { … }

    #[post("/")]
    async fn create(users: Service<UserService>, Json(input): Json<CreateUser>)
        -> FlyResult<Json<User>> { … }
}

pub fn routes(r: Router) -> Router {
    r.register_controller::<UserController>()
}
```

Feasibility: an attribute macro on an `impl` block can read the inner method
attributes and generate `register_controller`, which calls the same
`Router::route` API. No new runtime path. Associated functions are wrapped in a
shim that implements `Handler`; `Service<T>` is a normal extractor.

`#[fly::main]` expands to a Tokio multi-thread runtime plus FLY initialization;
it must not hide configuration. Users can always write `#[tokio::main]`
manually.

Controller restrictions:
- Methods must be associated functions (no `&self`), so the controller is a
  namespace, not state. State lives in services.
- Paths are concatenated with the controller prefix; a leading `/` is relative
  to the prefix.
- The macro emits readable code and supports `cargo expand`.

## Testing utilities (v0.2)

```rust
let app = TestApp::new(app);
let res = app.get("/users/1").header("accept", "application/json").send().await;
assert_eq!(res.status(), StatusCode::OK);
assert_eq!(res.json::<User>().await.unwrap().id, 1);
```

`TestApp` drives the router and pipeline in-process, without a socket, and
still spawns the Runact task. This is both a DX feature and the basis for
acceptance tests.

## Configuration (v0.2)

```rust
pub struct ServerConfig {
    pub max_body_bytes: usize,        // 8 MiB
    pub request_timeout: Duration,    // 30 s
    pub drain_timeout: Duration,      // 30 s
    pub max_concurrent_requests: usize,
    pub expose_errors: bool,          // false in production
    // header limits, keep-alive, etc.
}
```

Loaded from code, environment (`FLY__SERVER__MAX_BODY_BYTES`), or a config file
in v0.2. No config file is read implicitly by `Fly::new()`; `Config::load()` is
explicit.

## Rejected API directions

| Direction | Why rejected |
|---|---|
| tower `Service` as the core abstraction | Powerful, but leaks tower types into every user signature and does not carry FLY's context/lifecycle |
| Actor per request | Cost with no benefit; requests are short-lived tasks |
| General DI container | Hidden resolution, runtime failures, lifetimes; explicit `manage` is enough |
| Macro-first routing only | Hurts readability, IDE support and compile errors |
| Implicit `T: Serialize` responses | Surprising content types; require `Json` |
| `anyhow` in public errors | Erases status semantics |
| Global logger/state | Untestable, hidden coupling |

## Compile status

- The Runact↔Tokio execution adapter and oneshot bridge: **compiles and runs**
  (`spikes/runact-lifecycle-bridge`).
- The API examples above: **not yet compiled**; they are the contract for
  Phase 1 and will be turned into acceptance tests before implementation.
