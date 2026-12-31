//! Synthetic entries only, in temporary directories.

use super::*;

const PASSWORD: &str = "zebra-quilt-canary-7391";

fn run(content: impl AsRef<[u8]>, password: &str) -> Result<Coverage, BlocklistError> {
    scan(content.as_ref(), password)
}

fn file(entries: usize) -> Result<Coverage, BlocklistError> {
    Ok(Coverage::File { entries })
}

#[test]
fn only_a_whole_case_sensitive_line_matches() {
    let near = format!(
        "{}\n x{PASSWORD}\n{PASSWORD} \n {PASSWORD}\n{}\nzebra\n# comment\n",
        PASSWORD.to_uppercase(),
        &PASSWORD[1..],
    );
    assert_eq!(run(near, PASSWORD), file(7));
    for position in [
        format!("{PASSWORD}\nother\n"),
        format!("other\n{PASSWORD}\nmore\n"),
        format!("other\n{PASSWORD}"),
        format!("{PASSWORD}\r\n"),
    ] {
        assert_eq!(run(position, PASSWORD), Err(BlocklistError::Listed));
    }
}

#[test]
fn entries_are_compared_in_nfc() {
    let composed = "caf\u{e9} under the sea";
    for entry in [composed, "cafe\u{301} under the sea"] {
        assert_eq!(run(entry, composed), Err(BlocklistError::Listed));
    }
}

#[test]
fn a_bad_line_is_reported_even_after_a_match() {
    let long = "q".repeat(MAX_LINE_BYTES + 1);
    let cases: [(&[u8], &str); 8] = [
        (b"", "is empty"),
        (b"\r", "is empty"),
        (b"a\tb", "has a control character"),
        (b"a\rb", "has a control character"),
        (b"a\0b", "has a control character"),
        (b"\xff\xfe", "is not UTF-8"),
        (long.as_bytes(), "is longer than 1024 bytes"),
        (&[b'q'; 4096], "is longer than 1024 bytes"),
    ];
    for (bad, why) in cases {
        let content = [PASSWORD.as_bytes(), b"\n", bad, b"\nlast\n"].concat();
        let error = run(content, PASSWORD).unwrap_err();
        assert_eq!(error, BlocklistError::Malformed { line: 2, why });
        assert!(!error.to_string().contains(PASSWORD));
    }
    assert_eq!(
        run("\u{feff}first\n", PASSWORD),
        Err(BlocklistError::Malformed {
            line: 1,
            why: "starts with a byte-order mark"
        })
    );
}

#[test]
fn limits_are_exact() {
    let line = "q".repeat(MAX_LINE_BYTES);
    assert_eq!(run(format!("{line}\r\n{line}\n{line}"), PASSWORD), file(3));
    assert_eq!(run("q\n".repeat(MAX_ENTRIES), PASSWORD), file(MAX_ENTRIES));
    assert_eq!(
        run("q\n".repeat(MAX_ENTRIES + 1), PASSWORD),
        Err(BlocklistError::TooManyEntries)
    );
    let full = format!("{}\n", "q".repeat(1023)).repeat(16 * 1024);
    assert_eq!(full.len() as u64, MAX_FILE_BYTES);
    assert_eq!(run(&full, PASSWORD), file(16 * 1024));
    assert_eq!(run(full + "q", PASSWORD), Err(BlocklistError::TooLarge));
    assert_eq!(run("", PASSWORD), Err(BlocklistError::Empty));
}

#[test]
fn absence_is_accepted_and_the_file_is_left_alone() {
    let directory = tempfile::tempdir().unwrap();
    assert_eq!(check(directory.path(), PASSWORD), Ok(Coverage::BuiltInOnly));
    let path = directory.path().join(FILE);
    let content = format!("other\n{PASSWORD}\n");
    private(&path, &content);
    assert_eq!(
        check(directory.path(), PASSWORD),
        Err(BlocklistError::Listed)
    );
    assert_eq!(check(directory.path(), "something else"), file(2));
    assert_eq!(fs::read_to_string(&path).unwrap(), content);

    fs::File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_len(MAX_FILE_BYTES + 1)
        .unwrap();
    assert_eq!(
        check(directory.path(), PASSWORD),
        Err(BlocklistError::TooLarge)
    );
}

fn private(path: &Path, content: &str) {
    fs::write(path, content).unwrap();
    #[cfg(unix)]
    fs::set_permissions(path, std::os::unix::fs::PermissionsExt::from_mode(0o600)).unwrap();
}

#[test]
fn something_else_by_that_name_is_refused() {
    let directory = tempfile::tempdir().unwrap();
    fs::create_dir(directory.path().join(FILE)).unwrap();
    assert_eq!(
        check(directory.path(), PASSWORD),
        Err(BlocklistError::NotAFile)
    );
}

#[cfg(windows)]
#[test]
fn a_file_that_cannot_be_opened_is_refused() {
    use std::os::windows::fs::OpenOptionsExt;
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join(FILE);
    private(&path, "other\n");
    // Held without sharing, so nothing else can open it.
    let _held = fs::File::options()
        .read(true)
        .share_mode(0)
        .open(&path)
        .unwrap();
    assert!(matches!(
        check(directory.path(), PASSWORD),
        Err(BlocklistError::Unreadable(_))
    ));
}

#[cfg(unix)]
#[test]
fn links_and_files_others_can_reach_are_refused() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join(FILE);
    let elsewhere = directory.path().join("elsewhere");
    private(&elsewhere, "other\n");
    symlink(&elsewhere, &path).unwrap();
    assert_eq!(
        check(directory.path(), PASSWORD),
        Err(BlocklistError::NotAFile)
    );
    fs::remove_file(&path).unwrap();
    fs::hard_link(&elsewhere, &path).unwrap();
    assert_eq!(
        check(directory.path(), PASSWORD),
        Err(BlocklistError::NotAFile)
    );
    fs::remove_file(&elsewhere).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).unwrap();
    assert_eq!(
        check(directory.path(), PASSWORD),
        Err(BlocklistError::NotPrivate)
    );
    // Root can read anything, so this is only checked for other users.
    fs::set_permissions(&path, fs::Permissions::from_mode(0o000)).unwrap();
    if fs::File::open(&path).is_err() {
        assert!(matches!(
            check(directory.path(), PASSWORD),
            Err(BlocklistError::Unreadable(_))
        ));
    }
}
