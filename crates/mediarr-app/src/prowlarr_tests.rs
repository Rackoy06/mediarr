use std::{
    io::{Read, Write},
    net::{Ipv4Addr, TcpListener},
    thread,
};

use super::*;
use crate::outbound::{Network, address};

const KEY: &str = "0123456789abcdef0123456789abcdef";

/// Answers one request with `status` and `body`, and hands back what it was sent.
fn server(status: &'static str, body: String) -> (String, thread::JoinHandle<String>) {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let served = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut sent = Vec::new();
        let mut piece = [0; 1024];
        while !sent.windows(4).any(|end| end == b"\r\n\r\n") {
            let read = stream.read(&mut piece).unwrap();
            assert!(read > 0);
            sent.extend_from_slice(&piece[..read]);
        }
        let reply = format!(
            "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        stream.write_all(reply.as_bytes()).unwrap();
        String::from_utf8(sent).unwrap()
    });
    (url, served)
}

/// The production endpoint refuses this computer, where the test server is.
fn loopback(url: &str, key: Zeroizing<String>) -> Endpoint {
    let mut endpoint = Endpoint::prowlarr(url, key).unwrap();
    endpoint.allow_loopback();
    endpoint
}

pub(crate) fn under_test(directory: &Path) -> Prowlarr {
    let mut prowlarr = Prowlarr::new(directory);
    prowlarr.test_endpoint = Some(loopback);
    prowlarr
}

fn key() -> Zeroizing<String> {
    Zeroizing::new(KEY.to_owned())
}

const STATUS: &str = r#"{"appName":"Prowlarr","version":"2.0.0","startupPath":"/app"}"#;

#[tokio::test]
async fn connecting_saves_only_what_prowlarr_accepted() {
    let directory = tempfile::tempdir().unwrap();
    let prowlarr = under_test(directory.path());

    let (url, served) = server("401 Unauthorized", String::new());
    assert_eq!(
        prowlarr.connect(&url, key()).await,
        Err(Error::Outbound(outbound::Error::Refused(401)))
    );
    served.join().unwrap();
    let (url, served) = server("200 OK", r#"{"appName":"Sonarr","version":"4"}"#.to_owned());
    assert!(prowlarr.connect(&url, key()).await.is_err());
    served.join().unwrap();
    assert!(!directory.path().join(FILE).exists());
    assert_eq!(prowlarr.url(), None);

    let (url, served) = server("200 OK", STATUS.to_owned());
    assert_eq!(prowlarr.connect(&url, key()).await.unwrap(), "2.0.0");
    let sent = served.join().unwrap();
    assert!(
        sent.starts_with("GET /api/v1/system/status HTTP/1.1\r\n"),
        "{sent}"
    );
    assert!(sent.contains(&format!("x-api-key: {KEY}\r\n")), "{sent}");
    assert!(!sent.lines().next().unwrap().contains(KEY));
    assert_eq!(prowlarr.url().as_deref(), Some(url.as_str()));
    assert!(!directory.path().join(TEMPORARY).exists());

    // Read again at the next start.
    assert_eq!(under_test(directory.path()).url(), Some(url));
    prowlarr.forget().await.unwrap();
    assert!(!directory.path().join(FILE).exists());
    assert_eq!(prowlarr.url(), None);
}

#[tokio::test]
async fn a_search_keeps_no_link_and_no_echo_of_the_key() {
    let directory = tempfile::tempdir().unwrap();
    let prowlarr = under_test(directory.path());
    assert_eq!(prowlarr.search("x").await, Err(Error::NotSet));
    let listed = format!(
        r#"[
          {{"title":"Few","indexer":"A","size":5,"seeders":1,"age":2,
            "downloadUrl":"http://prowlarr/1/download?apikey={KEY}"}},
          {{"title":"Many","indexer":"B","size":-1,"seeders":90}},
          {{"title":"echo {KEY}","indexer":"C"}},
          {{"title":"http://tracker/announce/secret","indexer":"D"}},
          {{"indexer":"E"}}
        ]"#
    );
    // One server for the connection, another on the same saved key for the search.
    let (url, served) = server("200 OK", STATUS.to_owned());
    prowlarr.connect(&url, key()).await.unwrap();
    served.join().unwrap();
    let (url, served) = server("200 OK", listed);
    *prowlarr.current() = Some(Arc::new(Connected {
        endpoint: loopback(&url, key()),
        url,
    }));
    let found = prowlarr.search("big buck & bunny").await.unwrap();
    let sent = served.join().unwrap();
    assert!(
        sent.starts_with(
            "GET /api/v1/search?type=search&limit=100&query=big%20buck%20%26%20bunny HTTP/1.1"
        ),
        "{sent}"
    );
    assert_eq!(
        found,
        [
            Release {
                title: "Many".to_owned(),
                indexer: "B".to_owned(),
                size: None,
                seeders: Some(90),
                age_days: None,
                link: None,
                leechers: None,
                sort: None,
            },
            Release {
                title: "Few".to_owned(),
                indexer: "A".to_owned(),
                size: Some(5),
                seeders: Some(1),
                age_days: Some(2),
                link: None,
                leechers: None,
                sort: None,
            },
        ]
    );
}

