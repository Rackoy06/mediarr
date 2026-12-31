//! Loopback fake servers, made-up names and throwaway certificates only. Nothing here
//! leaves this machine.

use std::{
    io,
    net::{IpAddr, SocketAddr},
    sync::{Arc, Mutex},
    time::Duration,
};

use rcgen::{BasicConstraints, CertificateParams, IsCa, Issuer, KeyPair};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    net::TcpListener,
    sync::{mpsc, oneshot},
};
use tokio_rustls::{
    TlsAcceptor,
    rustls::{
        RootCertStore, ServerConfig,
        crypto::ring,
        pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer},
    },
};
use zeroize::Zeroizing;

use super::*;
use crate::torznab::ParseError;

const CAPS: &str = r#"<?xml version="1.0"?><caps><searching><search available="yes"/></searching>
<categories><category id="5000" name="TV"><subcat id="5070" name="Anime"/></category></categories></caps>"#;
const KEY: &str = "canary+key/0123456789";

fn results(titles: &[&str]) -> String {
    let items: String = titles
        .iter()
        .map(|title| format!("<item><title>{title}</title></item>"))
        .collect();
    format!(r#"<?xml version="1.0"?><rss version="2.0"><channel>{items}</channel></rss>"#)
}

fn reply(status: &str, headers: &str, body: &str) -> Vec<u8> {
    format!(
        "HTTP/1.1 {status}\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
    .into_bytes()
}

fn ok(body: &str) -> Vec<u8> {
    reply("200 OK", "", body)
}

/// What one fake server does with each connection: send these parts, a pause before
/// each, then wait for the client to close.
#[derive(Clone)]
struct Script(Vec<(Duration, Vec<u8>)>);

impl Script {
    fn now(bytes: Vec<u8>) -> Self {
        Self(vec![(Duration::ZERO, bytes)])
    }
}

struct Server {
    address: SocketAddr,
    /// The head of each request.
    requests: mpsc::UnboundedReceiver<String>,
    /// One message for each connection the client has closed.
    closed: mpsc::UnboundedReceiver<()>,
    accept: tokio::task::JoinHandle<()>,
}

impl Drop for Server {
    fn drop(&mut self) {
        self.accept.abort();
    }
}

async fn answer<S: AsyncRead + AsyncWrite + Unpin>(
    mut stream: S,
    script: Script,
    requests: mpsc::UnboundedSender<String>,
    closed: mpsc::UnboundedSender<()>,
) {
    let mut head = Vec::new();
    let mut byte = [0; 1];
    while !head.ends_with(b"\r\n\r\n") {
        if !matches!(stream.read(&mut byte).await, Ok(1)) {
            return;
        }
        head.push(byte[0]);
    }
    let _ = requests.send(String::from_utf8_lossy(&head).into_owned());
    for (pause, part) in script.0 {
        tokio::time::sleep(pause).await;
        if stream.write_all(&part).await.is_err() || stream.flush().await.is_err() {
            break;
        }
    }
    let mut rest = [0; 256];
    while matches!(stream.read(&mut rest).await, Ok(1..)) {}
    let _ = closed.send(());
}

async fn serve(script: Script, tls: Option<TlsAcceptor>) -> Server {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let (request_in, requests) = mpsc::unbounded_channel();
    let (closed_in, closed) = mpsc::unbounded_channel();
    let accept = tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let (script, requests, closed) =
                (script.clone(), request_in.clone(), closed_in.clone());
            let tls = tls.clone();
            tokio::spawn(async move {
                match tls {
                    Some(tls) => {
                        if let Ok(stream) = tls.accept(stream).await {
                            answer(stream, script, requests, closed).await;
                        }
                    }
                    None => answer(stream, script, requests, closed).await,
                }
            });
        }
    });
    Server {
        address,
        requests,
        closed,
        accept,
    }
}

