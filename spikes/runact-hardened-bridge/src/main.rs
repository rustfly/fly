use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;

use runact::{CancellationToken, Runtime, RuntimeConfig};

/// Runact workers have no Tokio runtime context; SQLx/reqwest/timers need one.
/// Enter it on every poll, exactly as FLY's bridge does.
struct EnterTokio<F> {
    inner: Pin<Box<F>>,
    handle: tokio::runtime::Handle,
}

impl<F> EnterTokio<F> {
    fn new(inner: F, handle: tokio::runtime::Handle) -> Self {
        Self {
            inner: Box::pin(inner),
            handle,
        }
    }
}

impl<F: Future> Future for EnterTokio<F> {
    type Output = F::Output;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<F::Output> {
        // SAFETY: the inner future is heap-pinned and never moved.
        let this = unsafe { self.get_unchecked_mut() };
        let _guard = this.handle.enter();
        this.inner.as_mut().poll(cx)
    }
}

#[tokio::main]
async fn main() {
    let mut runtime = Runtime::with_config(RuntimeConfig {
        async_workers: 2,
        ..Default::default()
    })
    .expect("runtime");
    println!("configured workers = {}", runtime.async_worker_count());
    assert_eq!(runtime.async_worker_count(), 2);

    let app = runtime.handle();
    let tokio_handle = tokio::runtime::Handle::current();

    // 1. RuntimeHandle::spawn_task from independent Tokio tasks; await the
    //    TaskHandle directly (no oneshot bridge).
    let mut requests = Vec::new();
    for i in 0..4_u32 {
        let app = app.clone();
        let handle = tokio_handle.clone();
        requests.push(tokio::spawn(async move {
            let task = app
                .spawn_task(EnterTokio::new(
                    async move {
                        let worker = std::thread::current()
                            .name()
                            .unwrap_or("<unnamed>")
                            .to_string();
                        // Tokio-backed I/O/timer inside a Runact task.
                        tokio::time::sleep(Duration::from_millis(5)).await;
                        (i, worker)
                    },
                    handle,
                ))
                .expect("spawn");
            task.await.expect("join")
        }));
    }

    let mut workers = Vec::new();
    for request in requests {
        let (value, worker) = request.await.expect("tokio task");
        assert!(worker.starts_with("runact-async-worker"), "{worker}");
        workers.push(worker);
        print!("{value} ");
    }
    println!("\nall handlers ran on Runact workers");

    // 2. Cancellation now wakes a waiter on another executor.
    let token = CancellationToken::new();
    let waiter_token = token.clone();
    let cancelled = Arc::new(AtomicBool::new(false));
    let flag = cancelled.clone();
    let wake = app
        .spawn_task(EnterTokio::new(
            async move {
                waiter_token.cancelled().await;
                flag.store(true, Ordering::SeqCst);
            },
            tokio_handle.clone(),
        ))
        .expect("spawn waiter");
    // Give the Runact task time to park on cancelled().
    tokio::time::sleep(Duration::from_millis(10)).await;
    token.cancel();
    wake.await.expect("cancel must wake the waiter");
    assert!(cancelled.load(Ordering::SeqCst));
    println!("cancellation wake: ok");

    // 3. A pending task is visible and drain respects its deadline.
    let pending = app
        .spawn_task(EnterTokio::new(
            std::future::pending::<()>(),
            tokio_handle.clone(),
        ))
        .expect("spawn pending");
    assert_eq!(app.live_task_count(), 1);
    let remaining = app.drain_tasks(Duration::from_millis(10));
    assert_eq!(remaining, 1, "drain must time out with a pending task");

    // 4. Runact's timer driver works under the adapter (5 ms sleep, no thread
    //    per timer, no busy-poll).
    let sleeper = app
        .spawn_task(EnterTokio::new(
            Runtime::sleep(Duration::from_millis(5)),
            tokio_handle.clone(),
        ))
        .expect("spawn sleeper");
    sleeper.await.expect("sleep must complete");
    println!("timer + await + drain: ok");

    // 5. Shutdown rejects new work, even through a cloned handle.
    runtime.shutdown().expect("shutdown");
    assert!(app.spawn_task(async {}).is_err());
    drop(pending);
    println!("hardened bridge OK");
}
