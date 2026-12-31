//! First start of the container image on a new volume (ADR-016).
//!
//! The image holds a marker in `/config`. Docker copies it into a named volume that is
//! empty when first mounted, and not into a bind mount. What is checked is a mounted
//! directory holding that marker: a bind mount given a copy of it cannot be told apart.
//! Only [`FLAG`] or `init` acts on the marker, only in `/config`, and removes it before
//! the database is made, so it cannot be used twice. Every doubt is a refusal. No other
//! configuration directory is affected, whatever its files are called.

use std::{fmt, fs, io, path::Path};

use crate::storage::{self, StorageError};

/// The argument that allows a database to be made on a new volume.
pub const FLAG: &str = "--initialize-new-volume";
/// The marker the image puts in [`MOUNT`].
pub const MARKER: &str = ".mediarr-new-volume";
/// The only contents the marker may have.
pub const MARKER_CONTENT: &[u8] = b"mediarr new volume marker 1\n";
/// The only directory [`FLAG`] works with.
pub const MOUNT: &str = "/config";

/// Filesystems that lose their contents with the container or the host's next start.
const FORGETFUL: [&str; 3] = ["tmpfs", "ramfs", "overlay"];

#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The marker was used up and an empty database made.
    Created,
    /// The volume has been used before; the ordinary start checks it.
    InUse,
}

#[derive(Debug)]
pub enum BootstrapError {
    Unsupported,
    OtherDirectory,
    NotMounted,
    Forgetful,
    Used,
    Unexpected,
    NotPrivate,
    Marker,
    Io(&'static str, io::ErrorKind),
    Storage(StorageError),
}

impl fmt::Display for BootstrapError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        const KEPT: &str = "Nothing was changed.";
        match self {
            Self::Unsupported => write!(f, "{FLAG} works only in the Linux container image."),
            Self::OtherDirectory => {
                write!(
                    f,
                    "{FLAG} works only with the configuration directory {MOUNT}."
                )
            }
            Self::NotMounted => write!(
                f,
                "Nothing is mounted at {MOUNT}, so a database there would be lost with the container. Mount a named volume at {MOUNT}. {KEPT}"
            ),
            Self::Forgetful => write!(
                f,
                "{MOUNT} is held in memory or in the container, so a database there would be lost. Mount a named volume at {MOUNT}. {KEPT}"
            ),
            Self::Used => write!(
                f,
                "There is no database in {MOUNT} and it is not a new volume, so none was made. Check that the right volume is mounted: a database may be missing. {KEPT}"
            ),
            Self::Unexpected => write!(
                f,
                "{MOUNT} holds the new-volume marker together with other files, so no database was made. {KEPT}"
            ),
            Self::NotPrivate => write!(
                f,
                "{MOUNT} must belong to the user running Mediarr and be closed to all others (mode 0700). {KEPT}"
            ),
            Self::Marker => write!(
                f,
                "The new-volume marker {MARKER} is not the file the image provides, so no database was made. {KEPT}"
            ),
            Self::Io(action, kind) => write!(f, "Could not {action}: {kind}. {KEPT}"),
            Self::Storage(error) => write!(f, "{error}"),
        }
    }
}

impl std::error::Error for BootstrapError {}

/// Makes the database if, and only if, `directory` is a mounted image-seeded directory
/// that has not been used.
pub fn prepare(directory: &Path) -> Result<Outcome, BootstrapError> {
    if !cfg!(target_os = "linux") {
        return Err(BootstrapError::Unsupported);
    }
    if directory != Path::new(MOUNT) {
        return Err(BootstrapError::OtherDirectory);
    }
    check_mount(directory)?;
    prepare_mounted(directory)
}

/// `mediarr init`. In the image's `/config` with a marker present, the marker is checked
/// and used up first; anywhere else this is [`storage::init`] and no file is special.
pub fn init(directory: &Path) -> Result<(), BootstrapError> {
    if is_seeded_mount_path(directory)? {
        check_mount(directory)?;
        return init_marked(directory);
    }
    storage::init(directory).map_err(BootstrapError::Storage)
}

/// Says so when the directory is the image's own `/config` with nothing mounted on it.
pub fn check_mounted(directory: &Path) -> Result<(), BootstrapError> {
    if is_seeded_mount_path(directory)? {
        check_mount(directory)?;
    }
    Ok(())
}

/// Whether this is the image's `/config` and something has the marker's name there.
fn is_seeded_mount_path(directory: &Path) -> Result<bool, BootstrapError> {
    Ok(cfg!(target_os = "linux")
        && directory == Path::new(MOUNT)
        && present(&directory.join(MARKER))?)
}

/// Makes the database and uses up the marker. A marker that is not the image's is kept.
fn init_marked(directory: &Path) -> Result<(), BootstrapError> {
    // Before the lock file is made, so that a refusal writes nothing.
    check_marker(directory)?;
    let lock = storage::lock(directory).map_err(BootstrapError::Storage)?;
    consume_and_create(directory, &lock)
}

