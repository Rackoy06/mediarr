//! Offline inspection and recovery of a database with a non-empty write-ahead log.
//!
//! SQLite stops reading a log at the first damaged entry without saying so, so passing
//! checks do not show that every commit is there. Recovery therefore happens only when
//! asked for, and only after the original files have been saved and compared.

use super::*;

pub const RECOVERY_DIR: &str = "recovery";
/// Written last: a saved set without it is incomplete.
const COMPLETE: &str = "complete";
const FILES: [&str; 2] = [DATABASE_FILE, "mediarr.db-wal"];

/// What a look at the database found. Changes no database file.
#[derive(Debug)]
pub struct Inspection {
    pub log_bytes: u64,
    /// Whole frames the log file has room for, including unused ones.
    pub frames_in_file: u64,
    /// Frames SQLite would read, if it could say.
    pub frames_used: Option<u64>,
    /// The schema version, or why the checks on a private copy failed.
    pub checks: Result<u32, StorageError>,
}

impl Inspection {
    /// Whether the offline storage checks pass and the log is empty or absent. This does
    /// not promise that a start will succeed: write access, for one, is not tested.
    pub fn is_clean(&self) -> bool {
        self.log_bytes == 0 && self.checks.is_ok()
    }
}

impl fmt::Display for Inspection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.checks {
            Ok(version) => writeln!(f, "Checks on a private copy: passed (schema {version}).")?,
            Err(error) => writeln!(f, "Checks on a private copy: FAILED. {error}")?,
        }
        if self.log_bytes == 0 {
            return write!(f, "Write-ahead log: empty or absent.");
        }
        let used = self
            .frames_used
            .map_or_else(|| "an unknown number".to_owned(), |used| used.to_string());
        write!(
            f,
            "Write-ahead log: {} bytes. SQLite would use {used} of about {} frames.\n\
             This does not show whether commits are missing. Unused frames are normal after \
             an interrupted write or a reused log, and damage looks the same. Passing checks \
             mean the result is consistent, not that it is complete.",
            self.log_bytes, self.frames_in_file
        )?;
        if self.checks.is_ok() {
            write!(
                f,
                "\nTo recover, read docs/DATABASE.md, then run `mediarr recover --accept-possible-data-loss`."
            )?;
        } else {
            write!(
                f,
                "\nMediarr will not recover this. Keep every file and restore a backup."
            )?;
        }
        Ok(())
    }
}

/// Reports on the database from a private copy. Takes the lock.
pub fn inspect_offline(directory: &Path) -> Result<Inspection, StorageError> {
    let _lock = lock(directory)?;
    let original = directory.join(DATABASE_FILE);
    let log_bytes = check_layout(&original)?;
    let mut frames_in_file = 0;
    let mut frames_used = None;
    if log_bytes > 0 {
        let header = read_start::<18>(&original)?;
        let page = match u16::from_be_bytes([header[16], header[17]]) {
            1 => 65_536,
            size => u64::from(size),
        };
        frames_in_file = log_bytes.saturating_sub(32) / (page + 24);
        // A copy of its own: asking changes the copy, and checking must start fresh.
        let scratch = Scratch::new(directory)?;
        copy_pair(directory, &scratch.0)?;
        frames_used = Connection::open(scratch.database())
            .and_then(|copy| {
                copy.query_row("PRAGMA wal_checkpoint(PASSIVE)", [], |row| {
                    row.get::<_, i64>(1)
                })
            })
            .ok()
            .and_then(|used| u64::try_from(used).ok());
    }
    Ok(Inspection {
        log_bytes,
        frames_in_file,
        frames_used,
        checks: check_pair(directory, MIGRATIONS),
    })
}

/// Saves the original database and log, then lets SQLite apply the log to the original.
/// Returns the saved set's path relative to the configuration directory.
pub fn recover(directory: &Path) -> Result<String, StorageError> {
    let _lock = lock(directory)?;
    let original = directory.join(DATABASE_FILE);
    if check_layout(&original)? == 0 {
        return Err(StorageError::NothingToRecover);
    }
    check_pair(directory, MIGRATIONS)?;
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis());
    let saved = preserve(directory, &now.to_string())
        .map_err(|error| StorageError::Preserve(Box::new(error)))?;
    apply_log(&original).map_err(|error| StorageError::Interrupted {
        saved: saved.clone(),
        cause: Box::new(error),
    })?;
    Ok(saved)
}

