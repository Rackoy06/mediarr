//! What the container image does before an ordinary command (ADR-016).
//!
//! The image starts as root, switches to the user named by `PUID` and `PGID`, and only then
//! reads configuration or opens the database. As root it changes one thing: the owner and
//! mode of an empty `/config` mount, through an open handle on that directory. Existing
//! files are never given a new owner. A database is made only in an empty `/config` mount,
//! and only by [`FLAG`], the image's default argument, or `init`.
//!
//! Outside the image, known by the file [`IMAGE_FILE`], [`enter`] does nothing. A file and
//! not a variable, so that no setting of the container turns these rules off.

#[cfg(any(target_os = "linux", test))]
use std::ffi::OsString;
use std::{env, fmt, fs, io, path::Path};

use crate::{
    config::CONFIG_DIR_VAR,
    storage::{self, StorageError},
};

/// The argument that allows a database to be made in an empty configuration mount.
pub const FLAG: &str = "--initialize-new-volume";
/// The only directory [`FLAG`] works with.
pub const MOUNT: &str = "/config";
/// Present in the image only.
pub const IMAGE_FILE: &str = "/etc/mediarr-container";
#[cfg(target_os = "linux")]
const PUID_VAR: &str = "PUID";
#[cfg(target_os = "linux")]
const PGID_VAR: &str = "PGID";
#[cfg(target_os = "linux")]
/// Tells the second process which identity it must have.
const SWITCHED_VAR: &str = "MEDIARR_SWITCHED_TO";
#[cfg(target_os = "linux")]
/// The user and group when `PUID` and `PGID` are not set.
const DEFAULT_ID: u32 = 65532;

/// Filesystems that lose their contents with the container or the host's next start.
const FORGETFUL: [&str; 3] = ["tmpfs", "ramfs", "overlay"];

/// What the command about to run may do to an empty configuration mount.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Purpose {
    /// It may make a database, so an empty mount may be handed to the app's user.
    Create,
    /// It only uses what is there.
    Use,
    /// It reads a file it was given, and no configuration directory.
    File,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The mount was empty and now holds an empty database.
    Created,
    /// There is a database; the ordinary start checks it.
    InUse,
}

#[derive(Debug)]
pub enum BootstrapError {
    Unsupported,
    OtherDirectory,
    NotMounted,
    Forgetful,
    Unexpected,
    Root,
    OtherOwner(u32, u32),
    Mode(io::ErrorKind),
    Restore(io::ErrorKind),
    InvalidId(&'static str),
    ConflictingId(&'static str, u32),
    Switch(io::ErrorKind),
    NotSwitched,
    Ownership(u32, u32, io::ErrorKind),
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
                "Nothing is mounted at {MOUNT}, so a database there would be lost with the container. Add a volume such as ./configs/mediarr:{MOUNT}. {KEPT}"
            ),
            Self::Forgetful => write!(
                f,
                "{MOUNT} is held in memory or in the container, so a database there would be lost. Mount a folder or volume that is kept. {KEPT}"
            ),
            Self::Unexpected => write!(
                f,
                "{MOUNT} holds files but no database, so none was made. Check that the right folder is mounted: a database may be missing. For a new installation, mount an empty folder. {KEPT}"
            ),
            Self::Root => write!(f, "No database is made while running as root. {KEPT}"),
            Self::OtherOwner(uid, gid) => write!(
                f,
                "The empty {MOUNT} belongs to user {uid}:{gid}. Set PUID={uid} and PGID={gid}, or change the folder's owner on the host. {KEPT}"
            ),
            Self::Mode(kind) => write!(
                f,
                "Could not close the empty {MOUNT} to other users (mode 0700): {kind}. A folder with access lists can refuse this; set the mode on the host. {KEPT}"
            ),
            Self::Restore(kind) => write!(
                f,
                "Could not change the owner of the empty {MOUNT}, and could not restore its mode: {kind}. The folder is now mode 0700."
            ),
            Self::InvalidId(name) => write!(
                f,
                "{name} must be a whole number from 1 to 4294967294. Running as root is refused. {KEPT}"
            ),
            Self::ConflictingId(name, running) => write!(
                f,
                "The container was started as a user, but {name} asks for another one than {running}. Remove `user:` or {name}. {KEPT}"
            ),
            Self::Switch(kind) => write!(
                f,
                "Could not switch from root to the app's user: {kind}. If capabilities are dropped, keep CHOWN, SETUID and SETGID, or set `user:` instead. {KEPT}"
            ),
            Self::NotSwitched => write!(
                f,
                "The switch from root was not complete, so Mediarr stopped. {KEPT}"
            ),
            Self::Ownership(uid, gid, kind) => write!(
                f,
                "Could not give the empty {MOUNT} to user {uid}:{gid}: {kind}. Change its owner on the host."
            ),
            Self::Io(action, kind) => write!(f, "Could not {action}: {kind}. {KEPT}"),
            Self::Storage(error) => write!(f, "{error}"),
        }
    }
}

