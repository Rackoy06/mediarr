//! Storage tests on temporary directories only.

use super::*;
use std::collections::BTreeMap;

const ADD_TABLE: Migration = Migration {
    version: 2,
    name: "example",
    sql: "CREATE TABLE example (id INTEGER PRIMARY KEY) STRICT;",
};
const FAILS_HALFWAY: Migration = Migration {
    version: 2,
    name: "broken",
    sql: "CREATE TABLE example (id INTEGER PRIMARY KEY); INSERT INTO missing VALUES (1);",
};

/// Version 1 followed by a test migration.
fn upgraded(second: Migration) -> Vec<Migration> {
    vec![MIGRATIONS[0], second]
}

fn initialized() -> tempfile::TempDir {
    let directory = tempfile::tempdir().unwrap();
    init(directory.path()).unwrap();
    directory
}

/// A database as the first schema left it, for upgrade tests.
fn version_one() -> tempfile::TempDir {
    let directory = tempfile::tempdir().unwrap();
    init_with(directory.path(), &MIGRATIONS[..1]).unwrap();
    directory
}

fn raw(directory: &Path) -> Connection {
    Connection::open(directory.join(DATABASE_FILE)).unwrap()
}

/// Every file except the lock, by relative name.
fn snapshot(root: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut files = BTreeMap::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(directory) = pending.pop() {
        for item in fs::read_dir(directory).unwrap() {
            let path = item.unwrap().path();
            let name = path.strip_prefix(root).unwrap().display().to_string();
            if path.is_dir() {
                files.insert(format!("{name}/"), Vec::new());
                pending.push(path);
            } else if name != LOCK_FILE {
                files.insert(name, fs::read(path).unwrap());
            }
        }
    }
    files
}

fn backups(directory: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(directory.join(BACKUP_DIR)) else {
        return Vec::new();
    };
    entries.map(|item| item.unwrap().path()).collect()
}

fn version_of(directory: &Path) -> u32 {
    let copy = tempfile::tempdir().unwrap();
    let database = directory.join(DATABASE_FILE);
    inspect_copy(copy.path(), &database, &upgraded(ADD_TABLE)).unwrap()
}

/// Copies an initialised database while a connection is open, as a crash would leave it.
fn crashed(change: &str) -> tempfile::TempDir {
    let source = initialized();
    let connection = raw(source.path());
    connection
        .execute_batch("PRAGMA journal_mode = WAL; PRAGMA wal_autocheckpoint = 0;")
        .unwrap();
    connection.execute_batch(change).unwrap();
    let target = tempfile::tempdir().unwrap();
    for name in ["mediarr.db", "mediarr.db-wal"] {
        copy_new(&source.path().join(name), &target.path().join(name)).unwrap();
    }
    assert!(
        fs::metadata(target.path().join("mediarr.db-wal"))
            .unwrap()
            .len()
            > 32
    );
    target
}

/// Expects `open` to fail and every byte in the directory to be left alone.
fn rejected(directory: &Path, migrations: &[Migration]) -> StorageError {
    let before = snapshot(directory);
    let error = open_with(directory, migrations).err().unwrap();
    assert_eq!(snapshot(directory), before, "files changed after: {error}");
    error
}

#[test]
fn init_creates_only_the_database_and_lock_and_reopens() {
    let directory = initialized();
    let names: Vec<_> = snapshot(directory.path()).into_keys().collect();
    assert_eq!(names, [DATABASE_FILE]);
    for _ in 0..2 {
        assert!(open(directory.path()).unwrap().upgrade_backup.is_none());
    }
    let names: Vec<_> = snapshot(directory.path()).into_keys().collect();
    assert_eq!(names, [DATABASE_FILE]);
    let rows = history(&raw(directory.path())).unwrap();
    assert_eq!(rows.len(), MIGRATIONS.len());
    for (row, migration) in rows.iter().zip(MIGRATIONS) {
        assert_eq!(row.2, normalized(migration.sql));
    }
}

#[test]
fn open_never_creates_a_database() {
    let directory = tempfile::tempdir().unwrap();
    assert!(matches!(
        rejected(directory.path(), MIGRATIONS),
        StorageError::NotInitialized
    ));
    assert!(!directory.path().join(DATABASE_FILE).exists());
}

#[test]
fn init_refuses_to_replace_anything() {
    for existing in [
        "mediarr.db",
        "mediarr.db-wal",
        "mediarr.db-shm",
        "mediarr.db-journal",
        "backups/old.db",
    ] {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join(existing);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, "keep").unwrap();
        let before = snapshot(directory.path());
        assert!(
            matches!(init(directory.path()), Err(StorageError::AlreadyExists(_))),
            "{existing}"
        );
        assert_eq!(snapshot(directory.path()), before);
    }
}

#[test]
fn one_process_at_a_time() {
    let directory = initialized();
    let store = open(directory.path()).unwrap();
    assert!(matches!(open(directory.path()), Err(StorageError::InUse)));
    assert!(matches!(init(directory.path()), Err(StorageError::InUse)));
    drop(store);
    open(directory.path()).unwrap();
}

