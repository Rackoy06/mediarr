//! The SQLite database in the configuration directory.
//!
//! An existing database is never changed until a private copy of it has been validated.
//! Anything unexpected stops startup and leaves the files as they were, including a
//! write-ahead log with anything in it, which only the explicit commands in
//! [`recovery`] act on. This relies on exclusive access to a trusted
//! directory: the lock keeps other Mediarr processes out, but these checks are not
//! proof against another program changing files while Mediarr runs.

use std::{
    ffi::OsString,
    fmt, fs,
    io::{self, BufRead, Read, Write},
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use rusqlite::{Connection, MAIN_DB, OpenFlags, TransactionBehavior};

mod accounts;
mod check;
mod recovery;

pub use accounts::{Administrator, ChangeError, CreateError};
pub(crate) use check::check_live;
pub use recovery::{Inspection, RECOVERY_DIR, inspect_offline, recover};

pub const DATABASE_FILE: &str = "mediarr.db";
mod auto;
mod library;
pub use auto::{AutoState, AutoTitle};
pub use library::{TitleRow, UnitKey, UnitRow};

pub const LOCK_FILE: &str = "mediarr.lock";
pub const BACKUP_DIR: &str = "backups";
const SCRATCH_PREFIX: &str = ".inspect-";
const SCRATCH_BACKUP: &str = "backup.db";
/// Marks a SQLite file as Mediarr's ("MDAR").
const APPLICATION_ID: i32 = 0x4D44_4152;

/// Applied migrations are permanent: add a new one, never edit an old one.
#[derive(Debug, Clone, Copy)]
pub struct Migration {
    pub version: u32,
    pub name: &'static str,
    pub sql: &'static str,
}

pub const MIGRATIONS: &[Migration] = &[
    Migration {
        version: 1,
        name: "schema_migrations",
        sql: include_str!("../migrations/0001_schema_migrations.sql"),
    },
    Migration {
        version: 2,
        name: "users",
        sql: include_str!("../migrations/0002_users.sql"),
    },
    Migration {
        version: 3,
        name: "library",
        sql: include_str!("../migrations/0003_library.sql"),
    },
    Migration {
        version: 4,
        name: "automatic",
        sql: include_str!("../migrations/0004_automatic.sql"),
    },
];

/// Messages name files inside the configuration directory, never its path.
#[derive(Debug)]
pub enum StorageError {
    InUse,
    NotInitialized,
    AlreadyExists(&'static str),
    UnsupportedLayout(&'static str),
    UnrecoveredLog,
    NothingToRecover,
    NeedsStart,
    NotPrivate(&'static str),
    Preserve(Box<StorageError>),
    Interrupted {
        saved: String,
        cause: Box<StorageError>,
    },
    Unrecognized(&'static str),
    Damaged(String),
    TooNew {
        found: u32,
        supported: u32,
    },
    ReadOnly,
    Backup(Box<StorageError>),
    Io(&'static str, io::ErrorKind),
    Database(&'static str, String),
}

impl fmt::Display for StorageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        const KEEP: &str =
            "Nothing was changed. Keep all database files and see docs/DATABASE.md before acting.";
        match self {
            Self::InUse => write!(
                f,
                "Another Mediarr process is using this configuration directory."
            ),
            Self::NotInitialized => write!(
                f,
                "There is no {DATABASE_FILE} in the configuration directory. For a new installation run `mediarr init`. Otherwise check the path and any mount."
            ),
            Self::AlreadyExists(what) => write!(
                f,
                "Not initialising: {what} already exists in the configuration directory."
            ),
            Self::UnsupportedLayout(what) => {
                write!(f, "Unsupported database files: {what}. {KEEP}")
            }
            Self::UnrecoveredLog => write!(
                f,
                "mediarr.db-wal still holds data, usually after a crash or power cut. Mediarr does not recover it automatically, because it cannot tell whether the log is complete. {KEEP} With Mediarr stopped, `mediarr inspect` reports what it can see."
            ),
            Self::NothingToRecover => write!(
                f,
                "There is nothing to recover: the write-ahead log is empty or absent."
            ),
            Self::NeedsStart => write!(
                f,
                "{DATABASE_FILE} is from an older version or is a restored copy, and has to be prepared first. Start Mediarr once, stop it, and run this again."
            ),
            Self::Preserve(error) => write!(
                f,
                "Could not save the original database files, so nothing was recovered. {error}"
            ),
            Self::Interrupted { saved, cause } => write!(
                f,
                "Recovery did not finish. The original files are saved in {saved}. {cause}"
            ),
            Self::NotPrivate(what) => write!(
                f,
                "Other users can reach {what}, so no password will be stored. With Mediarr stopped, run chmod 700 on the configuration directory and chmod 600 on {DATABASE_FILE} and any mediarr.db-wal and mediarr.db-shm, then try again. In a container the directory is the folder mounted at /config; a TrueNAS access list can block the change. Removing MEDIARR_SIGNIN runs the status page meanwhile. The database was not changed."
            ),
            Self::Unrecognized(why) => write!(
                f,
                "{DATABASE_FILE} is not a database this version recognises: {why}. {KEEP}"
            ),
            Self::Damaged(why) => write!(f, "{DATABASE_FILE} appears damaged: {why}. {KEEP}"),
            Self::TooNew { found, supported } => write!(
                f,
                "{DATABASE_FILE} has schema version {found}, newer than the {supported} this version supports. Run the newer Mediarr. {KEEP}"
            ),
            Self::ReadOnly => write!(
                f,
                "{DATABASE_FILE} is read-only. Give Mediarr write access to the configuration directory."
            ),
            Self::Backup(error) => write!(
                f,
                "Could not make a verified backup, so the database was not upgraded. {error}"
            ),
            Self::Io(action, io::ErrorKind::PermissionDenied) => write!(
                f,
                "Could not {action}: permission denied. Check that the user running Mediarr can write to the configuration directory."
            ),
            Self::Io(action, kind) => write!(f, "Could not {action}: {kind}."),
            Self::Database(action, why) => write!(f, "Could not {action}: {why}."),
        }
    }
}

impl std::error::Error for StorageError {}

/// Keeps only SQLite's result code, because its messages can contain paths.
fn code(error: &rusqlite::Error) -> String {
    match error {
        rusqlite::Error::SqliteFailure(failure, _) => failure.to_string(),
        rusqlite::Error::SqlInputError { error, .. } => error.to_string(),
        _ => "unexpected database content".to_owned(),
    }
}

fn database(action: &'static str) -> impl Fn(rusqlite::Error) -> StorageError {
    move |error| StorageError::Database(action, code(&error))
}

fn file_error(action: &'static str) -> impl Fn(io::Error) -> StorageError {
    move |error| StorageError::Io(action, error.kind())
}

/// An open, validated database. Holds the directory lock until dropped.
pub struct Store {
    // Declared first so the connection closes before the lock is released.
    connection: Connection,
    lock: Arc<fs::File>,
    log: PathBuf,
    /// The database file this store has open.
    pub database: PathBuf,
    /// The newest migration recorded in the database when it was opened.
    pub schema_version: u32,
    /// File name of the backup made before upgrading, if an upgrade happened.
    pub upgrade_backup: Option<String>,
}

/// A share of a store's hold on the directory lock. The lock is released only when the
/// store and every lease have gone, or the process has ended.
pub struct Lease {
    _lock: Arc<fs::File>,
}

impl Store {
    /// For work that may still be reading when the store is dropped. It is the same lock,
    /// not a second one.
    pub fn lease(&self) -> Lease {
        Lease {
            _lock: Arc::clone(&self.lock),
        }
    }
}

/// Creates the database. Refuses if any database file or backup is already present.
pub fn init(directory: &Path) -> Result<(), StorageError> {
    init_with(directory, MIGRATIONS)
}

/// Validates and opens the existing database, upgrading it after a verified backup.
pub fn open(directory: &Path) -> Result<Store, StorageError> {
    open_with(directory, MIGRATIONS)
}

fn init_with(directory: &Path, migrations: &[Migration]) -> Result<(), StorageError> {
    let held = lock(directory)?;
    create(directory, migrations, &held)
}

/// [`init`] for a caller that already holds the lock of this directory.
pub(crate) fn init_locked(directory: &Path, held: &fs::File) -> Result<(), StorageError> {
    create(directory, MIGRATIONS, held)
}

/// Refuses a directory that holds anything a new database could replace or orphan.
pub(crate) fn refuse_existing(directory: &Path) -> Result<(), StorageError> {
    for (suffix, name) in [
        ("", DATABASE_FILE),
        ("-wal", "mediarr.db-wal"),
        ("-shm", "mediarr.db-shm"),
        ("-journal", "mediarr.db-journal"),
    ] {
        if entry(&sibling(&directory.join(DATABASE_FILE), suffix))?.is_some() {
            return Err(StorageError::AlreadyExists(name));
        }
    }
    for (name, unsupported, present) in [
        (
            BACKUP_DIR,
            "backups is a link or not a directory",
            "a backup in backups/",
        ),
        (
            RECOVERY_DIR,
            "recovery is a link or not a directory",
            "saved files in recovery/",
        ),
    ] {
        let path = directory.join(name);
        if check_directory(&path, unsupported)?
            && fs::read_dir(&path)
                .map_err(file_error("read the data directories"))?
                .next()
                .is_some()
        {
            return Err(StorageError::AlreadyExists(present));
        }
    }

    Ok(())
}

fn create(
    directory: &Path,
    migrations: &[Migration],
    _held: &fs::File,
) -> Result<(), StorageError> {
    refuse_existing(directory)?;

    // Built privately and hard-linked into place, so a crash cannot leave half a database.
    let scratch = Scratch::new(directory)?;
    let new = scratch.database();
    // Made first, so that SQLite keeps these permissions.
    new_private_file(&new).map_err(file_error("create the database"))?;
    let mut connection = Connection::open(&new).map_err(database("create the database"))?;
    connection
        .pragma_update(None, "application_id", APPLICATION_ID)
        .map_err(database("mark the database"))?;
    migrate(&mut connection, migrations)?;
    set_wal(&connection)?;
    connection
        .close()
        .map_err(|(_, error)| database("close the new database")(error))?;
    inspect_copy(directory, &new, migrations)?;
    sync_file(&new)?;
    publish(&new, &directory.join(DATABASE_FILE)).map_err(|error| {
        if error.kind() == io::ErrorKind::AlreadyExists {
            StorageError::AlreadyExists(DATABASE_FILE)
        } else {
            file_error("publish the database")(error)
        }
    })?;
    sync_directory(directory)
}

/// Gives a finished file its real name, failing if that name is taken. `rename` would
/// replace an existing file. This needs a file system with hard links.
fn publish(finished: &Path, name: &Path) -> io::Result<()> {
    fs::hard_link(finished, name)?;
    // The caller's scratch directory owns the other name, and drops it too if this fails.
    let _ = fs::remove_file(finished);
    Ok(())
}

fn open_with(directory: &Path, migrations: &[Migration]) -> Result<Store, StorageError> {
    open_checked(directory, migrations, None, Upgrade::Allowed)
}

/// Whether opening may change the database: back up and upgrade an older one, or move
/// one to the write-ahead log.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Upgrade {
    Allowed,
    Refused,
}

fn open_checked(
    directory: &Path,
    migrations: &[Migration],
    private: Option<AccessRule>,
    upgrade: Upgrade,
) -> Result<Store, StorageError> {
    open_repairing(directory, migrations, private, upgrade, None)
}

/// [`open_checked`], first repairing permissions under the same lock where asked to.
fn open_repairing(
    directory: &Path,
    migrations: &[Migration],
    private: Option<AccessRule>,
    upgrade: Upgrade,
    chmod: Option<Chmod>,
) -> Result<Store, StorageError> {
    let lock = lock(directory)?;
    if let Some(chmod) = chmod {
        // Nothing is touched in a directory laid out in a way that would be refused.
        check_layout(&directory.join(DATABASE_FILE))?;
        repair(directory, chmod);
    }
    if let Some(rule) = private {
        check_private(directory, rule)?;
    }
    let original = directory.join(DATABASE_FILE);
    if check_layout(&original)? > 0 {
        return Err(StorageError::UnrecoveredLog);
    }

    let scratch = Scratch::new(directory)?;
    let copy = scratch.database();
    copy_new(&original, &copy)?;
    let version = inspect(&copy, migrations)?;
    // Bytes 18 and 19 of the header are 2 for a write-ahead log. Setting that mode on
    // any other database, such as a `VACUUM INTO` copy, rewrites it.
    if upgrade == Upgrade::Refused && read_start::<20>(&copy)?[18..] != [2, 2] {
        return Err(StorageError::NeedsStart);
    }
    let pending = migrations.get(version as usize..).unwrap_or_default();
    let upgrade_backup = if pending.is_empty() {
        None
    } else if upgrade == Upgrade::Refused {
        return Err(StorageError::NeedsStart);
    } else {
        // Taken from the validated copy, so a failure leaves the original untouched.
        let name = back_up(directory, &copy, version, migrations)
            .map_err(|error| StorageError::Backup(Box::new(error)))?;
        Some(name)
    };
    drop(scratch);

    let flags = OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NOFOLLOW;
    let mut connection =
        Connection::open_with_flags(&original, flags).map_err(database("open the database"))?;
    if connection
        .is_readonly(MAIN_DB)
        .map_err(database("check the database"))?
    {
        return Err(StorageError::ReadOnly);
    }
    connection
        .busy_timeout(Duration::from_secs(5))
        .map_err(database("configure the database"))?;
    set_wal(&connection)?;
    connection
        .execute_batch("PRAGMA synchronous = FULL; PRAGMA foreign_keys = ON;")
        .map_err(database("configure the database"))?;
    migrate(&mut connection, pending)?;
    if !pending.is_empty() {
        // Leave the log empty, or a later crash would make the next start refuse it.
        checkpoint(&connection)?;
    }

    let schema_version = connection
        .query_row("SELECT max(version) FROM schema_migrations", [], |row| {
            row.get(0)
        })
        .map_err(database("read the schema version"))?;

    Ok(Store {
        schema_version,
        connection,
        lock: Arc::new(lock),
        log: sibling(&original, "-wal"),
        database: original,
        upgrade_backup,
    })
}

/// Makes the lock file, which must not exist yet, and takes the lock. Only a first start
/// uses this: whoever makes the file is the one that may make the database (ADR-016).
pub(crate) fn create_lock(directory: &Path) -> Result<fs::File, StorageError> {
    let file = fs::File::options()
        .read(true)
        .write(true)
        .create_new(true)
        .open(directory.join(LOCK_FILE))
        .map_err(|error| match error.kind() {
            io::ErrorKind::AlreadyExists => StorageError::InUse,
            _ => file_error("create the lock file")(error),
        })?;
    take(file)
}

fn take(file: fs::File) -> Result<fs::File, StorageError> {
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(fs::TryLockError::WouldBlock) => Err(StorageError::InUse),
        Err(fs::TryLockError::Error(error)) => Err(file_error("lock the directory")(error)),
    }
}

/// Takes the exclusive lock. The operating system releases it if the process dies.
pub(crate) fn lock(directory: &Path) -> Result<fs::File, StorageError> {
    let path = directory.join(LOCK_FILE);
    if entry(&path)?.is_some_and(|found| !is_unlinked_file(&found)) {
        return Err(StorageError::UnsupportedLayout(
            "mediarr.lock is a link or not a regular file",
        ));
    }
    let file = fs::File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
        .map_err(file_error("open the lock file"))?;
    take(file)
}

/// Describes a path without following links.
fn entry(path: &Path) -> Result<Option<fs::Metadata>, StorageError> {
    match fs::symlink_metadata(path) {
        Ok(found) => Ok(Some(found)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(file_error("examine the database files")(error)),
    }
}

fn sibling(path: &Path, suffix: &str) -> PathBuf {
    let mut name = OsString::from(path);
    name.push(suffix);
    name.into()
}

/// Rejects unsupported files, and returns how many bytes the write-ahead log holds.
fn check_layout(database: &Path) -> Result<u64, StorageError> {
    let found = entry(database)?;
    let wal = entry(&sibling(database, "-wal"))?;
    let shm = entry(&sibling(database, "-shm"))?;
    if entry(&sibling(database, "-journal"))?.is_some() {
        return Err(StorageError::UnsupportedLayout(
            "a rollback journal (mediarr.db-journal) is present",
        ));
    }
    let Some(found) = found else {
        return Err(if wal.is_some() || shm.is_some() {
            StorageError::UnsupportedLayout("write-ahead log files exist without mediarr.db")
        } else {
            StorageError::NotInitialized
        });
    };
    if [Some(&found), wal.as_ref(), shm.as_ref()]
        .into_iter()
        .flatten()
        .any(|file| !is_unlinked_file(file))
    {
        return Err(StorageError::UnsupportedLayout(
            "a database file is a link or not a regular file",
        ));
    }
    if found.len() < 100 || read_start::<16>(database)? != *b"SQLite format 3\0" {
        return Err(StorageError::Unrecognized("it is not a SQLite database"));
    }
    Ok(wal.map_or(0, |log| log.len()))
}

/// Symbolic links are rejected everywhere; extra hard links can only be seen on Unix.
pub(crate) fn is_unlinked_file(found: &fs::Metadata) -> bool {
    #[cfg(unix)]
    if std::os::unix::fs::MetadataExt::nlink(found) != 1 {
        return false;
    }
    found.is_file()
}

/// Returns whether a data directory exists, rejecting anything else by that name.
fn check_directory(path: &Path, unsupported: &'static str) -> Result<bool, StorageError> {
    match entry(path)? {
        None => Ok(false),
        Some(found) if found.is_dir() => Ok(true),
        Some(_) => Err(StorageError::UnsupportedLayout(unsupported)),
    }
}

fn read_start<const N: usize>(path: &Path) -> Result<[u8; N], StorageError> {
    let mut start = [0; N];
    fs::File::open(path)
        .and_then(|mut file| file.read_exact(&mut start))
        .map_err(file_error("read the database files"))?;
    Ok(start)
}

/// A new file that, on Unix, only its owner can read. It may come to hold password
/// hashes. On Windows it inherits the directory's access list.
pub(crate) fn new_private_file(path: &Path) -> io::Result<fs::File> {
    let mut options = fs::File::options();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let file = options.open(path)?;
    // A NAS access list can widen what was asked for. The file is this call's own and
    // still empty; where it cannot be narrowed, the caller's check says so.
    let _ = set_mode(&file, 0o600);
    Ok(file)
}

/// Like [`open`], for a command that will store a password hash. Under the lock, and
/// before anything is opened or upgraded, refuses unless only the owner can reach the
/// directory, the database and its side files. Changes no permissions. Windows access
/// lists are not checked.
pub fn open_private(directory: &Path) -> Result<Store, StorageError> {
    open_checked(directory, MIGRATIONS, Some(owner_only), Upgrade::Allowed)
}

/// Like [`open_private`], but refuses instead of upgrading or changing the journal mode,
/// for a command that must leave the database alone unless it succeeds.
pub fn open_private_current(directory: &Path) -> Result<Store, StorageError> {
    open_checked(directory, MIGRATIONS, Some(owner_only), Upgrade::Refused)
}

/// For the home network sign-in and the account commands (ADR-017): like [`open_private`],
/// but first removes group and other access from the directory, database and side files,
/// since a NAS can leave them open and its owner may have no shell. Refuses as before
/// where that does not work.
pub fn open_repaired(directory: &Path) -> Result<Store, StorageError> {
    let chmod = Some(set_mode as Chmod);
    open_repairing(
        directory,
        MIGRATIONS,
        Some(owner_only),
        Upgrade::Allowed,
        chmod,
    )
}

/// Like [`open_repaired`], but refuses instead of upgrading.
pub fn open_repaired_current(directory: &Path) -> Result<Store, StorageError> {
    let chmod = Some(set_mode as Chmod);
    open_repairing(
        directory,
        MIGRATIONS,
        Some(owner_only),
        Upgrade::Refused,
        chmod,
    )
}

/// Changes the mode of what an open handle refers to.
type Chmod = fn(&fs::File, u32) -> io::Result<()>;

fn set_mode(handle: &fs::File, mode: u32) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        handle.set_permissions(fs::Permissions::from_mode(mode))
    }
    #[cfg(not(unix))]
    {
        let _ = (handle, mode);
        Ok(())
    }
}

/// Closes only what it has opened without following a link and then found to be the
/// directory itself, or a regular file with one name in it. The kernel refuses another
/// user's files, as Mediarr does not run as root in its container. Best effort: the
/// caller's check decides whether it was enough.
#[cfg(target_os = "linux")]
fn repair(directory: &Path, chmod: Chmod) {
    use std::os::{
        fd::AsRawFd,
        unix::fs::{MetadataExt, OpenOptionsExt},
    };
    let open = |path: &Path, flags: i32| {
        fs::File::options()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | flags)
            .open(path)
    };
    // The owner's own bits stay as they are: nothing becomes writable that was not.
    let close = |handle: &fs::File, name: &str, expected: fn(&fs::Metadata) -> bool| {
        let Ok(found) = handle.metadata() else { return };
        if expected(&found) && !owner_only(&found) {
            match chmod(handle, found.mode() & 0o7700) {
                Ok(()) => tracing::info!(name, "closed to other users"),
                Err(error) => tracing::warn!(name, %error, "could not be closed to other users"),
            }
        }
    };
    let Ok(pinned) = open(directory, libc::O_DIRECTORY) else {
        return;
    };
    close(&pinned, "the configuration directory", fs::Metadata::is_dir);
    // The open directory itself, whatever its path names by now.
    let within = PathBuf::from(format!("/proc/self/fd/{}", pinned.as_raw_fd()));
    for name in [DATABASE_FILE, "mediarr.db-wal", "mediarr.db-shm"] {
        // Not waiting, should something else have that name.
        if let Ok(handle) = open(&within.join(name), libc::O_NONBLOCK) {
            close(&handle, name, |found| found.is_file() && found.nlink() == 1);
        }
    }
}

#[cfg(not(target_os = "linux"))]
fn repair(_: &Path, _: Chmod) {}

/// Says whether only the owner has access.
type AccessRule = fn(&fs::Metadata) -> bool;

pub(crate) fn owner_only(found: &fs::Metadata) -> bool {
    #[cfg(unix)]
    {
        std::os::unix::fs::PermissionsExt::mode(&found.permissions()) & 0o077 == 0
    }
    #[cfg(not(unix))]
    {
        let _ = found;
        true
    }
}

fn check_private(directory: &Path, rule: AccessRule) -> Result<(), StorageError> {
    let found = fs::metadata(directory).map_err(file_error("examine the directory"))?;
    if !rule(&found) {
        return Err(StorageError::NotPrivate("the configuration directory"));
    }
    let original = directory.join(DATABASE_FILE);
    for (suffix, name) in [
        ("", DATABASE_FILE),
        ("-wal", "mediarr.db-wal"),
        ("-shm", "mediarr.db-shm"),
    ] {
        // SQLite writes into existing files, which keep the access they already have.
        if let Some(found) = entry(&sibling(&original, suffix))?
            && !(found.is_file() && rule(&found))
        {
            return Err(StorageError::NotPrivate(name));
        }
    }
    Ok(())
}

/// Copies contents only, so the copy is writable and private.
fn copy_new(from: &Path, to: &Path) -> Result<(), StorageError> {
    let copy = || -> io::Result<()> {
        let mut source = fs::File::open(from)?;
        let mut target = new_private_file(to)?;
        io::copy(&mut source, &mut target)?;
        Ok(())
    };
    copy().map_err(file_error("copy the database for checking"))
}

/// Validates a disposable database and returns its schema version. This may change it.
fn inspect(path: &Path, migrations: &[Migration]) -> Result<u32, StorageError> {
    let damaged = |error: rusqlite::Error| StorageError::Damaged(code(&error));
    let connection =
        Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE).map_err(damaged)?;
    connection
        .execute_batch("PRAGMA trusted_schema = OFF;")
        .map_err(damaged)?;
    validate(&connection, migrations).map_err(|invalid| match invalid {
        Invalid::Sqlite(error) => damaged(error),
        Invalid::HistoryUnreadable(_) => {
            StorageError::Unrecognized("its migration history cannot be read")
        }
        Invalid::Reference(error) => error,
        Invalid::Defect(defect) => match defect {
            Defect::Application => StorageError::Unrecognized("it was not created by Mediarr"),
            Defect::Integrity => StorageError::Damaged("the integrity check failed".to_owned()),
            Defect::ForeignKey => StorageError::Damaged("a foreign key check failed".to_owned()),
            Defect::TooNew { found, supported } => StorageError::TooNew { found, supported },
            Defect::History => StorageError::Unrecognized("its migration history does not match"),
            Defect::Schema => StorageError::Unrecognized("its tables are not as expected"),
        },
    })
}

