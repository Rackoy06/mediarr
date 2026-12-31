//! Runs real servers to check port selection, and that fixed port numbers agree.

// Test-only helpers sit outside #[test] functions, where clippy.toml does not reach.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::{
    io::{BufRead, BufReader, Read},
    net::SocketAddr,
    path::Path,
    process::{Child, Command, ExitStatus, Output, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

use mediarr_app::config::DEFAULT_BIND;

/// A child process, killed and reaped when dropped, including when a test fails.
struct Process(Child);

impl Process {
    /// Waits for the process to exit by itself, or returns `None` once the limit passes.
    fn wait_within(&mut self, limit: Duration) -> Option<ExitStatus> {
        let deadline = Instant::now() + limit;
        loop {
            if let Some(status) = self.0.try_wait().unwrap() {
                return Some(status);
            }
            if Instant::now() >= deadline {
                return None;
            }
            thread::sleep(Duration::from_millis(10));
        }
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// A running server, stopped when dropped.
struct Server {
    _process: Process,
    address: SocketAddr,
}

impl Server {
    /// Lets the operating system choose a port and reads it from the log.
    fn start(directory: &Path) -> Self {
        let mut process = Process(
            command(directory, "127.0.0.1:0")
                .stderr(Stdio::piped())
                .spawn()
                .unwrap(),
        );
        let log = BufReader::new(process.0.stderr.take().unwrap());
        let (sender, receiver) = mpsc::channel();
        thread::spawn(move || {
            // Keeps draining after the receiver is gone, so the server never blocks.
            for line in log.lines().map_while(Result::ok) {
                let _ = sender.send(line);
            }
        });
        loop {
            let line = receiver.recv_timeout(Duration::from_secs(10)).unwrap();
            if let Some((_, rest)) = line.split_once("address=") {
                let address = rest.split_whitespace().next().unwrap();
                assert!(line.contains(&format!("url=http://{address}")), "{line}");
                return Self {
                    address: address.parse().unwrap(),
                    _process: process,
                };
            }
        }
    }
}

fn command(directory: &Path, bind: &str) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_mediarr"));
    command
        .env("MEDIARR_CONFIG_DIR", directory)
        .env("MEDIARR_BIND", bind);
    command
}

/// A temporary configuration directory with a new database.
fn installation() -> tempfile::TempDir {
    let directory = tempfile::tempdir().unwrap();
    mediarr_app::storage::init(directory.path()).unwrap();
    directory
}

fn healthcheck(directory: &Path, bind: &str) -> Output {
    command(directory, bind)
        .arg("healthcheck")
        .output()
        .unwrap()
}

#[test]
fn port_zero_gives_each_server_its_own_reported_port() {
    // Separate directories: one directory belongs to one running server.
    let directories = [installation(), installation()];
    let first = Server::start(directories[0].path());
    let second = Server::start(directories[1].path());

    assert!(first.address.ip().is_loopback());
    assert_ne!(first.address.port(), 0);
    assert_ne!(first.address.port(), second.address.port());
    for (server, directory) in [&first, &second].into_iter().zip(&directories) {
        let output = healthcheck(directory.path(), &server.address.to_string());
        assert!(output.status.success(), "{output:?}");
    }
}

#[test]
fn a_second_server_cannot_share_a_directory() {
    let directory = installation();
    let first = Server::start(directory.path());

    let mut second = Process(
        command(directory.path(), "127.0.0.1:0")
            .stderr(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let status = second.wait_within(Duration::from_secs(10));
    assert_eq!(status.expect("a second server started").code(), Some(1));
    let mut stderr = String::new();
    let mut log = second.0.stderr.take().unwrap();
    log.read_to_string(&mut stderr).unwrap();
    assert!(stderr.contains("Another Mediarr process"), "{stderr}");
    let address = first.address.to_string();
    assert!(healthcheck(directory.path(), &address).status.success());
}

#[test]
fn a_killed_server_starts_again() {
    let directory = installation();
    // Dropping kills the process without giving it a chance to shut down.
    drop(Server::start(directory.path()));
    drop(Server::start(directory.path()));
}

#[test]
fn healthcheck_explains_that_port_zero_is_not_a_destination() {
    let directory = tempfile::tempdir().unwrap();
    let output = healthcheck(directory.path(), "127.0.0.1:0");
    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("port the server reported"), "{stderr}");
}

#[test]
fn an_occupied_explicit_port_fails_without_falling_back() {
    let directories = [installation(), installation()];
    let first = Server::start(directories[0].path());
    let taken = first.address.to_string();

    let mut second = Process(
        command(directories[1].path(), &taken)
            .stderr(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let status = second.wait_within(Duration::from_secs(10));
    let status = status.expect("still running: did it fall back to another port?");
    assert_eq!(status.code(), Some(1));
    // The process has exited, so reading to the end cannot block.
    let mut stderr = String::new();
    let mut log = second.0.stderr.take().unwrap();
    log.read_to_string(&mut stderr).unwrap();
    assert!(stderr.contains("Cannot listen on"), "{stderr}");
    assert!(healthcheck(directories[0].path(), &taken).status.success());
}

#[test]
fn container_and_development_files_use_the_default_port() {
    let port = DEFAULT_BIND.port();
    let dockerfile = include_str!("../../../Dockerfile");
    assert!(dockerfile.contains(&format!("MEDIARR_BIND=0.0.0.0:{port}\n")));
    assert!(dockerfile.contains(&format!("EXPOSE {port}\n")));
    let vite = include_str!("../../../frontend/vite.config.ts");
    assert!(vite.contains(&format!("http://127.0.0.1:{port}\"")));
}
