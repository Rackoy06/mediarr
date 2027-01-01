//! A small settings file holding a secret: readable by its owner only, replaced whole,
//! and left untouched where it is not as Mediarr writes it.

use std::{
    fs,
    io::{self, Read, Write},
    path::Path,
};

use serde::{Serialize, de::DeserializeOwned};
use zeroize::Zeroizing;

use crate::storage;

const MAX_FILE: u64 = 4096;

/// How far a change to the file got before it failed.
#[derive(Debug)]
pub(crate) enum Failed {
    /// The file is as it was.
    Unchanged(io::Error),
    /// It changed, but may not stay so through a power cut.
    Unsure(io::Error),
}

/// Only a regular file of one name that no other user can read is believed. `None` where
/// there is none.
pub(crate) fn load<T: DeserializeOwned>(path: &Path) -> io::Result<Option<T>> {
    load_up_to(path, MAX_FILE)
}

/// [`load`] for a file allowed to be larger.
pub(crate) fn load_up_to<T: DeserializeOwned>(path: &Path, most: u64) -> io::Result<Option<T>> {
    let mut options = fs::File::options();
    options.read(true);
    // The open file is what is examined, and a link is not followed to it.
    #[cfg(target_os = "linux")]
    std::os::unix::fs::OpenOptionsExt::custom_flags(
        &mut options,
        libc::O_NOFOLLOW | libc::O_NONBLOCK,
    );
    let file = match options.open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let found = file.metadata()?;
    if !storage::is_unlinked_file(&found) || !storage::owner_only(&found) || found.len() > most {
        return Err(io::Error::other(
            "it is not a private file of the expected size",
        ));
    }
    let mut text = Zeroizing::new(String::new());
    file.take(most).read_to_string(&mut text)?;
    // The parser's own message could repeat the file.
    serde_json::from_str(&text)
        .map(Some)
        .map_err(|_| io::Error::other("it is not as Mediarr writes it"))
}

/// Replaces the file as a whole, private from the moment it exists.
pub(crate) fn save(
    directory: &Path,
    name: &str,
    temporary: &str,
    value: &impl Serialize,
) -> Result<(), Failed> {
    let mut text =
        Zeroizing::new(serde_json::to_vec(value).map_err(|error| Failed::Unchanged(error.into()))?);
    text.push(b'\n');
    let temporary = directory.join(temporary);
    // Left by an interrupted save. Removing a link removes the link only.
    match fs::remove_file(&temporary) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(Failed::Unchanged(error)),
    }
    let written = (|| {
        let mut file = storage::new_private_file(&temporary)?;
        if !storage::owner_only(&file.metadata()?) {
            return Err(io::Error::other("the folder would let other users read it"));
        }
        file.write_all(&text)?;
        file.sync_all()?;
        fs::rename(&temporary, directory.join(name))
    })();
    if let Err(error) = written {
        let _ = fs::remove_file(&temporary);
        return Err(Failed::Unchanged(error));
    }
    sync(directory).map_err(Failed::Unsure)
}

/// So that a new or removed name survives a power cut.
pub(crate) fn sync(directory: &Path) -> io::Result<()> {
    #[cfg(unix)]
    fs::File::open(directory)?.sync_all()?;
    #[cfg(not(unix))]
    let _ = directory;
    Ok(())
}