/// Why a database did not pass.
enum Invalid {
    Sqlite(rusqlite::Error),
    HistoryUnreadable(rusqlite::Error),
    Defect(Defect),
    /// What to compare against could not be built; this says nothing about the database.
    Reference(StorageError),
}

enum Defect {
    Application,
    Integrity,
    ForeignKey,
    TooNew { found: u32, supported: u32 },
    History,
    Schema,
}

impl From<rusqlite::Error> for Invalid {
    fn from(error: rusqlite::Error) -> Self {
        Self::Sqlite(error)
    }
}

/// Every check of an open database, returning its schema version. It only reads.
fn validate(connection: &Connection, migrations: &[Migration]) -> Result<u32, Invalid> {
    let application: i32 =
        connection.pragma_query_value(None, "application_id", |row| row.get(0))?;
    if application != APPLICATION_ID {
        return Err(Invalid::Defect(Defect::Application));
    }
    let integrity: String =
        connection.query_row("PRAGMA integrity_check(1)", [], |row| row.get(0))?;
    if integrity != "ok" {
        return Err(Invalid::Defect(Defect::Integrity));
    }
    if connection
        .prepare("PRAGMA foreign_key_check")
        .and_then(|mut statement| statement.exists([]))?
    {
        return Err(Invalid::Defect(Defect::ForeignKey));
    }

    let history = history(connection).map_err(Invalid::HistoryUnreadable)?;
    let supported = migrations.len() as u32;
    let found = history.last().map_or(0, |row| row.0);
    if found > supported {
        return Err(Invalid::Defect(Defect::TooNew { found, supported }));
    }
    let matches = !history.is_empty()
        && history
            .iter()
            .zip(migrations)
            .all(|((version, name, sql), known)| {
                *version == known.version && name == known.name && *sql == normalized(known.sql)
            });
    if !matches {
        return Err(Invalid::Defect(Defect::History));
    }

    // The tables and indexes must be exactly what those migrations create.
    let reference_failed =
        |error| Invalid::Reference(database("build the reference schema")(error));
    let mut reference = Connection::open_in_memory().map_err(reference_failed)?;
    migrate(&mut reference, &migrations[..history.len()]).map_err(Invalid::Reference)?;
    if schema(connection)? != schema(&reference).map_err(reference_failed)? {
        return Err(Invalid::Defect(Defect::Schema));
    }
    Ok(found)
}

