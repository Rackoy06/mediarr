//! Runs the real binary to check that bad configuration fails before serving.

// Test-only helpers sit outside #[test] functions, where clippy.toml does not reach.
#![allow(clippy::unwrap_used)]

use std::{
    net::TcpListener,
    process::{Command, Output, Stdio},
    thread,
    time::{Duration, Instant},
};

/// Runs the binary, which must exit by itself; a server that starts instead fails the test.
fn mediarr(variables: &[(&str, &str)], arguments: &[&str]) -> Output {
    let mut process = Command::new(env!("CARGO_BIN_EXE_mediarr"))
        .env_remove("MEDIARR_CONFIG_DIR")
        .env_remove("MEDIARR_BIND")
        .envs(variables.iter().copied())
        .args(arguments)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // These runs print a few lines at most, so a full pipe cannot stall them.
    let deadline = Instant::now() + Duration::from_secs(10);
    let exited = loop {
        if process.try_wait().unwrap().is_some() {
            break true;
        }
        if Instant::now() >= deadline {
            let _ = process.kill();
            break false;
        }
        thread::sleep(Duration::from_millis(10));
    };
    let output = process.wait_with_output().unwrap();
    assert!(exited, "still running after 10 seconds: {output:?}");
    output
}

fn assert_fails(output: &Output, code: i32, message: &str) {
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(code), "{stderr}");
    assert!(stderr.contains(message), "{stderr}");
}

#[test]
fn invalid_configuration_directory_fails() {
    let root = tempfile::tempdir().unwrap();
    let missing = root.path().join("missing");
    let file = root.path().join("file");
    std::fs::write(&file, "").unwrap();

    assert_fails(&mediarr(&[], &[]), 2, "MEDIARR_CONFIG_DIR is not set");
    for (value, message) in [
        ("", "is not set"),
        ("relative", "absolute path"),
        (missing.to_str().unwrap(), "Cannot read"),
        (file.to_str().unwrap(), "must name a directory"),
    ] {
        assert_fails(&mediarr(&[("MEDIARR_CONFIG_DIR", value)], &[]), 2, message);
    }
    assert!(!missing.exists());
}

#[test]
fn unusable_addresses_fail() {
    let root = tempfile::tempdir().unwrap();
    let directory = ("MEDIARR_CONFIG_DIR", root.path().to_str().unwrap());
    assert!(mediarr(&[directory], &["init"]).status.success());
    let occupied = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = occupied.local_addr().unwrap().to_string();

    let output = mediarr(&[directory, ("MEDIARR_BIND", "nonsense")], &[]);
    assert_fails(&output, 2, "MEDIARR_BIND must be");
    let output = mediarr(&[directory, ("MEDIARR_BIND", &address)], &[]);
    assert_fails(&output, 1, "Cannot listen on");
}

#[test]
fn the_database_is_created_only_by_init() {
    let root = tempfile::tempdir().unwrap();
    let directory = ("MEDIARR_CONFIG_DIR", root.path().to_str().unwrap());
    let database = root.path().join("mediarr.db");

    assert_fails(&mediarr(&[directory], &[]), 1, "run `mediarr init`");
    assert!(!database.exists());
    assert!(mediarr(&[directory], &["init"]).status.success());
    let created = std::fs::read(&database).unwrap();
    assert_fails(&mediarr(&[directory], &["init"]), 1, "already exists");
    assert_eq!(std::fs::read(&database).unwrap(), created);
}

#[test]
fn a_log_left_by_a_crash_is_recovered_only_on_request() {
    // Copied while a writer is open, which is what a crash leaves behind.
    let source = tempfile::tempdir().unwrap();
    mediarr_app::storage::init(source.path()).unwrap();
    let writer = rusqlite::Connection::open(source.path().join("mediarr.db")).unwrap();
    writer
        .execute_batch(
            "PRAGMA wal_autocheckpoint = 0; UPDATE schema_migrations SET applied_at = 'kept';",
        )
        .unwrap();
    let root = tempfile::tempdir().unwrap();
    for name in ["mediarr.db", "mediarr.db-wal"] {
        std::fs::copy(source.path().join(name), root.path().join(name)).unwrap();
    }
    let directory = ("MEDIARR_CONFIG_DIR", root.path().to_str().unwrap());
    let log = std::fs::read(root.path().join("mediarr.db-wal")).unwrap();

    assert_fails(&mediarr(&[directory], &[]), 1, "mediarr inspect");
    let report = mediarr(&[directory], &["inspect"]);
    assert_eq!(report.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&report.stdout).contains("Checks on a private copy: passed"));
    assert_fails(
        &mediarr(&[directory], &["recover"]),
        2,
        "--accept-possible-data-loss",
    );
    assert_eq!(
        std::fs::read(root.path().join("mediarr.db-wal")).unwrap(),
        log
    );
    assert!(!root.path().join("recovery").exists());

    let arguments = ["recover", "--accept-possible-data-loss"];
    assert!(mediarr(&[directory], &arguments).status.success());
    assert!(mediarr(&[directory], &["inspect"]).status.success());
}