fn apply_log(original: &Path) -> Result<(), StorageError> {
    let flags = OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NOFOLLOW;
    let connection =
        Connection::open_with_flags(original, flags).map_err(database("open the database"))?;
    if connection
        .is_readonly(MAIN_DB)
        .map_err(database("check the database"))?
    {
        return Err(StorageError::ReadOnly);
    }
    connection
        .busy_timeout(Duration::from_secs(5))
        .and_then(|()| connection.execute_batch("PRAGMA synchronous = FULL;"))
        .map_err(database("configure the database"))?;
    checkpoint(&connection)?;
    connection
        .close()
        .map_err(|(_, error)| database("close the database")(error))
}

fn copy_pair(from: &Path, to: &Path) -> Result<(), StorageError> {
    for name in FILES {
        let source = from.join(name);
        if entry(&source)?.is_some() {
            copy_new(&source, &to.join(name))?;
        }
    }
    Ok(())
}

/// Runs every startup check on a private copy of the database together with its log.
fn check_pair(directory: &Path, migrations: &[Migration]) -> Result<u32, StorageError> {
    let scratch = Scratch::new(directory)?;
    copy_pair(directory, &scratch.0)?;
    inspect(&scratch.database(), migrations)
}

/// Saves a byte-identical set under a new name. Never replaces or removes a set.
pub(super) fn preserve(directory: &Path, stem: &str) -> Result<String, StorageError> {
    let recovery = directory.join(RECOVERY_DIR);
    if !check_directory(&recovery, "recovery is a link or not a directory")? {
        create_private_directory(&recovery).map_err(file_error("create the recovery directory"))?;
    }
    // Finished and compared privately before anything appears under recovery/.
    let staging = Scratch::new(directory)?;
    copy_pair(directory, &staging.0)?;
    for name in FILES {
        sync_file(&staging.0.join(name))?;
        if !same_contents(&directory.join(name), &staging.0.join(name))? {
            return Err(StorageError::Damaged(
                "a saved copy differs from its original".to_owned(),
            ));
        }
    }

    let (name, set) = new_set(&recovery, stem)?;
    for file in FILES {
        publish(&staging.0.join(file), &set.join(file))
            .map_err(file_error("save the original database files"))?;
    }
    let marker = set.join(COMPLETE);
    fs::File::options()
        .write(true)
        .create_new(true)
        .open(marker)
        .and_then(|mut file| {
            file.write_all(b"Both files were saved and compared.\n")?;
            file.sync_all()
        })
        .map_err(file_error("finish the saved set"))?;
    for path in [&set, &recovery, &directory.to_path_buf()] {
        sync_directory(path)?;
    }
    Ok(format!("{RECOVERY_DIR}/{name}"))
}

fn new_set(recovery: &Path, stem: &str) -> Result<(String, PathBuf), StorageError> {
    for attempt in 0..1000 {
        let name = format!("{stem}-{attempt}");
        let path = recovery.join(&name);
        match create_private_directory(&path) {
            Ok(()) => return Ok((name, path)),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(file_error("create a saved set")(error)),
        }
    }
    Err(StorageError::AlreadyExists("every candidate recovery name"))
}

pub(super) fn same_contents(first: &Path, second: &Path) -> Result<bool, StorageError> {
    let compare = || -> io::Result<bool> {
        let mut first = io::BufReader::new(fs::File::open(first)?);
        let mut second = io::BufReader::new(fs::File::open(second)?);
        loop {
            let left = first.fill_buf()?;
            let right = second.fill_buf()?;
            if left.is_empty() || right.is_empty() {
                return Ok(left.is_empty() && right.is_empty());
            }
            let length = left.len().min(right.len());
            if left[..length] != right[..length] {
                return Ok(false);
            }
            first.consume(length);
            second.consume(length);
        }
    };
    compare().map_err(file_error("compare a saved copy with its original"))
}