/// Inspects a fresh copy, so the file being checked stays exactly as written.
fn inspect_copy(
    directory: &Path,
    database: &Path,
    migrations: &[Migration],
) -> Result<u32, StorageError> {
    let scratch = Scratch::new(directory)?;
    let copy = scratch.database();
    copy_new(database, &copy)?;
    inspect(&copy, migrations)
}

fn history(connection: &Connection) -> rusqlite::Result<Vec<(u32, String, String)>> {
    connection
        .prepare("SELECT version, name, sql FROM schema_migrations ORDER BY version")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
        .collect()
}

fn schema(connection: &Connection) -> rusqlite::Result<Vec<(String, String, Option<String>)>> {
    connection
        .prepare(
            "SELECT type, name, sql FROM sqlite_schema \
             WHERE name NOT LIKE 'sqlite\\_%' ESCAPE '\\' ORDER BY type, name",
        )?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
        .collect()
}

/// Line endings must not change what counts as the same migration.
fn normalized(sql: &str) -> String {
    sql.replace("\r\n", "\n")
}

/// Applies all the given migrations in one transaction.
fn migrate(connection: &mut Connection, pending: &[Migration]) -> Result<(), StorageError> {
    if pending.is_empty() {
        return Ok(());
    }
    let failed = database("apply the database migrations");
    let transaction = connection
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(&failed)?;
    for migration in pending {
        let sql = normalized(migration.sql);
        transaction.execute_batch(&sql).map_err(&failed)?;
        transaction
            .execute(
                "INSERT INTO schema_migrations (version, name, sql, applied_at) \
                 VALUES (?1, ?2, ?3, strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))",
                (migration.version, migration.name, &sql),
            )
            .map_err(&failed)?;
    }
    transaction.commit().map_err(&failed)
}