impl std::error::Error for BootstrapError {}

fn in_image() -> Result<bool, BootstrapError> {
    // Any doubt counts as an error, never as "not the image".
    Ok(cfg!(target_os = "linux") && present(Path::new(IMAGE_FILE))?)
}

/// Called before a command reads configuration or any file it was given. In the image,
/// started as root, this replaces the process with one running as the app's user and does
/// not return.
pub fn enter(purpose: Purpose) -> Result<(), BootstrapError> {
    if !in_image()? {
        return Ok(());
    }
    let directory = env::var_os(CONFIG_DIR_VAR).unwrap_or_default();
    let image_mount = purpose != Purpose::File && Path::new(&directory) == Path::new(MOUNT);
    if image_mount {
        check_mount(Path::new(MOUNT))?;
    }
    identity::enter(image_mount && purpose == Purpose::Create)
}

/// `mediarr init`. In the image it also refuses a directory holding unrelated files.
pub fn init(directory: &Path) -> Result<(), BootstrapError> {
    if !in_image()? {
        return storage::init(directory).map_err(BootstrapError::Storage);
    }
    init_empty(directory)
}

fn init_empty(directory: &Path) -> Result<(), BootstrapError> {
    match prepare_mounted(directory)? {
        Outcome::Created => Ok(()),
        Outcome::InUse => Err(BootstrapError::Storage(StorageError::AlreadyExists(
            storage::DATABASE_FILE,
        ))),
    }
}

/// Explains a failure that a difference in ownership would cause, in the image only.
pub fn ownership_hint() -> Option<String> {
    if !in_image().ok()? {
        return None;
    }
    identity::ownership_hint(Path::new(&env::var_os(CONFIG_DIR_VAR)?))
}

#[cfg(any(target_os = "linux", test))]
/// Reads `PUID` or `PGID`. Unset and empty mean the default.
fn parse_id(name: &'static str, value: Option<OsString>) -> Result<Option<u32>, BootstrapError> {
    let Some(value) = value.filter(|value| !value.is_empty()) else {
        return Ok(None);
    };
    value
        .to_str()
        .filter(|text| text.bytes().all(|byte| byte.is_ascii_digit()))
        .and_then(|text| text.parse().ok())
        // 0 is root, and the highest number means "no change" to the system calls.
        .filter(|id| *id != 0 && *id != u32::MAX)
        .map(Some)
        .ok_or(BootstrapError::InvalidId(name))
}

#[cfg(any(target_os = "linux", test))]
/// Whether `/proc/self/status` shows exactly this user and group, no other groups and no
/// capabilities, so that nothing of root remains.
fn is_only(status: &str, uid: u32, gid: u32) -> bool {
    let field = |name: &str| {
        status
            .lines()
            .find_map(|line| line.strip_prefix(name)?.strip_prefix(':'))
            .map(str::split_whitespace)
    };
    let all = |name: &str, id: u32| {
        field(name).is_some_and(|values| {
            let values: Vec<_> = values.collect();
            values.len() == 4 && values.iter().all(|value| *value == id.to_string())
        })
    };
    // Some kernels list the primary group among the supplementary ones.
    let groups =
        field("Groups").is_some_and(|mut groups| groups.all(|group| group == gid.to_string()));
    let powerless = ["CapInh", "CapPrm", "CapEff", "CapAmb"].iter().all(|name| {
        field(name).is_some_and(|mut set| {
            set.next()
                .is_some_and(|value| value.bytes().all(|byte| byte == b'0'))
        })
    });
    all("Uid", uid) && all("Gid", gid) && groups && powerless
}

/// Refuses [`FLAG`] as root before anything is read, in case the image's own file was
/// missed and the switch of user did not happen. `init` is not affected.
pub fn refuse_root() -> Result<(), BootstrapError> {
    if cfg!(target_os = "linux") && identity::is_root()? {
        return Err(BootstrapError::Root);
    }
    Ok(())
}