#[test]
fn unrecognized_and_newer_databases_are_left_alone() {
    type Expected = fn(&StorageError) -> bool;
    let cases: [(&str, Expected); 5] = [
        ("PRAGMA application_id = 0", |e| {
            matches!(e, StorageError::Unrecognized(_))
        }),
        ("UPDATE schema_migrations SET sql = 'edited'", |e| {
            matches!(e, StorageError::Unrecognized(_))
        }),
        ("DELETE FROM schema_migrations", |e| {
            matches!(e, StorageError::Unrecognized(_))
        }),
        ("CREATE TABLE stranger (x)", |e| {
            matches!(e, StorageError::Unrecognized(_))
        }),
        (
            "INSERT INTO schema_migrations VALUES (9, 'future', 'sql', 'now')",
            |e| matches!(e, StorageError::TooNew { found: 9, .. }),
        ),
    ];
    for (change, expected) in cases {
        let directory = initialized();
        raw(directory.path()).execute_batch(change).unwrap();
        let error = rejected(directory.path(), MIGRATIONS);
        assert!(expected(&error), "{change}: {error}");
    }
}

#[test]
fn damaged_and_unsupported_files_are_left_alone() {
    type Damage = fn(&Path);
    let cases: [(&str, Damage); 8] = [
        ("empty database", |d| {
            fs::write(d.join(DATABASE_FILE), "").unwrap()
        }),
        ("not a database", |d| {
            fs::write(d.join(DATABASE_FILE), [7; 8192]).unwrap();
        }),
        ("damaged table page", |d| {
            let mut bytes = fs::read(d.join(DATABASE_FILE)).unwrap();
            bytes[4096..4200].fill(0xff);
            fs::write(d.join(DATABASE_FILE), bytes).unwrap();
        }),
        ("truncated", |d| {
            let bytes = fs::read(d.join(DATABASE_FILE)).unwrap();
            fs::write(d.join(DATABASE_FILE), &bytes[..4096]).unwrap();
        }),
        ("bytes that are not a log", |d| {
            fs::write(d.join("mediarr.db-wal"), [1; 4096]).unwrap();
        }),
        ("rollback journal", |d| {
            fs::write(d.join("mediarr.db-journal"), "journal").unwrap();
        }),
        ("log without database", |d| {
            fs::rename(d.join(DATABASE_FILE), d.join("mediarr.db-wal")).unwrap();
        }),
        ("directory as log", |d| {
            fs::create_dir(d.join("mediarr.db-wal")).unwrap();
        }),
    ];
    for (label, damage) in cases {
        let directory = initialized();
        damage(directory.path());
        let error = rejected(directory.path(), MIGRATIONS);
        assert!(
            matches!(
                error,
                StorageError::Unrecognized(_)
                    | StorageError::Damaged(_)
                    | StorageError::UnsupportedLayout(_)
                    | StorageError::UnrecoveredLog
            ),
            "{label}: {error}"
        );
    }
}

#[cfg(unix)]
#[test]
fn symbolic_and_hard_links_are_rejected() {
    for name in [DATABASE_FILE, "mediarr.db-wal", "mediarr.db-shm", LOCK_FILE] {
        for hard in [false, true] {
            let elsewhere = initialized();
            let target = elsewhere.path().join(DATABASE_FILE);
            let directory = initialized();
            let path = directory.path().join(name);
            let _ = fs::remove_file(&path);
            if hard {
                fs::hard_link(&target, &path).unwrap();
            } else {
                std::os::unix::fs::symlink(&target, &path).unwrap();
            }
            assert!(
                matches!(
                    open(directory.path()),
                    Err(StorageError::UnsupportedLayout(_))
                ),
                "{name}, hard link: {hard}"
            );
        }
    }
}

fn applied_at(directory: &Path) -> String {
    raw(directory)
        .query_row("SELECT applied_at FROM schema_migrations", [], |row| {
            row.get(0)
        })
        .unwrap()
}

#[test]
fn a_log_with_committed_data_is_refused_and_kept() {
    let directory = crashed("UPDATE schema_migrations SET applied_at = 'from the log'");
    let error = rejected(directory.path(), MIGRATIONS);
    assert!(matches!(error, StorageError::UnrecoveredLog), "{error}");
    recover(directory.path()).unwrap();
    drop(open(directory.path()).unwrap());
    assert_eq!(applied_at(directory.path()), "from the log");
}

#[test]
fn a_damaged_log_that_sqlite_would_silently_truncate_is_refused_and_kept() {
    let directory = crashed(
        "UPDATE schema_migrations SET applied_at = 'first'; \
         UPDATE schema_migrations SET applied_at = 'second';",
    );
    let log = directory.path().join("mediarr.db-wal");
    let mut bytes = fs::read(&log).unwrap();
    // The header stays valid; only the newest entry is damaged.
    *bytes.last_mut().unwrap() ^= 0xff;
    fs::write(&log, bytes).unwrap();

    // Shows the hazard: SQLite drops the newest commit and still passes its checks.
    let copy = tempfile::tempdir().unwrap();
    for name in ["mediarr.db", "mediarr.db-wal"] {
        copy_new(&directory.path().join(name), &copy.path().join(name)).unwrap();
    }
    assert_eq!(applied_at(copy.path()), "first");
    assert!(inspect(&copy.path().join(DATABASE_FILE), MIGRATIONS).is_ok());

    let error = rejected(directory.path(), MIGRATIONS);
    assert!(matches!(error, StorageError::UnrecoveredLog), "{error}");
}

#[test]
fn a_migration_interrupted_before_commit_is_refused_until_recovered() {
    // A one-page cache forces uncommitted pages into the log before the copy.
    let directory = crashed(
        "PRAGMA cache_size = 1; BEGIN; CREATE TABLE example (x); \
         INSERT INTO example VALUES (zeroblob(100000));",
    );
    rejected(directory.path(), MIGRATIONS);
    recover(directory.path()).unwrap();
    assert!(looked_at(directory.path()).is_clean());
}