fn set_wal(connection: &Connection) -> Result<(), StorageError> {
    let mode: String = connection
        .query_row("PRAGMA journal_mode = WAL", [], |row| row.get(0))
        .map_err(database("enable the write-ahead log"))?;
    if mode != "wal" {
        return Err(StorageError::UnsupportedLayout(
            "this file system does not support a write-ahead log",
        ));
    }
    Ok(())
}

/// Moves everything from the write-ahead log into the database and empties the log.
fn checkpoint(connection: &Connection) -> Result<(), StorageError> {
    let busy: i32 = connection
        .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| row.get(0))
        .map_err(database("finish writing the log into the database"))?;
    if busy != 0 {
        return Err(StorageError::InUse);
    }
    Ok(())
}

/// Writes a verified, uniquely named backup and returns its file name.
fn back_up(
    directory: &Path,
    source: &Path,
    version: u32,
    migrations: &[Migration],
) -> Result<String, StorageError> {
    let backups = directory.join(BACKUP_DIR);
    if !check_directory(&backups, "backups is a link or not a directory")? {
        create_private_directory(&backups).map_err(file_error("create the backups directory"))?;
    }
    // Built and checked privately, so backups/ only ever receives finished files.
    let scratch = Scratch::new(directory)?;
    let finished = scratch.0.join(SCRATCH_BACKUP);
    let target = finished.to_str().ok_or(StorageError::UnsupportedLayout(
        "the configuration path is not valid Unicode",
    ))?;
    // VACUUM INTO accepts an empty file, which keeps these permissions.
    new_private_file(&finished).map_err(file_error("create the backup"))?;
    Connection::open_with_flags(source, OpenFlags::SQLITE_OPEN_READ_WRITE)
        .and_then(|connection| connection.execute("VACUUM INTO ?1", [target]))
        .map_err(database("write the backup"))?;
    if inspect_copy(directory, &finished, migrations)? != version {
        return Err(StorageError::Damaged(
            "the backup has a different schema version".to_owned(),
        ));
    }
    sync_file(&finished)?;
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis());
    let name = publish_backup(&finished, &backups, &format!("mediarr-v{version}-{now}"))?;
    sync_directory(&backups)?;
    sync_directory(directory)?;
    Ok(name)
}

