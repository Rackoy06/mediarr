//! Admission, cancellation and shutdown, with work that the test controls.

use std::sync::mpsc;

use super::*;
use crate::storage::{self, StorageError};

const LONG: Duration = Duration::from_secs(10);

/// Work that reports it has started and then returns only what the test sends, taking no
/// notice of any request to stop.
fn held(limit: Duration) -> (DatabaseCheck, mpsc::Receiver<()>, mpsc::Sender<Outcome>) {
    let (started, starts) = mpsc::channel();
    let (release, released) = mpsc::channel();
    let released = Mutex::new(released);
    let check = DatabaseCheck::with_work(limit, move |_| {
        started.send(()).unwrap();
        released.lock().unwrap().recv().unwrap()
    });
    (check, starts, release)
}

/// Work that returns as soon as it is asked to stop.
fn cooperative(limit: Duration) -> DatabaseCheck {
    DatabaseCheck::with_work(limit, |stop| {
        loop {
            if let Some(outcome) = stop.outcome() {
                return outcome;
            }
            thread::sleep(Duration::from_millis(1));
        }
    })
}

#[test]
fn nothing_has_run_until_asked() {
    let (check, starts, _release) = held(LONG);
    let found = check.snapshot();
    assert_eq!(
        found,
        Snapshot {
            id: None,
            state: State::NotRun,
            seconds: None
        }
    );
    assert!(starts.try_recv().is_err());
}

#[test]
fn only_one_runs_and_the_next_can_follow_once_it_has_returned() {
    let (check, starts, release) = held(LONG);
    let first = check.start().unwrap();
    assert_eq!(first.state, State::Running);
    starts.recv_timeout(LONG).unwrap();
    assert_eq!(check.start(), Err(Refused::Busy));
    release.send(Outcome::NoProblems).unwrap();
    assert!(check.wait(LONG));
    let done = check.snapshot();
    assert_eq!(done.id, first.id);
    assert_eq!(done.state, State::Finished(Outcome::NoProblems));

    let second = check.start().unwrap();
    assert_ne!(second.id, first.id);
    starts.recv_timeout(LONG).unwrap();
    release.send(Outcome::NoProblems).unwrap();
    assert!(check.wait(LONG));
}

#[test]
fn many_starts_at_once_admit_one() {
    let (check, starts, release) = held(LONG);
    let admitted: usize = thread::scope(|scope| {
        let attempts: Vec<_> = (0..16).map(|_| scope.spawn(|| check.start())).collect();
        attempts
            .into_iter()
            .map(|attempt| usize::from(attempt.join().unwrap().is_ok()))
            .sum()
    });
    assert_eq!(admitted, 1);
    release.send(Outcome::NoProblems).unwrap();
    assert!(check.wait(LONG));
    assert_eq!(starts.try_iter().count(), 1);
}

#[test]
fn a_stale_id_cancels_nothing() {
    let (check, starts, release) = held(LONG);
    assert_eq!(check.cancel(0), Err(Refused::NoSuchCheck));
    let first = check.start().unwrap().id.unwrap();
    starts.recv_timeout(LONG).unwrap();
    release.send(Outcome::NoProblems).unwrap();
    assert!(check.wait(LONG));
    assert_eq!(check.cancel(first), Err(Refused::NoSuchCheck));

    let second = check.start().unwrap().id.unwrap();
    starts.recv_timeout(LONG).unwrap();
    assert_eq!(check.cancel(first), Err(Refused::NoSuchCheck));
    assert_eq!(check.snapshot().state, State::Running);
    assert_eq!(check.cancel(second).unwrap().state, State::Stopping);
    // Asking again is harmless.
    assert_eq!(check.cancel(second).unwrap().state, State::Stopping);
    release.send(Outcome::Cancelled).unwrap();
    assert!(check.wait(LONG));
}