/// A client that trusts only `roots` and resolves every name to `addresses`.
fn client(roots: RootCertStore, addresses: Vec<SocketAddr>) -> Client {
    let mut client = Client::with_roots(roots);
    client.resolve = Arc::new(move |_, _| {
        let addresses = addresses.clone();
        Box::pin(async move { Ok(addresses) })
    });
    client.deadlines = Deadlines {
        // Windows takes about two seconds to report a refused connection.
        connect: Duration::from_secs(10),
        whole: Duration::from_secs(15),
    };
    client
}

fn plain(server: &Server) -> (Client, Endpoint) {
    let endpoint = Endpoint::new("http://indexer.test/api", Network::Local, None).unwrap();
    (
        client(RootCertStore::empty(), vec![server.address]),
        endpoint,
    )
}

struct Authority {
    issuer: Issuer<'static, KeyPair>,
    roots: RootCertStore,
}

fn authority() -> Authority {
    let mut params = CertificateParams::new(Vec::new()).unwrap();
    params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    let key = KeyPair::generate().unwrap();
    let certificate = params.self_signed(&key).unwrap();
    let mut roots = RootCertStore::empty();
    roots.add(certificate.der().clone()).unwrap();
    Authority {
        issuer: Issuer::new(params, key),
        roots,
    }
}

#[expect(deprecated, reason = "the same provider as the client")]
fn acceptor(certificate: CertificateDer<'static>, key: &KeyPair) -> TlsAcceptor {
    let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key.serialize_der()));
    let config = ServerConfig::builder_with_provider(Arc::new(ring::default_provider()))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![certificate], key)
        .unwrap();
    TlsAcceptor::from(Arc::new(config))
}

impl Authority {
    fn server(&self, name: &str, expired: bool) -> TlsAcceptor {
        let mut params = CertificateParams::new(vec![name.to_owned()]).unwrap();
        if expired {
            params.not_before = rcgen::date_time_ymd(2000, 1, 1);
            params.not_after = rcgen::date_time_ymd(2001, 1, 1);
        }
        let key = KeyPair::generate().unwrap();
        let certificate = params.signed_by(&key, &self.issuer).unwrap();
        acceptor(certificate.der().clone(), &key)
    }
}

fn keyed() -> Endpoint {
    Endpoint::new(
        "https://indexer.test/api",
        Network::Local,
        Some(Zeroizing::new(KEY.to_owned())),
    )
    .unwrap()
}

#[test]
fn each_address_block_belongs_to_at_most_one_profile() {
    // (address, public, local)
    let table = [
        ("93.184.216.34", true, false),
        ("8.8.8.8", true, false),
        ("0.0.0.0", false, false),
        ("10.1.2.3", false, true),
        ("100.64.0.1", false, false),
        ("127.0.0.1", false, true),
        ("127.255.255.254", false, true),
        ("169.254.169.254", false, false),
        ("172.15.255.255", true, false),
        ("172.16.0.1", false, true),
        ("172.31.255.255", false, true),
        ("172.32.0.0", true, false),
        ("192.0.0.170", false, false),
        ("192.0.2.1", false, false),
        ("192.31.196.1", false, false),
        ("192.52.193.1", false, false),
        ("192.88.99.1", false, false),
        ("192.168.1.1", false, true),
        ("192.175.48.1", false, false),
        ("198.18.0.1", false, false),
        ("198.19.255.255", false, false),
        ("198.51.100.1", false, false),
        ("203.0.113.1", false, false),
        ("224.0.0.1", false, false),
        ("240.0.0.1", false, false),
        ("255.255.255.255", false, false),
        ("168.63.129.16", false, false),
        ("2606:2800:220:1:248:1893:25c8:1946", true, false),
        ("::", false, false),
        ("::1", false, true),
        ("::ffff:8.8.8.8", true, false),
        ("::ffff:10.0.0.1", false, true),
        ("::ffff:127.0.0.1", false, true),
        ("::ffff:169.254.169.254", false, false),
        ("::127.0.0.1", false, false),
        ("64:ff9b::808:808", false, false),
        ("64:ff9b:1::a00:1", false, false),
        ("100::1", false, false),
        ("2001::1", false, false),
        ("2001:1ff:ffff::1", false, false),
        ("2001:200::1", true, false),
        ("2001:db8::1", false, false),
        ("2002:a00:1::1", false, false),
        ("2620:4f:8000::1", false, false),
        ("3fff::1", false, false),
        ("4000::1", false, false),
        ("5f00::1", false, false),
        ("fc00::1", false, true),
        ("fd12:3456:789a::1", false, true),
        ("fd00:ec2::254", false, false),
        ("fd20:ce::254", false, false),
        ("fe80::1", false, false),
        ("fec0::1", false, false),
        ("ff02::1", false, false),
    ];
    for (text, public, local) in table {
        let ip: IpAddr = text.parse().unwrap();
        assert_eq!(
            address::allowed(ip, Network::Public),
            public,
            "public {text}"
        );
        assert_eq!(address::allowed(ip, Network::Local), local, "local {text}");
    }
}

