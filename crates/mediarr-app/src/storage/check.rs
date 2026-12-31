//! A check of the database while the server has it open (ADR-009). It only reads.
//!
//! The file is never opened with ordinary file calls here: on Unix, closing such a
//! descriptor would drop the locks SQLite holds for the server's own connection. SQLite
//! itself still takes read locks and may write to the `-shm` index beside the database.

use std::{path::Path, time::Duration};

use rusqlite::{Connection, ErrorCode, OpenFlags};

use super::{Defect, Invalid, MIGRATIONS, Migration, validate};
use crate::dbcheck::{Outcome, Problem, Stop};

/// How long to wait for a lock. The progress handler is not called while waiting.
const BUSY_TIMEOUT: Duration = Duration::from_millis(250);
/// Virtual machine steps between looks at the stop request.
const STEPS: i32 = 1000;

/// Checks the database at `path` in one read transaction.
///
/// A stop request is seen between SQLite's own steps only: a read the operating system
/// does not return from delays it for as long as that takes.
pub(crate) fn check_live(path: &Path, stop: &Stop) -> Outcome {
    check_with(path, MIGRATIONS, stop)
}

fn check_with(path: &Path, migrations: &[Migration], stop: &Stop) -> Outcome {
    if let Some(outcome) = stop.outcome() {
        return outcome;
    }
    // A check that ran to its end is reported even if a stop was asked for meanwhile.
    match read(path, migrations, stop) {
        Ok(()) => Outcome::NoProblems,
        Err(Invalid::Defect(defect)) => Outcome::ProblemsFound(match defect {
            Defect::Integrity => Problem::Damaged,
            Defect::ForeignKey => Problem::ForeignKey,
            Defect::Application | Defect::TooNew { .. } | Defect::History | Defect::Schema => {
                Problem::Unrecognised
            }
        }),
        Err(Invalid::Sqlite(error)) => stop.outcome().unwrap_or_else(|| classify(&error)),
        Err(Invalid::HistoryUnreadable(error)) => stop.outcome().unwrap_or_else(|| {
            // A missing table or column is reported as a plain SQL error.
            match error.sqlite_error_code() {
                Some(ErrorCode::Unknown) | None => Outcome::ProblemsFound(Problem::Unrecognised),
                _ => classify(&error),
            }
        }),
        Err(Invalid::Reference(_)) => Outcome::CouldNotCheck,
    }
}

fn classify(error: &rusqlite::Error) -> Outcome {
    match error.sqlite_error_code() {
        Some(ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase) => {
            Outcome::ProblemsFound(Problem::Damaged)
        }
        _ => Outcome::CouldNotCheck,
    }
}

fn read(path: &Path, migrations: &[Migration], stop: &Stop) -> Result<(), Invalid> {
    // No URI flag, so nothing in a path can ask for `immutable` or `nolock`.
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NOFOLLOW;
    let mut connection = Connection::open_with_flags(path, flags)?;
    connection.busy_timeout(BUSY_TIMEOUT)?;
    let asked = stop.clone();
    connection.progress_handler(STEPS, Some(move || asked.outcome().is_some()))?;
    // The transaction takes its view at the first read and ends when the connection closes.
    connection.execute_batch("PRAGMA query_only = ON; PRAGMA trusted_schema = OFF; BEGIN;")?;
    validate(&connection, migrations)?;
    Ok(())
}

#[cfg(test)]
#[path = "check_tests.rs"]
mod tests;
