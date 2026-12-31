//! Runs the real binary to check how `settings.json` is treated (ADR-008, stage A).

// Test-only helpers sit outside #[test] functions, where clippy.toml does not reach.
#![allow(clippy::unwrap_used)]

use std::{
    fs,
    net::TcpListener,
    path::Path,
    process::{Command, Output, Stdio},
    thread,
    time::{Duration, Instant},
};

const VALID: &str = r#"{"version": 1, "modules": {"enabled": []}}"#;
const PLANNED: &str = r#"{"version": 1, "modules": {"enabled": ["movies"]}}"#;
const MARKED: &str = r#"{"version": 1, "canary-7391": true}"#;

/// Writes a file only its owner can change, whatever the umask of whoever runs the test.
fn write(path: impl AsRef<std::path::Path>, content: impl AsRef<[u8]>) {
    fs::write(&path, content).unwrap();
    #[cfg(unix)]
    fs::set_permissions(&path, std::os::unix::fs::PermissionsExt::from_mode(0o600)).unwrap();
}

/// Runs the binary, which must exit by itself; a server that starts instead fails the test.
fn mediarr(variables: &[(&str, &str)], arguments: &[&str]) -> Output {
    let mut process = Command::new(env!("CARGO_BIN_EXE_mediarr"))
        .env_remove("MEDIARR_CONFIG_DIR")
        .env_remove("MEDIARR_BIND")
        .env_remove("MEDIARR_DEV_SIGNIN")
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

fn text(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

/// Every name, content and modification time in the directory.
fn contents(directory: &Path) -> Vec<(String, Vec<u8>, std::time::SystemTime)> {
    let mut found: Vec<_> = fs::read_dir(directory)
        .unwrap()
        .map(|entry| {
            let entry = entry.unwrap();
            let bytes = if entry.path().is_file() {
                fs::read(entry.path()).unwrap()
            } else {
                Vec::new()
            };
            let changed = entry.metadata().unwrap().modified().unwrap();
            (entry.file_name().into_string().unwrap(), bytes, changed)
        })
        .collect();
    found.sort();
    found
}

#[test]
fn a_refused_file_stops_the_server_before_the_database_or_a_port() {
    let root = tempfile::tempdir().unwrap();
    let directory = ("MEDIARR_CONFIG_DIR", root.path().to_str().unwrap());
    // Were the port tried first, the message would be about the port.
    let occupied = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = occupied.local_addr().unwrap().to_string();
    let variables = [directory, ("MEDIARR_BIND", address.as_str())];

    for initialised in [false, true] {
        if initialised {
            fs::remove_file(root.path().join("settings.json")).unwrap();
            assert!(mediarr(&[directory], &["init"]).status.success());
        }
        for bad in ["", "{", PLANNED, MARKED] {
            write(root.path().join("settings.json"), bad);
            let before = contents(root.path());
            let output = mediarr(&variables, &[]);
            let shown = text(&output);
            assert_eq!(output.status.code(), Some(2), "{shown}");
            assert!(shown.contains("The settings are refused"), "{shown}");
            assert!(shown.contains(VALID), "{shown}");
            assert!(!shown.contains("canary"), "{shown}");
            assert_eq!(contents(root.path()), before);
        }
    }
}

#[test]
fn a_start_with_a_valid_or_absent_file_goes_on_and_creates_no_file() {
    let root = tempfile::tempdir().unwrap();
    let directory = ("MEDIARR_CONFIG_DIR", root.path().to_str().unwrap());
    assert!(mediarr(&[directory], &["init"]).status.success());
    let occupied = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = occupied.local_addr().unwrap().to_string();
    let variables = [directory, ("MEDIARR_BIND", address.as_str())];
    let settings = root.path().join("settings.json");

    for present in [false, true] {
        if present {
            write(&settings, VALID);
        }
        // Reaching the busy port shows that the settings were accepted.
        let shown = text(&mediarr(&variables, &[]));
        assert!(shown.contains("Cannot listen on"), "{shown}");
        assert_eq!(settings.exists(), present);
    }
}

#[test]
fn config_check_reports_the_configured_directory() {
    let root = tempfile::tempdir().unwrap();
    let directory = ("MEDIARR_CONFIG_DIR", root.path().to_str().unwrap());
    let output = mediarr(&[directory], &["config", "check"]);
    assert!(output.status.success(), "{}", text(&output));
    assert!(
        text(&output).contains("No settings.json"),
        "{}",
        text(&output)
    );
    assert!(contents(root.path()).is_empty());

    for (content, code) in [(VALID, 0), (PLANNED, 2)] {
        write(root.path().join("settings.json"), content);
        let before = contents(root.path());
        let output = mediarr(&[directory], &["config", "check"]);
        assert_eq!(output.status.code(), Some(code), "{}", text(&output));
        assert_eq!(contents(root.path()), before);
    }
}

#[test]
fn config_check_of_a_named_file_needs_no_environment_and_writes_nothing() {
    let root = tempfile::tempdir().unwrap();
    let candidate = root.path().join("canary-7391 candidate.json");
    let path = candidate.to_str().unwrap();

    for (content, code) in [(Some(VALID), 0), (Some(MARKED), 2), (None, 2)] {
        match content {
            Some(content) => write(&candidate, content),
            None => fs::remove_file(&candidate).unwrap(),
        }
        let before = contents(root.path());
        let output = mediarr(&[], &["config", "check", path]);
        let shown = text(&output);
        assert_eq!(output.status.code(), Some(code), "{shown}");
        assert!(!shown.contains("canary"), "{shown}");
        assert_eq!(contents(root.path()), before);
    }
}

#[test]
fn config_check_neither_takes_the_lock_nor_opens_the_database() {
    let root = tempfile::tempdir().unwrap();
    let directory = ("MEDIARR_CONFIG_DIR", root.path().to_str().unwrap());
    // By the binary, not this process: a child that another test is starting can briefly
    // share a lock this process has just released, and the next line would find it taken.
    assert!(mediarr(&[directory], &["init"]).status.success());
    let _held = mediarr_app::storage::open(root.path()).unwrap();
    let output = mediarr(&[directory], &["config", "check"]);
    assert!(output.status.success(), "{}", text(&output));
}

/// Offline commands do not use these settings, so a mistake there does not block repair.
#[test]
fn offline_commands_do_not_depend_on_the_file() {
    let root = tempfile::tempdir().unwrap();
    let directory = ("MEDIARR_CONFIG_DIR", root.path().to_str().unwrap());
    write(root.path().join("settings.json"), "{");
    assert!(mediarr(&[directory], &["init"]).status.success());
    assert!(mediarr(&[directory], &["inspect"]).status.success());
}
