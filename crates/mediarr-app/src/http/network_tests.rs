//! The home network sign-in (ADR-017): setup, addresses and sessions.

use std::sync::{Arc, Mutex};

use super::*;
use crate::hosts::Allowed;

const HOST: &str = "192.168.1.10:8967";
const ORIGIN: &str = "http://192.168.1.10:8967";
const NEW_PASSWORD: &str = "walnut-ferry-canary-4826";

struct Network {
    directory: tempfile::TempDir,
    store: Arc<Mutex<storage::Store>>,
    router: Router,
    sign_in: Arc<SignIn>,
    code: Option<String>,
}

fn serve(directory: tempfile::TempDir, store: Arc<Mutex<storage::Store>>) -> Network {
    let allowed = Allowed::new("tower.lan").unwrap();
    let (sign_in, code) = SignIn::lan(&store, directory.path(), allowed).unwrap();
    let sign_in = Arc::new(sign_in);
    let settings = settings::load_with(directory.path(), false).unwrap();
    let router = crate::http::router_with_sign_in(
        sign_in.clone(),
        &settings,
        facts(),
        no_check(),
        TestSearch::Off,
    );
    Network {
        directory,
        store,
        router,
        sign_in,
        code,
    }
}

/// A new installation: a database and no account, and no list of refused passwords.
fn fresh() -> Network {
    let directory = tempfile::tempdir().unwrap();
    storage::init(directory.path()).unwrap();
    let store = storage::open(directory.path()).unwrap();
    serve(directory, Arc::new(Mutex::new(store)))
}

impl Network {
    async fn call(
        &self,
        method: &str,
        path: &str,
        changes: &[(&str, Option<&str>)],
        body: &str,
    ) -> Reply {
        let mut headers = vec![("host", Some(HOST))];
        if method != "GET" {
            headers.push(("origin", Some(ORIGIN)));
            // A browser sends no fetch metadata over plain HTTP.
            headers.push(("sec-fetch-site", None));
        }
        headers.extend_from_slice(changes);
        send_to(
            &self.router,
            request(method, path, &headers, body),
            body.to_owned(),
        )
        .await
    }

    async fn create(&self, code: &str, username: &str, password: &str) -> Reply {
        let body = serde_json::json!({
            "code": code, "username": username, "password": password,
        });
        self.call("POST", "/api/v1/account", &[], &body.to_string())
            .await
    }

    fn has_account(&self) -> bool {
        self.store.lock().unwrap().has_account().unwrap()
    }

    fn code(&self) -> &str {
        self.code.as_deref().unwrap()
    }
}

fn error_code(reply: &Reply) -> String {
    let body: serde_json::Value = serde_json::from_str(&reply.body).unwrap();
    body["error"]["code"].as_str().unwrap().to_owned()
}