#[test]
fn endpoints_are_checked_without_echoing_them() {
    let new = |url: &str, network, key: Option<&str>| {
        Endpoint::new(url, network, key.map(|key| Zeroizing::new(key.to_owned()))).map(|_| ())
    };
    use EndpointError::{Extra, Key, Plaintext, Url};
    use Network::{Local, Public};
    for url in [
        "https://indexer.test",
        "https://indexer.test:8443/a/api",
        "https://[::1]/api",
    ] {
        assert_eq!(new(url, Public, Some(KEY)), Ok(()), "{url}");
    }
    assert_eq!(new("http://127.0.0.1:9117/api", Local, None), Ok(()));
    for url in [
        "",
        "indexer.test/api",
        "ftp://indexer.test/",
        "file:///etc/passwd",
        "https:///api",
        "https://indexer.test:0/",
        "https://indexer.test:65536/",
        "https://indexer.test:/",
        "https://indexer.test/../api",
        "https://indexer.test/%2e%2e/api",
        "https://indexer.test/a b",
    ] {
        assert_eq!(new(url, Public, None), Err(Url), "{url}");
    }
    for url in [
        "https://user:pass@indexer.test/",
        "https://indexer.test/api?apikey=x",
        "https://indexer.test/api#x",
    ] {
        assert_eq!(new(url, Public, None), Err(Extra), "{url}");
    }
    assert_eq!(new("http://indexer.test/", Public, None), Err(Plaintext));
    assert_eq!(new("http://127.0.0.1/", Local, Some(KEY)), Err(Plaintext));
    for key in ["", "has space", "line\nbreak", &"k".repeat(MAX_KEY + 1)] {
        assert_eq!(new("https://indexer.test/", Public, Some(key)), Err(Key));
    }
}

#[test]
fn query_text_cannot_add_parameters() {
    assert_eq!(
        encoded("a b&apikey=x#?%é"),
        "a%20b%26apikey%3Dx%23%3F%25%C3%A9"
    );
}

#[tokio::test]
async fn a_request_carries_only_what_it_must() {
    let mut server = serve(Script::now(ok(CAPS)), None).await;
    let (client, endpoint) = plain(&server);
    let found = client.capabilities(&endpoint).await.unwrap();
    assert_eq!(found.categories[0].subcategories[0].1, "Anime");
    let head = server.requests.recv().await.unwrap().to_ascii_lowercase();
    let mut lines: Vec<&str> = head.trim_end().split("\r\n").collect();
    assert_eq!(lines.remove(0), "get /api?t=caps http/1.1");
    lines.sort_unstable();
    assert_eq!(
        lines,
        [
            "accept-encoding: identity",
            "accept: application/rss+xml, application/xml, text/xml",
            "connection: close",
            "host: indexer.test",
            "user-agent: mediarr",
        ]
    );
    // The socket is closed once the reply is read.
    server.closed.recv().await.unwrap();
}

