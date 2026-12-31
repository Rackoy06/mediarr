//! The test search over a made-up installation and a fake test server on loopback.

use std::{
    pin::Pin,
    task::{Context, Poll},
    time::Duration,
};

use hyper::body::Frame;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::{mpsc, oneshot},
};

use super::*;
use crate::server::{self, Limits, ShutdownOutcome};

pub(super) const RSS: &str = r#"<?xml version="1.0"?><rss version="2.0"
xmlns:torznab="http://torznab.com/schemas/2015/feed"><channel><item><title>Invented Harbour S01E01</title>
<torznab:attr name="size" value="9007199254740993"/><pubDate>Thu, 31 Dec 2026 10:00:00 +0000</pubDate>
<link>http://elsewhere.invalid/get</link><enclosure url="http://elsewhere.invalid/get"/>
<torznab:attr name="seeders" value="4"/></item></channel></rss>"#;
pub(super) const PATH: &str = "/api/v1/indexers/search";

pub(super) fn reply(status: &str, body: &str) -> Vec<u8> {
    format!(
        "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
    .into_bytes()
}

/// A test server that answers every connection alike, or never for `None`.
pub(super) struct Fake {
    pub port: u16,
    /// The request line of each connection.
    pub asked: mpsc::UnboundedReceiver<String>,
    /// One message for each connection the other side has closed.
    pub closed: mpsc::UnboundedReceiver<()>,
    accept: tokio::task::JoinHandle<()>,
}

impl Drop for Fake {
    fn drop(&mut self) {
        self.accept.abort();
    }
}

pub(super) async fn fake(answer: Option<Vec<u8>>) -> Fake {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let (asked_in, asked) = mpsc::unbounded_channel();
    let (closed_in, closed) = mpsc::unbounded_channel();
    let accept = tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let (answer, asked, closed) = (answer.clone(), asked_in.clone(), closed_in.clone());
            tokio::spawn(async move {
                let mut head = Vec::new();
                let mut byte = [0];
                while !head.ends_with(b"\r\n\r\n") {
                    if !matches!(stream.read(&mut byte).await, Ok(1)) {
                        return;
                    }
                    head.push(byte[0]);
                }
                let head = String::from_utf8_lossy(&head);
                let _ = asked.send(head.lines().next().unwrap().to_owned());
                if let Some(answer) = answer {
                    let _ = stream.write_all(&answer).await;
                }
                while matches!(stream.read(&mut byte).await, Ok(1..)) {}
                let _ = closed.send(());
            });
        }
    });
    Fake {
        port,
        asked,
        closed,
        accept,
    }
}

async fn search(server: &Server, cookie: &str, body: &str) -> Reply {
    send(server, "POST", PATH, &[("cookie", Some(cookie))], body).await
}

fn query(text: &str) -> String {
    serde_json::json!({ "query": text }).to_string()
}

#[tokio::test]
async fn only_a_signed_in_page_of_mediarr_reaches_the_test_server() {
    let mut fake = fake(Some(reply("200 OK", RSS))).await;
    let server = server_with_search(fake.port);
    let cookie = signed_in(&server).await;
    let asked = query("harbour");

    let unsigned = send(&server, "POST", PATH, &[], &asked).await;
    assert_eq!(unsigned.status, StatusCode::UNAUTHORIZED);
    for change in [
        ("origin", Some("http://elsewhere.invalid")),
        ("origin", None),
        ("x-mediarr-request", None),
        ("sec-fetch-site", Some("cross-site")),
        ("content-type", Some("text/plain")),
        ("host", Some("127.0.0.1:8967")),
    ] {
        let changes = [("cookie", Some(cookie.as_str())), change];
        let refused = send(&server, "POST", PATH, &changes, &asked).await;
        assert_eq!(refused.status, StatusCode::FORBIDDEN, "{change:?}");
    }
    // Nothing but the text can be chosen, and the text is bounded.
    let long = query(&"é".repeat(129));
    let big = query(&"a".repeat(5000));
    for body in [
        "{}",
        r#"{"query":""}"#,
        r#"{"query":"   "}"#,
        r#"{"query":"a\nb"}"#,
        r#"{"query":"a","port":1}"#,
        r#"{"query":"a","url":"http://elsewhere.invalid/"}"#,
        &long,
        &big,
    ] {
        let refused = search(&server, &cookie, body).await;
        assert_eq!(refused.status, StatusCode::BAD_REQUEST, "{body}");
    }
    assert!(fake.asked.try_recv().is_err());
}

