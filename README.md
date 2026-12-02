# FLY

> Build freely. Fly further.

FLY is a proposed Rust web and application framework powered by
[Runact](https://github.com/runact/runact). Every application request executes
through Runact-managed execution, and the same core supports both a lightweight
API style and a structured application style.

**Status:** Phase 0 — architecture and feasibility. No framework code exists
yet. Start with [docs/PHASE0_REPORT.md](docs/PHASE0_REPORT.md) or the
[docs index](docs/README.md).

**Repository:** <https://github.com/rustfly/fly>

The only executable artifact in this repository is the feasibility spike:

```sh
cd spikes/runact-lifecycle-bridge
cargo run
```

It proves that a request pipeline runs on Runact workers, that Tokio-based I/O
works there only through a per-poll runtime-context adapter, that completion
crosses back without blocking, and that deadlines are cooperative.

FLY is not affiliated with Fly.io. The `fly` crate name on crates.io is held by
an unrelated 2015 project; the planned package name is `fly-framework`
(see [ADR-0005](docs/decisions/0005-naming-and-distribution.md)).
