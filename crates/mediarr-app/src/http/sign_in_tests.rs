//! The routes over a temporary installation with a made-up account.

use std::fs;

use axum::http::request::Builder;
use http_body_util::BodyExt;
use tower::ServiceExt;

use super::*;
use crate::{
    accounts,
    dbcheck::{DatabaseCheck, Outcome},
    settings::{self, Settings},
    storage,
};

#[path = "contract_tests.rs"]
mod contract;
#[path = "network_tests.rs"]
mod network;
#[path = "search_tests.rs"]
mod searching;

const PASSWORD: &str = "zebra-quilt-canary-7391";
const HOST: &str = "mediarr.localhost:8967";
const ORIGIN: &str = "http://mediarr.localhost:8967";

fn private(path: &std::path::Path, content: &str) {
    fs::write(path, content).unwrap();
    #[cfg(unix)]
    fs::set_permissions(path, std::os::unix::fs::PermissionsExt::from_mode(0o600)).unwrap();
}

struct Server {
    directory: tempfile::TempDir,
    router: Router,
    sign_in: Arc<SignIn>,
    /// Holds the lock, as the server does.
    _store: Arc<std::sync::Mutex<storage::Store>>,
}

/// A check that no test of these routes starts.
fn no_check() -> DatabaseCheck {
    DatabaseCheck::with_work(std::time::Duration::from_secs(30), |_| {
        panic!("not asked for")
    })
}

fn facts() -> crate::http::Facts {
    crate::http::Facts {
        started: std::time::Instant::now(),
        schema_version: 2,
    }
}

fn server_with(password: &str) -> Server {
    server_built(password, None)
}

/// With the test search on, aimed at `port`.
fn server_with_search(port: u16) -> Server {
    server_built(PASSWORD, std::num::NonZeroU16::new(port))
}

fn server_built(password: &str, port: Option<std::num::NonZeroU16>) -> Server {
    let directory = tempfile::tempdir().unwrap();
    storage::init(directory.path()).unwrap();
    let mut store = storage::open(directory.path()).unwrap();
    store
        .create_first_account("sam", &accounts::hash(password).unwrap())
        .unwrap();
    private(
        &directory.path().join("password-blocklist.txt"),
        "made-up entry\n",
    );
    let state = Arc::new(SignIn::new(&store, directory.path(), 8967).unwrap());
    if port.is_some() {
        private(
            &directory.path().join("settings.json"),
            r#"{"version":1,"modules":{"enabled":["indexers"]}}"#,
        );
    }
    let settings = settings::load_with(directory.path(), port.is_some()).unwrap();
    let test_search = port.map_or(TestSearch::Off, |port| {
        TestSearch::On(Arc::new(crate::outbound::Fixture::new(port)))
    });
    // As the running program does, so that the library's routes are there.
    let store = Arc::new(std::sync::Mutex::new(store));
    state.attach(Arc::clone(&store));
    Server {
        router: crate::http::router_with_sign_in(
            state.clone(),
            &settings,
            facts(),
            no_check(),
            test_search,
        ),
        sign_in: state,
        directory,
        _store: store,
    }
}

fn server() -> Server {
    server_with(PASSWORD)
}

struct Reply {
    status: StatusCode,
    headers: HeaderMap,
    body: String,
}

impl Reply {
    fn cookie(&self) -> String {
        let value = self.headers[header::SET_COOKIE].to_str().unwrap();
        value.split(';').next().unwrap().to_owned()
    }
}

/// A request as Mediarr's own page would send it, with headers replaced or removed.
fn request(method: &str, path: &str, changes: &[(&str, Option<&str>)], body: &str) -> Builder {
    let mut headers = vec![("host", HOST.to_owned())];
    if method != "GET" {
        headers.push(("origin", ORIGIN.to_owned()));
        headers.push(("x-mediarr-request", "1".to_owned()));
        headers.push(("sec-fetch-site", "same-origin".to_owned()));
    }
    if !body.is_empty() {
        headers.push(("content-type", "application/json".to_owned()));
    }
    for (name, value) in changes {
        headers.retain(|(had, _)| had != name);
        if let Some(value) = value {
            headers.push((name, (*value).to_owned()));
        }
    }
    let mut builder = Request::builder().method(method).uri(path);
    for (name, value) in headers {
        builder = builder.header(name, value);
    }
    builder
}

async fn send_to(router: &Router, builder: Builder, body: impl Into<Body>) -> Reply {
    let request = builder.body(body.into()).unwrap();
    let response = router.clone().oneshot(request).await.unwrap();
    let (parts, body) = response.into_parts();
    let bytes = body.collect().await.unwrap().to_bytes();
    Reply {
        status: parts.status,
        headers: parts.headers,
        body: String::from_utf8(bytes.to_vec()).unwrap(),
    }
}

async fn send(
    server: &Server,
    method: &str,
    path: &str,
    changes: &[(&str, Option<&str>)],
    body: &str,
) -> Reply {
    let builder = request(method, path, changes, body);
    send_to(&server.router, builder, body.to_owned()).await
}

