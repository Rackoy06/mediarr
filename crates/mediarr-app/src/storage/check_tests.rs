use std::fs;

use super::*;
use crate::storage::{self, DATABASE_FILE};

fn installation() -> (tempfile::TempDir, std::path::PathBuf) {
    let directory = tempfile::tempdir().unwrap();
    storage::init(directory.path()).unwrap();
    let path = directory.path().join(DATABASE_FILE);
    (directory, path)
}

/// Changes the database as something other than Mediarr might.
fn alter(path: &Path, sql: &str) {
    let connection = Connection::open(path).unwrap();
    connection.execute_batch(sql).unwrap();
}

fn outcome(path: &Path) -> Outcome {
    check_live(path, &Stop::new(Duration::from_secs(30)))
}

/// The database and its log. Only for when no connection is open in this process.
fn bytes(path: &Path) -> (Vec<u8>, Vec<u8>) {
    let log = path.with_file_name("mediarr.db-wal");
    (fs::read(path).unwrap(), fs::read(log).unwrap_or_default())
}

#[test]
fn a_new_database_has_no_problems() {
    let (_directory, path) = installation();
    let before = bytes(&path);
    assert_eq!(outcome(&path), Outcome::NoProblems);
    assert_eq!(bytes(&path), before);
}

#[test]
fn a_database_held_open_by_the_server_is_read_with_its_log_and_left_unchanged() {
    let (directory, path) = installation();
    let store = storage::open(directory.path()).unwrap();
    // A committed row that is still only in the log.
    let writer = Connection::open(&path).unwrap();
    writer
        .execute_batch("UPDATE schema_migrations SET applied_at = 'from the log'")
        .unwrap();
    // Read while connections are open: acceptable only for a throwaway fixture.
    let before = bytes(&path);
    assert!(!before.1.is_empty());

    assert_eq!(outcome(&path), Outcome::NoProblems);
    assert_eq!(bytes(&path), before);
    drop((writer, store));
}

#[test]
fn the_log_is_part_of_what_is_checked() {
    let (_directory, path) = installation();
    let writer = Connection::open(&path).unwrap();
    writer
        .execute_batch("CREATE TABLE extra (x INTEGER) STRICT")
        .unwrap();
    assert_eq!(
        outcome(&path),
        Outcome::ProblemsFound(Problem::Unrecognised)
    );
}

#[test]
fn each_kind_of_fault_is_told_apart_and_nothing_is_repaired() {
    for (sql, problem) in [
        ("PRAGMA application_id = 1", Problem::Unrecognised),
        (
            "UPDATE schema_migrations SET sql = 'edited'",
            Problem::Unrecognised,
        ),
        (
            "INSERT INTO schema_migrations VALUES (9, 'later', 'sql', 'now')",
            Problem::Unrecognised,
        ),
        ("DROP TABLE schema_migrations", Problem::Unrecognised),
        ("CREATE TABLE extra (x INTEGER)", Problem::Unrecognised),
        (
            "PRAGMA foreign_keys = OFF;
             CREATE TABLE parent (id INTEGER PRIMARY KEY);
             CREATE TABLE child (parent INTEGER REFERENCES parent (id));
             INSERT INTO child VALUES (7);",
            Problem::ForeignKey,
        ),
    ] {
        let (_directory, path) = installation();
        alter(&path, sql);
        let before = bytes(&path);
        assert_eq!(outcome(&path), Outcome::ProblemsFound(problem), "{sql}");
        assert_eq!(bytes(&path), before, "{sql}");
    }
}

#[test]
fn a_damaged_page_and_a_file_that_is_no_database_are_reported_as_damage() {
    let (_directory, path) = installation();
    let mut content = fs::read(&path).unwrap();
    let page = usize::from(u16::from_be_bytes([content[16], content[17]]));
    content[page..page * 2].fill(0xff);
    fs::write(&path, &content).unwrap();
    assert_eq!(outcome(&path), Outcome::ProblemsFound(Problem::Damaged));
    assert_eq!(fs::read(&path).unwrap(), content);

    fs::write(&path, vec![b'x'; 4096]).unwrap();
    assert_eq!(outcome(&path), Outcome::ProblemsFound(Problem::Damaged));
}

#[test]
fn a_missing_database_is_not_created() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join(DATABASE_FILE);
    assert_eq!(outcome(&path), Outcome::CouldNotCheck);
    assert_eq!(fs::read_dir(directory.path()).unwrap().count(), 0);
}

#[test]
fn a_database_locked_by_another_writer_gives_up_after_the_busy_timeout() {
    let (_directory, path) = installation();
    // In rollback mode an exclusive lock shuts readers out.
    let holder = Connection::open(&path).unwrap();
    holder
        .execute_batch("PRAGMA locking_mode = EXCLUSIVE; BEGIN EXCLUSIVE;")
        .unwrap();
    let started = std::time::Instant::now();
    assert_eq!(outcome(&path), Outcome::CouldNotCheck);
    assert!(started.elapsed() < Duration::from_secs(10));
}

/// Enough rows that the check takes many times the progress interval.
fn large() -> (tempfile::TempDir, std::path::PathBuf) {
    let (directory, path) = installation();
    alter(
        &path,
        "CREATE TABLE extra (x INTEGER PRIMARY KEY, y TEXT UNIQUE);
         WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 20000)
         INSERT INTO extra SELECT i, hex(randomblob(16)) FROM n;",
    );
    (directory, path)
}

#[test]
fn a_stop_during_the_check_interrupts_sqlite_and_is_never_reported_as_a_result() {
    let (_directory, path) = large();
    // The extra table is a fault, found only if the integrity check is allowed to end.
    assert_eq!(
        outcome(&path),
        Outcome::ProblemsFound(Problem::Unrecognised)
    );
    // The first look is made before SQLite is opened; this one is several steps in.
    let Err(Invalid::Sqlite(error)) = read(&path, MIGRATIONS, &Stop::cancelled_after(3)) else {
        panic!("not interrupted");
    };
    assert_eq!(
        error.sqlite_error_code(),
        Some(ErrorCode::OperationInterrupted),
        "{error}"
    );
    assert_eq!(
        check_live(&path, &Stop::cancelled_after(3)),
        Outcome::Cancelled
    );
    // A deadline already passed is seen before anything is opened.
    assert_eq!(
        check_live(&path, &Stop::new(Duration::ZERO)),
        Outcome::TimedOut
    );
}

#[test]
fn a_cancelled_check_does_not_open_anything() {
    let directory = tempfile::tempdir().unwrap();
    let stop = Stop::new(Duration::from_secs(30));
    stop.cancel();
    let path = directory.path().join(DATABASE_FILE);
    assert_eq!(check_live(&path, &stop), Outcome::Cancelled);
}
