//! The opt-in end to end: the real binary, both loopback addresses, made-up credentials.

#![allow(clippy::unwrap_used)]

use std::{
    fs,
    io::{Read, Write},
    net::{Ipv4Addr, Ipv6Addr, SocketAddr, TcpListener, TcpStream},
    path::Path,
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use mediarr_app::{accounts, storage};

const PASSWORD: &str = "zebra-quilt-canary-7391";

fn private(path: &Path, mode: u32) {
    #[cfg(unix)]
    fs::set_permissions(path, std::os::unix::fs::PermissionsExt::from_mode(mode)).unwrap();
    #[cfg(not(unix))]
    let _ = (path, mode);
}

/// A child that another test is starting can briefly share a lock this process has just
/// released, so an immediate reopening may find it still taken.
fn open(directory: &Path) -> storage::Store {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        match storage::open(directory) {
            Err(storage::StorageError::InUse) if Instant::now() < deadline => {
                thread::sleep(Duration::from_millis(10));
            }
            opened => return opened.unwrap(),
        }
    }
}

fn installation() -> tempfile::TempDir {
    let directory = tempfile::tempdir().unwrap();
    private(directory.path(), 0o700);
    storage::init(directory.path()).unwrap();
    open(directory.path())
        .create_first_account("sam", &accounts::hash(PASSWORD).unwrap())
        .unwrap();
    let list = directory.path().join("password-blocklist.txt");
    fs::write(&list, "made-up entry\n").unwrap();
    private(&list, 0o600);
    directory
}

fn command(directory: &Path, bind: &str, opt_in: &str) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_mediarr"));
    command
        .env("MEDIARR_CONFIG_DIR", directory)
        .env("MEDIARR_BIND", bind)
        .env("MEDIARR_DEV_SIGNIN", opt_in)
        .env_remove("MEDIARR_SIGNIN")
        .env_remove("MEDIARR_ALLOWED_HOSTS")
        .env_remove("MEDIARR_DEV_SEARCH_FIXTURE_PORT")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    command
}

/// A port free on both loopback addresses just now.
fn free_port() -> u16 {
    loop {
        let first = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = first.local_addr().unwrap().port();
        if TcpListener::bind((Ipv6Addr::LOCALHOST, port)).is_ok() {
            return port;
        }
    }
}

struct Server(Option<Child>);

impl Server {
    /// Stops the process and returns everything it logged.
    fn stop(&mut self) -> String {
        let mut child = self.0.take().unwrap();
        child.kill().unwrap();
        let output = child.wait_with_output().unwrap();
        String::from_utf8_lossy(&[output.stdout, output.stderr].concat()).into_owned()
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        if self.0.is_some() {
            self.stop();
        }
    }
}

fn start(directory: &Path, port: u16) -> Server {
    let child = command(directory, &format!("127.0.0.1:{port}"), "1")
        .spawn()
        .unwrap();
    wait_for(Server(Some(child)), port)
}

fn wait_for(mut server: Server, port: u16) -> Server {
    let deadline = Instant::now() + Duration::from_secs(20);
    // The second listener is bound before either serves.
    while TcpStream::connect((Ipv6Addr::LOCALHOST, port)).is_err() {
        assert!(Instant::now() < deadline, "{}", server.stop());
        thread::sleep(Duration::from_millis(20));
    }
    server
}

fn exchange(address: SocketAddr, head: &str, body: &str) -> String {
    let mut stream = TcpStream::connect(address).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(20)))
        .unwrap();
    let length = body.len();
    write!(
        stream,
        "{head}\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n{body}"
    )
    .unwrap();
    let mut reply = String::new();
    stream.read_to_string(&mut reply).unwrap();
    reply
}

