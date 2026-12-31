//! An optional list of refused passwords that the operator puts in the configuration
//! directory (ADR-006). Nothing is bundled or downloaded, and the file is only read.
//!
//! Without the file, only the rules in [`crate::accounts`] apply. Neither is a claim to
//! meet the NIST blocklist requirement.

use std::{
    fmt, fs,
    io::{self, BufRead, BufReader, Read},
    path::Path,
};

use unicode_normalization::UnicodeNormalization;
use zeroize::Zeroizing;

use crate::storage;

pub const FILE: &str = "password-blocklist.txt";
pub const MAX_FILE_BYTES: u64 = 16 * 1024 * 1024;
/// Without the line ending.
pub const MAX_LINE_BYTES: usize = 1024;
pub const MAX_ENTRIES: usize = 500_000;

/// What a password that may be used was checked against.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Coverage {
    /// There is no file.
    BuiltInOnly,
    /// The whole file was valid and none of its entries matched.
    File { entries: usize },
}

/// Why the file cannot be used. Never contains anything from it or from the password.
#[derive(Debug, PartialEq, Eq)]
pub enum BlocklistError {
    Listed,
    NotAFile,
    NotPrivate,
    Unreadable(io::ErrorKind),
    TooLarge,
    TooManyEntries,
    Empty,
    Malformed { line: usize, why: &'static str },
}

impl fmt::Display for BlocklistError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Listed => write!(f, "That password is listed in {FILE}."),
            Self::NotAFile => write!(f, "{FILE} is a link or not a regular file."),
            Self::NotPrivate => write!(f, "Other users can reach {FILE}. Run chmod 600 on it."),
            Self::Unreadable(kind) => write!(f, "Could not read {FILE}: {kind}."),
            Self::TooLarge => write!(f, "{FILE} is larger than {MAX_FILE_BYTES} bytes."),
            Self::TooManyEntries => write!(f, "{FILE} has more than {MAX_ENTRIES} lines."),
            Self::Empty => write!(f, "{FILE} is empty. Add entries or remove it."),
            Self::Malformed { line, why } => write!(f, "Line {line} of {FILE} {why}."),
        }
    }
}

impl std::error::Error for BlocklistError {}

fn unreadable(error: io::Error) -> BlocklistError {
    BlocklistError::Unreadable(error.kind())
}

/// Refuses a password, already in NFC, that the file lists. A file that is present but
/// cannot be fully trusted and read also refuses. The caller holds the instance lock.
pub fn check(directory: &Path, password: &str) -> Result<Coverage, BlocklistError> {
    let path = directory.join(FILE);
    let found = match fs::symlink_metadata(&path) {
        Ok(found) => found,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Coverage::BuiltInOnly),
        Err(error) => return Err(unreadable(error)),
    };
    // Before opening: opening something like a pipe could wait for ever.
    if !storage::is_unlinked_file(&found) {
        return Err(BlocklistError::NotAFile);
    }
    if !storage::owner_only(&found) {
        return Err(BlocklistError::NotPrivate);
    }
    if found.len() > MAX_FILE_BYTES {
        return Err(BlocklistError::TooLarge);
    }
    scan(fs::File::open(path).map_err(unreadable)?, password)
}

/// Reads every line, even after a match, so that a damaged file is always reported.
fn scan(source: impl Read, password: &str) -> Result<Coverage, BlocklistError> {
    // One byte over, to notice a file that has grown past the limit.
    let mut source = BufReader::new(source.take(MAX_FILE_BYTES + 1));
    // Both are wiped, since a matching line is the password itself.
    let mut line = Zeroizing::new(Vec::with_capacity(MAX_LINE_BYTES + 2));
    let mut normalised = Zeroizing::new(String::with_capacity(MAX_LINE_BYTES * 3));
    let (mut bytes, mut entries, mut listed) = (0, 0, false);
    loop {
        line.clear();
        let read = (&mut source)
            .take(MAX_LINE_BYTES as u64 + 2)
            .read_until(b'\n', &mut line)
            .map_err(unreadable)?;
        if read == 0 {
            break;
        }
        bytes += read as u64;
        entries += 1;
        if bytes > MAX_FILE_BYTES {
            return Err(BlocklistError::TooLarge);
        }
        if entries > MAX_ENTRIES {
            return Err(BlocklistError::TooManyEntries);
        }
        let malformed = |why| BlocklistError::Malformed { line: entries, why };
        let content = line
            .strip_suffix(b"\r\n")
            .or_else(|| line.strip_suffix(b"\n"))
            .unwrap_or(&line);
        if content.len() > MAX_LINE_BYTES {
            return Err(malformed("is longer than 1024 bytes"));
        }
        let text = std::str::from_utf8(content).map_err(|_| malformed("is not UTF-8"))?;
        if text.is_empty() {
            return Err(malformed("is empty"));
        }
        if entries == 1 && text.starts_with('\u{feff}') {
            return Err(malformed("starts with a byte-order mark"));
        }
        if text.chars().any(char::is_control) {
            return Err(malformed("has a control character"));
        }
        normalised.clear();
        normalised.extend(text.nfc());
        listed |= *normalised == password;
    }
    if entries == 0 {
        Err(BlocklistError::Empty)
    } else if listed {
        Err(BlocklistError::Listed)
    } else {
        Ok(Coverage::File { entries })
    }
}

#[cfg(test)]
#[path = "blocklist_tests.rs"]
mod tests;