#[tokio::test]
async fn the_first_account_needs_the_code_and_the_code_works_once() {
    let server = fresh();
    let reply = server.call("GET", "/api/v1/session", &[], "").await;
    assert_eq!(reply.status, StatusCode::UNAUTHORIZED);
    assert_eq!(error_code(&reply), "setup_required");
    contract::documented("/api/v1/session", "GET", &reply);
    // Nobody can sign in before there is an account.
    let body = credentials("sam", NEW_PASSWORD);
    let reply = server.call("POST", "/api/v1/session", &[], &body).await;
    assert_eq!(reply.status, StatusCode::UNAUTHORIZED);

    let code = server.code().to_owned();
    assert_eq!(code.len(), 19, "{code}");
    for wrong in ["", "0000-0000-0000-0000", &code[..18], "é"] {
        let reply = server.create(wrong, "sam", NEW_PASSWORD).await;
        assert_eq!(reply.status, StatusCode::FORBIDDEN, "{wrong}");
        assert_eq!(error_code(&reply), "wrong_setup_code");
        assert!(!reply.headers.contains_key(header::SET_COOKIE));
        contract::documented("/api/v1/account", "POST", &reply);
    }
    // Without the code, the name and password are not even judged.
    let reply = server.create("wrong", "s", "short").await;
    assert_eq!(error_code(&reply), "wrong_setup_code");
    for (name, password) in [
        ("s", NEW_PASSWORD),
        ("sam", "short"),
        ("sam", "mediarrpassword1"),
    ] {
        let reply = server.create(&code, name, password).await;
        assert_eq!(reply.status, StatusCode::BAD_REQUEST, "{name} {password}");
        assert_eq!(error_code(&reply), "account_refused");
        contract::documented("/api/v1/account", "POST", &reply);
    }
    assert!(!server.has_account());

    // As typed: any case, spaces for hyphens.
    let typed = code.to_lowercase().replace('-', " ");
    let reply = server.create(&typed, "Sam", NEW_PASSWORD).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    assert_eq!(reply.body, r#"{"username":"sam","role":"admin"}"#);
    assert_eq!(reply.headers[header::CACHE_CONTROL], "no-store");
    contract::documented("/api/v1/account", "POST", &reply);
    let cookie = reply.cookie();
    assert!(cookie.starts_with("mediarr_session="), "{cookie}");
    assert_eq!(
        reply.headers[header::SET_COOKIE],
        format!("{cookie}; Path=/; Max-Age=2592000; HttpOnly; SameSite=Strict")
    );
    assert!(server.has_account());
    let session = [("cookie", Some(cookie.as_str()))];
    let reply = server.call("GET", "/api/v1/modules", &session, "").await;
    assert_eq!(reply.status, StatusCode::OK);

    // Used up, whoever asks and whatever they send.
    for code in [code.as_str(), "wrong"] {
        let reply = server.create(code, "eve", NEW_PASSWORD).await;
        assert_eq!(reply.status, StatusCode::CONFLICT);
        assert_eq!(error_code(&reply), "already_set_up");
        contract::documented("/api/v1/account", "POST", &reply);
    }
    let body = credentials("sam", NEW_PASSWORD);
    let reply = server.call("POST", "/api/v1/session", &[], &body).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);

    // After a restart there is no code and no setup.
    let Network {
        directory,
        store,
        router,
        sign_in,
        ..
    } = server;
    drop((router, sign_in));
    let server = serve(directory, store);
    assert_eq!(server.code, None);
    let reply = server.create(&code, "eve", NEW_PASSWORD).await;
    assert_eq!(error_code(&reply), "already_set_up");
    let reply = server.call("GET", "/api/v1/session", &session, "").await;
    assert_eq!(
        error_code(&reply),
        "unauthorized",
        "sessions end at a restart"
    );
}

#[tokio::test]
async fn an_expired_code_makes_nothing_and_a_restart_gives_another() {
    let server = fresh();
    server.sign_in.expire_code();
    let old = server.code().to_owned();
    let reply = server.create(&old, "sam", NEW_PASSWORD).await;
    assert_eq!(reply.status, StatusCode::FORBIDDEN);
    assert_eq!(error_code(&reply), "setup_code_expired");
    contract::documented("/api/v1/account", "POST", &reply);
    assert!(!server.has_account());

    let server = serve(server.directory, server.store);
    assert_ne!(server.code(), old);
    let reply = server.create(&old, "sam", NEW_PASSWORD).await;
    assert_eq!(error_code(&reply), "wrong_setup_code");
}

