use std::{
    io::{Read, Write},
    net::{Ipv4Addr, TcpListener},
    thread,
};

use super::*;

const KEY: &str = "0123456789abcdef0123456789abcdef";
const CAPS: &str = r#"<caps><searching><search available="yes"/></searching></caps>"#;

/// Answers each reply in turn, one connection each, and hands back the request lines.
fn server(replies: Vec<(&'static str, String)>) -> (String, thread::JoinHandle<Vec<String>>) {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let served = thread::spawn(move || {
        let mut lines = Vec::new();
        for (status, body) in replies {
            let (mut stream, _) = listener.accept().unwrap();
            let mut sent = Vec::new();
            let mut piece = [0; 1024];
            while !sent.windows(4).any(|end| end == b"\r\n\r\n") {
                let read = stream.read(&mut piece).unwrap();
                assert!(read > 0);
                sent.extend_from_slice(&piece[..read]);
            }
            let reply = format!(
                "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            stream.write_all(reply.as_bytes()).unwrap();
            let sent = String::from_utf8(sent).unwrap();
            lines.push(sent.lines().next().unwrap().to_owned());
        }
        lines
    });
    (url, served)
}

fn under_test(directory: &Path) -> Indexers {
    let mut indexers = Indexers::new(directory);
    indexers.loopback = true;
    indexers
}

fn key() -> Option<Zeroizing<String>> {
    Some(Zeroizing::new(KEY.to_owned()))
}

fn feed(items: &str) -> String {
    format!(
        r#"<rss version="2.0" xmlns:newznab="http://www.newznab.com/DTD/2010/feeds/attributes/"><channel>{items}</channel></rss>"#
    )
}

#[tokio::test]
async fn an_indexer_is_kept_only_if_it_answers_and_can_be_switched_off() {
    let directory = tempfile::tempdir().unwrap();
    // A file an earlier build left is not this one's to remove.
    fs::write(directory.path().join("prowlarr.json"), "{}").unwrap();
    let indexers = under_test(directory.path());
    assert!(directory.path().join("prowlarr.json").exists());
    assert_eq!(indexers.search("x").await.err(), Some(Error::None));

    let (url, served) = server(vec![("401 Unauthorized", String::new())]);
    assert_eq!(
        indexers.add("Mine", &url, key()).await,
        Err(Error::Outbound(outbound::Error::Refused(401)))
    );
    served.join().unwrap();
    assert!(!directory.path().join(FILE).exists());

    let (url, served) = server(vec![("200 OK", CAPS.to_owned())]);
    indexers.add(" Mine ", &url, key()).await.unwrap();
    assert_eq!(
        served.join().unwrap(),
        [format!("GET /api?t=caps&apikey={KEY} HTTP/1.1")]
    );
    let listed = Listed {
        id: 1,
        name: "Mine".to_owned(),
        url,
        enabled: true,
    };
    assert_eq!(indexers.list(), [listed]);
    assert!(!directory.path().join(TEMPORARY).exists());

    indexers.set_enabled(1, false).await.unwrap();
    // Switched off: nothing is asked of it.
    assert_eq!(indexers.search("x").await.err(), Some(Error::None));
    assert_eq!(indexers.test(1).await, Err(Error::NotFound));
    let again = under_test(directory.path());
    assert!(!again.list()[0].enabled);
    again.remove(1).await.unwrap();
    assert_eq!(again.remove(1).await, Err(Error::NotFound));
    assert!(under_test(directory.path()).list().is_empty());
}

#[tokio::test]
async fn a_search_joins_the_indexers_and_says_which_failed() {
    let directory = tempfile::tempdir().unwrap();
    let indexers = under_test(directory.path());
    let found = feed(
        r#"<item><title>Usenet</title><guid>1</guid>
             <link>http://x/get?apikey=secret</link>
             <newznab:attr name="size" value="5"/></item>
           <item><title>Enclosed</title><guid>2</guid>
             <enclosure url="http://x" length="7" type="application/x-nzb"/></item>"#,
    );
    let (good, served) = server(vec![("200 OK", CAPS.to_owned()), ("200 OK", found)]);
    indexers.add("Good", &good, None).await.unwrap();
    let (bad, refused) = server(vec![
        ("200 OK", CAPS.to_owned()),
        ("500 Internal Server Error", String::new()),
    ]);
    indexers.add("Bad", &bad, None).await.unwrap();

    let found = indexers.search("big buck & bunny").await.unwrap();
    let lines = served.join().unwrap();
    assert_eq!(
        lines[1],
        "GET /api?t=search&extended=1&q=big%20buck%20%26%20bunny HTTP/1.1"
    );
    refused.join().unwrap();
    let mut sizes: Vec<_> = found
        .releases
        .iter()
        .map(|release| {
            (
                release.title.as_str(),
                release.indexer.as_str(),
                release.size,
            )
        })
        .collect();
    sizes.sort_unstable();
    assert_eq!(
        sizes,
        [("Enclosed", "Good", Some(7)), ("Usenet", "Good", Some(5))]
    );
    assert_eq!(
        found.failed,
        [("Bad".to_owned(), outbound::Error::Status(500))]
    );
}