/// Removes the marker, durably, and only then makes the database, under the caller's lock.
fn consume_and_create(directory: &Path, lock: &fs::File) -> Result<(), BootstrapError> {
    check_marker(directory)?;
    // A refusal to replace something keeps the marker.
    storage::refuse_existing(directory).map_err(BootstrapError::Storage)?;
    fs::remove_file(directory.join(MARKER))
        .map_err(|error| BootstrapError::Io("remove the new-volume marker", error.kind()))?;
    storage::sync_directory(directory).map_err(BootstrapError::Storage)?;
    storage::init_locked(directory, lock).map_err(BootstrapError::Storage)
}

fn prepare_mounted(directory: &Path) -> Result<Outcome, BootstrapError> {
    if !present(&directory.join(MARKER))? {
        return if present(&directory.join(storage::DATABASE_FILE))? {
            Ok(Outcome::InUse)
        } else {
            Err(BootstrapError::Used)
        };
    }
    // Checked before the lock file is made, so that a refusal writes nothing, and again
    // once no other Mediarr can be working here.
    check_new(directory)?;
    let lock = storage::lock(directory).map_err(BootstrapError::Storage)?;
    check_new(directory)?;
    consume_and_create(directory, &lock)?;
    Ok(Outcome::Created)
}

/// Requires a private directory holding nothing but the unused marker and the lock.
fn check_new(directory: &Path) -> Result<(), BootstrapError> {
    const EXAMINE: &str = "examine the configuration directory";
    let failed = |error: io::Error| BootstrapError::Io(EXAMINE, error.kind());

    let found = fs::symlink_metadata(directory).map_err(failed)?;
    if !found.is_dir() || !is_ours(&found, 0o700)? {
        return Err(BootstrapError::NotPrivate);
    }
    let mut marked = false;
    for entry in fs::read_dir(directory).map_err(failed)? {
        let entry = entry.map_err(failed)?;
        let found = fs::symlink_metadata(entry.path()).map_err(failed)?;
        let name = entry.file_name();
        if name == MARKER {
            check_marker(directory)?;
            marked = true;
        } else if name != storage::LOCK_FILE
            || !storage::is_unlinked_file(&found)
            || found.len() != 0
        {
            return Err(BootstrapError::Unexpected);
        }
    }
    // It may have gone since the caller looked, used up by another start.
    if marked {
        Ok(())
    } else {
        Err(BootstrapError::Used)
    }
}

/// Requires the marker to be the file the image provides.
fn check_marker(directory: &Path) -> Result<(), BootstrapError> {
    const EXAMINE: &str = "examine the new-volume marker";
    let failed = |error: io::Error| BootstrapError::Io(EXAMINE, error.kind());

    let path = directory.join(MARKER);
    let found = fs::symlink_metadata(&path).map_err(failed)?;
    let right = storage::is_unlinked_file(&found)
        && is_ours(&found, 0o600)?
        && found.len() == MARKER_CONTENT.len() as u64
        && fs::read(&path).map_err(failed)? == MARKER_CONTENT;
    if right {
        Ok(())
    } else {
        Err(BootstrapError::Marker)
    }
}

/// Whether this process's user owns the file and no other user can reach it.
#[cfg(target_os = "linux")]
fn is_ours(found: &fs::Metadata, mode: u32) -> Result<bool, BootstrapError> {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    let own = fs::metadata("/proc/self")
        .map_err(|error| BootstrapError::Io("read this process's user", error.kind()))?;
    Ok(found.uid() == own.uid() && found.permissions().mode() & 0o7777 & !mode == 0)
}

#[cfg(not(target_os = "linux"))]
fn is_ours(_: &fs::Metadata, _: u32) -> Result<bool, BootstrapError> {
    Err(BootstrapError::Unsupported)
}

/// Describes whether anything, a link included, has this name.
fn present(path: &Path) -> Result<bool, BootstrapError> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(BootstrapError::Io(
            "examine the configuration directory",
            error.kind(),
        )),
    }
}

fn check_mount(directory: &Path) -> Result<(), BootstrapError> {
    let table = fs::read_to_string("/proc/self/mountinfo")
        .map_err(|error| BootstrapError::Io("read the list of mounts", error.kind()))?;
    let Some(directory) = directory.to_str() else {
        return Err(BootstrapError::NotMounted);
    };
    match filesystem_at(&table, directory) {
        None => Err(BootstrapError::NotMounted),
        Some(kind) if FORGETFUL.contains(&kind) => Err(BootstrapError::Forgetful),
        Some(_) => Ok(()),
    }
}

/// The type of the filesystem mounted exactly at `directory`, from the text of
/// `/proc/self/mountinfo`. A later line covers an earlier one.
///
/// The kernel writes spaces and backslashes in paths as octal escapes. They are not
/// decoded, so such a directory is reported as not mounted.
fn filesystem_at<'a>(table: &'a str, directory: &str) -> Option<&'a str> {
    table
        .lines()
        .filter_map(|line| {
            let (mount, filesystem) = line.split_once(" - ")?;
            (mount.split(' ').nth(4)? == directory)
                .then(|| filesystem.split(' ').next())
                .flatten()
        })
        .next_back()
}

#[cfg(test)]
#[path = "bootstrap_tests.rs"]
mod tests;
