use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;

use runact::{CancellationToken, Runtime};

/// Adapts any future so each poll runs inside a Tokio runtime context.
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
        // SAFETY: inner is already pinned on the heap and never moved.
        let this = unsafe { self.get_unchecked_mut() };
        let _guard = this.handle.enter();
        this.inner.as_mut().poll(cx)
    }
}

struct Admission {
    limit: usize,
    inflight: AtomicUsize,
}

impl Admission {
    fn try_acquire(self: &Arc<Self>) -> Option<AdmissionGuard> {
        let mut cur = self.inflight.load(Ordering::Acquire);
        loop {
            if cur >= self.limit {
                return None;
            }
            match self.inflight.compare_exchange_weak(
                cur,
                cur + 1,
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => {
                    return Some(AdmissionGuard {
                        admission: self.clone(),
                    })
                }
                Err(c) => cur = c,
            }
        }
    }
}

struct AdmissionGuard {
    admission: Arc<Admission>,
}
impl Drop for AdmissionGuard {
    fn drop(&mut self) {
        self.admission.inflight.fetch_sub(1, Ordering::AcqRel);
    }
}

async fn application_pipeline(
    token: CancellationToken,
    ran_on: Arc<std::sync::Mutex<Option<String>>>,
) -> &'static str {
    let name = std::thread::current()
        .name()
        .unwrap_or("<unnamed>")
        .to_string();
    *ran_on.lock().unwrap() = Some(name);
    // Tokio-backed I/O/timer: would panic without the EnterTokio adapter.
    tokio::time::sleep(Duration::from_millis(30)).await;
    if token.is_cancelled() {
        "cancelled"
    } else {
        "ok"
    }
}

#[tokio::main]
async fn main() {
    let admission = Arc::new(Admission {
        limit: 2,
        inflight: AtomicUsize::new(0),
    });
    let g1 = admission.try_acquire().expect("slot 1");
    let g2 = admission.try_acquire().expect("slot 2");
    assert!(
        admission.try_acquire().is_none(),
        "third request must be rejected"
    );
    drop(g1);
    drop(g2);
    println!("admission: bounded OK");

    let runtime = Arc::new(Runtime::new().expect("runtime"));
    let token2 = CancellationToken::new();
    let ran_on2 = Arc::new(std::sync::Mutex::new(None));
    let (tx2, rx2) = tokio::sync::oneshot::channel();
    let fut2 = application_pipeline(token2.clone(), ran_on2.clone());
    let handle2 = tokio::runtime::Handle::current();
    let _ = runtime
        .spawn_task(EnterTokio::new(
            async move {
                let v = fut2.await;
                let _ = tx2.send(v);
            },
            handle2,
        ))
        .expect("spawn 2");
    let val = rx2.await.expect("completion");
    let thread_name = ran_on2.lock().unwrap().clone().unwrap();
    println!("pipeline result={val}, ran on thread={thread_name}");
    assert!(
        thread_name.starts_with("runact-async-worker"),
        "must run on runact executor"
    );

    // Timeout + cooperative cancellation.
    let token3 = CancellationToken::new();
    let ran_on3 = Arc::new(std::sync::Mutex::new(None));
    let (tx3, rx3) = tokio::sync::oneshot::channel();
    let done = Arc::new(AtomicBool::new(false));
    let d3 = done.clone();
    let fut3 = application_pipeline(token3.clone(), ran_on3.clone());
    let h3 = tokio::runtime::Handle::current();
    let _ = runtime
        .spawn_task(EnterTokio::new(
            async move {
                let v = fut3.await;
                d3.store(true, Ordering::Release);
                let _ = tx3.send(v);
            },
            h3,
        ))
        .expect("spawn 3");

    let timed_out = tokio::time::timeout(Duration::from_millis(10), rx3)
        .await
        .is_err();
    assert!(timed_out, "should time out before 30ms handler completes");
    token3.cancel();
    // response already 504; original task finishes later and observes the token.
    tokio::time::sleep(Duration::from_millis(40)).await;
    assert!(done.load(Ordering::Acquire), "cooperative task must finish");
    println!("timeout: 504 then cooperative cancel observed (no forced abort)");

    drop(runtime); // Runtime::drop -> shutdown
    println!("spike OK");
}