#[tokio::test]
async fn a_search_returns_only_what_may_be_shown() {
    let mut fake = fake(Some(reply("200 OK", RSS))).await;
    let server = server_with_search(fake.port);
    let cookie = signed_in(&server).await;
    let found = search(&server, &cookie, &query("  harbour&apikey=x#y  ")).await;
    assert_eq!(found.status, StatusCode::OK, "{}", found.body);
    assert_eq!(found.headers[header::CACHE_CONTROL], "no-store");
    let body: serde_json::Value = serde_json::from_str(&found.body).unwrap();
    assert_eq!(
        body,
        serde_json::json!({
            "releases": [{
                "title": "Invented Harbour S01E01",
                "published": 1_798_711_200_u64,
                "size": "9007199254740993",
                "seeders": 4,
            }],
            "unusable": 0,
            "truncated": false,
        })
    );
    assert_eq!(
        fake.asked.recv().await.unwrap(),
        "GET /api?t=search&extended=1&q=harbour%26apikey%3Dx%23y HTTP/1.1"
    );
}

#[tokio::test]
async fn failures_are_fixed_answers_and_nothing_is_retried() {
    for (answer, status, code) in [
        (reply("500 Internal Server Error", "hostile-text"), 502, "search_failed"),
        (reply("200 OK", "<rss>hostile-text"), 502, "search_failed"),
        (
            reply("200 OK", r#"<error code="100" description="hostile-text"/>"#),
            502,
            "search_failed",
        ),
        (
            b"HTTP/1.1 302 Found\r\nLocation: http://elsewhere.invalid/\r\nContent-Length: 0\r\n\r\n"
                .to_vec(),
            502,
            "search_failed",
        ),
    ] {
        let mut fake = fake(Some(answer)).await;
        let server = server_with_search(fake.port);
        let cookie = signed_in(&server).await;
        let found = search(&server, &cookie, &query("a")).await;
        assert_eq!(found.status.as_u16(), status, "{}", found.body);
        assert!(found.body.contains(code) && !found.body.contains("hostile"));
        fake.asked.recv().await.unwrap();
        fake.closed.recv().await.unwrap();
        assert!(fake.asked.try_recv().is_err());
    }

    let mut fake = fake(Some(reply("429 Too Many Requests", ""))).await;
    let server = server_with_search(fake.port);
    let cookie = signed_in(&server).await;
    search(&server, &cookie, &query("a")).await;
    let waiting = search(&server, &cookie, &query("a")).await;
    assert_eq!(waiting.status, StatusCode::TOO_MANY_REQUESTS);
    assert!(waiting.body.contains("search_waiting"), "{}", waiting.body);
    assert!(waiting.headers.contains_key(header::RETRY_AFTER));
    fake.asked.recv().await.unwrap();
    assert!(fake.asked.try_recv().is_err());

    let gone = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = gone.local_addr().unwrap().port();
    drop(gone);
    let server = server_with_search(port);
    let cookie = signed_in(&server).await;
    let found = search(&server, &cookie, &query("a")).await;
    // Windows may report a refused connection only after the connect deadline.
    assert!(
        found.body.contains("search_unreachable") || found.body.contains("search_timed_out"),
        "{}",
        found.body
    );
}

#[tokio::test]
async fn a_second_search_is_refused_and_signing_out_withholds_the_first() {
    let mut fake = fake(None).await;
    let server = server_with_search(fake.port);
    let cookie = signed_in(&server).await;
    let asked = query("a");
    let changes = [("cookie", Some(cookie.as_str()))];
    let builder = request("POST", PATH, &changes, &asked);
    let router = server.router.clone();
    let body = asked.clone();
    let first = tokio::spawn(async move { send_to(&router, builder, body).await });
    fake.asked.recv().await.unwrap();
    let second = search(&server, &cookie, &asked).await;
    assert_eq!(second.status, StatusCode::CONFLICT, "{}", second.body);
    let signed_out = send(&server, "DELETE", "/api/v1/session", &changes, "").await;
    assert_eq!(signed_out.status, StatusCode::NO_CONTENT);
    let first = first.await.unwrap();
    assert_eq!(first.status, StatusCode::UNAUTHORIZED, "{}", first.body);
    fake.closed.recv().await.unwrap();
}

#[tokio::test]
async fn a_session_that_ends_while_the_body_arrives_starts_no_search() {
    let mut fake = fake(Some(reply("200 OK", RSS))).await;
    let server = server_with_search(fake.port);
    let cookie = signed_in(&server).await;
    let changes = [("cookie", Some(cookie.as_str()))];
    // A body that says when it is first read, and arrives only when told to.
    let (reading_in, reading) = oneshot::channel::<()>();
    let (send_in, send_body) = oneshot::channel::<()>();
    let body = Body::new(Paused {
        state: Some((reading_in, send_body)),
        waiting: None,
        data: Some(query("a").into()),
    });
    let builder = request("POST", PATH, &changes, "{}");
    let router = server.router.clone();
    let asking = tokio::spawn(async move { send_to(&router, builder, body).await });
    reading.await.unwrap();
    let signed_out = send(&server, "DELETE", "/api/v1/session", &changes, "").await;
    assert_eq!(signed_out.status, StatusCode::NO_CONTENT);
    send_in.send(()).unwrap();
    let refused = asking.await.unwrap();
    assert_eq!(refused.status, StatusCode::UNAUTHORIZED, "{}", refused.body);
    // A connection made before the answer would have been accepted by now.
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(fake.asked.try_recv().is_err());
}

struct Paused {
    state: Option<(oneshot::Sender<()>, oneshot::Receiver<()>)>,
    waiting: Option<oneshot::Receiver<()>>,
    data: Option<axum::body::Bytes>,
}

impl hyper::body::Body for Paused {
    type Data = axum::body::Bytes;
    type Error = std::convert::Infallible;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Self::Data>, Self::Error>>> {
        if let Some((reading, send_body)) = self.state.take() {
            let _ = reading.send(());
            self.waiting = Some(send_body);
        }
        if let Some(waiting) = &mut self.waiting {
            if Pin::new(waiting).poll(context).is_pending() {
                return Poll::Pending;
            }
            self.waiting = None;
        }
        Poll::Ready(self.data.take().map(|data| Ok(Frame::data(data))))
    }
}

/// The router on a real socket, so that leaving and stopping are what a browser does.
async fn serving(
    server: &Server,
) -> (
    std::net::SocketAddr,
    oneshot::Sender<()>,
    tokio::task::JoinHandle<ShutdownOutcome>,
) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let (stop, stopped) = oneshot::channel::<()>();
    let router = server.router.clone();
    let running = tokio::spawn(server::serve_all(
        vec![listener],
        router,
        async move {
            let _ = stopped.await;
        },
        Limits::default(),
    ));
    (address, stop, running)
}