#[tokio::test]
async fn tls_is_verified_and_the_key_goes_only_inside_it() {
    let authority = authority();
    let body = results(&[
        "Plain title",
        "leak canary+key/0123456789",
        "leak CANARY%2BKEY%2F0123456789",
    ]);
    let mut server = serve(
        Script::now(ok(&body)),
        Some(authority.server("indexer.test", false)),
    )
    .await;
    let client = client(authority.roots.clone(), vec![server.address]);
    let found = client.search(&keyed(), "one two").await.unwrap();
    assert_eq!(found.releases.len(), 1);
    assert_eq!(found.releases[0].title, "Plain title");
    assert_eq!(found.unusable, 2);
    let head = server.requests.recv().await.unwrap();
    assert!(head.starts_with(
        "GET /api?t=search&extended=1&q=one%20two&apikey=canary%2Bkey%2F0123456789 HTTP/1.1\r\n"
    ));
}

#[tokio::test]
async fn a_certificate_for_an_address_is_matched_against_that_address() {
    let authority = authority();
    let server = serve(
        Script::now(ok(CAPS)),
        Some(authority.server("127.0.0.1", false)),
    )
    .await;
    let client = client(authority.roots.clone(), vec![server.address]);
    let endpoint = Endpoint::new("https://127.0.0.1/api", Network::Local, None).unwrap();
    client.capabilities(&endpoint).await.unwrap();
}

#[tokio::test]
async fn untrusted_certificates_are_refused_before_anything_is_sent() {
    let trusted = authority();
    let stranger = authority();
    let self_signed = {
        let params = CertificateParams::new(vec!["indexer.test".to_owned()]).unwrap();
        let key = KeyPair::generate().unwrap();
        let certificate = params.self_signed(&key).unwrap();
        acceptor(certificate.der().clone(), &key)
    };
    for acceptor in [
        trusted.server("other.test", false),
        trusted.server("indexer.test", true),
        stranger.server("indexer.test", false),
        self_signed,
    ] {
        let mut server = serve(Script::now(ok(CAPS)), Some(acceptor)).await;
        let client = client(trusted.roots.clone(), vec![server.address]);
        assert_eq!(client.capabilities(&keyed()).await.err(), Some(Error::Tls));
        assert!(server.requests.try_recv().is_err());
    }
    // No roots at all.
    let server = serve(
        Script::now(ok(CAPS)),
        Some(trusted.server("indexer.test", false)),
    )
    .await;
    let client = client(RootCertStore::empty(), vec![server.address]);
    assert_eq!(client.capabilities(&keyed()).await.err(), Some(Error::Tls));
}

#[tokio::test]
async fn a_server_without_tls_gets_no_request() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let (sent_in, sent) = oneshot::channel();
    tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        stream.write_all(&ok(CAPS)).await.unwrap();
        let mut sent = Vec::new();
        let _ = stream.read_to_end(&mut sent).await;
        sent_in.send(sent).unwrap();
    });
    let client = client(authority().roots, vec![address]);
    assert_eq!(client.capabilities(&keyed()).await.err(), Some(Error::Tls));
    let sent = sent.await.unwrap();
    assert!(!sent.windows(3).any(|part| part == b"GET"));
}

#[tokio::test]
async fn one_refused_answer_refuses_them_all() {
    let mut server = serve(Script::now(ok(CAPS)), None).await;
    let outside = "93.184.216.34:80".parse().unwrap();
    let client = client(RootCertStore::empty(), vec![server.address, outside]);
    let endpoint = Endpoint::new("http://indexer.test/api", Network::Local, None).unwrap();
    assert_eq!(
        client.capabilities(&endpoint).await.err(),
        Some(Error::Address)
    );
    assert!(server.requests.try_recv().is_err());
    // Loopback offered to a public endpoint, and too many answers.
    let public = Endpoint::new("https://indexer.test/api", Network::Public, None).unwrap();
    assert_eq!(
        client.capabilities(&public).await.err(),
        Some(Error::Address)
    );
    let many = self::client(
        RootCertStore::empty(),
        vec![server.address; MAX_ADDRESSES + 1],
    );
    assert_eq!(
        many.capabilities(&endpoint).await.err(),
        Some(Error::Address)
    );
    let none = self::client(RootCertStore::empty(), Vec::new());
    assert_eq!(
        none.capabilities(&endpoint).await.err(),
        Some(Error::Resolve)
    );
}