fn credentials(username: &str, password: &str) -> String {
    serde_json::json!({ "username": username, "password": password }).to_string()
}

async fn attempt(server: &Server, username: &str, password: &str) -> Reply {
    let body = credentials(username, password);
    send(server, "POST", "/api/v1/session", &[], &body).await
}

async fn signed_in(server: &Server) -> String {
    let reply = attempt(server, "sam", PASSWORD).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    reply.cookie()
}

async fn status_with(server: &Server, path: &str, cookie: &str) -> StatusCode {
    let changes = [("cookie", Some(cookie))];
    send(server, "GET", path, &changes, "").await.status
}

#[tokio::test]
async fn signing_in_opens_the_protected_routes_and_signing_out_closes_them() {
    let server = server();
    for path in ["/api/v1/session", "/api/v1/modules"] {
        let reply = send(&server, "GET", path, &[], "").await;
        assert_eq!(reply.status, StatusCode::UNAUTHORIZED, "{path}");
    }
    let reply = attempt(&server, "Sam", PASSWORD).await;
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(reply.body, r#"{"username":"sam","role":"admin"}"#);
    assert_eq!(reply.headers[header::CACHE_CONTROL], "no-store");
    let set = reply.headers[header::SET_COOKIE].to_str().unwrap();
    let cookie = reply.cookie();
    let (name, value) = cookie.split_once('=').unwrap();
    assert_eq!(name, "__Host-mediarr_session");
    assert!(signin::from_hex(value).is_some(), "{value}");
    assert_eq!(
        set,
        format!("{cookie}; Path=/; Max-Age=43200; Secure; HttpOnly; SameSite=Strict")
    );
    assert!(!reply.body.contains(value));
    assert!(
        !reply
            .headers
            .contains_key(header::ACCESS_CONTROL_ALLOW_ORIGIN)
    );

    let with = format!("other=1; {cookie}");
    assert_eq!(
        status_with(&server, "/api/v1/session", &with).await,
        StatusCode::OK
    );
    let changes = [("cookie", Some(cookie.as_str()))];
    let reply = send(&server, "GET", "/api/v1/modules", &changes, "").await;
    assert_eq!(reply.status, StatusCode::OK);
    let modules: serde_json::Value = serde_json::from_str(&reply.body).unwrap();
    assert_eq!(modules.as_array().unwrap().len(), CATALOG.len());
    assert_eq!(modules[0]["available"], false);

    let reply = send(&server, "DELETE", "/api/v1/session", &changes, "").await;
    assert_eq!(reply.status, StatusCode::NO_CONTENT);
    assert!(
        reply.headers[header::SET_COOKIE]
            .to_str()
            .unwrap()
            .starts_with("__Host-mediarr_session=; Path=/; Max-Age=0; Secure;")
    );
    for path in ["/api/v1/session", "/api/v1/modules"] {
        assert_eq!(
            status_with(&server, path, &cookie).await,
            StatusCode::UNAUTHORIZED
        );
    }
}

#[tokio::test]
async fn each_sign_in_makes_a_new_session_and_replaces_a_presented_one() {
    let server = server();
    let planted = format!("__Host-mediarr_session={}", "a".repeat(64));
    let body = credentials("sam", PASSWORD);
    let changes = [("cookie", Some(planted.as_str()))];
    let first = send(&server, "POST", "/api/v1/session", &changes, &body)
        .await
        .cookie();
    assert_ne!(first, planted);
    assert_eq!(
        status_with(&server, "/api/v1/session", &planted).await,
        StatusCode::UNAUTHORIZED
    );
    let changes = [("cookie", Some(first.as_str()))];
    let second = send(&server, "POST", "/api/v1/session", &changes, &body)
        .await
        .cookie();
    assert_ne!(first, second);
    assert_eq!(
        status_with(&server, "/api/v1/session", &first).await,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        status_with(&server, "/api/v1/session", &second).await,
        StatusCode::OK
    );
}

#[tokio::test]
async fn forged_repeated_and_malformed_cookies_are_refused() {
    let server = server();
    let good = signed_in(&server).await;
    let value = good.split_once('=').unwrap().1;
    for bad in [
        format!("__Host-mediarr_session={}", "0".repeat(64)),
        format!("mediarr_session={value}"),
        format!("__host-mediarr_session={value}"),
        format!("__Host-mediarr_session={}", value.to_uppercase()),
        format!("__Host-mediarr_session={}", &value[1..]),
        format!("__Host-mediarr_session=\"{value}\""),
        format!("{good}; {good}"),
        "__Host-mediarr_session".to_owned(),
        String::new(),
    ] {
        assert_eq!(
            status_with(&server, "/api/v1/modules", &bad).await,
            StatusCode::UNAUTHORIZED,
            "{bad}"
        );
    }
    assert_eq!(
        status_with(&server, "/api/v1/modules", &good).await,
        StatusCode::OK
    );
}

#[tokio::test]
async fn a_restart_ends_every_session() {
    let server = server();
    let cookie = signed_in(&server).await;
    let state = SignIn::new(
        &server._store.lock().unwrap(),
        server.directory.path(),
        8967,
    )
    .unwrap();
    let settings = settings::load(server.directory.path()).unwrap();
    let restarted = crate::http::router_with_sign_in(
        Arc::new(state),
        &settings,
        facts(),
        no_check(),
        TestSearch::Off,
    );
    let builder = request("GET", "/api/v1/session", &[("cookie", Some(&cookie))], "");
    let reply = send_to(&restarted, builder, "").await;
    assert_eq!(reply.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn only_the_canonical_host_reaches_the_account_routes() {
    let server = server();
    let cookie = signed_in(&server).await;
    for host in [
        None,
        Some("localhost:8967"),
        Some("127.0.0.1:8967"),
        Some("[::1]:8967"),
        Some("mediarr.localhost"),
        Some("mediarr.localhost:8968"),
        Some("MEDIARR.localhost:8967"),
        Some("mediarr.localhost.:8967"),
        Some("evil.example:8967"),
    ] {
        for (method, path) in [
            ("GET", "/api/v1/session"),
            ("GET", "/api/v1/modules"),
            ("GET", "/api/v1/setup"),
            ("GET", "/api/v1/system"),
            ("GET", "/api/v1/diagnostics/database-check"),
            ("POST", "/api/v1/diagnostics/database-check"),
            ("DELETE", "/api/v1/diagnostics/database-check/0"),
            ("DELETE", "/api/v1/session"),
        ] {
            let changes = [("host", host), ("cookie", Some(cookie.as_str()))];
            let reply = send(&server, method, path, &changes, "").await;
            assert_eq!(
                reply.status,
                StatusCode::FORBIDDEN,
                "{method} {path} {host:?}"
            );
        }
        // Liveness and the page are not tied to the name.
        let reply = send(&server, "GET", "/api/v1/health", &[("host", host)], "").await;
        assert_eq!(reply.status, StatusCode::OK);
    }
    // A second Host header, or an absolute target naming another host.
    let builder = request("GET", "/api/v1/session", &[("cookie", Some(&cookie))], "")
        .header("host", "evil.example");
    let reply = send_to(&server.router, builder, "").await;
    assert_eq!(reply.status, StatusCode::FORBIDDEN);
    let builder = request(
        "GET",
        "http://evil.example/api/v1/session",
        &[("cookie", Some(&cookie))],
        "",
    );
    let reply = send_to(&server.router, builder, "").await;
    assert_eq!(reply.status, StatusCode::FORBIDDEN);
    assert_eq!(
        status_with(&server, "/api/v1/session", &cookie).await,
        StatusCode::OK
    );
}

#[tokio::test]
async fn other_pages_cannot_sign_in_or_out() {
    let server = server();
    let cookie = signed_in(&server).await;
    let body = credentials("sam", PASSWORD);
    let cases: [(&str, Option<&str>); 9] = [
        ("origin", None),
        ("origin", Some("null")),
        ("origin", Some("http://localhost:8967")),
        // The residual of ADR-007: another port receives the cookie, but cannot use it
        // from a browser. A stolen cookie replayed by a program is not stopped by this.
        ("origin", Some("http://mediarr.localhost:9000")),
        ("origin", Some("https://mediarr.localhost:8967")),
        ("x-mediarr-request", None),
        ("x-mediarr-request", Some("0")),
        ("sec-fetch-site", Some("same-site")),
        ("sec-fetch-site", Some("cross-site")),
    ];
    for change in cases {
        for (method, body) in [("POST", body.as_str()), ("DELETE", "")] {
            let changes = [change, ("cookie", Some(cookie.as_str()))];
            let reply = send(&server, method, "/api/v1/session", &changes, body).await;
            assert_eq!(reply.status, StatusCode::FORBIDDEN, "{method} {change:?}");
            assert!(!reply.headers.contains_key(header::SET_COOKIE));
        }
    }
    for kind in [
        None,
        Some("text/plain"),
        Some("application/x-www-form-urlencoded"),
    ] {
        let changes = [("content-type", kind)];
        let reply = send(&server, "POST", "/api/v1/session", &changes, &body).await;
        assert_eq!(reply.status, StatusCode::FORBIDDEN, "{kind:?}");
    }
    assert_eq!(
        status_with(&server, "/api/v1/session", &cookie).await,
        StatusCode::OK
    );
    // Sec-Fetch-Site is optional, and a preflight gets no permission.
    let changes = [("sec-fetch-site", None)];
    let reply = send(&server, "POST", "/api/v1/session", &changes, &body).await;
    assert_eq!(reply.status, StatusCode::OK);
    let reply = send(&server, "OPTIONS", "/api/v1/session", &[], "").await;
    assert_eq!(reply.status, StatusCode::METHOD_NOT_ALLOWED);
    assert!(
        !reply
            .headers
            .contains_key(header::ACCESS_CONTROL_ALLOW_ORIGIN)
    );
}

#[tokio::test]
async fn every_wrong_credential_gets_the_same_answer_and_nothing_is_echoed() {
    let server = server();
    let long = "canary ".repeat(200);
    let mut answers = Vec::new();
    for (name, password) in [
        ("sam", WRONG),
        ("kim", PASSWORD),
        ("not a name!", PASSWORD),
        ("sam", long.as_str()),
    ] {
        let reply = attempt(&server, name, password).await;
        assert!(!reply.headers.contains_key(header::SET_COOKIE));
        answers.push((reply.status, reply.headers, reply.body));
    }
    assert_eq!(answers[0].0, StatusCode::UNAUTHORIZED);
    assert!(answers.iter().all(|answer| *answer == answers[0]));
    assert!(!answers[0].2.contains("canary"));
}

#[tokio::test]
async fn unreadable_and_oversized_bodies_are_refused_without_counting() {
    let server = server();
    let extra = r#"{"username":"sam","password":"x","unknown":true}"#;
    let huge = credentials("sam", &"q".repeat(MAX_BODY));
    for body in ["{", "[]", extra, huge.as_str()] {
        for _ in 0..3 {
            let reply = send(&server, "POST", "/api/v1/session", &[], body).await;
            assert_eq!(reply.status, StatusCode::BAD_REQUEST, "{body:.40}");
        }
    }
    signed_in(&server).await;
}

#[tokio::test(start_paused = true)]
async fn a_body_that_never_arrives_is_given_up() {
    let server = server();
    let builder = request("POST", "/api/v1/session", &[], "{");
    let stalled = Body::from_stream(Never);
    let reply = send_to(&server.router, builder, stalled).await;
    assert_eq!(reply.status, StatusCode::REQUEST_TIMEOUT);
}

struct Never;

impl futures_core::Stream for Never {
    type Item = Result<Vec<u8>, std::io::Error>;

    fn poll_next(
        self: std::pin::Pin<&mut Self>,
        _: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<Self::Item>> {
        std::task::Poll::Pending
    }
}

#[tokio::test]
async fn repeated_failures_are_delayed_even_for_the_right_password() {
    let server = server();
    for _ in 0..signin::FREE_FAILURES {
        let reply = attempt(&server, "sam", "walnut-ferry-canary-4826").await;
        assert_eq!(reply.status, StatusCode::UNAUTHORIZED);
    }
    server.sign_in.restart_delay(Duration::from_secs(1));
    for name in ["sam", "kim"] {
        let reply = attempt(&server, name, PASSWORD).await;
        assert_eq!(reply.status, StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(reply.headers[header::RETRY_AFTER], "1");
        assert!(!reply.headers.contains_key(header::SET_COOKIE));
    }
    tokio::time::sleep(Duration::from_millis(1100)).await;
    signed_in(&server).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn only_one_password_is_checked_at_a_time() {
    let server = server();
    let (first, second, third) = tokio::join!(
        attempt(&server, "sam", PASSWORD),
        attempt(&server, "sam", PASSWORD),
        attempt(&server, "sam", PASSWORD),
    );
    let statuses = [first.status, second.status, third.status];
    let count = |status| statuses.iter().filter(|had| **had == status).count();
    assert_eq!(count(StatusCode::OK), 1, "{statuses:?}");
    assert_eq!(count(StatusCode::TOO_MANY_REQUESTS), 2, "{statuses:?}");
}

const WRONG: &str = "walnut-ferry-canary-4826";

fn list(server: &Server) -> std::path::PathBuf {
    server.directory.path().join("password-blocklist.txt")
}

/// The status, headers and body for each name and password.
async fn answers(server: &Server, attempts: &[(&str, &str)]) -> Vec<(u16, HeaderMap, String)> {
    let mut answers = Vec::new();
    for (name, password) in attempts {
        let reply = attempt(server, name, password).await;
        answers.push((reply.status.as_u16(), reply.headers, reply.body));
    }
    answers
}

#[tokio::test]
async fn a_right_but_no_longer_allowed_password_looks_like_a_wrong_one() {
    let listed = server();
    private(&list(&listed), &format!("{PASSWORD}\n"));
    let found = answers(
        &listed,
        &[
            ("sam", PASSWORD),
            ("sam", WRONG),
            ("kim", PASSWORD),
            ("kim", WRONG),
        ],
    )
    .await;
    assert_eq!(found[0].0, 401);
    assert!(found.iter().all(|answer| *answer == found[0]), "{found:?}");
    assert!(found[0].2.contains("reset-password"));

    // A rule the stored password never met, whatever the file says.
    let weak = server_with("password password");
    let other = answers(&weak, &[("sam", "password password")]).await;
    assert_eq!(other[0], found[0]);
}

#[tokio::test]
async fn an_unusable_list_refuses_every_credential_alike() {
    let server = server();
    for content in [Some("bad\n\n"), Some(""), None] {
        match content {
            Some(content) => private(&list(&server), content),
            None => fs::remove_file(list(&server)).unwrap(),
        }
        let found = answers(
            &server,
            &[("sam", PASSWORD), ("sam", WRONG), ("kim", PASSWORD)],
        )
        .await;
        assert_eq!(found[0].0, 503, "{content:?}");
        assert!(found.iter().all(|answer| *answer == found[0]), "{found:?}");
        assert!(!found[0].1.contains_key(header::SET_COOKIE));
        // Three of the free attempts are used; start the count again for the next file.
        private(&list(&server), "made-up entry\n");
        signed_in(&server).await;
    }
}

#[tokio::test]
async fn only_an_issued_session_clears_the_failure_count() {
    let server = server();
    // The right password, refused because it is listed, still counts.
    private(&list(&server), &format!("{PASSWORD}\n"));
    for _ in 0..signin::FREE_FAILURES {
        let reply = attempt(&server, "sam", PASSWORD).await;
        assert_eq!(reply.status, StatusCode::UNAUTHORIZED);
    }
    server.sign_in.restart_delay(Duration::from_secs(1));
    let reply = attempt(&server, "sam", PASSWORD).await;
    assert_eq!(reply.status, StatusCode::TOO_MANY_REQUESTS);

    // A session clears it: the free attempts are all available again.
    private(&list(&server), "made-up entry\n");
    tokio::time::sleep(Duration::from_millis(1100)).await;
    signed_in(&server).await;
    for _ in 0..signin::FREE_FAILURES {
        let reply = attempt(&server, "sam", WRONG).await;
        assert_eq!(reply.status, StatusCode::UNAUTHORIZED);
    }
}

/// Not a pass or fail check. Run with
/// `cargo test --release -p mediarr-app measure_sign_in -- --ignored --nocapture`.
#[tokio::test]
#[ignore = "a measurement, not a check"]
async fn measure_sign_in_with_the_largest_lists() {
    let server = server();
    // At the line limit, at the byte limit, and at the byte limit with text to compose.
    let cases = [
        ("one short line", "made-up entry\n".to_owned()),
        (
            "500,000 ASCII lines",
            format!("{}\n", "q".repeat(32)).repeat(500_000),
        ),
        (
            "16 MiB of long ASCII lines",
            format!("{}\n", "q".repeat(1023)).repeat(16 * 1024),
        ),
        (
            "16 MiB of decomposed text",
            format!("{}q\n", "e\u{301}".repeat(340)).repeat(16 * 1024),
        ),
    ];
    for (name, content) in cases {
        private(&list(&server), &content);
        let mut times: Vec<_> = Vec::new();
        for _ in 0..5 {
            let started = std::time::Instant::now();
            signed_in(&server).await;
            times.push(started.elapsed().as_millis());
        }
        times.sort_unstable();
        println!(
            "{name}: {} bytes, median {} ms, max {} ms",
            content.len(),
            times[2],
            times[4]
        );
    }
}

#[tokio::test]
async fn without_opt_in_the_account_routes_do_not_exist() {
    let router = crate::http::router();
    for (method, path) in [
        ("GET", "/api/v1/session"),
        ("POST", "/api/v1/session"),
        ("DELETE", "/api/v1/session"),
        ("GET", "/api/v1/modules"),
        ("GET", "/api/v1/setup"),
        ("GET", "/api/v1/system"),
        ("GET", "/api/v1/diagnostics/database-check"),
        ("POST", "/api/v1/diagnostics/database-check"),
        ("DELETE", "/api/v1/diagnostics/database-check/0"),
    ] {
        let reply = send_to(&router, request(method, path, &[], ""), "").await;
        assert_eq!(reply.status, StatusCode::NOT_FOUND, "{method} {path}");
    }
}

#[test]
fn sign_in_needs_one_administrator_an_accepted_hash_and_a_list() {
    let directory = tempfile::tempdir().unwrap();
    storage::init(directory.path()).unwrap();
    let file = directory.path().join("password-blocklist.txt");
    let refusal = |store: &storage::Store| {
        SignIn::new(store, directory.path(), 8967)
            .err()
            .unwrap()
            .to_string()
    };
    let store = storage::open(directory.path()).unwrap();
    assert!(refusal(&store).contains("there is no account"));
    drop(store);

    let good = accounts::hash(PASSWORD).unwrap();
    let change = |statement: String| {
        rusqlite::Connection::open(directory.path().join(storage::DATABASE_FILE))
            .unwrap()
            .execute_batch(&statement)
            .unwrap();
    };
    let open = || storage::open(directory.path()).unwrap();
    change(format!(
        "INSERT INTO users VALUES (1, 'sam', '{good}', 'admin', 'now');"
    ));
    assert!(refusal(&open()).contains("list of refused passwords"));
    for (content, expected) in [("", "is empty"), ("a\n\n", "Line 2")] {
        private(&file, content);
        assert!(refusal(&open()).contains(expected));
    }
    private(&file, "made-up entry\n");
    assert!(SignIn::new(&open(), directory.path(), 8967).is_ok());

    for bad in [
        good.replace("m=19456", "m=19457"),
        good.replace("t=2", "t=3"),
        good.replace("p=1", "p=2"),
        good.replace("argon2id", "argon2i"),
        good.replace("v=19", "v=16"),
        good.replace("p=1$", "p=1,keyid=AAAA$"),
        good[..good.len() - 4].to_owned(),
        "hash".to_owned(),
        format!("{good}$extra"),
    ] {
        change(format!("UPDATE users SET password_hash = '{bad}';"));
        assert!(refusal(&open()).contains("accepted form"), "{bad}");
    }
    change(format!(
        "UPDATE users SET password_hash = '{good}', role = 'viewer';"
    ));
    assert!(refusal(&open()).contains("exactly one valid administrator"));
    change("UPDATE users SET role = 'admin', username = 'No Good';".to_owned());
    assert!(refusal(&open()).contains("exactly one valid administrator"));
}

/// Every file in the directory with its content.
fn files(directory: &std::path::Path) -> Vec<(std::ffi::OsString, Vec<u8>)> {
    let mut found: Vec<_> = fs::read_dir(directory)
        .unwrap()
        .map(|entry| entry.unwrap())
        // Held open and locked by the server, and empty.
        .filter(|entry| entry.file_name() != storage::LOCK_FILE)
        .map(|entry| (entry.file_name(), fs::read(entry.path()).unwrap()))
        .collect();
    found.sort();
    found
}

async fn setup(router: &Router, cookie: Option<&str>) -> Reply {
    let changes = [("cookie", cookie)];
    send_to(router, request("GET", "/api/v1/setup", &changes, ""), "").await
}

#[tokio::test]
async fn setup_needs_a_session_and_reports_the_settings_read_at_start() {
    let server = server();
    assert_eq!(
        setup(&server.router, None).await.status,
        StatusCode::UNAUTHORIZED
    );
    let cookie = signed_in(&server).await;
    let before = files(server.directory.path());

    let reply = setup(&server.router, Some(&cookie)).await;
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(reply.headers[header::CACHE_CONTROL], "no-store");
    let body: serde_json::Value = serde_json::from_str(&reply.body).unwrap();
    assert_eq!(body["source"], "defaults");
    assert_eq!(body.as_object().unwrap().len(), 2);
    let modules = body["modules"].as_array().unwrap();
    assert_eq!(modules.len(), crate::modules::CATALOG.len());
    for module in modules {
        assert_eq!(module.as_object().unwrap().len(), 5, "{module}");
        assert_eq!(module["status"], "planned");
        assert_eq!(module["available"], false);
        assert_eq!(module["enabled"], false);
    }
    assert!(!reply.body.contains("settings.json"), "{}", reply.body);
    assert_eq!(files(server.directory.path()), before);

    // Nothing written or broken afterwards is seen until a restart.
    let file = server.directory.path().join(settings::FILE);
    for content in [settings::EXAMPLE, "{"] {
        private(&file, content);
        assert_eq!(setup(&server.router, Some(&cookie)).await.body, reply.body);
    }
    private(&file, settings::EXAMPLE);
    let state = SignIn::new(
        &server._store.lock().unwrap(),
        server.directory.path(),
        8967,
    )
    .unwrap();
    let loaded = settings::load(server.directory.path()).unwrap();
    let restarted = crate::http::router_with_sign_in(
        Arc::new(state),
        &loaded,
        facts(),
        no_check(),
        TestSearch::Off,
    );
    assert_eq!(
        setup(&restarted, Some(&cookie)).await.status,
        StatusCode::UNAUTHORIZED
    );
    let body = credentials("sam", PASSWORD);
    let signing_in = request("POST", "/api/v1/session", &[], &body);
    let cookie = send_to(&restarted, signing_in, body).await.cookie();
    let after = setup(&restarted, Some(&cookie)).await;
    assert!(after.body.contains(r#""source":"file""#), "{}", after.body);
}

#[tokio::test]
async fn setup_shows_what_the_snapshot_enables_and_offers_no_change() {
    let server = server();
    let state = SignIn::new(
        &server._store.lock().unwrap(),
        server.directory.path(),
        8967,
    )
    .unwrap();
    // No build can load this yet; the view must still report it faithfully.
    let loaded = Settings {
        source: settings::Source::File,
        enabled: vec!["shoko"],
    };
    let router = crate::http::router_with_sign_in(
        Arc::new(state),
        &loaded,
        facts(),
        no_check(),
        TestSearch::Off,
    );
    let body = credentials("sam", PASSWORD);
    let signing_in = request("POST", "/api/v1/session", &[], &body);
    let cookie = send_to(&router, signing_in, body).await.cookie();
    let reply = setup(&router, Some(&cookie)).await;
    let body: serde_json::Value = serde_json::from_str(&reply.body).unwrap();
    for module in body["modules"].as_array().unwrap() {
        assert_eq!(module["enabled"], module["id"] == "shoko", "{module}");
    }

    for method in ["POST", "PUT", "PATCH", "DELETE"] {
        let changes = [("cookie", Some(cookie.as_str()))];
        let asking = request(method, "/api/v1/setup", &changes, "{}");
        let reply = send_to(&router, asking, "{}").await;
        assert_eq!(reply.status, StatusCode::METHOD_NOT_ALLOWED, "{method}");
    }
}

#[tokio::test]
async fn an_expired_session_does_not_reach_setup() {
    let server = server();
    let state = Arc::new(
        SignIn::new(
            &server._store.lock().unwrap(),
            server.directory.path(),
            8967,
        )
        .unwrap(),
    );
    let loaded = settings::load(server.directory.path()).unwrap();
    let router = crate::http::router_with_sign_in(
        Arc::clone(&state),
        &loaded,
        facts(),
        no_check(),
        TestSearch::Off,
    );
    let body = credentials("sam", PASSWORD);
    let signing_in = request("POST", "/api/v1/session", &[], &body);
    let cookie = send_to(&router, signing_in, body).await.cookie();
    assert_eq!(setup(&router, Some(&cookie)).await.status, StatusCode::OK);
    state.expire_sessions();
    assert_eq!(
        setup(&router, Some(&cookie)).await.status,
        StatusCode::UNAUTHORIZED
    );
}

async fn system(router: &Router, cookie: Option<&str>) -> Reply {
    let changes = [("cookie", cookie)];
    send_to(router, request("GET", "/api/v1/system", &changes, ""), "").await
}

#[tokio::test]
async fn system_needs_a_live_session_and_reports_what_is_held_in_memory() {
    let server = server();
    let state = Arc::new(
        SignIn::new(
            &server._store.lock().unwrap(),
            server.directory.path(),
            8967,
        )
        .unwrap(),
    );
    let loaded = settings::load(server.directory.path()).unwrap();
    let started = std::time::Instant::now()
        .checked_sub(std::time::Duration::from_millis(90_500))
        .unwrap();
    let facts = crate::http::Facts {
        started,
        schema_version: server._store.lock().unwrap().schema_version,
    };
    let router = crate::http::router_with_sign_in(
        Arc::clone(&state),
        &loaded,
        facts,
        no_check(),
        TestSearch::Off,
    );
    assert_eq!(system(&router, None).await.status, StatusCode::UNAUTHORIZED);
    let body = credentials("sam", PASSWORD);
    let signing_in = request("POST", "/api/v1/session", &[], &body);
    let cookie = send_to(&router, signing_in, body).await.cookie();
    let before = files(server.directory.path());

    let reply = system(&router, Some(&cookie)).await;
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(reply.headers[header::CACHE_CONTROL], "no-store");
    let first: serde_json::Value = serde_json::from_str(&reply.body).unwrap();
    assert_eq!(first.as_object().unwrap().len(), 3, "{first}");
    assert_eq!(first["version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(first["schema_version"], 4);
    // Seconds, not milliseconds.
    let uptime = first["uptime_seconds"].as_u64().unwrap();
    assert!((90..150).contains(&uptime), "{uptime}");
    let later = system(&router, Some(&cookie)).await;
    let later: serde_json::Value = serde_json::from_str(&later.body).unwrap();
    assert!(later["uptime_seconds"].as_u64().unwrap() >= uptime);
    assert_eq!(files(server.directory.path()), before);

    // Liveness says no more than before.
    let health = request("GET", "/api/v1/health", &[], "");
    assert_eq!(
        send_to(&router, health, "").await.body,
        r#"{"status":"ok"}"#
    );
    for method in ["POST", "DELETE"] {
        let changes = [("cookie", Some(cookie.as_str()))];
        let asking = request(method, "/api/v1/system", &changes, "{}");
        let reply = send_to(&router, asking, "{}").await;
        assert_eq!(reply.status, StatusCode::METHOD_NOT_ALLOWED, "{method}");
    }
    state.expire_sessions();
    assert_eq!(
        system(&router, Some(&cookie)).await.status,
        StatusCode::UNAUTHORIZED
    );
}

const CHECK: &str = "/api/v1/diagnostics/database-check";

/// A server's routes with this check behind them, and a session.
async fn checking(server: &Server, check: DatabaseCheck) -> (Router, String) {
    let state = SignIn::new(
        &server._store.lock().unwrap(),
        server.directory.path(),
        8967,
    )
    .unwrap();
    let loaded = settings::load(server.directory.path()).unwrap();
    let router =
        crate::http::router_with_sign_in(Arc::new(state), &loaded, facts(), check, TestSearch::Off);
    let body = credentials("sam", PASSWORD);
    let signing_in = request("POST", "/api/v1/session", &[], &body);
    let cookie = send_to(&router, signing_in, body).await.cookie();
    (router, cookie)
}

async fn ask(router: &Router, method: &str, path: &str, cookie: &str) -> (StatusCode, String) {
    let body = if method == "POST" { "{}" } else { "" };
    let changes = [("cookie", Some(cookie))];
    let reply = send_to(router, request(method, path, &changes, body), body).await;
    assert_eq!(reply.headers[header::CACHE_CONTROL], "no-store", "{method}");
    assert!(
        !reply.headers.contains_key("access-control-allow-origin"),
        "{method}"
    );
    (reply.status, reply.body)
}

fn field(body: &str, name: &str) -> serde_json::Value {
    serde_json::from_str::<serde_json::Value>(body).unwrap()[name].clone()
}

#[tokio::test]
async fn the_real_check_runs_over_the_routes_and_changes_neither_database_nor_log() {
    let server = server();
    let check = DatabaseCheck::new(&server._store.lock().unwrap());
    let (router, cookie) = checking(&server, check.clone()).await;
    let before = files(server.directory.path());
    // The shared-memory index is SQLite's own working file.
    let kept = |files: Vec<(std::ffi::OsString, Vec<u8>)>| -> Vec<_> {
        files
            .into_iter()
            .filter(|(name, _)| name != "mediarr.db-shm")
            .collect()
    };

    let (status, body) = ask(&router, "GET", CHECK, &cookie).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(field(&body, "state"), "not_run");
    assert_eq!(field(&body, "id"), serde_json::Value::Null);

    let (status, started) = ask(&router, "POST", CHECK, &cookie).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{started}");
    assert!(check.wait(std::time::Duration::from_secs(10)));
    let (_, body) = ask(&router, "GET", CHECK, &cookie).await;
    assert_eq!(field(&body, "state"), "finished");
    assert_eq!(field(&body, "outcome"), "no_problems", "{body}");
    assert_eq!(field(&body, "id"), field(&started, "id"));
    assert_eq!(field(&body, "id").as_str().unwrap().len(), 16);
    assert_eq!(kept(files(server.directory.path())), kept(before));
}

#[tokio::test]
async fn a_running_check_is_neither_doubled_nor_cancelled_by_a_stale_id() {
    let server = server();
    let check = DatabaseCheck::with_work(std::time::Duration::from_secs(30), |stop| {
        loop {
            if let Some(outcome) = stop.outcome() {
                return outcome;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    });
    let (router, cookie) = checking(&server, check.clone()).await;

    let (_, started) = ask(&router, "POST", CHECK, &cookie).await;
    let id = field(&started, "id").as_str().unwrap().to_owned();
    let (status, body) = ask(&router, "POST", CHECK, &cookie).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert!(body.contains("check_running"), "{body}");
    for stale in ["0000000000000000", "0", "x", &format!("+{}", &id[1..])] {
        let path = format!("{CHECK}/{stale}");
        let (status, body) = ask(&router, "DELETE", &path, &cookie).await;
        assert_eq!(status, StatusCode::CONFLICT, "{stale}");
        assert!(body.contains("no_such_check"), "{body}");
    }
    let (_, body) = ask(&router, "GET", CHECK, &cookie).await;
    assert_eq!(field(&body, "state"), "running");

    let path = format!("{CHECK}/{id}");
    let (status, _) = ask(&router, "DELETE", &path, &cookie).await;
    assert_eq!(status, StatusCode::ACCEPTED);
    assert!(check.wait(std::time::Duration::from_secs(10)));
    let (_, body) = ask(&router, "GET", CHECK, &cookie).await;
    assert_eq!(field(&body, "outcome"), "cancelled");
}

#[tokio::test]
async fn nothing_is_started_by_a_request_that_is_refused() {
    let server = server();
    let (started, starts) = std::sync::mpsc::channel();
    let check = DatabaseCheck::with_work(std::time::Duration::from_secs(30), move |_| {
        started.send(()).unwrap();
        Outcome::NoProblems
    });
    let (router, cookie) = checking(&server, check.clone()).await;
    let session = ("cookie", Some(cookie.as_str()));
    let forged = "__Host-mediarr_session=00";
    for (changes, expected) in [
        (vec![], StatusCode::UNAUTHORIZED),
        (vec![("cookie", Some(forged))], StatusCode::UNAUTHORIZED),
        (
            vec![session, ("host", Some("localhost:8967"))],
            StatusCode::FORBIDDEN,
        ),
        (vec![session, ("origin", None)], StatusCode::FORBIDDEN),
        (
            vec![session, ("origin", Some("http://evil.example"))],
            StatusCode::FORBIDDEN,
        ),
        (
            vec![session, ("x-mediarr-request", None)],
            StatusCode::FORBIDDEN,
        ),
        (
            vec![session, ("sec-fetch-site", Some("cross-site"))],
            StatusCode::FORBIDDEN,
        ),
        (
            vec![session, ("content-type", Some("text/plain"))],
            StatusCode::FORBIDDEN,
        ),
    ] {
        let asking = request("POST", CHECK, &changes, "{}");
        let reply = send_to(&router, asking, "{}").await;
        assert_eq!(reply.status, expected, "{changes:?}");
    }
    let changes = [session];
    let reply = send_to(&router, request("OPTIONS", CHECK, &changes, ""), "").await;
    assert_ne!(reply.status, StatusCode::OK);
    assert!(!reply.headers.contains_key("access-control-allow-origin"));
    assert!(check.wait(std::time::Duration::from_secs(10)));
    assert!(starts.try_recv().is_err());
}