async fn begin(address: std::net::SocketAddr, cookie: &str) -> TcpStream {
    let body = query("a");
    let mut stream = TcpStream::connect(address).await.unwrap();
    let head = format!(
        "POST {PATH} HTTP/1.1\r\nHost: {HOST}\r\nOrigin: {ORIGIN}\r\nX-Mediarr-Request: 1\r\n\
         Content-Type: application/json\r\nCookie: {cookie}\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(head.as_bytes()).await.unwrap();
    stream
}

#[tokio::test]
async fn leaving_closes_the_connection_to_the_test_server() {
    let mut fake = fake(None).await;
    let server = server_with_search(fake.port);
    let cookie = signed_in(&server).await;
    let (address, stop, running) = serving(&server).await;
    let browser = begin(address, &cookie).await;
    fake.asked.recv().await.unwrap();
    drop(browser);
    // Well before the search's own deadline.
    tokio::time::timeout(Duration::from_secs(2), fake.closed.recv())
        .await
        .unwrap()
        .unwrap();
    stop.send(()).unwrap();
    running.await.unwrap();
}

#[tokio::test]
async fn stopping_waits_no_longer_than_the_search_deadline() {
    let mut fake = fake(None).await;
    let server = server_with_search(fake.port);
    let cookie = signed_in(&server).await;
    let (address, stop, running) = serving(&server).await;
    let mut browser = begin(address, &cookie).await;
    fake.asked.recv().await.unwrap();
    stop.send(()).unwrap();
    let outcome = tokio::time::timeout(Duration::from_secs(8), running)
        .await
        .unwrap()
        .unwrap();
    assert!(matches!(outcome, ShutdownOutcome::Drained));
    fake.closed.recv().await.unwrap();
    let mut reply = String::new();
    browser.read_to_string(&mut reply).await.unwrap();
    assert!(reply.starts_with("HTTP/1.1 504"), "{reply}");
}

#[tokio::test]
async fn without_the_test_server_or_its_module_there_is_no_search() {
    let server = server();
    let cookie = signed_in(&server).await;
    assert_eq!(
        search(&server, &cookie, &query("a")).await.status,
        StatusCode::NOT_FOUND
    );
    let changes = [("cookie", Some(cookie.as_str()))];
    let setup = send(&server, "GET", "/api/v1/setup", &changes, "").await;
    assert!(!setup.body.contains("test_fixture"), "{}", setup.body);

    let fake = fake(None).await;
    let server = server_with_search(fake.port);
    let cookie = signed_in(&server).await;
    let changes = [("cookie", Some(cookie.as_str()))];
    for path in ["/api/v1/setup", "/api/v1/modules"] {
        let reply = send(&server, "GET", path, &changes, "").await;
        assert!(
            reply.body.contains(r#""status":"test_fixture""#),
            "{}",
            reply.body
        );
    }
}