#[tokio::test]
async fn the_name_is_looked_up_once_for_each_request() {
    let server = serve(Script::now(ok(CAPS)), None).await;
    let (mut client, endpoint) = plain(&server);
    // A name that changes its answer after the first lookup.
    let lookups = Arc::new(Mutex::new(0));
    let count = Arc::clone(&lookups);
    let address = server.address;
    client.resolve = Arc::new(move |host, _| {
        let mut count = count.lock().unwrap();
        *count += 1;
        let found = if *count == 1 {
            vec![address]
        } else {
            vec!["169.254.169.254:80".parse().unwrap()]
        };
        assert_eq!(host, "indexer.test");
        Box::pin(async move { Ok(found) })
    });
    client.capabilities(&endpoint).await.unwrap();
    assert_eq!(*lookups.lock().unwrap(), 1);
    assert_eq!(
        client.capabilities(&endpoint).await.err(),
        Some(Error::Address)
    );
}

#[tokio::test]
async fn resolving_and_connecting_failures_are_told_apart() {
    let gone = {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        listener.local_addr().unwrap()
    };
    let endpoint = Endpoint::new("http://indexer.test/api", Network::Local, None).unwrap();
    let mut client = client(RootCertStore::empty(), vec![gone]);
    assert_eq!(
        client.capabilities(&endpoint).await.err(),
        Some(Error::Connect)
    );
    client.resolve = Arc::new(|_, _| Box::pin(async { Err(io::Error::other("nope")) }));
    assert_eq!(
        client.capabilities(&endpoint).await.err(),
        Some(Error::Resolve)
    );
}

#[tokio::test]
async fn bad_replies_give_fixed_errors() {
    let big = torznab::MAX_BYTES + 1;
    let mut chunked = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n".to_vec();
    chunked.extend(format!("{big:x}\r\n").into_bytes());
    chunked.extend(vec![b'a'; big]);
    chunked.extend(b"\r\n0\r\n\r\n");
    let many_headers: String = (0..MAX_HEADERS + 1)
        .map(|n| format!("X-{n}: a\r\n"))
        .collect();
    let huge_header = format!("X-Big: {}\r\n", "a".repeat(2 * HEAD_BUFFER));
    let cases = [
        (
            reply("302 Found", "Location: http://127.0.0.1:1/x\r\n", ""),
            Error::Redirect(302),
        ),
        (reply("401 Unauthorized", "", "no"), Error::Refused(401)),
        (reply("403 Forbidden", "", "no"), Error::Refused(403)),
        (reply("429 Too Many Requests", "", ""), Error::Limited),
        (
            reply("500 Internal Server Error", "", "<html>oops</html>"),
            Error::Status(500),
        ),
        (
            reply("500 Internal Server Error", "", CAPS),
            Error::Status(500),
        ),
        (
            reply(
                "400 Bad Request",
                "",
                r#"<error code="100" description="x"/>"#,
            ),
            Error::Reply(ParseError::Indexer(Some(100))),
        ),
        (
            reply("200 OK", "Content-Encoding: gzip\r\n", "x"),
            Error::Encoding,
        ),
        (
            format!("HTTP/1.1 200 OK\r\nContent-Length: {big}\r\n\r\n").into_bytes(),
            Error::TooLarge,
        ),
        (chunked, Error::TooLarge),
        (reply("200 OK", &many_headers, ""), Error::Protocol),
        (reply("200 OK", &huge_header, ""), Error::Protocol),
        (b"SSH-2.0-not-a-web-server\r\n".to_vec(), Error::Protocol),
        (ok("not xml"), Error::Reply(ParseError::Malformed)),
    ];
    for (number, (bytes, expected)) in cases.into_iter().enumerate() {
        let mut server = serve(Script::now(bytes), None).await;
        let (client, endpoint) = plain(&server);
        assert_eq!(
            client.capabilities(&endpoint).await.err(),
            Some(expected),
            "case {number}"
        );
        server.requests.recv().await.unwrap();
        server.closed.recv().await.unwrap();
        // Nothing was followed or retried.
        assert!(server.requests.try_recv().is_err(), "{expected:?}");
    }
}