#[tokio::test]
async fn this_computer_and_metadata_addresses_are_never_asked() {
    let directory = tempfile::tempdir().unwrap();
    let prowlarr = Prowlarr::new(directory.path());
    for url in [
        "http://127.0.0.1:9696",
        "http://[::1]:9696",
        "http://0.0.0.0:9696",
        "http://169.254.169.254",
        "http://100.100.100.200",
        "http://[::ffff:127.0.0.1]:9696",
        "http://8.8.8.8",
        "ftp://192.168.1.10",
        "http://user@192.168.1.10",
    ] {
        let refused = prowlarr.connect(url, key()).await;
        assert!(
            matches!(
                refused,
                Err(Error::Address | Error::Outbound(outbound::Error::Address))
            ),
            "{url} {refused:?}"
        );
    }
    for (ip, private) in [
        ("10.0.0.2", true),
        ("172.18.0.5", true),
        ("192.168.1.10", true),
        ("100.101.1.1", true),
        ("fd12::5", true),
        ("127.0.0.1", false),
        ("224.0.0.1", false),
        ("fe80::1", false),
        ("1.1.1.1", false),
    ] {
        let found = address::allowed(ip.parse().unwrap(), Network::Private);
        assert_eq!(found, private, "{ip}");
    }
    assert!(!directory.path().join(FILE).exists());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_save_its_caller_leaves_still_finishes_before_anything_else_changes() {
    let directory = tempfile::tempdir().unwrap();
    let prowlarr = Arc::new(under_test(directory.path()));
    let (entered, saving) = tokio::sync::oneshot::channel();
    let (release, held) = std::sync::mpsc::channel();
    *prowlarr.pause.lock().unwrap() = Some((entered, held));
    let (url, served) = server("200 OK", STATUS.to_owned());
    let request = tokio::spawn({
        let (prowlarr, url) = (Arc::clone(&prowlarr), url.clone());
        async move { prowlarr.connect(&url, key()).await }
    });
    saving.await.unwrap();
    served.join().unwrap();
    request.abort();
    assert!(request.await.unwrap_err().is_cancelled());
    // The save still holds the turn, with neither half of it done.
    assert_eq!(prowlarr.forget().await, Err(Error::Busy));
    assert_eq!(prowlarr.connect(&url, key()).await, Err(Error::Busy));
    assert_eq!(prowlarr.url(), None);
    release.send(()).unwrap();
    while prowlarr.changing.available_permits() == 0 {
        tokio::task::yield_now().await;
    }
    assert_eq!(prowlarr.url(), Some(url));
    assert!(directory.path().join(FILE).exists());
    // And what it saved can be removed for good.
    prowlarr.forget().await.unwrap();
    assert!(!directory.path().join(FILE).exists());
    assert_eq!(prowlarr.url(), None);
}

#[test]
fn the_categories_say_what_a_release_is() {
    let body = br#"[{"title":"a","categories":[{"id":2040}]},{"title":"b","categories":[{"id":5040}]},{"title":"c","categories":[{"id":5000},{"id":5070}]},{"title":"d","categories":[{"id":100001}]},{"title":"e"}]"#;
    let found = releases(body).unwrap();
    let sorts: Vec<_> = found.iter().map(|(release, _)| release.sort).collect();
    assert_eq!(
        sorts,
        [
            Some(Sort::Film),
            Some(Sort::Show),
            Some(Sort::Anime),
            None,
            None
        ]
    );
}
