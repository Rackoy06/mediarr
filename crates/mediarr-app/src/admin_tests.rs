//! Command flow and key handling, with scripted entries and temporary directories.

use super::*;
use std::{collections::VecDeque, fs};

const PASSWORD: &str = "zebra-quilt-canary-7391";

struct Script(VecDeque<Option<String>>);

impl Script {
    fn new<const N: usize>(entries: [&str; N]) -> Self {
        Self(entries.map(|e| Some(e.to_owned())).into())
    }
}

impl Prompt for Script {
    fn entry(&mut self, _: &str, _: bool) -> io::Result<Option<Entry>> {
        let Some(text) = self.0.pop_front().expect("an unexpected prompt") else {
            return Ok(None);
        };
        let mut entry = Entry::new();
        text.chars().for_each(|c| entry.push(c));
        Ok(Some(entry))
    }
}

fn installation() -> tempfile::TempDir {
    let directory = tempfile::tempdir().unwrap();
    // As the account commands require; a temporary directory follows the umask.
    #[cfg(unix)]
    fs::set_permissions(
        directory.path(),
        std::os::unix::fs::PermissionsExt::from_mode(0o700),
    )
    .unwrap();
    storage::init(directory.path()).unwrap();
    directory
}

fn run(directory: &Path, mut script: Script) -> Result<Saved, AdminError> {
    let mut store = open_for_account(directory)?;
    create_with(&mut store, directory, &mut script)
}

/// Whether the text occurs in any file below the directory.
fn stored(directory: &Path, text: &str) -> bool {
    fs::read_dir(directory).unwrap().any(|item| {
        let path = item.unwrap().path();
        if path.is_dir() {
            stored(&path, text)
        } else {
            fs::read(path)
                .unwrap()
                .windows(text.len())
                .any(|part| part == text.as_bytes())
        }
    })
}

#[test]
fn one_account_is_created_and_the_password_is_stored_nowhere() {
    let directory = installation();
    let created = run(directory.path(), Script::new(["Sam", PASSWORD, PASSWORD])).unwrap();
    assert_eq!(created.name, "sam");
    assert_eq!(created.coverage, Coverage::BuiltInOnly);
    assert!(!stored(directory.path(), PASSWORD));
    assert!(stored(directory.path(), "$argon2id$v=19$m=19456,t=2,p=1$"));

    // A second run refuses without asking anything.
    let database = fs::read(directory.path().join("mediarr.db")).unwrap();
    let error = run(directory.path(), Script::new([])).unwrap_err();
    assert!(
        matches!(error, AdminError::Create(CreateError::Exists)),
        "{error}"
    );
    assert_eq!(
        fs::read(directory.path().join("mediarr.db")).unwrap(),
        database
    );
}

#[test]
fn refused_entries_create_nothing_and_are_not_repeated() {
    let long = "q z".repeat(400);
    let other = "zebra-quilt-canary-7392";
    let cases: [Script; 6] = [
        Script::new(["s m"]),
        Script::new(["sam", "too short"]),
        Script::new(["sam", &long]),
        Script::new(["sam", PASSWORD, other]),
        Script(VecDeque::from([None])),
        Script(VecDeque::from([Some("sam".to_owned()), None])),
    ];
    for script in cases {
        let directory = installation();
        let error = run(directory.path(), script).unwrap_err().to_string();
        assert!(error.contains("No account was created"), "{error}");
        for secret in [PASSWORD, other, "too short", "s m"] {
            assert!(!error.contains(secret), "{error}");
        }
        assert!(
            !storage::open(directory.path())
                .unwrap()
                .has_account()
                .unwrap()
        );
    }
}

#[test]
fn a_blocklist_refuses_before_anything_is_written() {
    let listed = format!("{PASSWORD}\n");
    let damaged = format!("{PASSWORD}-not\n\n");
    for (content, expected) in [(listed, "is listed in"), (damaged, "Line 2 of")] {
        let directory = installation();
        let path = directory.path().join(blocklist::FILE);
        fs::write(&path, content).unwrap();
        #[cfg(unix)]
        fs::set_permissions(&path, std::os::unix::fs::PermissionsExt::from_mode(0o600)).unwrap();
        let database = fs::read(directory.path().join("mediarr.db")).unwrap();
        // No confirmation is asked for.
        let error = run(directory.path(), Script::new(["sam", PASSWORD]))
            .unwrap_err()
            .to_string();
        assert!(error.contains(expected), "{error}");
        assert!(error.contains("No account was created"), "{error}");
        assert!(!error.contains(PASSWORD), "{error}");
        assert_eq!(
            fs::read(directory.path().join("mediarr.db")).unwrap(),
            database
        );
    }
}

fn typed(entry: &mut Entry, text: &str) {
    for character in text.chars() {
        assert_eq!(entry.character(character), Step::More);
    }
}

#[test]
fn characters_edit_finish_and_cancel_an_entry() {
    let mut entry = Entry::new();
    typed(&mut entry, "abc\u{8}@\0");
    typed(&mut entry, "d\u{7f}");
    assert_eq!(*entry.text, "ab@");
    for character in ['\r', '\n'] {
        assert_eq!(entry.character(character), Step::Done);
    }
    for character in ['\u{3}', '\u{4}', '\u{1b}'] {
        assert_eq!(entry.character(character), Step::Cancel);
    }
    // A stray control character stays, so that the password rules refuse it.
    typed(&mut entry, "\u{18}");
    assert_eq!(*entry.text, "ab@\u{18}");
}

