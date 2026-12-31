//! The one database check an administrator can ask for (ADR-009).
//!
//! It is held in memory only, so a restart forgets it. Nothing exists until a check is
//! asked for: then one thread, which only reads. A check is over when that thread has
//! returned and not before, whatever was asked of it.

use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{
        Arc, Condvar, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use crate::storage::{Lease, Store, check_live};

/// After this long a check is asked to stop.
pub const DEADLINE: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Problem {
    Damaged,
    ForeignKey,
    /// Not the database this build expects.
    Unrecognised,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// None found, which is not proof that there are none.
    NoProblems,
    ProblemsFound(Problem),
    Cancelled,
    TimedOut,
    CouldNotCheck,
}

/// What a running check looks at to learn that it should end.
#[derive(Debug, Clone)]
pub struct Stop {
    cancelled: Arc<AtomicBool>,
    deadline: Instant,
    /// Cancels on a chosen look, to stop a real check at a known point inside SQLite.
    #[cfg(test)]
    looks_left: Option<Arc<std::sync::atomic::AtomicUsize>>,
}

impl Stop {
    pub(crate) fn new(limit: Duration) -> Self {
        Self {
            cancelled: Arc::default(),
            deadline: Instant::now() + limit,
            #[cfg(test)]
            looks_left: None,
        }
    }

    #[cfg(test)]
    pub(crate) fn cancelled_after(looks: usize) -> Self {
        Self {
            looks_left: Some(Arc::new(looks.into())),
            ..Self::new(Duration::from_secs(3600))
        }
    }

    pub(crate) fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
    }

    /// Why to stop, if at all. No timer runs: the deadline is read when asked.
    pub(crate) fn outcome(&self) -> Option<Outcome> {
        #[cfg(test)]
        if let Some(looks) = &self.looks_left
            && looks
                .try_update(Ordering::AcqRel, Ordering::Acquire, |n| n.checked_sub(1))
                .is_err()
        {
            self.cancel();
        }
        if self.cancelled.load(Ordering::Acquire) {
            Some(Outcome::Cancelled)
        } else if Instant::now() >= self.deadline {
            Some(Outcome::TimedOut)
        } else {
            None
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    NotRun,
    Running,
    /// Asked to end, and not ended yet.
    Stopping,
    Finished(Outcome),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Snapshot {
    pub id: Option<u64>,
    pub state: State,
    /// Whole seconds since it started, or since it finished.
    pub seconds: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    /// Another check has not ended.
    Busy,
    /// The server is stopping.
    Closed,
    /// No random ID or no thread could be had.
    Unavailable,
    /// No check with that ID is running.
    NoSuchCheck,
}

struct Running {
    id: u64,
    stop: Stop,
    since: Instant,
}

#[derive(Default)]
struct Current {
    running: Option<Running>,
    finished: Option<(u64, Outcome, Instant)>,
    closed: bool,
}

type Work = dyn Fn(&Stop) -> Outcome + Send + Sync;

struct Shared {
    current: Mutex<Current>,
    ended: Condvar,
    work: Box<Work>,
    limit: Duration,
}

impl Shared {
    fn current(&self) -> MutexGuard<'_, Current> {
        // Each change is a whole assignment, so a panic leaves nothing half done.
        self.current.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[derive(Clone)]
pub struct DatabaseCheck(Arc<Shared>);

impl DatabaseCheck {
    /// For the database the server holds open. Nothing is opened or started here.
    pub fn new(store: &Store) -> Self {
        let database = store.database.clone();
        Self::guarded(store.lease(), DEADLINE, move |stop| {
            check_live(&database, stop)
        })
    }

    /// The lease lives as long as the work can be running: its thread holds what holds
    /// the lease. So the directory stays locked while a connection may be open, even
    /// after the server has given up waiting and dropped the store.
    fn guarded(
        lease: Lease,
        limit: Duration,
        work: impl Fn(&Stop) -> Outcome + Send + Sync + 'static,
    ) -> Self {
        Self::with_work(limit, move |stop| {
            let _held = &lease;
            work(stop)
        })
    }

    pub(crate) fn with_work(
        limit: Duration,
        work: impl Fn(&Stop) -> Outcome + Send + Sync + 'static,
    ) -> Self {
        Self(Arc::new(Shared {
            current: Mutex::default(),
            ended: Condvar::new(),
            work: Box::new(work),
            limit,
        }))
    }

    /// Starts a check, unless one has not ended.
    pub fn start(&self) -> Result<Snapshot, Refused> {
        let mut bytes = [0; 8];
        getrandom::fill(&mut bytes).map_err(|_| Refused::Unavailable)?;
        let id = u64::from_le_bytes(bytes);
        let stop = Stop::new(self.0.limit);
        let mut current = self.0.current();
        if current.closed {
            return Err(Refused::Closed);
        }
        if current.running.is_some() {
            return Err(Refused::Busy);
        }
        let shared = Arc::clone(&self.0);
        let asked = stop.clone();
        // A thread of its own, not the runtime's: one stuck in a read must not keep the
        // process from exiting. It cannot record its end before the lock is released.
        thread::Builder::new()
            .name("database-check".to_owned())
            .spawn(move || run(&shared, id, &asked))
            .map_err(|_| Refused::Unavailable)?;
        current.running = Some(Running {
            id,
            stop,
            since: Instant::now(),
        });
        Ok(snapshot(&current))
    }

    /// Asks the running check with this ID to stop.
    pub fn cancel(&self, id: u64) -> Result<Snapshot, Refused> {
        let current = self.0.current();
        match &current.running {
            Some(running) if running.id == id => running.stop.cancel(),
            _ => return Err(Refused::NoSuchCheck),
        }
        Ok(snapshot(&current))
    }

    pub fn snapshot(&self) -> Snapshot {
        snapshot(&self.0.current())
    }

    /// Refuses further checks and asks a running one to stop. Returns at once.
    pub fn close(&self) {
        let mut current = self.0.current();
        current.closed = true;
        if let Some(running) = &current.running {
            running.stop.cancel();
        }
    }

    /// Waits for no check to be running; false if one still is after `limit`.
    pub fn wait(&self, limit: Duration) -> bool {
        let current = self.0.current();
        let (current, _) = self
            .0
            .ended
            .wait_timeout_while(current, limit, |current| current.running.is_some())
            .unwrap_or_else(PoisonError::into_inner);
        current.running.is_none()
    }
}

fn snapshot(current: &Current) -> Snapshot {
    if let Some(running) = &current.running {
        return Snapshot {
            id: Some(running.id),
            state: match running.stop.outcome() {
                Some(_) => State::Stopping,
                None => State::Running,
            },
            seconds: Some(running.since.elapsed().as_secs()),
        };
    }
    match current.finished {
        Some((id, outcome, at)) => Snapshot {
            id: Some(id),
            state: State::Finished(outcome),
            seconds: Some(at.elapsed().as_secs()),
        },
        None => Snapshot {
            id: None,
            state: State::NotRun,
            seconds: None,
        },
    }
}

fn run(shared: &Shared, id: u64, stop: &Stop) {
    let outcome =
        catch_unwind(AssertUnwindSafe(|| (shared.work)(stop))).unwrap_or(Outcome::CouldNotCheck);
    // Categories only: SQLite's messages can quote what is stored.
    match outcome {
        Outcome::ProblemsFound(problem) => tracing::error!(
            ?problem,
            "the database check found problems; stop Mediarr and run `mediarr inspect`"
        ),
        _ => tracing::info!(?outcome, "database check ended"),
    }
    let mut current = shared.current();
    current.running = None;
    current.finished = Some((id, outcome, Instant::now()));
    drop(current);
    shared.ended.notify_all();
}

#[cfg(test)]
#[path = "dbcheck_tests.rs"]
mod tests;