#[test]
fn an_upgrade_leaves_the_log_empty_while_the_database_is_open() {
    let directory = version_one();
    let store = open_with(directory.path(), &upgraded(ADD_TABLE)).unwrap();
    let log = directory.path().join("mediarr.db-wal");
    assert_eq!(fs::metadata(log).map_or(0, |found| found.len()), 0);
    drop(store);
}

#[test]
fn publishing_never_replaces_an_existing_file() {
    let directory = tempfile::tempdir().unwrap();
    let finished = directory.path().join("finished");
    let taken = directory.path().join("taken");
    fs::write(&finished, "new").unwrap();
    fs::write(&taken, "keep").unwrap();
    let error = publish(&finished, &taken).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
    assert_eq!(fs::read(&taken).unwrap(), b"keep");
    assert_eq!(fs::read(&finished).unwrap(), b"new");

    fs::write(directory.path().join("b-0.db"), "keep").unwrap();
    let name = publish_backup(&finished, directory.path(), "b").unwrap();
    assert_eq!(name, "b-1.db");
    assert_eq!(fs::read(directory.path().join("b-0.db")).unwrap(), b"keep");
    assert_eq!(fs::read(directory.path().join(name)).unwrap(), b"new");
    assert!(!finished.exists());
}

#[test]
fn an_upgrade_keeps_a_restorable_backup() {
    let directory = version_one();
    raw(directory.path())
        .execute_batch("UPDATE schema_migrations SET applied_at = 'before upgrade'")
        .unwrap();
    let store = open_with(directory.path(), &upgraded(ADD_TABLE)).unwrap();
    let name = store.upgrade_backup.clone().unwrap();
    drop(store);
    assert_eq!(version_of(directory.path()), 2);
    assert_eq!(
        backups(directory.path()),
        [directory.path().join(BACKUP_DIR).join(&name)]
    );

    // Restoring is copying the backup into place.
    let restored = tempfile::tempdir().unwrap();
    fs::copy(
        directory.path().join(BACKUP_DIR).join(&name),
        restored.path().join(DATABASE_FILE),
    )
    .unwrap();
    open(restored.path()).unwrap();
    assert_eq!(applied_at(restored.path()), "before upgrade");

    // No upgrade, no new backup.
    drop(open_with(directory.path(), &upgraded(ADD_TABLE)).unwrap());
    assert_eq!(backups(directory.path()).len(), 1);
}

#[test]
fn a_failed_migration_rolls_back_and_retries_keep_every_backup() {
    let directory = version_one();
    for attempt in 1..=2 {
        let error = open_with(directory.path(), &upgraded(FAILS_HALFWAY))
            .err()
            .unwrap();
        assert!(matches!(error, StorageError::Database(..)), "{error}");
        assert_eq!(version_of(directory.path()), 1);
        assert_eq!(backups(directory.path()).len(), attempt);
    }
    assert!(open_with(directory.path(), &MIGRATIONS[..1]).is_ok());
}

#[test]
fn a_failed_backup_prevents_the_upgrade_and_changes_nothing() {
    let directory = version_one();
    fs::write(directory.path().join(BACKUP_DIR), "in the way").unwrap();
    let error = rejected(directory.path(), &upgraded(ADD_TABLE));
    assert!(matches!(error, StorageError::Backup(_)), "{error}");
}

#[test]
fn a_read_only_database_is_reported() {
    let directory = initialized();
    let database = directory.path().join(DATABASE_FILE);
    let original = fs::metadata(&database).unwrap().permissions();
    let mut read_only = original.clone();
    read_only.set_readonly(true);
    fs::set_permissions(&database, read_only).unwrap();
    // A privileged user can write regardless, which would make this meaningless.
    let writable_anyway = fs::File::options().write(true).open(&database).is_ok();
    let result = open(directory.path());
    fs::set_permissions(&database, original).unwrap();
    assert!(!writable_anyway, "run this test as an unprivileged user");
    assert!(matches!(result, Err(StorageError::ReadOnly)));
}

#[test]
fn inspection_does_not_promise_that_a_start_will_succeed() {
    let directory = initialized();
    let database = directory.path().join(DATABASE_FILE);
    let original = fs::metadata(&database).unwrap().permissions();
    let mut read_only = original.clone();
    read_only.set_readonly(true);
    fs::set_permissions(&database, read_only).unwrap();
    let writable_anyway = fs::File::options().write(true).open(&database).is_ok();
    let found = inspect_offline(directory.path());
    let started = open(directory.path());
    fs::set_permissions(&database, original).unwrap();
    assert!(!writable_anyway, "run this test as an unprivileged user");
    assert!(found.unwrap().is_clean());
    assert!(matches!(started, Err(StorageError::ReadOnly)));
}

#[test]
fn messages_do_not_contain_the_directory() {
    let directory = tempfile::Builder::new()
        .prefix("hunter2-")
        .tempdir()
        .unwrap();
    fs::write(directory.path().join(DATABASE_FILE), [7; 4096]).unwrap();
    let message = open(directory.path()).err().unwrap().to_string();
    assert!(!message.contains("hunter2"), "{message}");
}