#[test]
fn work_that_ignores_the_request_stays_stopping_and_keeps_its_place() {
    // Both the deadline and a cancel.
    for limit in [Duration::ZERO, LONG] {
        let (check, starts, release) = held(limit);
        let id = check.start().unwrap().id.unwrap();
        starts.recv_timeout(LONG).unwrap();
        check.cancel(id).unwrap();
        assert!(!check.wait(Duration::from_millis(20)));
        assert_eq!(check.snapshot().state, State::Stopping);
        assert_eq!(check.start(), Err(Refused::Busy));
        // It ran to its end after all, and that is what is reported.
        release.send(Outcome::NoProblems).unwrap();
        assert!(check.wait(LONG));
        assert_eq!(check.snapshot().state, State::Finished(Outcome::NoProblems));
    }
}

#[test]
fn the_deadline_and_a_cancel_end_cooperative_work() {
    let check = cooperative(Duration::from_millis(5));
    check.start().unwrap();
    assert!(check.wait(LONG));
    assert_eq!(check.snapshot().state, State::Finished(Outcome::TimedOut));

    let check = cooperative(LONG);
    let id = check.start().unwrap().id.unwrap();
    check.cancel(id).unwrap();
    assert!(check.wait(LONG));
    assert_eq!(check.snapshot().state, State::Finished(Outcome::Cancelled));
}

#[test]
fn closing_stops_the_running_check_and_admits_no_other() {
    let check = cooperative(LONG);
    check.start().unwrap();
    check.close();
    assert!(check.wait(LONG));
    assert_eq!(check.snapshot().state, State::Finished(Outcome::Cancelled));
    assert_eq!(check.start(), Err(Refused::Closed));
}

#[test]
fn closing_does_not_wait_for_work_that_will_not_stop() {
    let (check, starts, release) = held(LONG);
    check.start().unwrap();
    starts.recv_timeout(LONG).unwrap();
    check.close();
    assert!(!check.wait(Duration::from_millis(20)));
    release.send(Outcome::Cancelled).unwrap();
    assert!(check.wait(LONG));
}

#[test]
fn a_panic_is_a_check_that_could_not_be_made_and_frees_the_place() {
    let check = DatabaseCheck::with_work(LONG, |_| panic!("made-up fault"));
    for _ in 0..2 {
        check.start().unwrap();
        assert!(check.wait(LONG));
        assert_eq!(
            check.snapshot().state,
            State::Finished(Outcome::CouldNotCheck)
        );
    }
}

#[test]
fn an_abandoned_check_keeps_the_directory_locked_until_it_returns() {
    let directory = tempfile::tempdir().unwrap();
    storage::init(directory.path()).unwrap();
    let store = storage::open(directory.path()).unwrap();
    let (started, starts) = mpsc::channel();
    let (release, released) = mpsc::channel::<()>();
    let released = Mutex::new(released);
    let check = DatabaseCheck::guarded(store.lease(), LONG, move |_| {
        started.send(()).unwrap();
        released.lock().unwrap().recv().unwrap();
        Outcome::Cancelled
    });
    check.start().unwrap();
    starts.recv_timeout(LONG).unwrap();

    // What a stopping server does with work that will not stop.
    check.close();
    assert!(!check.wait(Duration::from_millis(20)));
    drop(check);
    drop(store);
    assert!(matches!(
        storage::open(directory.path()),
        Err(StorageError::InUse)
    ));

    release.send(()).unwrap();
    let deadline = Instant::now() + LONG;
    while let Err(error) = storage::open(directory.path()) {
        assert!(matches!(error, StorageError::InUse), "{error}");
        assert!(Instant::now() < deadline, "the lock was not released");
        thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn an_idle_check_does_not_outlive_its_owners_hold_on_the_lock() {
    let directory = tempfile::tempdir().unwrap();
    storage::init(directory.path()).unwrap();
    let store = storage::open(directory.path()).unwrap();
    let check = DatabaseCheck::new(&store);
    drop(store);
    assert!(storage::open(directory.path()).is_err());
    drop(check);
    assert!(storage::open(directory.path()).is_ok());
}