#[test]
fn utf16_pairs_are_joined_and_broken_ones_are_reported() {
    let mut entry = Entry::new();
    // Releases send zero between the halves.
    for unit in [0xD83E, 0, 0xDD80, 0, u16::from(b'a')] {
        assert_eq!(entry.unit(unit), Step::More);
    }
    assert_eq!(*entry.text, "🦀a");
    assert!(!entry.garbled);
    for broken in [
        vec![0xDD80],
        vec![0xD83E, u16::from(b'a')],
        vec![0xD83E, 0xD83E],
    ] {
        let mut entry = Entry::new();
        broken.iter().for_each(|unit| {
            entry.unit(*unit);
        });
        assert!(entry.garbled, "{broken:x?}");
    }
}

#[test]
fn an_entry_never_grows_past_its_buffer() {
    let mut entry = Entry::new();
    let capacity = entry.text.capacity();
    (0..5000).for_each(|_| entry.push('é'));
    assert!(entry.overflowed);
    assert_eq!(entry.text.len(), MAX_INPUT_BYTES);
    assert_eq!(entry.text.capacity(), capacity);
    // Deleting does not make a truncated entry usable.
    typed(&mut entry, "\u{8}a");
    assert!(entry.overflowed);
}

const NEW_PASSWORD: &str = "walnut-ferry-lantern-4826";

fn account_for_reset() -> tempfile::TempDir {
    let directory = installation();
    run(directory.path(), Script::new(["sam", PASSWORD, PASSWORD])).unwrap();
    directory
}

fn run_reset(directory: &Path, mut script: Script) -> Result<Saved, ResetError> {
    let (mut store, administrator) = open_for_reset(directory).map_err(ResetError)?;
    reset_with(&mut store, &administrator, directory, &mut script).map_err(ResetError)
}

fn sql(directory: &Path, statement: &str) {
    rusqlite::Connection::open(directory.join(storage::DATABASE_FILE))
        .unwrap()
        .execute_batch(statement)
        .unwrap();
}

fn stored_hash(directory: &Path) -> String {
    rusqlite::Connection::open(directory.join(storage::DATABASE_FILE))
        .unwrap()
        .query_row("SELECT password_hash FROM users", [], |row| row.get(0))
        .unwrap()
}

fn database_bytes(directory: &Path) -> Vec<u8> {
    fs::read(directory.join(storage::DATABASE_FILE)).unwrap()
}

#[test]
fn a_reset_replaces_the_old_password_with_the_new_one() {
    let directory = account_for_reset();
    let saved = run_reset(
        directory.path(),
        Script::new(["SAM", NEW_PASSWORD, NEW_PASSWORD]),
    )
    .unwrap();
    assert_eq!(saved.name, "sam");
    let hash = stored_hash(directory.path());
    assert!(accounts::matches(NEW_PASSWORD, &hash));
    assert!(!accounts::matches(PASSWORD, &hash));
    assert!(!stored(directory.path(), NEW_PASSWORD));
}

#[test]
fn a_refused_reset_changes_nothing() {
    let directory = account_for_reset();
    let listed = "made-up-but-listed-2948";
    let path = directory.path().join(blocklist::FILE);
    fs::write(&path, listed).unwrap();
    #[cfg(unix)]
    fs::set_permissions(&path, std::os::unix::fs::PermissionsExt::from_mode(0o600)).unwrap();
    let before = database_bytes(directory.path());
    let entered =
        |entries: &[Option<&str>]| Script(entries.iter().map(|e| e.map(str::to_owned)).collect());
    let (name, new) = (Some("sam"), Some(NEW_PASSWORD));
    let cases = [
        (entered(&[None]), "Cancelled"),
        (entered(&[name, None]), "Cancelled"),
        (entered(&[name, new, None]), "Cancelled"),
        (entered(&[Some("samuel")]), "not the account's name"),
        (entered(&[Some("")]), "not the account's name"),
        (entered(&[name, Some("too short")]), "at least 15"),
        (entered(&[name, Some(listed)]), "is listed in"),
        (entered(&[name, new, Some(PASSWORD)]), "differ"),
    ];
    for (script, expected) in cases {
        let error = run_reset(directory.path(), script).unwrap_err().to_string();
        assert!(error.contains(expected), "{error}");
        assert!(error.contains("The password was not changed"), "{error}");
        for secret in [PASSWORD, NEW_PASSWORD, listed, "too short", "samuel"] {
            assert!(!error.contains(secret), "{error}");
        }
        assert_eq!(database_bytes(directory.path()), before);
    }
}

#[test]
fn only_a_single_administrator_can_be_reset() {
    const SECOND: &str = "INSERT INTO users VALUES (2, 'kim', 'hash', 'admin', 'now');";
    for (change, expected) in [
        ("DELETE FROM users;", "There is no account"),
        (
            "UPDATE users SET role = 'viewer';",
            "exactly one administrator",
        ),
        (
            "UPDATE users SET username = 'Not Valid';",
            "exactly one administrator",
        ),
        (SECOND, "exactly one administrator"),
    ] {
        let directory = account_for_reset();
        sql(directory.path(), change);
        let before = database_bytes(directory.path());
        // Refused before anything is asked.
        let error = run_reset(directory.path(), Script::new([]))
            .unwrap_err()
            .to_string();
        assert!(error.contains(expected), "{error}");
        assert!(error.contains("not changed"), "{error}");
        assert_eq!(database_bytes(directory.path()), before);
    }
}

#[test]
fn a_reset_waits_for_no_other_process() {
    let directory = account_for_reset();
    let _running = storage::open(directory.path()).unwrap();
    let error = run_reset(directory.path(), Script::new([])).unwrap_err();
    assert!(
        matches!(error.0, AdminError::Storage(storage::StorageError::InUse)),
        "{error}"
    );
}