#[test]
fn a_backup_that_fails_verification_is_not_kept() {
    let directory = initialized();
    let source = directory.path().join(DATABASE_FILE);
    let before = fs::read(&source).unwrap();
    // A file Mediarr did not make, whatever it is called, is not its to remove.
    let stranger = directory.path().join("backups/mediarr-v1-0-0.db.partial");
    fs::create_dir(directory.path().join(BACKUP_DIR)).unwrap();
    fs::write(&stranger, "keep").unwrap();
    // Claiming the wrong source version makes the written backup fail its check.
    let error = back_up(directory.path(), &source, 9, MIGRATIONS)
        .err()
        .unwrap();
    assert!(matches!(error, StorageError::Damaged(_)), "{error}");
    assert_eq!(backups(directory.path()), std::slice::from_ref(&stranger));
    assert_eq!(fs::read(&stranger).unwrap(), b"keep");
    assert_eq!(fs::read(&source).unwrap(), before);
}

/// Inspects, and expects no byte in the directory to change.
fn looked_at(directory: &Path) -> Inspection {
    let before = snapshot(directory);
    let found = inspect_offline(directory).unwrap();
    assert_eq!(snapshot(directory), before);
    found
}

fn saved_files(directory: &Path) -> Vec<Vec<u8>> {
    ["mediarr.db", "mediarr.db-wal"]
        .map(|name| fs::read(directory.join(name)).unwrap())
        .into()
}

/// Three separate commits, each acknowledged before the copy was taken.
fn three_commits() -> tempfile::TempDir {
    crashed(
        "UPDATE schema_migrations SET applied_at = 'one'; \
         UPDATE schema_migrations SET applied_at = 'two'; \
         UPDATE schema_migrations SET applied_at = 'three';",
    )
}

#[test]
fn inspection_reports_without_changing_anything() {
    let clean = looked_at(initialized().path());
    assert!(clean.is_clean(), "{clean}");

    let found = looked_at(three_commits().path());
    assert!(!found.is_clean());
    assert_eq!((found.frames_used, found.frames_in_file), (Some(3), 3));
    let report = found.to_string();
    assert!(report.contains("passed"), "{report}");
    assert!(
        report.contains("does not show whether commits are missing"),
        "{report}"
    );
}

#[test]
fn a_consistent_but_incomplete_log_is_never_called_complete() {
    let directory = three_commits();
    let log = directory.path().join("mediarr.db-wal");
    let mut bytes = fs::read(&log).unwrap();
    // Damage in the first commit costs all three, and every check still passes.
    bytes[32 + 100] ^= 0xff;
    fs::write(&log, bytes).unwrap();
    let originals = saved_files(directory.path());

    let found = looked_at(directory.path());
    assert_eq!(found.frames_used, Some(0), "{found}");
    assert!(found.checks.is_ok(), "{found}");
    rejected(directory.path(), MIGRATIONS);

    let saved = recover(directory.path()).unwrap();
    assert_eq!(saved_files(&directory.path().join(saved)), originals);
    assert_ne!(applied_at(directory.path()), "three");
}

#[test]
fn recovery_keeps_every_acknowledged_commit_and_the_original_bytes() {
    let directory = three_commits();
    let originals = saved_files(directory.path());
    let saved = recover(directory.path()).unwrap();
    let set = directory.path().join(&saved);
    assert_eq!(saved_files(&set), originals);
    assert!(set.join("complete").is_file());
    drop(open(directory.path()).unwrap());
    assert_eq!(applied_at(directory.path()), "three");
    assert!(matches!(
        recover(directory.path()),
        Err(StorageError::NothingToRecover)
    ));
    assert_eq!(saved_files(&set), originals);
}

#[test]
fn recovery_can_be_repeated_after_stopping_partway_through_writing() {
    let directory = three_commits();
    // Finish on a copy, then give the original half of the result, keeping its log.
    let finished = tempfile::tempdir().unwrap();
    for name in ["mediarr.db", "mediarr.db-wal"] {
        copy_new(&directory.path().join(name), &finished.path().join(name)).unwrap();
    }
    checkpoint(&raw(finished.path())).unwrap();
    let database = directory.path().join(DATABASE_FILE);
    let mut partial = fs::read(&database).unwrap();
    let new = fs::read(finished.path().join(DATABASE_FILE)).unwrap();
    let half = new.len() / 2;
    partial[..half].copy_from_slice(&new[..half]);
    fs::write(&database, partial).unwrap();

    recover(directory.path()).unwrap();
    assert_eq!(applied_at(directory.path()), "three");
}

#[test]
fn nothing_is_recovered_unless_the_originals_can_be_saved() {
    let directory = three_commits();
    fs::write(directory.path().join(RECOVERY_DIR), "in the way").unwrap();
    let before = snapshot(directory.path());
    let error = recover(directory.path()).unwrap_err();
    assert!(matches!(error, StorageError::Preserve(_)), "{error}");
    assert_eq!(snapshot(directory.path()), before);
}

#[test]
fn a_copy_that_fails_checks_is_neither_recovered_nor_saved() {
    let directory = crashed("UPDATE schema_migrations SET sql = 'edited'");
    let before = snapshot(directory.path());
    assert!(looked_at(directory.path()).checks.is_err());
    let error = recover(directory.path()).unwrap_err();
    assert!(matches!(error, StorageError::Unrecognized(_)), "{error}");
    assert_eq!(snapshot(directory.path()), before);
}

#[test]
fn saved_sets_are_never_replaced() {
    let directory = three_commits();
    let earlier = directory.path().join(RECOVERY_DIR).join("s-0");
    fs::create_dir_all(&earlier).unwrap();
    fs::write(earlier.join(DATABASE_FILE), "keep").unwrap();

    let first = recovery::preserve(directory.path(), "s").unwrap();
    let second = recovery::preserve(directory.path(), "s").unwrap();
    assert_eq!([first, second], ["recovery/s-1", "recovery/s-2"]);
    assert_eq!(fs::read(earlier.join(DATABASE_FILE)).unwrap(), b"keep");
    assert!(!earlier.join("complete").exists());
}