#[tokio::test]
async fn this_computer_and_metadata_addresses_are_never_asked() {
    let directory = tempfile::tempdir().unwrap();
    let indexers = Indexers::new(directory.path());
    for url in [
        "http://127.0.0.1:9117",
        "http://[::1]:9117",
        "http://169.254.169.254",
        "http://100.100.100.200",
        "http://[::ffff:127.0.0.1]:9117",
        "http://8.8.8.8",
        "ftp://192.168.1.10",
        "http://user@192.168.1.10",
    ] {
        let refused = indexers.add("x", url, key()).await;
        assert!(
            matches!(
                refused,
                Err(Error::Invalid | Error::Outbound(outbound::Error::Address))
            ),
            "{url} {refused:?}"
        );
    }
    assert!(!directory.path().join(FILE).exists());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_save_its_caller_leaves_still_finishes_before_anything_else_changes() {
    let directory = tempfile::tempdir().unwrap();
    let indexers = Arc::new(under_test(directory.path()));
    let (entered, saving) = tokio::sync::oneshot::channel();
    let (release, held) = std::sync::mpsc::channel();
    *indexers.pause.lock().unwrap() = Some((entered, held));
    let (url, served) = server(vec![("200 OK", CAPS.to_owned())]);
    let request = tokio::spawn({
        let (indexers, url) = (Arc::clone(&indexers), url.clone());
        async move { indexers.add("Mine", &url, None).await }
    });
    saving.await.unwrap();
    served.join().unwrap();
    request.abort();
    assert!(request.await.unwrap_err().is_cancelled());
    // The save still holds the turn, with neither half of it done.
    assert_eq!(indexers.remove(1).await, Err(Error::Busy));
    assert!(indexers.list().is_empty());
    release.send(()).unwrap();
    while indexers.changing.available_permits() == 0 {
        tokio::task::yield_now().await;
    }
    assert_eq!(indexers.list().len(), 1);
    indexers.remove(1).await.unwrap();
    assert!(under_test(directory.path()).list().is_empty());
}

#[tokio::test]
async fn a_list_that_cannot_be_used_is_left_exactly_as_it_is() {
    let one = |id: u32, url: &str| {
        format!(r#"{{"id":{id},"name":"n","url":"{url}","api_key":null,"enabled":true}}"#)
    };
    let good = "https://indexer.example";
    let many: Vec<_> = (1..=21).map(|id| one(id, good)).collect();
    for contents in [
        "not json".to_owned(),
        format!("[{}]", one(0, good)),
        format!("[{},{}]", one(1, good), one(1, good)),
        format!("[{},{}]", one(1, good), one(2, "ftp://indexer.example")),
        format!("[{}]", many.join(",")),
        r#"[{"id":1,"name":"n","url":"https://x.example","api_key":null,"enabled":true,"new":1}]"#
            .to_owned(),
    ] {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join(FILE);
        let mut file = storage::new_private_file(&path).unwrap();
        file.write_all(contents.as_bytes()).unwrap();
        drop(file);
        let indexers = under_test(directory.path());
        assert_eq!(indexers.readable(), Err(Error::Unreadable), "{contents}");
        assert!(indexers.list().is_empty());
        assert_eq!(indexers.add("x", good, None).await, Err(Error::Unreadable));
        assert_eq!(indexers.set_enabled(1, false).await, Err(Error::Unreadable));
        assert_eq!(indexers.remove(1).await, Err(Error::Unreadable));
        assert_eq!(indexers.search("x").await.err(), Some(Error::Unreadable));
        assert_eq!(fs::read_to_string(&path).unwrap(), contents);
    }
    // The highest number does not stop another being added.
    let directory = tempfile::tempdir().unwrap();
    let mut file = storage::new_private_file(&directory.path().join(FILE)).unwrap();
    file.write_all(format!("[{}]", one(u32::MAX, good)).as_bytes())
        .unwrap();
    drop(file);
    let indexers = under_test(directory.path());
    let (url, served) = server(vec![("200 OK", CAPS.to_owned())]);
    indexers.add("x", &url, None).await.unwrap();
    served.join().unwrap();
    assert_eq!(indexers.list()[1].id, 1);
}