#[tokio::test]
async fn header_names_and_values_are_counted_exactly() {
    // What `reply` adds itself, and the name of the header under test.
    let others = "content-length".len()
        + CAPS.len().to_string().len()
        + "connection".len()
        + "close".len()
        + "x-big".len();
    for (extra, expected) in [(0, None), (1, Some(Error::TooLarge))] {
        let value = "a".repeat(MAX_FIELD_BYTES - others + extra);
        let bytes = reply("200 OK", &format!("X-Big: {value}\r\n"), CAPS);
        let server = serve(Script::now(bytes), None).await;
        let (client, endpoint) = plain(&server);
        assert_eq!(client.capabilities(&endpoint).await.err(), expected);
    }
}

#[tokio::test]
async fn a_slow_parser_misses_the_deadline_and_keeps_its_permits() {
    // Once running out of time, once with the caller leaving first.
    for leave in [false, true] {
        let server = serve(Script::now(ok(CAPS)), None).await;
        let (mut client, endpoint) = plain(&server);
        if !leave {
            client.deadlines.whole = Duration::from_millis(500);
        }
        let (started_in, started) = oneshot::channel();
        let (release, held) = std::sync::mpsc::channel::<()>();
        let parse = move |_: &[u8]| {
            started_in.send(()).unwrap();
            let _ = held.recv();
            Ok(())
        };
        let asking = client.ask(&endpoint, "t=caps".to_owned(), parse);
        if leave {
            tokio::select! {
                _ = asking => panic!("the parser is still held"),
                started = started => started.unwrap(),
            }
        } else {
            assert_eq!(asking.await, Err(Error::Timeout));
            started.await.unwrap();
        }
        assert_eq!(
            client.capabilities(&endpoint).await.err(),
            Some(Error::Busy)
        );
        assert_eq!(client.requests.available_permits(), MAX_REQUESTS - 1);
        assert_eq!(endpoint.wait.lock().unwrap().failures, 0);
        release.send(()).unwrap();
        tokio::time::timeout(Duration::from_secs(2), async {
            while endpoint.turn.available_permits() == 0 {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        assert_eq!(client.requests.available_permits(), MAX_REQUESTS);
    }
}

#[tokio::test]
async fn a_reply_that_stops_short_is_not_read_as_whole() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let mut request = [0; 1024];
        let _ = stream.read(&mut request).await.unwrap();
        let cut = b"HTTP/1.1 200 OK\r\nContent-Length: 500\r\n\r\n<caps>";
        stream.write_all(cut).await.unwrap();
    });
    let client = client(RootCertStore::empty(), vec![address]);
    let endpoint = Endpoint::new("http://indexer.test/api", Network::Local, None).unwrap();
    assert_eq!(
        client.capabilities(&endpoint).await.err(),
        Some(Error::Protocol)
    );
}

#[tokio::test]
async fn slow_replies_end_at_the_deadline_and_close_the_socket() {
    let slow = Duration::from_secs(30);
    let head = b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\n".to_vec();
    for script in [
        Script(vec![(slow, ok(CAPS))]),
        Script(vec![(Duration::ZERO, head), (slow, vec![b'a'; 100])]),
    ] {
        let mut server = serve(script.clone(), None).await;
        let (mut client, endpoint) = plain(&server);
        client.deadlines.whole = Duration::from_millis(300);
        assert_eq!(
            client.capabilities(&endpoint).await.err(),
            Some(Error::Timeout)
        );
        server.requests.recv().await.unwrap();
        // The fake server is still pausing; it learns of the close when it next writes.
        drop(server);
    }
}