/// Publishes under the first free name, never replacing an earlier backup.
fn publish_backup(finished: &Path, backups: &Path, stem: &str) -> Result<String, StorageError> {
    for attempt in 0..1000 {
        let name = format!("{stem}-{attempt}.db");
        match publish(finished, &backups.join(&name)) {
            Ok(()) => return Ok(name),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(file_error("save the backup")(error)),
        }
    }
    Err(StorageError::AlreadyExists("every candidate backup name"))
}

fn sync_file(path: &Path) -> Result<(), StorageError> {
    fs::File::options()
        .write(true)
        .open(path)
        .and_then(|file| file.sync_all())
        .map_err(file_error("flush a database file to disk"))
}

#[cfg(unix)]
pub(crate) fn sync_directory(path: &Path) -> Result<(), StorageError> {
    fs::File::open(path)
        .and_then(|directory| directory.sync_all())
        .map_err(file_error("flush a directory to disk"))
}

/// Windows offers no way to flush a directory through the standard library.
#[cfg(not(unix))]
pub(crate) fn sync_directory(_: &Path) -> Result<(), StorageError> {
    Ok(())
}

fn create_private_directory(path: &Path) -> io::Result<()> {
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(path)
}

/// A private directory for disposable copies, beside the database.
struct Scratch(PathBuf);

impl Scratch {
    fn new(directory: &Path) -> Result<Self, StorageError> {
        let mut attempt = 0_u32;
        loop {
            let name = format!("{SCRATCH_PREFIX}{}-{attempt}", std::process::id());
            let path = directory.join(name);
            match create_private_directory(&path) {
                Ok(()) => return Ok(Self(path)),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists && attempt < 1000 => {
                    attempt += 1;
                }
                Err(error) => return Err(file_error("create a scratch directory")(error)),
            }
        }
    }

    fn database(&self) -> PathBuf {
        self.0.join(DATABASE_FILE)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        // Removes only the names this module creates, never recursively.
        for file in [self.database(), self.0.join(SCRATCH_BACKUP)] {
            for suffix in ["", "-wal", "-shm", "-journal"] {
                let _ = fs::remove_file(sibling(&file, suffix));
            }
        }
        let _ = fs::remove_dir(&self.0);
    }
}

#[cfg(test)]
#[path = "storage_tests.rs"]
mod tests;