#[test]
fn copies_are_compared_byte_for_byte() {
    let directory = tempfile::tempdir().unwrap();
    let [a, b] = ["a", "b"].map(|name| directory.path().join(name));
    let original = vec![5; 20_000];
    fs::write(&a, &original).unwrap();
    for (bytes, expected) in [
        (original.clone(), true),
        (original[..19_999].to_vec(), false),
        ([&original[..19_999], &[6]].concat(), false),
        ([&original[..], &[5]].concat(), false),
    ] {
        fs::write(&b, bytes).unwrap();
        assert_eq!(recovery::same_contents(&a, &b).unwrap(), expected);
    }
}

#[test]
fn init_refuses_to_start_over_beside_saved_sets() {
    let directory = tempfile::tempdir().unwrap();
    fs::create_dir_all(directory.path().join(RECOVERY_DIR).join("s-0")).unwrap();
    assert!(matches!(
        init(directory.path()),
        Err(StorageError::AlreadyExists(_))
    ));
}

#[cfg(unix)]
#[test]
fn a_linked_recovery_directory_is_refused() {
    let directory = three_commits();
    let elsewhere = tempfile::tempdir().unwrap();
    std::os::unix::fs::symlink(elsewhere.path(), directory.path().join(RECOVERY_DIR)).unwrap();
    assert!(matches!(
        recover(directory.path()),
        Err(StorageError::Preserve(_))
    ));
    assert_eq!(fs::read_dir(elsewhere.path()).unwrap().count(), 0);
}

/// The names of the accounts in an installation.
fn accounts_of(directory: &Path) -> Vec<String> {
    raw(directory)
        .prepare("SELECT username FROM users")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

fn log_bytes(directory: &Path) -> u64 {
    fs::metadata(directory.join("mediarr.db-wal")).map_or(0, |log| log.len())
}

/// Copies the database and log while they are in use, as a crash would leave them.
fn as_crashed(directory: &Path) -> tempfile::TempDir {
    let target = tempfile::tempdir().unwrap();
    for name in ["mediarr.db", "mediarr.db-wal"] {
        copy_new(&directory.join(name), &target.path().join(name)).unwrap();
    }
    target
}

#[test]
fn the_first_account_is_the_only_one_and_leaves_the_log_empty() {
    let directory = initialized();
    let mut store = open(directory.path()).unwrap();
    assert!(!store.has_account().unwrap());
    store.create_first_account("first", "hash").unwrap();
    assert!(store.has_account().unwrap());
    assert_eq!(log_bytes(directory.path()), 0);
    let second = store.create_first_account("second", "hash");
    assert!(matches!(second, Err(CreateError::Exists)), "{second:?}");
    assert_eq!(accounts_of(directory.path()), ["first"]);
}

#[test]
fn a_failed_insert_creates_nothing() {
    let directory = initialized();
    let mut store = open(directory.path()).unwrap();
    store
        .connection
        .execute_batch(
            "CREATE TEMP TRIGGER refuse BEFORE INSERT ON users \
             BEGIN SELECT RAISE(ABORT, 'no'); END;",
        )
        .unwrap();
    let error = store.create_first_account("first", "hash");
    assert!(
        matches!(error, Err(CreateError::NotCreated(_))),
        "{error:?}"
    );
    assert!(!store.has_account().unwrap());
}

#[test]
fn a_full_database_leaves_no_partial_account() {
    let directory = initialized();
    let mut store = open(directory.path()).unwrap();
    let pages: i64 = store
        .connection
        .query_row("PRAGMA page_count", [], |row| row.get(0))
        .unwrap();
    store
        .connection
        .query_row(&format!("PRAGMA max_page_count = {pages}"), [], |_| Ok(()))
        .unwrap();
    let error = store.create_first_account("first", &"h".repeat(100_000));
    assert!(
        matches!(error, Err(CreateError::NotCreated(_))),
        "{error:?}"
    );
    assert!(!store.has_account().unwrap());
}

#[test]
fn a_commit_that_reports_an_error_is_called_uncertain() {
    let directory = initialized();
    let mut store = open(directory.path()).unwrap();
    store.connection.commit_hook(Some(|| true)).unwrap();
    let error = store.create_first_account("first", "hash").unwrap_err();
    assert!(matches!(error, CreateError::Uncertain(_)), "{error}");
    assert!(error.to_string().contains("mediarr inspect"), "{error}");
}

#[test]
fn an_unfinished_checkpoint_is_not_reported_as_success() {
    let directory = initialized();
    let mut store = open(directory.path()).unwrap();
    // Another reader holding a snapshot keeps the log from being emptied.
    let reader = raw(directory.path());
    reader
        .execute_batch("BEGIN; SELECT count(*) FROM users;")
        .unwrap();
    let error = store.create_first_account("first", "hash").unwrap_err();
    assert!(matches!(error, CreateError::NotCheckpointed(_)), "{error}");

    // A crash now is refused, and recovery shows the account exists.
    let crashed = as_crashed(directory.path());
    let refused = rejected(crashed.path(), MIGRATIONS);
    assert!(matches!(refused, StorageError::UnrecoveredLog), "{refused}");
    recover(crashed.path()).unwrap();
    assert_eq!(accounts_of(crashed.path()), ["first"]);
}

/// A crash after the commit and before the checkpoint.
fn committed_in_the_log_only() -> tempfile::TempDir {
    let source = initialized();
    let connection = raw(source.path());
    connection
        .execute_batch(
            "PRAGMA wal_autocheckpoint = 0; \
             INSERT INTO users VALUES (1, 'first', 'hash', 'admin', 'now');",
        )
        .unwrap();
    as_crashed(source.path())
}

fn create_after_recovery(directory: &Path) -> Result<(), CreateError> {
    open(directory)
        .unwrap()
        .create_first_account("again", "hash")
}

#[test]
fn a_crash_before_the_commit_allows_creation_after_recovery() {
    let directory = crashed(
        "PRAGMA cache_size = 1; BEGIN; \
         INSERT INTO users VALUES (1, 'first', hex(zeroblob(100000)), 'admin', 'now');",
    );
    rejected(directory.path(), MIGRATIONS);
    recover(directory.path()).unwrap();
    create_after_recovery(directory.path()).unwrap();
    assert_eq!(accounts_of(directory.path()), ["again"]);
}

#[test]
fn a_crash_after_the_commit_keeps_the_account() {
    let directory = committed_in_the_log_only();
    rejected(directory.path(), MIGRATIONS);
    recover(directory.path()).unwrap();
    let again = create_after_recovery(directory.path());
    assert!(matches!(again, Err(CreateError::Exists)), "{again:?}");
    assert_eq!(accounts_of(directory.path()), ["first"]);
}

#[test]
fn a_damaged_log_can_lose_the_account_and_creation_runs_again() {
    let directory = committed_in_the_log_only();
    let log = directory.path().join("mediarr.db-wal");
    let mut bytes = fs::read(&log).unwrap();
    bytes[32 + 100] ^= 0xff;
    fs::write(&log, bytes).unwrap();
    rejected(directory.path(), MIGRATIONS);
    recover(directory.path()).unwrap();
    assert!(accounts_of(directory.path()).is_empty());
    create_after_recovery(directory.path()).unwrap();
}

#[test]
fn the_account_upgrade_is_backed_up_and_restoring_it_has_no_account() {
    let directory = version_one();
    let mut store = open(directory.path()).unwrap();
    let backup = store.upgrade_backup.clone().unwrap();
    store.create_first_account("first", "hash").unwrap();
    drop(store);

    let restored = tempfile::tempdir().unwrap();
    fs::copy(
        directory.path().join(BACKUP_DIR).join(backup),
        restored.path().join(DATABASE_FILE),
    )
    .unwrap();
    let store = open(restored.path()).unwrap();
    assert!(store.upgrade_backup.is_some());
    assert!(!store.has_account().unwrap());
}

#[cfg(unix)]
fn mode(path: &Path) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    fs::metadata(path).unwrap().permissions().mode() & 0o777
}

