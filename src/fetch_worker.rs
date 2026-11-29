use std::collections::HashMap;
use std::sync::mpsc::{self, Receiver, SyncSender, TrySendError};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use crate::cancel::CancelToken;
use crate::history::GlobalJump;
use crate::source::ResolvedSource;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpenIntent {
    Foreground,
    Background,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OpenExtras {
    pub page: Option<i32>,
    pub find: Option<String>,
    pub by: Option<String>,
}

pub struct FetchDone {
    #[allow(dead_code)]
    pub id: u64,
    pub target: String,
    pub identity: String,
    pub intent: OpenIntent,
    pub origin: Option<GlobalJump>,
    pub extras: OpenExtras,
    pub result: Result<ResolvedSource, String>,
}

pub type Resolver = Arc<dyn Fn(&str, &CancelToken) -> anyhow::Result<ResolvedSource> + Send + Sync>;

#[derive(Debug, PartialEq, Eq)]
pub enum SubmitOutcome {
    Queued(u64),
    AlreadyInFlight(u64),
    Busy,
}

pub const MAX_QUEUED_FETCHES: usize = 4;

const PANIC_MESSAGE: &str = "fetch worker panicked";
const MAX_ERROR_CHARS: usize = 300;
const DROP_JOIN_TIMEOUT: Duration = Duration::from_millis(500);

type DoneFlag = Arc<(Mutex<bool>, Condvar)>;

struct FetchJob {
    id: u64,
    target: String,
    identity: String,
    intent: OpenIntent,
    origin: Option<GlobalJump>,
    extras: OpenExtras,
    resolve: Resolver,
}

pub struct FetchWorker {
    tx: Option<SyncSender<FetchJob>>,
    rx: Receiver<FetchDone>,
    in_flight: HashMap<String, u64>,
    cancel: CancelToken,
    next_id: u64,
    handle: Option<JoinHandle<()>>,
    finished: DoneFlag,
}

impl FetchWorker {
    pub fn new() -> Self {
        let (tx, jobs) = mpsc::sync_channel::<FetchJob>(MAX_QUEUED_FETCHES);
        let (done_tx, rx) = mpsc::channel::<FetchDone>();
        let cancel = CancelToken::new();
        let worker_cancel = cancel.clone();
        let finished: DoneFlag = Arc::new((Mutex::new(false), Condvar::new()));
        let worker_finished = finished.clone();

        let handle = thread::Builder::new()
            .name("hoja-fetch".to_string())
            .spawn(move || worker_loop(jobs, done_tx, worker_cancel, worker_finished))
            .expect("failed to spawn fetch worker thread");

        Self {
            tx: Some(tx),
            rx,
            in_flight: HashMap::new(),
            cancel,
            next_id: 1,
            handle: Some(handle),
            finished,
        }
    }

    pub fn submit(
        &mut self,
        target: &str,
        identity: &str,
        intent: OpenIntent,
        origin: Option<GlobalJump>,
        extras: OpenExtras,
        resolve: Resolver,
    ) -> SubmitOutcome {
        if let Some(id) = self.in_flight.get(identity) {
            return SubmitOutcome::AlreadyInFlight(*id);
        }

        let id = self.next_id;
        self.next_id += 1;

        let job = FetchJob {
            id,
            target: target.to_string(),
            identity: identity.to_string(),
            intent,
            origin,
            extras,
            resolve,
        };

        let Some(tx) = self.tx.as_ref() else {
            return SubmitOutcome::Busy;
        };
        match tx.try_send(job) {
            Ok(()) => {
                self.in_flight.insert(identity.to_string(), id);
                SubmitOutcome::Queued(id)
            }
            Err(TrySendError::Full(_)) | Err(TrySendError::Disconnected(_)) => SubmitOutcome::Busy,
        }
    }

    pub fn poll(&mut self) -> Option<FetchDone> {
        match self.rx.try_recv() {
            Ok(done) => {
                self.in_flight.remove(&done.identity);
                Some(done)
            }
            Err(_) => None,
        }
    }

    pub fn in_flight_len(&self) -> usize {
        self.in_flight.len()
    }
}

impl Drop for FetchWorker {
    fn drop(&mut self) {
        self.cancel.cancel();
        drop(self.tx.take());

        let ready = {
            let (lock, cvar) = &*self.finished;
            let flag = lock.lock().unwrap_or_else(|err| err.into_inner());
            let (flag, _) = cvar
                .wait_timeout_while(flag, DROP_JOIN_TIMEOUT, |done| !*done)
                .unwrap_or_else(|err| err.into_inner());
            *flag
        };

        if ready && let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

fn worker_loop(
    jobs: Receiver<FetchJob>,
    done: mpsc::Sender<FetchDone>,
    cancel: CancelToken,
    done_flag: DoneFlag,
) {
    for job in jobs {
        let FetchJob {
            id,
            target,
            identity,
            intent,
            origin,
            extras,
            resolve,
        } = job;

        let outcome =
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| resolve(&target, &cancel)));

        let result = match outcome {
            Ok(Ok(source)) => Ok(source),
            Ok(Err(err)) => Err(crate::term_text::sanitize(
                &err.to_string(),
                MAX_ERROR_CHARS,
            )),
            Err(_) => Err(PANIC_MESSAGE.to_string()),
        };

        let finished = FetchDone {
            id,
            target,
            identity,
            intent,
            origin,
            extras,
            result,
        };

        if done.send(finished).is_err() {
            break;
        }
    }

    let (lock, cvar) = &*done_flag;
    {
        let mut flag = lock.lock().unwrap_or_else(|err| err.into_inner());
        *flag = true;
    }
    cvar.notify_all();
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::{Duration, Instant};

    use super::*;

    fn resolver<F>(f: F) -> Resolver
    where
        F: Fn(&str, &CancelToken) -> anyhow::Result<ResolvedSource> + Send + Sync + 'static,
    {
        Arc::new(f)
    }

    fn submit_probe(worker: &mut FetchWorker, identity: &str, resolve: Resolver) -> SubmitOutcome {
        worker.submit(
            "https://example.com/paper.pdf",
            identity,
            OpenIntent::Foreground,
            None,
            OpenExtras::default(),
            resolve,
        )
    }

    fn wait_done(worker: &mut FetchWorker) -> FetchDone {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if let Some(done) = worker.poll() {
                return done;
            }
            assert!(
                Instant::now() < deadline,
                "timed out waiting for the fetch worker"
            );
            thread::sleep(Duration::from_millis(2));
        }
    }

    fn busy_resolver(gate: Arc<AtomicBool>) -> Resolver {
        resolver(move |_target, _cancel| {
            while !gate.load(Ordering::SeqCst) {
                thread::sleep(Duration::from_millis(1));
            }
            Err(anyhow::anyhow!("released"))
        })
    }

    #[test]
    fn queue_full_reports_busy() {
        let gate = Arc::new(AtomicBool::new(false));
        let mut worker = FetchWorker::new();
        let mut queued = 0usize;
        let mut saw_busy = false;

        for i in 0..(MAX_QUEUED_FETCHES + 8) {
            match submit_probe(&mut worker, &format!("doc{i}"), busy_resolver(gate.clone())) {
                SubmitOutcome::Queued(_) => queued += 1,
                SubmitOutcome::Busy => {
                    saw_busy = true;
                    break;
                }
                SubmitOutcome::AlreadyInFlight(id) => panic!("unexpected duplicate {id}"),
            }
        }

        assert!(saw_busy, "queue never reported Busy");
        assert!(
            queued >= MAX_QUEUED_FETCHES,
            "queued {queued} should fill the channel"
        );
        assert_eq!(worker.in_flight_len(), queued);

        gate.store(true, Ordering::SeqCst);
        drop(worker);
    }

    #[test]
    fn duplicate_identity_is_already_in_flight() {
        let gate = Arc::new(AtomicBool::new(false));
        let mut worker = FetchWorker::new();

        let first = submit_probe(&mut worker, "doc-a", busy_resolver(gate.clone()));
        let id = match first {
            SubmitOutcome::Queued(id) => id,
            other => panic!("expected Queued, got {other:?}"),
        };

        assert_eq!(
            submit_probe(&mut worker, "doc-a", busy_resolver(gate.clone())),
            SubmitOutcome::AlreadyInFlight(id)
        );
        assert_eq!(worker.in_flight_len(), 1);

        assert!(matches!(
            submit_probe(&mut worker, "doc-b", busy_resolver(gate.clone())),
            SubmitOutcome::Queued(_)
        ));
        assert_eq!(worker.in_flight_len(), 2);

        gate.store(true, Ordering::SeqCst);
        drop(worker);
    }

    #[test]
    fn panicking_resolver_becomes_error() {
        let mut worker = FetchWorker::new();
        let id = match submit_probe(
            &mut worker,
            "doc-panic",
            resolver(|_target, _cancel| panic!("resolver exploded")),
        ) {
            SubmitOutcome::Queued(id) => id,
            other => panic!("expected Queued, got {other:?}"),
        };

        let done = wait_done(&mut worker);
        assert_eq!(done.id, id);
        assert_eq!(done.identity, "doc-panic");
        assert_eq!(done.target, "https://example.com/paper.pdf");
        assert_eq!(done.intent, OpenIntent::Foreground);
        assert_eq!(done.origin, None);
        assert_eq!(done.result.unwrap_err(), PANIC_MESSAGE);
        assert_eq!(worker.in_flight_len(), 0);
    }

    #[test]
    fn error_strings_are_sanitized_and_truncated() {
        let mut worker = FetchWorker::new();
        submit_probe(
            &mut worker,
            "doc-error",
            resolver(|_target, _cancel| {
                Err(anyhow::anyhow!(
                    "\x1b[31mboom\x1b[0m \u{202e}evil\u{202c} {}",
                    "x".repeat(600)
                ))
            }),
        );

        let done = wait_done(&mut worker);
        let err = done.result.unwrap_err();
        assert!(err.contains("boom"), "{err}");
        assert!(!err.contains('\u{1b}'), "escape sequences survived: {err}");
        assert!(!err.contains('\u{202e}'), "bidi controls survived: {err}");
        assert!(err.chars().count() <= MAX_ERROR_CHARS, "{err}");
    }

    #[test]
    fn drop_reaps_cancelled_worker_before_returning() {
        let started = Arc::new(AtomicBool::new(false));
        let exited = Arc::new(AtomicBool::new(false));
        let started_flag = started.clone();
        let exited_flag = exited.clone();
        let mut worker = FetchWorker::new();

        submit_probe(
            &mut worker,
            "doc-reap",
            resolver(move |_target, cancel| {
                started_flag.store(true, Ordering::SeqCst);
                while !cancel.is_cancelled() {
                    thread::sleep(Duration::from_millis(1));
                }
                exited_flag.store(true, Ordering::SeqCst);
                Err(anyhow::anyhow!("cancelled"))
            }),
        );

        let deadline = Instant::now() + Duration::from_secs(5);
        while !started.load(Ordering::SeqCst) {
            assert!(
                Instant::now() < deadline,
                "resolver never started on the worker thread"
            );
            thread::sleep(Duration::from_millis(1));
        }

        let before = Instant::now();
        drop(worker);
        let elapsed = before.elapsed();

        assert!(
            exited.load(Ordering::SeqCst),
            "drop returned before the worker finished"
        );
        assert!(
            elapsed < Duration::from_secs(2),
            "drop blocked for {elapsed:?}"
        );
    }

    #[test]
    fn drop_cancels_running_resolver() {
        let exited = Arc::new(AtomicBool::new(false));
        let observed = exited.clone();
        let mut worker = FetchWorker::new();

        submit_probe(
            &mut worker,
            "doc-cancel",
            resolver(move |_target, cancel| {
                while !cancel.is_cancelled() {
                    thread::sleep(Duration::from_millis(2));
                }
                observed.store(true, Ordering::SeqCst);
                Err(anyhow::anyhow!("cancelled"))
            }),
        );

        drop(worker);

        let deadline = Instant::now() + Duration::from_secs(5);
        while !exited.load(Ordering::SeqCst) {
            assert!(
                Instant::now() < deadline,
                "worker never observed the cancel token"
            );
            thread::sleep(Duration::from_millis(2));
        }
    }
}