#[tokio::test]
async fn a_tls_handshake_that_never_finishes_ends_and_closes() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let (done_in, done) = oneshot::channel();
    tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let mut sink = [0; 4096];
        while matches!(stream.read(&mut sink).await, Ok(1..)) {}
        done_in.send(()).unwrap();
    });
    let mut client = client(authority().roots, vec![address]);
    client.deadlines.connect = Duration::from_millis(300);
    assert_eq!(
        client.capabilities(&keyed()).await.err(),
        Some(Error::Timeout)
    );
    tokio::time::timeout(Duration::from_secs(5), done)
        .await
        .unwrap()
        .unwrap();
}

#[tokio::test]
async fn cancelling_a_request_closes_its_socket_and_frees_the_endpoint() {
    let mut server = serve(Script(Vec::new()), None).await;
    let (client, endpoint) = plain(&server);
    let (client, endpoint) = (Arc::new(client), Arc::new(endpoint));
    let running = {
        let (client, endpoint) = (Arc::clone(&client), Arc::clone(&endpoint));
        tokio::spawn(async move { client.capabilities(&endpoint).await })
    };
    server.requests.recv().await.unwrap();
    assert_eq!(
        client.capabilities(&endpoint).await.err(),
        Some(Error::Busy)
    );
    running.abort();
    tokio::time::timeout(Duration::from_secs(2), server.closed.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(endpoint.turn.available_permits(), 1);
    assert_eq!(client.requests.available_permits(), MAX_REQUESTS);
}

#[tokio::test]
async fn an_unfinished_lookup_keeps_its_permits() {
    let (release, held) = oneshot::channel::<()>();
    let held = Arc::new(Mutex::new(Some(held)));
    let mut client = client(RootCertStore::empty(), Vec::new());
    client.resolve = Arc::new(move |_, _| {
        let held = held.lock().unwrap().take();
        Box::pin(async move {
            if let Some(held) = held {
                let _ = held.await;
            }
            Ok(Vec::new())
        })
    });
    client.deadlines.connect = Duration::from_millis(100);
    let endpoint = Endpoint::new("http://indexer.test/api", Network::Local, None).unwrap();
    assert_eq!(
        client.capabilities(&endpoint).await.err(),
        Some(Error::Timeout)
    );
    assert_eq!(
        client.capabilities(&endpoint).await.err(),
        Some(Error::Busy)
    );
    assert_eq!(client.requests.available_permits(), MAX_REQUESTS - 1);
    release.send(()).unwrap();
    tokio::time::timeout(Duration::from_secs(2), async {
        while client.requests.available_permits() < MAX_REQUESTS {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    assert_eq!(
        client.capabilities(&endpoint).await.err(),
        Some(Error::Resolve)
    );
}

#[tokio::test]
async fn only_a_few_requests_run_at_once() {
    let mut server = serve(Script(Vec::new()), None).await;
    let (client, _) = plain(&server);
    let client = Arc::new(client);
    let new = || Arc::new(Endpoint::new("http://indexer.test/api", Network::Local, None).unwrap());
    let running: Vec<_> = (0..MAX_REQUESTS)
        .map(|_| {
            let (client, endpoint) = (Arc::clone(&client), new());
            tokio::spawn(async move { client.capabilities(&endpoint).await })
        })
        .collect();
    for _ in 0..MAX_REQUESTS {
        server.requests.recv().await.unwrap();
    }
    assert_eq!(client.capabilities(&new()).await.err(), Some(Error::Busy));
    running.iter().for_each(tokio::task::JoinHandle::abort);
}

#[tokio::test(start_paused = true)]
async fn failures_make_the_endpoint_wait_longer_each_time() {
    let endpoint = Endpoint::new("http://indexer.test/api", Network::Local, None).unwrap();
    let fail = |seconds: u64| {
        let mut wait = endpoint.wait.lock().unwrap();
        wait.until = Some(Instant::now() + Duration::from_secs(seconds));
    };
    let client = client(RootCertStore::empty(), Vec::new());
    fail(30);
    assert_eq!(
        client.capabilities(&endpoint).await.err(),
        Some(Error::Waiting(30))
    );
    tokio::time::advance(Duration::from_secs(30)).await;
    // Asked again, and the lookup is what fails now.
    assert_eq!(
        client.capabilities(&endpoint).await.err(),
        Some(Error::Resolve)
    );
}

#[tokio::test]
async fn a_limit_is_remembered_and_success_clears_it() {
    let limited = reply("429 Too Many Requests", "Retry-After: 999999\r\n", "");
    let server = serve(Script::now(limited), None).await;
    let (client, endpoint) = plain(&server);
    assert_eq!(
        client.capabilities(&endpoint).await.err(),
        Some(Error::Limited)
    );
    assert!(matches!(
        client.capabilities(&endpoint).await.err(),
        Some(Error::Waiting(3599..=3600))
    ));

    let server = serve(
        Script::now(reply("500 Internal Server Error", "", "")),
        None,
    )
    .await;
    let (client, endpoint) = plain(&server);
    for expected in [30, 60, 120] {
        assert_eq!(
            client.capabilities(&endpoint).await.err(),
            Some(Error::Status(500))
        );
        let mut wait = endpoint.wait.lock().unwrap();
        let left = wait.until.unwrap() - Instant::now();
        assert!(left <= Duration::from_secs(expected));
        assert!(left > Duration::from_secs(expected - 5));
        wait.until = None;
    }
    let good = serve(Script::now(ok(CAPS)), None).await;
    let client = self::client(RootCertStore::empty(), vec![good.address]);
    client.capabilities(&endpoint).await.unwrap();
    assert_eq!(endpoint.wait.lock().unwrap().failures, 0);
}

#[derive(Clone, Default)]
struct Log(Arc<Mutex<Vec<u8>>>);

impl io::Write for Log {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[tokio::test]
async fn neither_logs_nor_errors_repeat_the_key_or_the_reply() {
    let log = Log::default();
    let writer = log.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .with_writer(move || writer.clone())
        .finish();
    let _guard = tracing::subscriber::set_default(subscriber);
    tracing::info!("capture works");

    let authority = authority();
    let hostile = format!(r#"<error code="100" description="{KEY} hostile-text"/>"#);
    let mut said = String::new();
    for bytes in [
        ok(&hostile),
        reply("302 Found", "Location: http://hostile-text/\r\n", ""),
        b"hostile-text\r\n".to_vec(),
    ] {
        let tls = Some(authority.server("indexer.test", false));
        let server = serve(Script::now(bytes), tls).await;
        let client = client(authority.roots.clone(), vec![server.address]);
        let error = client.search(&keyed(), "private-query").await.unwrap_err();
        said.push_str(&format!("{error} {error:?}\n"));
    }
    let logged = String::from_utf8(log.0.lock().unwrap().clone()).unwrap();
    assert!(logged.contains("capture works"));
    for secret in ["canary", "private-query", "hostile-text", "indexer.test"] {
        assert!(!said.contains(secret), "{secret} in {said}");
        assert!(!logged.contains(secret), "{secret} was logged");
    }
}

/// Offline: reads this machine's roots and builds the configuration from them.
#[test]
fn the_system_roots_load() {
    assert!(Client::new().tls.is_some());
}

#[tokio::test]
async fn the_server_fixture_is_plain_loopback_with_no_key_or_roots() {
    let mut server = serve(Script::now(ok(&results(&["Made up"]))), None).await;
    let fixture = Fixture::new(server.address.port().try_into().unwrap());
    assert!(fixture.client.tls.is_none());
    assert!(!fixture.endpoint.tls && fixture.endpoint.key.is_none());
    assert_eq!(fixture.search("a").await.unwrap().releases.len(), 1);
    let head = server.requests.recv().await.unwrap();
    assert!(head.starts_with("GET /api?t=search&extended=1&q=a HTTP/1.1\r\n"));
    assert!(!head.contains("apikey"));
}