#[cfg(unix)]
#[test]
fn new_files_are_private_and_an_open_directory_is_refused() {
    use std::os::unix::fs::PermissionsExt;
    let directory = version_one();
    assert_eq!(mode(&directory.path().join(DATABASE_FILE)), 0o600);
    let mut store = open(directory.path()).unwrap();
    store.create_first_account("first", "hash").unwrap();
    for file in backups(directory.path()) {
        assert_eq!(mode(&file), 0o600);
    }
    drop(store);
    let crashed = committed_in_the_log_only();
    let saved = recovery::preserve(crashed.path(), "s").unwrap();
    for name in ["mediarr.db", "mediarr.db-wal"] {
        assert_eq!(mode(&crashed.path().join(&saved).join(name)), 0o600);
    }

    for (open_mode, expected) in [(0o700, true), (0o750, false), (0o701, false)] {
        fs::set_permissions(directory.path(), fs::Permissions::from_mode(open_mode)).unwrap();
        assert_eq!(
            open_private(directory.path()).is_ok(),
            expected,
            "{open_mode:o}"
        );
        assert_eq!(mode(directory.path()), open_mode);
    }
}

/// Expects the private open to refuse, naming the file, without changing or upgrading.
fn refused_as_shared(directory: &Path, rule: AccessRule, expected: &str) {
    let before = snapshot(directory);
    let error = open_checked(directory, MIGRATIONS, Some(rule), Upgrade::Allowed)
        .err()
        .unwrap();
    assert!(
        matches!(error, StorageError::NotPrivate(what) if what == expected),
        "{error}"
    );
    assert!(error.to_string().contains("chmod 600"), "{error}");
    assert_eq!(snapshot(directory), before);
}

/// Stands in for Unix permissions on every system: files of 7 bytes are shared.
fn seven_bytes_are_shared(found: &fs::Metadata) -> bool {
    found.is_dir() || found.len() != 7
}

#[test]
fn a_shared_side_file_stops_the_account_command_before_any_change() {
    for name in ["mediarr.db-wal", "mediarr.db-shm"] {
        let directory = version_one();
        fs::write(directory.path().join(name), "7 bytes").unwrap();
        refused_as_shared(directory.path(), seven_bytes_are_shared, name);
    }
    let directory = version_one();
    refused_as_shared(directory.path(), |found| found.is_dir(), DATABASE_FILE);
    refused_as_shared(
        directory.path(),
        |found| !found.is_dir(),
        "the configuration directory",
    );
    // With nothing shared, the same installation is upgraded as usual.
    let store = open_checked(
        directory.path(),
        MIGRATIONS,
        Some(|_| true),
        Upgrade::Allowed,
    )
    .unwrap();
    assert!(store.upgrade_backup.is_some());
}