#[tokio::test]
async fn a_listed_password_is_refused_where_there_is_a_list() {
    let server = fresh();
    private(
        &server.directory.path().join("password-blocklist.txt"),
        &format!("{NEW_PASSWORD}\n"),
    );
    let reply = server.create(server.code(), "sam", NEW_PASSWORD).await;
    assert_eq!(error_code(&reply), "account_refused");
    assert!(!server.has_account());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn only_one_of_many_at_once_makes_the_account() {
    let server = Arc::new(fresh());
    let attempts: Vec<_> = (0..16)
        .map(|number| {
            let server = Arc::clone(&server);
            tokio::spawn(async move {
                let name = format!("user{number}");
                server
                    .create(server.code(), &name, NEW_PASSWORD)
                    .await
                    .status
            })
        })
        .collect();
    let mut statuses = Vec::new();
    for attempt in attempts {
        statuses.push(attempt.await.unwrap());
    }
    let made = statuses.iter().filter(|status| **status == StatusCode::OK);
    assert_eq!(made.count(), 1, "{statuses:?}");
    for status in statuses {
        assert!(
            [
                StatusCode::OK,
                StatusCode::CONFLICT,
                StatusCode::TOO_MANY_REQUESTS
            ]
            .contains(&status),
            "{status}"
        );
    }
    assert!(server.store.lock().unwrap().administrator().is_ok());
}

#[tokio::test]
async fn nothing_is_served_under_another_name() {
    let server = fresh();
    for path in [
        "/",
        "/api/v1/health",
        "/api/v1/session",
        "/assets/none.js",
        "/sign-in",
    ] {
        for host in [
            None,
            Some("evil.example:8967"),
            Some("8.8.8.8"),
            Some("192.168.1.10.evil.example"),
            Some("192.168.1.10:8967, evil.example"),
        ] {
            let changes = [
                ("host", host),
                // Neither is believed.
                ("x-forwarded-host", Some(HOST)),
                ("forwarded", Some("host=192.168.1.10:8967")),
            ];
            let reply = server.call("GET", path, &changes, "").await;
            assert_eq!(reply.status, StatusCode::FORBIDDEN, "{path} {host:?}");
            assert!(
                reply.body.contains("MEDIARR_ALLOWED_HOSTS"),
                "{}",
                reply.body
            );
            assert!(reply.headers.contains_key(header::CONTENT_SECURITY_POLICY));
        }
    }
    for host in [
        "192.168.1.10:8967",
        "tower.lan",
        "[fd00::1]:8967",
        "localhost",
    ] {
        let reply = server
            .call("GET", "/api/v1/health", &[("host", Some(host))], "")
            .await;
        assert_eq!(reply.status, StatusCode::OK, "{host}");
    }
    let twice = request("GET", "/api/v1/health", &[("host", Some(HOST))], "").header("host", HOST);
    let reply = send_to(&server.router, twice, Body::empty()).await;
    assert_eq!(reply.status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn changes_are_taken_only_from_the_page_at_the_same_address() {
    let server = fresh();
    let body = serde_json::json!({
        "code": server.code(), "username": "sam", "password": NEW_PASSWORD,
    })
    .to_string();
    for changes in [
        [("origin", None)],
        [("origin", Some("null"))],
        [("origin", Some("http://evil.example"))],
        [("origin", Some("http://192.168.1.11:8967"))],
        [("origin", Some("http://192.168.1.10:8968"))],
        [("origin", Some("http://192.168.1.10"))],
        [("origin", Some("https://192.168.1.10:8967"))],
        [("origin", Some("http://192.168.1.10:8967/"))],
        [("x-mediarr-request", None)],
        [("content-type", Some("text/plain"))],
        [("sec-fetch-site", Some("cross-site"))],
    ] {
        for (method, path) in [("POST", "/api/v1/account"), ("POST", "/api/v1/session")] {
            let reply = server.call(method, path, &changes, &body).await;
            assert_eq!(reply.status, StatusCode::FORBIDDEN, "{path} {changes:?}");
            assert_eq!(error_code(&reply), "request_refused");
        }
    }
    let twice = request(
        "POST",
        "/api/v1/account",
        &[("host", Some(HOST)), ("origin", Some(ORIGIN))],
        &body,
    )
    .header("origin", ORIGIN);
    let reply = send_to(&server.router, twice, body.clone()).await;
    assert_eq!(reply.status, StatusCode::FORBIDDEN);
    assert!(!server.has_account());
    // Port 80 is the same address written or not.
    let changes = [
        ("host", Some("192.168.1.10")),
        ("origin", Some("http://192.168.1.10:80")),
    ];
    let reply = server
        .call("POST", "/api/v1/account", &changes, &body)
        .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
}

#[tokio::test]
async fn the_development_cookie_is_not_accepted_and_old_sessions_end() {
    let server = fresh();
    let reply = server.create(server.code(), "sam", NEW_PASSWORD).await;
    let cookie = reply.cookie();
    let renamed = format!("__Host-{cookie}");
    let reply = server
        .call("GET", "/api/v1/session", &[("cookie", Some(&renamed))], "")
        .await;
    assert_eq!(reply.status, StatusCode::UNAUTHORIZED);
    let session = [("cookie", Some(cookie.as_str()))];
    let reply = server.call("GET", "/api/v1/session", &session, "").await;
    assert_eq!(reply.status, StatusCode::OK);
    server.sign_in.expire_sessions();
    let reply = server.call("GET", "/api/v1/session", &session, "").await;
    assert_eq!(reply.status, StatusCode::UNAUTHORIZED);
}

#[test]
fn every_rule_is_put_as_the_command_line_puts_it() {
    use crate::accounts::Rejected::*;
    for rejected in [Username, TooShort, TooLong, ControlCharacter, Expected] {
        assert_eq!(rule(rejected), rejected.to_string());
    }
}
