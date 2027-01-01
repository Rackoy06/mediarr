use std::{
    io::{Read, Write},
    net::{Ipv4Addr, TcpListener},
    thread,
};

use zeroize::Zeroizing;

use super::*;
use crate::qbittorrent::Categories;

const HASH: &str = "0123456789abcdef0123456789abcdef01234567";
const SESSION: Token = [7; 32];
const PASSWORD: &str = "canary-password";

pub(crate) type Reply = (&'static str, &'static str, String);

/// Answers each reply in turn, one connection each, and hands back what it was sent.
pub(crate) fn server(
    replies: impl FnOnce(&str) -> Vec<Reply>,
) -> (String, thread::JoinHandle<Vec<String>>) {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let replies = replies(&url);
    let served = thread::spawn(move || {
        let mut requests = Vec::new();
        for (status, headers, body) in replies {
            let (mut stream, _) = listener.accept().unwrap();
            let mut sent = Vec::new();
            let mut piece = [0; 4096];
            loop {
                let read = stream.read(&mut piece).unwrap();
                assert!(read > 0);
                sent.extend_from_slice(&piece[..read]);
                let text = String::from_utf8_lossy(&sent);
                let Some((head, rest)) = text.split_once("\r\n\r\n") else {
                    continue;
                };
                let expected: usize = head
                    .lines()
                    .find_map(|line| line.strip_prefix("content-length: "))
                    .map_or(0, |length| length.parse().unwrap());
                if rest.len() >= expected {
                    break;
                }
            }
            let reply = format!(
                "HTTP/1.1 {status}\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            stream.write_all(reply.as_bytes()).unwrap();
            requests.push(String::from_utf8_lossy(&sent).into_owned());
        }
        requests
    });
    (url, served)
}

pub(crate) fn ok(body: &str) -> Reply {
    ("200 OK", "", body.to_owned())
}

pub(crate) fn signed_in() -> [Reply; 2] {
    [
        (
            "200 OK",
            "Set-Cookie: QBT_SID_8080=abc; path=/\r\n",
            "Ok.".to_owned(),
        ),
        ok("2.11"),
    ]
}

/// A Prowlarr that accepts the connection and lists one torrent with a magnet link.
fn prowlarr(directory: &Path) -> (Arc<Prowlarr>, thread::JoinHandle<Vec<String>>) {
    let (url, served) = server(|_| {
        vec![
            ok(r#"{"appName":"Prowlarr","version":"2"}"#),
            ok(&format!(
                r#"[{{"title":"A film","indexer":"x","protocol":"torrent","magnetUrl":"magnet:?xt=urn:btih:{HASH}"}}]"#
            )),
        ]
    });
    let prowlarr = Arc::new(crate::prowlarr::tests::under_test(directory));
    let connecting = Arc::clone(&prowlarr);
    futures_executor(async move {
        connecting
            .connect(&url, Zeroizing::new("0123456789abcdef".to_owned()))
            .await
            .unwrap();
    });
    (prowlarr, served)
}

/// Runs a future to its end from a test that is already inside a runtime.
fn futures_executor(future: impl Future<Output = ()> + Send + 'static) {
    let handle = tokio::runtime::Handle::current();
    tokio::task::block_in_place(|| handle.block_on(future));
}

struct Ready {
    directory: tempfile::TempDir,
    downloads: Arc<Downloads>,
    id: String,
    served: thread::JoinHandle<Vec<String>>,
}

impl Ready {
    fn records(&self) -> Vec<Record> {
        secretfile::load_up_to(&self.directory.path().join(FILE), MAX_FILE)
            .unwrap()
            .unwrap_or_default()
    }
}

/// Connected to a Prowlarr with one release and to a qBittorrent that will answer
/// `qbit` after the sign-in that connects it. `noted` is on file from before.
async fn ready(qbit: impl FnOnce(&str) -> Vec<Reply>, noted: bool) -> Ready {
    let directory = tempfile::tempdir().unwrap();
    let (prowlarr, indexed) = prowlarr(directory.path());
    let (url, served) = server(|url| {
        let mut replies = signed_in().to_vec();
        replies.extend(qbit(url));
        replies
    });
    let mut downloads = Downloads::new(directory.path(), Arc::clone(&prowlarr), None);
    downloads.client.loopback = true;
    let downloads = Arc::new(downloads);
    downloads
        .client
        .connect(
            &url,
            "admin",
            Zeroizing::new(PASSWORD.to_owned()),
            &Categories::default(),
        )
        .await
        .unwrap();
    if noted {
        downloads
            .write(Record {
                client: url.clone(),
                hash: HASH.to_owned(),
                added: false,
            })
            .await
            .unwrap();
    }
    let link = prowlarr.search("film").await.unwrap()[0]
        .link
        .clone()
        .unwrap();
    let id = downloads.offer(SESSION, link, None).unwrap();
    indexed.join().unwrap();
    Ready {
        directory,
        downloads,
        id,
        served,
    }
}

async fn grab(qbit: Vec<Reply>) -> (Result<Outcome, Error>, Vec<String>, Vec<Record>) {
    let ready = ready(|_| qbit, false).await;
    // Another session may not use it.
    assert_eq!(
        ready.downloads.grab([8; 32], &ready.id, None, None).await,
        Err(Error::Gone)
    );
    let outcome = ready.downloads.grab(SESSION, &ready.id, None, None).await;
    let records = ready.records();
    (outcome, ready.served.join().unwrap(), records)
}

fn with_sign_in(after: Vec<Reply>) -> Vec<Reply> {
    let mut replies = signed_in().to_vec();
    replies.extend(after);
    replies
}

#[tokio::test(flavor = "multi_thread")]
async fn a_chosen_release_is_sent_once_and_confirmed_by_listing_it() {
    let (outcome, sent, records) = grab(with_sign_in(vec![
        ok("[]"),
        ok("Ok."),
        ok(r#"[{"hash":"x"}]"#),
    ]))
    .await;
    assert_eq!(outcome, Ok(Outcome::Added));
    assert!(records.iter().all(|record| record.added) && records.len() == 1);
    let login = &sent[0];
    assert!(
        login.starts_with("POST /api/v2/auth/login HTTP/1.1\r\n"),
        "{login}"
    );
    assert!(login.contains("referer: http://127.0.0.1:"), "{login}");
    let add = &sent[5];
    assert!(
        add.starts_with("POST /api/v2/torrents/add HTTP/1.1\r\n"),
        "{add}"
    );
    assert!(add.contains("cookie: QBT_SID_8080=abc\r\n"), "{add}");
    assert!(
        add.contains(&format!("magnet:?xt=urn:btih:{HASH}")),
        "{add}"
    );
    // The password goes to the sign-in and nowhere else.
    assert!(
        sent.iter()
            .filter(|request| request.contains(PASSWORD))
            .count()
            == 2
    );
    assert_eq!(
        sent[4].lines().next(),
        Some(format!("GET /api/v2/torrents/info?hashes={HASH} HTTP/1.1").as_str())
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn one_already_there_is_not_sent_and_a_refused_one_is_said_so() {
    let (outcome, sent, _) = grab(with_sign_in(vec![ok(r#"[{"hash":"x"}]"#)])).await;
    assert_eq!(outcome, Ok(Outcome::AlreadyThere));
    assert!(!sent.iter().any(|request| request.contains("torrents/add")));

    let (outcome, _, records) = grab(with_sign_in(vec![ok("[]"), ok("Fails."), ok("[]")])).await;
    assert_eq!(outcome, Err(Error::Rejected));
    // A clear refusal leaves nothing outstanding.
    assert!(records.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reply_alone_is_not_believed() {
    let (outcome, _, records) = grab(with_sign_in(vec![
        ok("[]"),
        ok("Ok."),
        ok("[]"),
        ok("[]"),
        ok("[]"),
        ok("[]"),
    ]))
    .await;
    assert_eq!(outcome, Err(Error::Unknown));
    assert!(!records[0].added);
}

fn adds(sent: &[String]) -> usize {
    sent.iter()
        .filter(|request| request.contains("torrents/add"))
        .count()
}

#[tokio::test(flavor = "multi_thread")]
async fn one_listed_only_after_a_while_counts_as_added() {
    let (outcome, sent, records) = grab(with_sign_in(vec![
        ok("[]"),
        ok("Ok."),
        ok("[]"),
        ok("[]"),
        ok(r#"[{"hash":"x"}]"#),
    ]))
    .await;
    assert_eq!(outcome, Ok(Outcome::Added));
    assert!(records[0].added);
    assert_eq!(adds(&sent), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn one_never_seen_is_looked_for_and_not_sent_again() {
    // As after a restart: the note is on file and qBittorrent does not list it.
    let first = with_sign_in(vec![ok("[]")]);
    let second = with_sign_in(vec![ok(r#"[{"hash":"x"}]"#)]);
    let ready = ready(|_| [first, second].concat(), true).await;
    assert_eq!(
        ready.downloads.grab(SESSION, &ready.id, None, None).await,
        Err(Error::Unknown)
    );
    assert!(!ready.records()[0].added);
    // Once it is listed the note is settled.
    assert_eq!(
        ready.downloads.grab(SESSION, &ready.id, None, None).await,
        Ok(Outcome::AlreadyThere)
    );
    assert!(ready.records()[0].added);
    assert_eq!(adds(&ready.served.join().unwrap()), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn two_clicks_at_once_send_it_once() {
    let ready = ready(
        |_| with_sign_in(vec![ok("[]"), ok("Ok."), ok(r#"[{"hash":"x"}]"#)]),
        false,
    )
    .await;
    let (one, two) = tokio::join!(
        ready.downloads.grab(SESSION, &ready.id, None, None),
        ready.downloads.grab(SESSION, &ready.id, None, None)
    );
    let mut outcomes = [one, two];
    outcomes.sort_by_key(Result::is_err);
    assert_eq!(
        outcomes,
        [
            Ok(Outcome::Added),
            Err(Error::Client(qbittorrent::Error::Busy))
        ]
    );
    // While one is under way the connection cannot be changed, and afterwards it can.
    let held = ready.downloads.client.hold().unwrap();
    assert_eq!(
        ready.downloads.client.forget().await,
        Err(qbittorrent::Error::Busy)
    );
    drop(held);
    assert_eq!(adds(&ready.served.join().unwrap()), 1);
}

#[tokio::test]
async fn an_unresolved_note_is_never_pushed_out() {
    let directory = tempfile::tempdir().unwrap();
    let prowlarr = Arc::new(crate::prowlarr::tests::under_test(directory.path()));
    let downloads = Downloads::new(directory.path(), prowlarr, None);
    let note = |number: usize, added| Record {
        client: "http://q".to_owned(),
        hash: format!("{number:040}"),
        added,
    };
    downloads.write(note(0, false)).await.unwrap();
    for number in 1..=MAX_RECORDS {
        downloads.write(note(number, true)).await.unwrap();
    }
    assert_eq!(downloads.unresolved(note(0, false)).await, Ok(true));
    for number in 1..MAX_RECORDS {
        downloads.write(note(number + 1000, false)).await.unwrap();
    }
    assert_eq!(
        downloads.write(note(5000, false)).await,
        Err(Error::NotStored)
    );
}