#[cfg(unix)]
#[test]
fn an_older_readable_database_or_side_file_is_refused_and_left_as_it_is() {
    use std::os::unix::fs::PermissionsExt;
    for name in [DATABASE_FILE, "mediarr.db-wal", "mediarr.db-shm"] {
        let directory = version_one();
        fs::set_permissions(directory.path(), fs::Permissions::from_mode(0o700)).unwrap();
        let path = directory.path().join(name);
        if name != DATABASE_FILE {
            fs::write(&path, "").unwrap();
        }
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        refused_as_shared(directory.path(), owner_only, name);
        assert_eq!(mode(&path), 0o644);
    }
}

/// An installation whose administrator has the hash `old`.
fn with_account() -> tempfile::TempDir {
    let directory = initialized();
    open(directory.path())
        .unwrap()
        .create_first_account("first", "old")
        .unwrap();
    directory
}

fn account_rows(directory: &Path) -> Vec<(i64, String, String, String, String)> {
    raw(directory)
        .prepare("SELECT id, username, password_hash, role, created_at FROM users")
        .unwrap()
        .query_map([], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
            ))
        })
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

fn replace(store: &mut Store, hash: &str) -> Result<(), ChangeError> {
    let administrator = store.administrator()?;
    store.replace_password(&administrator, hash)
}

#[test]
fn replacing_a_password_changes_only_the_hash() {
    let directory = with_account();
    let mut expected = account_rows(directory.path());
    expected[0].2 = "new".to_owned();
    let mut store = open(directory.path()).unwrap();
    replace(&mut store, "new").unwrap();
    assert_eq!(log_bytes(directory.path()), 0);
    assert_eq!(account_rows(directory.path()), expected);
}

#[test]
fn a_failed_or_uncertain_replacement_is_reported_as_such() {
    let directory = with_account();
    let mut store = open(directory.path()).unwrap();
    store
        .connection
        .execute_batch(
            "CREATE TEMP TRIGGER refuse BEFORE UPDATE ON users \
             BEGIN SELECT RAISE(ABORT, 'no'); END;",
        )
        .unwrap();
    let error = replace(&mut store, "new").unwrap_err();
    assert!(matches!(error, ChangeError::NotChanged(_)), "{error}");

    store
        .connection
        .execute_batch("DROP TRIGGER temp.refuse;")
        .unwrap();
    store.connection.commit_hook(Some(|| true)).unwrap();
    let error = replace(&mut store, "new").unwrap_err();
    assert!(matches!(error, ChangeError::Uncertain(_)), "{error}");
    assert!(error.to_string().contains("mediarr inspect"), "{error}");
    drop(store);
    assert_eq!(account_rows(directory.path())[0].2, "old");
}

#[test]
fn a_replacement_left_in_the_log_is_not_success_and_damage_brings_back_the_old_one() {
    let directory = with_account();
    let mut store = open(directory.path()).unwrap();
    let reader = raw(directory.path());
    reader
        .execute_batch("BEGIN; SELECT count(*) FROM users;")
        .unwrap();
    let error = replace(&mut store, "new").unwrap_err();
    assert!(matches!(error, ChangeError::NotCheckpointed(_)), "{error}");

    let crashed = as_crashed(directory.path());
    rejected(crashed.path(), MIGRATIONS);
    let damaged = as_crashed(directory.path());
    recover(crashed.path()).unwrap();
    assert_eq!(account_rows(crashed.path())[0].2, "new");

    let log = damaged.path().join("mediarr.db-wal");
    let mut bytes = fs::read(&log).unwrap();
    bytes[32 + 100] ^= 0xff;
    fs::write(&log, bytes).unwrap();
    recover(damaged.path()).unwrap();
    assert_eq!(account_rows(damaged.path())[0].2, "old");
}

#[test]
fn accounts_that_changed_since_they_were_read_are_not_touched() {
    let directory = with_account();
    let mut store = open(directory.path()).unwrap();
    let administrator = store.administrator().unwrap();
    store
        .connection
        .execute_batch("UPDATE users SET username = 'other';")
        .unwrap();
    let error = store.replace_password(&administrator, "new").unwrap_err();
    assert!(matches!(error, ChangeError::UnexpectedAccounts), "{error}");
    assert_eq!(account_rows(directory.path())[0].2, "old");
}

#[test]
fn an_older_database_is_not_upgraded_by_a_command_that_refuses() {
    let directory = version_one();
    let before = snapshot(directory.path());
    let error = open_checked(
        directory.path(),
        MIGRATIONS,
        Some(|_| true),
        Upgrade::Refused,
    )
    .err()
    .unwrap();
    assert!(matches!(error, StorageError::NeedsStart), "{error}");
    assert_eq!(snapshot(directory.path()), before);
}

/// What `admin reset-password` opens with, on any system.
fn open_for_reset(directory: &Path) -> Result<Store, StorageError> {
    open_checked(directory, MIGRATIONS, Some(|_| true), Upgrade::Refused)
}

/// The write and read versions in the header: 1 is a rollback journal, 2 is a log.
fn journal_versions(directory: &Path) -> [u8; 2] {
    let header = read_start::<20>(&directory.join(DATABASE_FILE)).unwrap();
    [header[18], header[19]]
}

#[test]
fn opening_for_a_reset_and_doing_nothing_leaves_the_database_as_it_was() {
    let directory = with_account();
    let before = snapshot(directory.path());
    drop(open_for_reset(directory.path()).unwrap());
    assert_eq!(snapshot(directory.path()), before);
}