#[test]
fn both_addresses_serve_one_set_of_sessions_without_database_writes() {
    let directory = installation();
    let database = directory.path().join("mediarr.db");
    let before = fs::read(&database).unwrap();
    let port = free_port();
    let mut server = start(directory.path(), port);
    let ipv4 = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let ipv6 = SocketAddr::from((Ipv6Addr::LOCALHOST, port));
    let host = format!("Host: mediarr.localhost:{port}");
    let mutation =
        format!("{host}\r\nOrigin: http://mediarr.localhost:{port}\r\nX-Mediarr-Request: 1");

    let body = format!(r#"{{"username":"sam","password":"{PASSWORD}"}}"#);
    let reply = exchange(
        ipv6,
        &format!("POST /api/v1/session HTTP/1.1\r\n{mutation}\r\nContent-Type: application/json"),
        &body,
    );
    assert!(reply.starts_with("HTTP/1.1 200"), "{reply}");
    let cookie = reply
        .lines()
        .find_map(|line| line.strip_prefix("set-cookie: "))
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_owned();
    for address in [ipv4, ipv6] {
        let reply = exchange(
            address,
            &format!("GET /api/v1/modules HTTP/1.1\r\n{host}\r\nCookie: {cookie}"),
            "",
        );
        assert!(reply.starts_with("HTTP/1.1 200"), "{reply}");
    }
    let reply = exchange(
        ipv4,
        &format!("DELETE /api/v1/session HTTP/1.1\r\n{mutation}\r\nCookie: {cookie}"),
        "",
    );
    assert!(reply.starts_with("HTTP/1.1 204"), "{reply}");

    // The health check names `localhost` and must keep working.
    let check = command(directory.path(), &ipv4.to_string(), "1")
        .arg("healthcheck")
        .output()
        .unwrap();
    assert!(check.status.success(), "{check:?}");

    let log = server.stop();
    assert!(log.contains("signed in"), "{log}");
    assert!(log.contains("signed out"), "{log}");
    let value = cookie.split_once('=').unwrap().1;
    for secret in [PASSWORD, value, "argon2"] {
        assert!(!log.contains(secret), "{log}");
    }
    assert_eq!(fs::read(&database).unwrap(), before);
    let wal = fs::metadata(directory.path().join("mediarr.db-wal"));
    assert_eq!(wal.map_or(0, |log| log.len()), 0);
}

fn refused(directory: &Path, bind: &str, opt_in: &str) -> (i32, String) {
    let mut child = command(directory, bind, opt_in).spawn().unwrap();
    let deadline = Instant::now() + Duration::from_secs(20);
    while child.try_wait().unwrap().is_none() {
        if Instant::now() >= deadline {
            child.kill().unwrap();
            assert!(
                Instant::now() < deadline,
                "kept running with {bind} and {opt_in}"
            );
        }
        thread::sleep(Duration::from_millis(20));
    }
    let output = child.wait_with_output().unwrap();
    (
        output.status.code().unwrap(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

#[test]
fn a_port_taken_on_either_address_stops_the_start() {
    let directory = installation();
    for taken in ["127.0.0.1", "[::1]"] {
        // The port can be taken again between choosing and binding it.
        let (port, _other) = loop {
            let port = free_port();
            if let Ok(listener) = TcpListener::bind(format!("{taken}:{port}")) {
                break (port, listener);
            }
        };
        for bind in [format!("127.0.0.1:{port}"), format!("[::1]:{port}")] {
            let (code, message) = refused(directory.path(), &bind, "1");
            assert_eq!(code, 1, "{message}");
            assert!(message.contains(&format!("{taken}:{port}")), "{message}");
            assert!(message.contains("both"), "{message}");
        }
    }
}

#[test]
fn the_opt_in_needs_loopback_a_fixed_port_and_a_ready_account() {
    let directory = installation();
    for (bind, opt_in, expected) in [
        ("0.0.0.0:8967", "1", "MEDIARR_DEV_SIGNIN needs"),
        ("127.0.0.2:8967", "1", "MEDIARR_DEV_SIGNIN needs"),
        ("192.0.2.1:8967", "1", "MEDIARR_DEV_SIGNIN needs"),
        ("127.0.0.1:0", "1", "MEDIARR_DEV_SIGNIN needs"),
        ("127.0.0.1:8967", "yes", "must be 0 or 1"),
    ] {
        let (code, message) = refused(directory.path(), bind, opt_in);
        assert_eq!(code, 2, "{bind} {opt_in} {message}");
        assert!(message.contains(expected), "{message}");
    }
    fs::remove_file(directory.path().join("password-blocklist.txt")).unwrap();
    let bind = format!("127.0.0.1:{}", free_port());
    let (code, message) = refused(directory.path(), &bind, "1");
    assert_eq!(code, 1, "{message}");
    assert!(message.contains("password-blocklist.txt"), "{message}");
}

/// Answers every search with one made-up entry and counts the connections.
fn test_server() -> (u16, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let asked = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let count = std::sync::Arc::clone(&asked);
    thread::spawn(move || {
        for mut stream in listener.incoming().map_while(Result::ok) {
            count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let mut head = Vec::new();
            let mut byte = [0];
            while !head.ends_with(b"\r\n\r\n") && stream.read(&mut byte).is_ok_and(|n| n == 1) {
                head.push(byte[0]);
            }
            let body = r#"<rss version="2.0"><channel><item><title>Made up</title></item></channel></rss>"#;
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    (port, asked)
}

/// Every file in the configuration directory with its content, apart from the lock and
/// SQLite's shared-memory index, which a killed process leaves behind.
fn contents(directory: &Path) -> std::collections::BTreeMap<std::ffi::OsString, Vec<u8>> {
    fs::read_dir(directory)
        .unwrap()
        .map(|entry| entry.unwrap())
        .filter(|entry| {
            let name = entry.file_name();
            name != "mediarr.lock" && name != "mediarr.db-shm"
        })
        .filter(|entry| entry.metadata().unwrap().len() > 0)
        .map(|entry| (entry.file_name(), fs::read(entry.path()).unwrap()))
        .collect()
}

/// Signs in and searches once, returning the reply.
fn search_once(port: u16) -> String {
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let mutation = format!(
        "Host: mediarr.localhost:{port}\r\nOrigin: http://mediarr.localhost:{port}\r\nX-Mediarr-Request: 1\r\nContent-Type: application/json"
    );
    let reply = exchange(
        address,
        &format!("POST /api/v1/session HTTP/1.1\r\n{mutation}"),
        &format!(r#"{{"username":"sam","password":"{PASSWORD}"}}"#),
    );
    let cookie = reply
        .lines()
        .find_map(|line| line.strip_prefix("set-cookie: "))
        .unwrap()
        .split(';')
        .next()
        .unwrap();
    exchange(
        address,
        &format!("POST /api/v1/indexers/search HTTP/1.1\r\n{mutation}\r\nCookie: {cookie}"),
        r#"{"query":"private-search-text"}"#,
    )
}

#[test]
fn the_test_search_is_switched_on_and_off_across_restarts() {
    let directory = installation();
    let (fixture, asked) = test_server();
    let settings = directory.path().join("settings.json");
    let count = || asked.load(std::sync::atomic::Ordering::SeqCst);
    let run = |enabled: bool, variable: bool| {
        let list = if enabled { r#"["indexers"]"# } else { "[]" };
        fs::write(
            &settings,
            format!(r#"{{"version":1,"modules":{{"enabled":{list}}}}}"#),
        )
        .unwrap();
        private(&settings, 0o600);
        let before = contents(directory.path());
        let port = free_port();
        let mut process = command(directory.path(), &format!("127.0.0.1:{port}"), "1");
        if variable {
            process.env("MEDIARR_DEV_SEARCH_FIXTURE_PORT", fixture.to_string());
        }
        let mut server = wait_for(Server(Some(process.spawn().unwrap())), port);
        let reply = search_once(port);
        let log = server.stop();
        assert!(!log.contains("private-search-text"), "{log}");
        let after = contents(directory.path());
        assert!(
            after == before,
            "changed: {:?} then {:?}",
            before.keys(),
            after.keys()
        );
        (
            reply,
            log.contains("search of a development test server is on"),
        )
    };
    for (enabled, variable) in [(false, false), (false, true)] {
        let (reply, built) = run(enabled, variable);
        assert!(reply.starts_with("HTTP/1.1 404"), "{reply}");
        assert!(!built);
        assert_eq!(count(), 0);
    }
    let (reply, built) = run(true, true);
    assert!(reply.starts_with("HTTP/1.1 200"), "{reply}");
    assert!(reply.contains("Made up"), "{reply}");
    assert!(built);
    assert_eq!(count(), 1);
    let (reply, built) = run(false, true);
    assert!(reply.starts_with("HTTP/1.1 404"), "{reply}");
    assert!(!built);
    assert_eq!(count(), 1);

    // Enabled without the test server, and the test server without sign-in.
    fs::write(
        &settings,
        r#"{"version":1,"modules":{"enabled":["indexers"]}}"#,
    )
    .unwrap();
    let bind = format!("127.0.0.1:{}", free_port());
    let (code, message) = refused(directory.path(), &bind, "1");
    assert_eq!(code, 2, "{message}");
    assert!(message.contains("cannot be enabled"), "{message}");
    fs::remove_file(&settings).unwrap();
    for (value, opt_in, expected) in [
        ("8968", "0", "needs MEDIARR_DEV_SIGNIN=1"),
        ("127.0.0.1:8968", "1", "must be a port number"),
        ("0", "1", "must be a port number"),
    ] {
        let output = command(directory.path(), &bind, opt_in)
            .env("MEDIARR_DEV_SEARCH_FIXTURE_PORT", value)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2), "{output:?}");
        let message = String::from_utf8_lossy(&output.stderr).into_owned();
        assert!(message.contains(expected), "{message}");
    }
    assert_eq!(count(), 1);
}

/// The home network opt-in (ADR-017): nothing new without it, and no setup code after.
#[test]
fn the_network_sign_in_is_opt_in_and_logs_a_code_only_without_an_account() {
    let directory = tempfile::tempdir().unwrap();
    private(directory.path(), 0o700);
    storage::init(directory.path()).unwrap();
    let port = free_port();
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let get = |path: &str| {
        let head = format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}");
        exchange(address, &head, "")
    };
    let run = |mode: Option<&str>| {
        let mut command = command(directory.path(), &address.to_string(), "0");
        if let Some(mode) = mode {
            command.env("MEDIARR_SIGNIN", mode);
        }
        let server = Server(Some(command.spawn().unwrap()));
        let deadline = Instant::now() + Duration::from_secs(20);
        while TcpStream::connect(address).is_err() {
            assert!(Instant::now() < deadline, "did not listen");
            thread::sleep(Duration::from_millis(20));
        }
        server
    };

    for off in [None, Some(""), Some("off")] {
        let mut server = run(off);
        for path in ["/api/v1/session", "/api/v1/account"] {
            assert!(get(path).starts_with("HTTP/1.1 404"), "{off:?} {path}");
        }
        assert!(!server.stop().contains("setup code"));
    }

    let mut codes = Vec::new();
    for _ in 0..2 {
        let mut server = run(Some("lan"));
        assert!(get("/api/v1/session").contains("setup_required"));
        let log = server.stop();
        let code = log
            .lines()
            .find_map(|line| line.trim().strip_prefix("Mediarr setup code:  "))
            .unwrap_or_else(|| panic!("{log}"));
        assert_eq!(log.matches(code).count(), 1, "{log}");
        codes.push(code.to_owned());
    }
    assert_ne!(codes[0], codes[1]);

    open(directory.path())
        .create_first_account("sam", &accounts::hash(PASSWORD).unwrap())
        .unwrap();
    let mut server = run(Some("lan"));
    assert!(get("/api/v1/session").contains("unauthorized"));
    assert!(!server.stop().contains("setup code"));

    for (mode, dev, names, expected) in [
        ("yes", "0", "", "must be lan or off"),
        ("lan", "1", "", "Set only one"),
        ("lan", "0", "http://tower", "MEDIARR_ALLOWED_HOSTS must be"),
    ] {
        let mut command = command(directory.path(), "127.0.0.1:8967", dev);
        command
            .env("MEDIARR_SIGNIN", mode)
            .env("MEDIARR_ALLOWED_HOSTS", names);
        let output = command.output().unwrap();
        let message = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(2), "{message}");
        assert!(message.contains(expected), "{message}");
    }
}