#[test]
fn errors_do_not_repeat_submitted_values() {
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("hunter2-file");
    std::fs::write(&file, "").unwrap();
    let hostile = "user:hunter2@host\u{1b}[31m\r\nforged";
    let absolute = root.path().join(hostile);
    let directory = ("MEDIARR_CONFIG_DIR", root.path().to_str().unwrap());

    for output in [
        mediarr(&[directory, ("MEDIARR_BIND", hostile)], &[]),
        mediarr(&[("MEDIARR_BIND", hostile)], &["healthcheck"]),
        mediarr(&[("MEDIARR_CONFIG_DIR", hostile)], &[]),
        mediarr(&[("MEDIARR_CONFIG_DIR", absolute.to_str().unwrap())], &[]),
        mediarr(&[("MEDIARR_CONFIG_DIR", file.to_str().unwrap())], &[]),
        mediarr(&[], &[hostile]),
    ] {
        assert_eq!(output.status.code(), Some(2));
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert!(!stderr.contains("hunter2"), "{stderr:?}");
        assert!(!stderr.contains("forged"), "{stderr:?}");
        assert!(!stderr.contains('\u{1b}'), "{stderr:?}");
    }
}

#[test]
fn accounts_cannot_be_created_from_a_script() {
    let root = tempfile::tempdir().unwrap();
    let directory = ("MEDIARR_CONFIG_DIR", root.path().to_str().unwrap());
    assert!(mediarr(&[directory], &["init"]).status.success());
    let database = std::fs::read(root.path().join("mediarr.db")).unwrap();
    // Standard input is not a terminal here.
    assert_fails(
        &mediarr(&[directory], &["admin", "create"]),
        2,
        "typed at a terminal",
    );
    assert_fails(
        &mediarr(&[directory], &["admin", "reset-password"]),
        2,
        "`admin reset-password` must be typed at a terminal",
    );
    assert_fails(
        &mediarr(&[directory], &["admin", "reset-password", "sam"]),
        2,
        "Unrecognised",
    );
    assert_fails(
        &mediarr(&[directory], &["admin", "create", "sam"]),
        2,
        "Unrecognised",
    );
    assert_eq!(
        std::fs::read(root.path().join("mediarr.db")).unwrap(),
        database
    );
}

#[test]
fn modules_are_listed_without_configuration_or_a_database() {
    let root = tempfile::tempdir().unwrap();
    let directory = ("MEDIARR_CONFIG_DIR", root.path().to_str().unwrap());
    for variables in [&[][..], &[("MEDIARR_CONFIG_DIR", "relative")], &[directory]] {
        let output = mediarr(variables, &["modules"]);
        assert!(output.status.success(), "{output:?}");
        let listing = String::from_utf8_lossy(&output.stdout);
        assert!(
            listing.starts_with("0 of 9 modules are available."),
            "{listing}"
        );
    }
    assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 0);
}

#[test]
fn unknown_arguments_fail_and_help_succeeds() {
    assert_fails(&mediarr(&[], &["--unknown"]), 2, "Unrecognised arguments");
    let help = mediarr(&[], &["--help"]);
    assert!(help.status.success());
    assert!(String::from_utf8_lossy(&help.stdout).contains("MEDIARR_CONFIG_DIR"));
}

#[test]
fn healthcheck_fails_when_nothing_answers() {
    // Holding the port and closing each connection avoids guessing at a free port.
    let silent = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = silent.local_addr().unwrap().to_string();
    std::thread::spawn(move || silent.incoming().for_each(drop));
    let output = mediarr(&[("MEDIARR_BIND", &address)], &["healthcheck"]);
    assert_eq!(output.status.code(), Some(1));
}