#[test]
fn a_rollback_mode_database_is_not_converted_until_an_ordinary_start() {
    let source = with_account();
    let directory = tempfile::tempdir().unwrap();
    let copy = directory.path().join(DATABASE_FILE);
    raw(source.path())
        .execute("VACUUM INTO ?1", [copy.to_str().unwrap()])
        .unwrap();
    assert_eq!(journal_versions(directory.path()), [1, 1]);
    let before = snapshot(directory.path());

    let error = open_for_reset(directory.path()).err().unwrap();
    assert!(matches!(error, StorageError::NeedsStart), "{error}");
    assert_eq!(snapshot(directory.path()), before);

    // Starting the server converts it, and the reset then works.
    drop(open(directory.path()).unwrap());
    assert_eq!(journal_versions(directory.path()), [2, 2]);
    let mut store = open_for_reset(directory.path()).unwrap();
    replace(&mut store, "new").unwrap();
    assert_eq!(account_rows(directory.path())[0].2, "new");
}

#[test]
fn an_opened_database_reports_the_newest_recorded_migration() {
    let directory = tempfile::tempdir().unwrap();
    init(directory.path()).unwrap();
    let store = open(directory.path()).unwrap();
    assert_eq!(store.schema_version, MIGRATIONS.last().unwrap().version);
}

#[test]
fn a_permission_error_says_what_to_check() {
    let denied = StorageError::Io("open the lock file", std::io::ErrorKind::PermissionDenied);
    let text = denied.to_string();
    assert!(text.contains("open the lock file"), "{text}");
    assert!(
        text.contains("can write to the configuration directory"),
        "{text}"
    );
    let other = StorageError::Io("open the lock file", std::io::ErrorKind::NotFound);
    assert!(!other.to_string().contains("can write"), "{other}");
}

/// A database and side file left open to others, as a NAS can leave them.
#[cfg(target_os = "linux")]
fn left_open() -> tempfile::TempDir {
    use std::os::unix::fs::PermissionsExt;
    let directory = initialized();
    let set = |path: &Path, mode| {
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
    };
    set(directory.path(), 0o770);
    set(&directory.path().join(DATABASE_FILE), 0o660);
    directory
}

#[cfg(target_os = "linux")]
#[test]
fn repair_closes_the_directory_and_database_to_others() {
    let directory = left_open();
    open_repaired(directory.path()).unwrap();
    assert_eq!(mode(directory.path()), 0o700);
    assert_eq!(mode(&directory.path().join(DATABASE_FILE)), 0o600);
}

#[cfg(target_os = "linux")]
#[test]
fn repair_does_not_make_a_read_only_database_writable() {
    use std::os::unix::fs::PermissionsExt;
    let directory = left_open();
    let database = directory.path().join(DATABASE_FILE);
    fs::set_permissions(&database, fs::Permissions::from_mode(0o440)).unwrap();
    let _ = open_repaired(directory.path());
    assert_eq!(mode(&database), 0o400);
}

#[cfg(target_os = "linux")]
#[test]
fn repair_that_is_denied_refuses_and_leaves_the_database() {
    let directory = left_open();
    let before = snapshot(directory.path());
    let denied: Chmod = |_, _| Err(io::ErrorKind::PermissionDenied.into());
    let error = open_repairing(
        directory.path(),
        MIGRATIONS,
        Some(owner_only),
        Upgrade::Allowed,
        Some(denied),
    )
    .err()
    .unwrap();
    assert!(matches!(error, StorageError::NotPrivate(_)), "{error}");
    assert_eq!(mode(&directory.path().join(DATABASE_FILE)), 0o660);
    assert_eq!(snapshot(directory.path()), before);
}

#[cfg(target_os = "linux")]
#[test]
fn repair_never_follows_or_changes_a_linked_file() {
    use std::os::unix::fs::PermissionsExt;
    for name in [DATABASE_FILE, "mediarr.db-wal", "mediarr.db-shm"] {
        for hard in [false, true] {
            let directory = left_open();
            let elsewhere = tempfile::tempdir().unwrap();
            let target = elsewhere.path().join("unrelated");
            fs::write(&target, "unrelated").unwrap();
            fs::set_permissions(&target, fs::Permissions::from_mode(0o644)).unwrap();
            let path = directory.path().join(name);
            if name == DATABASE_FILE {
                fs::remove_file(&path).unwrap();
            }
            if hard {
                fs::hard_link(&target, &path).unwrap();
            } else {
                std::os::unix::fs::symlink(&target, &path).unwrap();
            }
            assert!(open_repaired(directory.path()).is_err(), "{name} {hard}");
            assert_eq!(mode(&target), 0o644, "{name} {hard}");
            assert_eq!(fs::read_to_string(&target).unwrap(), "unrelated");
        }
    }
}

#[test]
fn an_installation_from_before_the_library_is_backed_up_and_keeps_its_account() {
    let directory = tempfile::tempdir().unwrap();
    init_with(directory.path(), &MIGRATIONS[..2]).unwrap();
    let mut before = open_with(directory.path(), &MIGRATIONS[..2]).unwrap();
    before.create_first_account("sam", "made-up-hash").unwrap();
    drop(before);
    let after = open_with(directory.path(), MIGRATIONS).unwrap();
    assert_eq!(after.schema_version, 3);
    assert!(after.has_account().unwrap());
    assert!(after.library_titles().unwrap().is_empty());
    let backup = after.upgrade_backup.clone().unwrap();
    drop(after);
    // The copy is the database as it was.
    let saved = directory.path().join(BACKUP_DIR).join(backup);
    assert_eq!(inspect(&saved, &MIGRATIONS[..2]).unwrap(), 2);
}