/// Makes the database if, and only if, `directory` is the mounted `/config` and empty.
pub fn prepare(directory: &Path) -> Result<Outcome, BootstrapError> {
    if !cfg!(target_os = "linux") {
        return Err(BootstrapError::Unsupported);
    }
    if directory != Path::new(MOUNT) {
        return Err(BootstrapError::OtherDirectory);
    }
    if identity::is_root()? {
        return Err(BootstrapError::Root);
    }
    check_mount(directory)?;
    prepare_mounted(directory)
}

fn prepare_mounted(directory: &Path) -> Result<Outcome, BootstrapError> {
    let database = directory.join(storage::DATABASE_FILE);
    if present(&database)? {
        return Ok(Outcome::InUse);
    }
    // Checked before the lock file is made, so that this refusal writes nothing, and again
    // once no other Mediarr can be working here.
    check_empty(directory)?;
    let lock = storage::lock(directory).map_err(BootstrapError::Storage)?;
    check_empty(directory)?;
    storage::init_locked(directory, &lock).map_err(BootstrapError::Storage)?;
    Ok(Outcome::Created)
}

/// Requires a directory holding nothing, or only the empty lock file of an earlier try.
fn check_empty(directory: &Path) -> Result<(), BootstrapError> {
    let failed =
        |error: io::Error| BootstrapError::Io("examine the configuration directory", error.kind());
    for entry in fs::read_dir(directory).map_err(failed)? {
        let entry = entry.map_err(failed)?;
        let found = fs::symlink_metadata(entry.path()).map_err(failed)?;
        if entry.file_name() != storage::LOCK_FILE
            || !storage::is_unlinked_file(&found)
            || found.len() != 0
        {
            return Err(BootstrapError::Unexpected);
        }
    }
    Ok(())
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

#[cfg(target_os = "linux")]
mod identity {
    use std::{
        env,
        fs::{self, File, Permissions},
        io,
        os::{
            fd::AsRawFd,
            unix::{
                fs::{MetadataExt, OpenOptionsExt, PermissionsExt, fchown},
                process::CommandExt,
            },
        },
        path::{Path, PathBuf},
        process::Command,
    };

    use super::{
        BootstrapError, DEFAULT_ID, MOUNT, PGID_VAR, PUID_VAR, SWITCHED_VAR, is_only, parse_id,
    };
    use crate::storage;

    fn status() -> Result<String, BootstrapError> {
        fs::read_to_string("/proc/self/status")
            .map_err(|error| BootstrapError::Io("read this process's user", error.kind()))
    }

    /// The effective user and group.
    fn current(status: &str) -> Result<(u32, u32), BootstrapError> {
        let effective = |name: &str| {
            status
                .lines()
                .find_map(|line| line.strip_prefix(name))
                .and_then(|values| values.split_whitespace().nth(1))
                .and_then(|value| value.parse().ok())
                .ok_or(BootstrapError::NotSwitched)
        };
        Ok((effective("Uid:")?, effective("Gid:")?))
    }

    pub(super) fn is_root() -> Result<bool, BootstrapError> {
        Ok(current(&status()?)?.0 == 0)
    }

    pub(super) fn enter(may_adopt: bool) -> Result<(), BootstrapError> {
        let status = status()?;
        let (uid, gid) = current(&status)?;
        let puid = parse_id(PUID_VAR, env::var_os(PUID_VAR))?;
        let pgid = parse_id(PGID_VAR, env::var_os(PGID_VAR))?;

        if uid == 0 {
            let (uid, gid) = (puid.unwrap_or(DEFAULT_ID), pgid.unwrap_or(DEFAULT_ID));
            if may_adopt {
                adopt_empty(Path::new(MOUNT), uid, gid)?;
            }
            // The standard library also empties the supplementary groups. The new process
            // checks that before it does anything else.
            let error = Command::new("/proc/self/exe")
                .arg0("mediarr")
                .args(env::args_os().skip(1))
                .env(SWITCHED_VAR, format!("{uid}:{gid}"))
                .gid(gid)
                .uid(uid)
                .exec();
            return Err(BootstrapError::Switch(error.kind()));
        }

        if let Some(expected) = env::var_os(SWITCHED_VAR) {
            return if expected.to_str() == Some(&format!("{uid}:{gid}"))
                && is_only(&status, uid, gid)
            {
                Ok(())
            } else {
                Err(BootstrapError::NotSwitched)
            };
        }
        // Started as a user by the container's own settings: nothing is changed.
        if puid.is_some_and(|wanted| wanted != uid) {
            return Err(BootstrapError::ConflictingId(PUID_VAR, uid));
        }
        if pgid.is_some_and(|wanted| wanted != gid) {
            return Err(BootstrapError::ConflictingId(PGID_VAR, gid));
        }
        Ok(())
    }

    /// Gives a new, empty mount to the app's user. Docker makes a missing host folder as
    /// root.
    ///
    /// The directory is opened once and then inspected and changed only through that handle,
    /// under a lock on it, so that two starts decide one after the other. Ownership moves
    /// only away from root: an empty folder that already belongs to another user, perhaps a
    /// first start that has not written yet, is refused. A directory with anything in it is
    /// left for the unprivileged checks.
    fn adopt_empty(directory: &Path, uid: u32, gid: u32) -> Result<(), BootstrapError> {
        let failed = |error: io::Error| BootstrapError::Ownership(uid, gid, error.kind());
        let handle = File::options()
            .read(true)
            .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
            .open(directory)
            .map_err(failed)?;
        handle.lock().map_err(failed)?;
        // The open directory itself, whatever its path names by now.
        let pinned = PathBuf::from(format!("/proc/self/fd/{}", handle.as_raw_fd()));
        for entry in fs::read_dir(&pinned).map_err(failed)? {
            let entry = entry.map_err(failed)?;
            let found = fs::symlink_metadata(entry.path()).map_err(failed)?;
            let earlier_lock = entry.file_name() == storage::LOCK_FILE
                && storage::is_unlinked_file(&found)
                && found.len() == 0
                && found.uid() == uid;
            if !earlier_lock {
                return Ok(());
            }
        }
        let found = handle.metadata().map_err(failed)?;
        if found.uid() != 0 && found.uid() != uid {
            return Err(BootstrapError::OtherOwner(found.uid(), found.gid()));
        }
        // The mode first: while root still owns a new folder, this needs no extra capability.
        if found.mode() & 0o7777 != 0o700 {
            handle
                .set_permissions(Permissions::from_mode(0o700))
                .map_err(|error| BootstrapError::Mode(error.kind()))?;
        }
        if found.uid() != uid
            && let Err(error) = fchown(&handle, Some(uid), Some(gid))
        {
            // Put the mode back, so that a refusal leaves the folder as it was.
            handle
                .set_permissions(found.permissions())
                .map_err(|error| BootstrapError::Restore(error.kind()))?;
            return Err(failed(error));
        }
        Ok(())
    }

    pub(super) fn ownership_hint(directory: &Path) -> Option<String> {
        let (uid, gid) = current(&status().ok()?).ok()?;
        // Root looks at nothing on its own behalf.
        if uid == 0 {
            return None;
        }
        // Metadata only: nothing is opened. Without a database there is nothing whose owner
        // should be matched, and a folder of other files must not be suggested as one.
        let paths = match fs::symlink_metadata(directory.join(storage::DATABASE_FILE)) {
            Ok(_) => vec![
                directory.to_path_buf(),
                directory.join(storage::DATABASE_FILE),
            ],
            Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {
                vec![directory.to_path_buf()]
            }
            Err(_) => return None,
        };
        paths
            .iter()
            .filter_map(|path| fs::symlink_metadata(path).ok())
            .find(|found| found.uid() != uid)
            .map(|found| {
                format!(
                    "The files in {directory} belong to user {owner}:{group}, but Mediarr runs as {uid}:{gid}. Set PUID={owner} and PGID={group}, or change their owner with Mediarr stopped.",
                    directory = directory.display(),
                    owner = found.uid(),
                    group = found.gid(),
                )
            })
    }
}

#[cfg(not(target_os = "linux"))]
mod identity {
    use std::path::Path;

    use super::BootstrapError;

    pub(super) fn is_root() -> Result<bool, BootstrapError> {
        Err(BootstrapError::Unsupported)
    }

    pub(super) fn enter(_: bool) -> Result<(), BootstrapError> {
        Ok(())
    }

    pub(super) fn ownership_hint(_: &Path) -> Option<String> {
        None
    }
}

#[cfg(test)]
#[path = "bootstrap_tests.rs"]
mod tests;
