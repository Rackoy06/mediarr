//! The one way Mediarr asks an indexer anything (ADR-013). The server builds only a
//! [`Fixture`], for the development test server: there is no real endpoint or key.
//!
//! One request makes one connection to an address that was checked, and follows nothing:
//! no redirect, proxy, pool, retry or decompression. No error keeps text from the network.

pub mod address;

use std::{
    future::Future,
    io,
    net::{Ipv4Addr, SocketAddr},
    num::NonZeroU16,
    pin::Pin,
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use http_body_util::{BodyExt, Full};
use hyper::{
    Method, Request, Response, StatusCode,
    body::{Bytes, Incoming},
    client::conn::http1,
    header,
};
use hyper_util::rt::TokioIo;
use tokio::{
    io::{AsyncRead, AsyncWrite},
    net::TcpStream,
    sync::{OwnedSemaphorePermit, Semaphore},
    time::Instant,
};
use tokio_rustls::{
    TlsConnector,
    rustls::{ClientConfig, RootCertStore, crypto::ring, pki_types::ServerName},
};
use zeroize::Zeroizing;

pub use self::address::Network;
use crate::torznab::{self, Capabilities, ParseError, Results};

const MAX_ADDRESSES: usize = 16;
const MAX_REQUESTS: usize = 4;
const MAX_HEADERS: usize = 64;
/// Most bytes of response header names and values, as decoded, added together. Exact.
const MAX_FIELD_BYTES: usize = 32 * 1024;
/// hyper's read buffer, which bounds the response head on the wire before
/// [`MAX_FIELD_BYTES`] is counted. It may overshoot by one read, so this is approximate.
const HEAD_BUFFER: usize = 64 * 1024;
const MAX_KEY: usize = 256;
/// A TMDB read access token is a long signed string.
const MAX_TOKEN: usize = 1024;
/// A poster at the width asked for is far smaller.
const MAX_IMAGE_BYTES: usize = 1024 * 1024;
const MAX_BEARER_BYTES: usize = 8 * 1024 * 1024;
/// A Prowlarr search lists every indexer's releases, each with long links.
const MAX_PROWLARR_BYTES: usize = 8 * 1024 * 1024;
pub const MAX_QUERY: usize = 256;
const FIRST_WAIT: Duration = Duration::from_secs(30);
const MAX_WAIT: Duration = Duration::from_secs(15 * 60);
const MAX_RETRY_AFTER: Duration = Duration::from_secs(60 * 60);

/// Why an endpoint was not accepted. Repeats nothing that was given.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EndpointError {
    Url,
    /// A user name, password, query or fragment.
    Extra,
    /// Plain `http` with a public address or a key.
    Plaintext,
    Key,
}

impl std::fmt::Display for EndpointError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Url => "the address is not a usable http or https URL",
            Self::Extra => "the address may not hold a user name, password, query or fragment",
            Self::Plaintext => "plain http is only for a local endpoint without a key",
            Self::Key => "the key is empty, too long or has characters that cannot be in one",
        })
    }
}

impl std::error::Error for EndpointError {}

/// A request made with [`Client::call`]. A body makes it a `POST`.
pub(crate) struct Call {
    /// A fixed API path with its already encoded query.
    pub target: String,
    pub cookie: Option<Zeroizing<String>>,
    /// The content type and the bytes.
    pub body: Option<(String, Vec<u8>)>,
}

pub(crate) struct Reply {
    pub status: u16,
    pub cookies: Vec<String>,
    pub body: Vec<u8>,
}

/// One configured indexer. It cannot be printed, because it may hold a key.
pub struct Endpoint {
    tls: bool,
    /// Without brackets.
    host: String,
    port: u16,
    /// What goes in the `Host` header.
    authority: String,
    path: String,
    network: Network,
    key: Option<Zeroizing<String>>,
    api: Api,
    /// Most bytes of a reply that are read.
    limit: usize,
    /// One request at a time.
    turn: Arc<Semaphore>,
    wait: Mutex<Wait>,
}

/// How an endpoint is asked.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Api {
    /// `path?query`, with any key as `apikey`.
    Torznab,
    /// `path` is a base for a JSON API, and the key goes in `X-Api-Key`.
    Prowlarr,
    /// As above, with the key as a bearer token.
    Bearer,
    /// As above, for pictures and without a key. One that is missing starts no wait.
    Images,
    /// A service asked through [`Client::call`], which signs in for itself.
    Session,
}

#[derive(Default)]
struct Wait {
    until: Option<Instant>,
    failures: u32,
}

impl Endpoint {
    pub fn new(
        url: &str,
        network: Network,
        key: Option<Zeroizing<String>>,
    ) -> Result<Self, EndpointError> {
        let endpoint = Self::parsed(url, network, key)?;
        if !endpoint.tls && (network != Network::Local || endpoint.key.is_some()) {
            return Err(EndpointError::Plaintext);
        }
        Ok(endpoint)
    }

    /// The operator's own Prowlarr (ADR-018). Plain `http` may carry the key, but only to
    /// a private address; `https` may also reach a public one.
    pub fn prowlarr(url: &str, key: Zeroizing<String>) -> Result<Self, EndpointError> {
        let mut endpoint = Self::parsed(url, Network::Private, Some(key))?;
        if endpoint.tls {
            endpoint.network = Network::Reachable;
        }
        endpoint.path = endpoint.path.trim_end_matches('/').to_owned();
        endpoint.api = Api::Prowlarr;
        endpoint.limit = MAX_PROWLARR_BYTES;
        Ok(endpoint)
    }

    /// A service on the operator's network that signs in, such as a download client.
    /// Plain `http` may reach a private address only; `https` also a public one.
    pub(crate) fn session(url: &str) -> Result<Self, EndpointError> {
        let mut endpoint = Self::parsed(url, Network::Private, None)?;
        if endpoint.tls {
            endpoint.network = Network::Reachable;
        }
        endpoint.path = endpoint.path.trim_end_matches('/').to_owned();
        endpoint.api = Api::Session;
        Ok(endpoint)
    }

    /// A public API that takes a bearer token, over `https` only.
    pub(crate) fn bearer(url: &str, token: Zeroizing<String>) -> Result<Self, EndpointError> {
        if token.is_empty()
            || token.len() > MAX_TOKEN
            || !token.bytes().all(|byte| byte.is_ascii_graphic())
        {
            return Err(EndpointError::Key);
        }
        let mut endpoint = Self::public(url, Api::Bearer)?;
        // A long-running show's whole cast runs to more than a feed does.
        endpoint.limit = MAX_BEARER_BYTES;
        endpoint.key = Some(token);
        Ok(endpoint)
    }

    /// A public image host, over `https` only and with nothing to tell it.
    pub(crate) fn images(url: &str) -> Result<Self, EndpointError> {
        let mut endpoint = Self::public(url, Api::Images)?;
        endpoint.limit = MAX_IMAGE_BYTES;
        Ok(endpoint)
    }

    fn public(url: &str, api: Api) -> Result<Self, EndpointError> {
        let mut endpoint = Self::parsed(url, Network::Public, None)?;
        // Tests stand in for the host on this computer.
        if !endpoint.tls && !cfg!(test) {
            return Err(EndpointError::Plaintext);
        }
        endpoint.path = endpoint.path.trim_end_matches('/').to_owned();
        endpoint.api = api;
        Ok(endpoint)
    }

    /// Test servers are on this computer.
    #[cfg(test)]
    pub(crate) fn allow_loopback(&mut self) {
        self.network = Network::Local;
    }

    /// Whether `text` repeats the key.
    pub fn echoes_key(&self, text: &str) -> bool {
        self.key
            .as_ref()
            .is_some_and(|key| Secret::new(key).is_in(text))
    }

    /// The parts of an address, whatever may then be sent to it.
    fn parsed(
        url: &str,
        network: Network,
        key: Option<Zeroizing<String>>,
    ) -> Result<Self, EndpointError> {
        if url.contains(['?', '#', '@']) {
            return Err(EndpointError::Extra);
        }
        let parsed: hyper::Uri = url.parse().map_err(|_| EndpointError::Url)?;
        let tls = match parsed.scheme_str() {
            Some("https") => true,
            Some("http") => false,
            _ => return Err(EndpointError::Url),
        };
        let authority = parsed.authority().ok_or(EndpointError::Url)?;
        let host = authority.host();
        let host = host
            .strip_prefix('[')
            .and_then(|host| host.strip_suffix(']'))
            .unwrap_or(host);
        let port = authority.port_u16().unwrap_or(if tls { 443 } else { 80 });
        // A port that was written but is not a number would otherwise be ignored.
        let written = authority.as_str().len() > authority.host().len();
        let path = parsed.path();
        let plain = path
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"/_.~-".contains(&byte));
        if host.is_empty()
            || port == 0
            || (written && authority.port_u16().is_none())
            || !plain
            || path.contains("..")
        {
            return Err(EndpointError::Url);
        }
        if let Some(key) = &key
            && (key.is_empty()
                || key.len() > MAX_KEY
                || !key.bytes().all(|byte| byte.is_ascii_graphic()))
        {
            return Err(EndpointError::Key);
        }
        Ok(Self {
            tls,
            host: host.to_owned(),
            port,
            authority: authority.as_str().to_owned(),
            path: path.to_owned(),
            network,
            key,
            api: Api::Torznab,
            limit: torznab::MAX_BYTES,
            turn: Arc::new(Semaphore::new(1)),
            wait: Mutex::default(),
        })
    }
}

/// Why a request gave nothing. Holds a status or an error number at most.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    /// This endpoint, or too many in all, is already being asked.
    Busy,
    /// Left alone after a failure, for this many more seconds.
    Waiting(u64),
    Query,
    Resolve,
    /// An address the endpoint may not have.
    Address,
    Connect,
    Tls,
    Timeout,
    Redirect(u16),
    /// `401` or `403`.
    Refused(u16),
    Limited,
    Status(u16),
    Encoding,
    TooLarge,
    /// The reply broke off or was not HTTP.
    Protocol,
    Reply(ParseError),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Busy => f.write_str("the indexer is already being asked"),
            Self::Waiting(seconds) => write!(f, "waiting {seconds} s after a failure"),
            Self::Query => f.write_str("the search text is too long"),
            Self::Resolve => f.write_str("the indexer's name did not resolve"),
            Self::Address => f.write_str("the indexer's address is not allowed"),
            Self::Connect => f.write_str("the indexer could not be reached"),
            Self::Tls => f.write_str("a verified secure connection could not be made"),
            Self::Timeout => f.write_str("the indexer took too long"),
            Self::Redirect(status) => write!(
                f,
                "the indexer redirected ({status}), which is not followed"
            ),
            Self::Refused(status) => write!(f, "the indexer refused the request ({status})"),
            Self::Limited => f.write_str("the indexer asked for fewer requests"),
            Self::Status(status) => write!(f, "the indexer answered {status}"),
            Self::Encoding => f.write_str("the indexer compressed its reply, which is not read"),
            Self::TooLarge => f.write_str("the reply is too large"),
            Self::Protocol => f.write_str("the reply broke off or was not understood"),
            Self::Reply(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for Error {}

type Lookup = Pin<Box<dyn Future<Output = io::Result<Vec<SocketAddr>>> + Send>>;
type Resolve = Arc<dyn Fn(String, u16) -> Lookup + Send + Sync>;

#[derive(Clone, Copy)]
struct Deadlines {
    /// Lookup, connection and TLS together.
    connect: Duration,
    /// Everything from the request's start to the parsed result.
    whole: Duration,
}

pub struct Client {
    resolve: Resolve,
    /// `None` when there are no trusted roots, so that `https` fails.
    tls: Option<Arc<ClientConfig>>,
    deadlines: Deadlines,
    requests: Arc<Semaphore>,
}

/// Held by whatever is still working for a request, even after its caller has gone.
type Permits = Arc<(OwnedSemaphorePermit, OwnedSemaphorePermit)>;

/// Ends the connection, and so closes the socket, however the request ends.
struct Connection(tokio::task::JoinHandle<()>);

impl Drop for Connection {
    fn drop(&mut self) {
        self.0.abort();
    }
}

impl Client {
    /// Verifies certificates against the roots `rustls-native-certs` finds: the operating
    /// system's store, **unless** `SSL_CERT_FILE` or `SSL_CERT_DIR` is set, which then
    /// replaces it. A root that cannot be read is left out without a report. With none
    /// left, every `https` request fails with [`Error::Tls`].
    ///
    /// This reads files or the certificate store, so it must not run on an async thread.
    pub fn new() -> Self {
        let mut roots = RootCertStore::empty();
        roots.add_parsable_certificates(rustls_native_certs::load_native_certs().certs);
        Self::with_roots(roots)
    }

    #[expect(
        deprecated,
        reason = "rustls deprecates ring for lacking post-quantum key exchange; ADR-013 keeps it"
    )]
    fn with_roots(roots: RootCertStore) -> Self {
        let tls = (!roots.is_empty())
            .then(|| {
                let provider = Arc::new(ring::default_provider());
                let builder = ClientConfig::builder_with_provider(provider)
                    .with_safe_default_protocol_versions()
                    .ok()?;
                let mut config = builder.with_root_certificates(roots).with_no_client_auth();
                config.alpn_protocols = vec![b"http/1.1".to_vec()];
                Some(Arc::new(config))
            })
            .flatten();
        let resolve: Resolve = Arc::new(|host, port| {
            Box::pin(async move { Ok(tokio::net::lookup_host((host, port)).await?.collect()) })
        });
        Self {
            resolve,
            tls,
            deadlines: Deadlines {
                connect: Duration::from_secs(5),
                whole: Duration::from_secs(20),
            },
            requests: Arc::new(Semaphore::new(MAX_REQUESTS)),
        }
    }

    /// For Prowlarr, which asks every indexer before it answers.
    pub fn patient() -> Self {
        let mut client = Self::new();
        client.deadlines.whole = Duration::from_secs(45);
        client
    }

    /// One request with a method, body and cookie of the caller's choosing, to a service
    /// that signs in. The caller reads the status; nothing is followed or repeated.
    pub(crate) async fn call(&self, endpoint: &Endpoint, call: Call) -> Result<Reply, Error> {
        let turn = Arc::clone(&endpoint.turn)
            .try_acquire_owned()
            .map_err(|_| Error::Busy)?;
        let slot = Arc::clone(&self.requests)
            .try_acquire_owned()
            .map_err(|_| Error::Busy)?;
        let permits: Permits = Arc::new((turn, slot));
        let exchange = async {
            let (mut sender, connection) =
                tokio::time::timeout(self.deadlines.connect, self.connect(endpoint, &permits))
                    .await
                    .map_err(|_| Error::Timeout)??;
            let method = if call.body.is_some() {
                Method::POST
            } else {
                Method::GET
            };
            let scheme = if endpoint.tls { "https" } else { "http" };
            let mut request = Request::builder()
                .method(method)
                .uri(format!("{}{}", endpoint.path, call.target))
                .header(header::HOST, &endpoint.authority)
                .header(header::USER_AGENT, "Mediarr")
                .header(
                    header::REFERER,
                    format!("{scheme}://{}", endpoint.authority),
                )
                .header(header::ACCEPT_ENCODING, "identity")
                .header(header::CONNECTION, "close");
            if let Some((kind, _)) = &call.body {
                request = request.header(header::CONTENT_TYPE, kind);
            }
            if let Some(cookie) = &call.cookie {
                let mut value =
                    header::HeaderValue::from_str(cookie).map_err(|_| Error::Protocol)?;
                value.set_sensitive(true);
                request = request.header(header::COOKIE, value);
            }
            let body = call.body.map(|(_, body)| body).unwrap_or_default();
            let request = request
                .body(Full::new(Bytes::from(body)))
                .map_err(|_| Error::Protocol)?;
            let response = sender
                .send_request(request)
                .await
                .map_err(|_| Error::Protocol)?;
            let status = response.status().as_u16();
            let cookies = response
                .headers()
                .get_all(header::SET_COOKIE)
                .iter()
                .filter_map(|value| value.to_str().ok().map(str::to_owned))
                .collect();
            let body = read(response.into_body(), endpoint.limit).await?;
            drop(connection);
            Ok(Reply {
                status,
                cookies,
                body,
            })
        };
        tokio::time::timeout(self.deadlines.whole, exchange)
            .await
            .map_err(|_| Error::Timeout)?
    }

    /// `target` is a fixed API path with its already encoded query.
    pub(crate) async fn json<T: Send + 'static>(
        &self,
        endpoint: &Endpoint,
        target: String,
        parse: impl FnOnce(&[u8]) -> Result<T, ParseError> + Send + 'static,
    ) -> Result<T, Error> {
        self.ask(endpoint, target, parse).await
    }

    pub async fn capabilities(&self, endpoint: &Endpoint) -> Result<Capabilities, Error> {
        let mut found = self
            .ask(endpoint, "t=caps".to_owned(), torznab::capabilities)
            .await?;
        if let Some(key) = &endpoint.key {
            let hidden = Secret::new(key);
            found.categories.retain_mut(|category| {
                category
                    .subcategories
                    .retain(|(_, name)| !hidden.is_in(name));
                !hidden.is_in(&category.name)
            });
        }
        Ok(found)
    }

    pub async fn search(&self, endpoint: &Endpoint, text: &str) -> Result<Results, Error> {
        if text.len() > MAX_QUERY {
            return Err(Error::Query);
        }
        let query = format!("t=search&extended=1&q={}", encoded(text));
        let mut found = self.ask(endpoint, query, torznab::results).await?;
        if let Some(key) = &endpoint.key {
            let hidden = Secret::new(key);
            let before = found.releases.len();
            found
                .releases
                .retain(|release| !hidden.is_in(&release.title));
            found.unusable += before - found.releases.len();
        }
        Ok(found)
    }

    async fn ask<T: Send + 'static>(
        &self,
        endpoint: &Endpoint,
        query: String,
        parse: impl FnOnce(&[u8]) -> Result<T, ParseError> + Send + 'static,
    ) -> Result<T, Error> {
        let turn = Arc::clone(&endpoint.turn)
            .try_acquire_owned()
            .map_err(|_| Error::Busy)?;
        let slot = Arc::clone(&self.requests)
            .try_acquire_owned()
            .map_err(|_| Error::Busy)?;
        let permits: Permits = Arc::new((turn, slot));
        let lock = || endpoint.wait.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(until) = lock().until {
            let left = until.saturating_duration_since(Instant::now());
            if !left.is_zero() {
                let seconds = left.as_secs() + u64::from(left.subsec_nanos() > 0);
                return Err(Error::Waiting(seconds));
            }
        }

        let whole = Instant::now() + self.deadlines.whole;
        let mut asked = None;
        let found = match tokio::time::timeout_at(
            whole,
            self.exchange(endpoint, &query, &permits, &mut asked),
        )
        .await
        {
            Ok(Ok((status, body))) => {
                let held = Arc::clone(&permits);
                // Off the async threads. The parser cannot be interrupted, so it keeps the
                // permits until it returns, even when nobody is waiting for it any more.
                // Shutting the runtime down waits for it too.
                let parser = tokio::task::spawn_blocking(move || {
                    let parsed = parse(&body);
                    drop(held);
                    match (status == StatusCode::OK || status.is_redirection(), parsed) {
                        (true, parsed) => parsed.map_err(Error::Reply),
                        (false, Err(error @ ParseError::Indexer(_))) => Err(Error::Reply(error)),
                        (false, _) => Err(Error::Status(status.as_u16())),
                    }
                });
                match tokio::time::timeout_at(whole, parser).await {
                    Ok(joined) => joined.unwrap_or(Err(Error::Protocol)),
                    // Like any timeout, this starts no wait, whatever the status was.
                    Err(_) => Err(Error::Timeout),
                }
            }
            Ok(Err(error)) => Err(error),
            Err(_) => Err(Error::Timeout),
        };

        let mut wait = lock();
        match &found {
            Err(_) if endpoint.api == Api::Images => {}
            Ok(_) => *wait = Wait::default(),
            Err(
                Error::Limited
                | Error::Refused(_)
                | Error::Status(_)
                | Error::Reply(ParseError::Indexer(_)),
            ) => {
                let doubled = FIRST_WAIT * (1 << wait.failures.min(10));
                let delay = doubled.min(MAX_WAIT).max(asked.unwrap_or_default());
                wait.failures += 1;
                wait.until = Some(Instant::now() + delay);
            }
            Err(_) => {}
        }
        found
    }

    /// The status and the whole bounded body of one request.
    async fn exchange(
        &self,
        endpoint: &Endpoint,
        query: &str,
        permits: &Permits,
        asked: &mut Option<Duration>,
    ) -> Result<(StatusCode, Vec<u8>), Error> {
        let (sender, connection) =
            tokio::time::timeout(self.deadlines.connect, self.connect(endpoint, permits))
                .await
                .map_err(|_| Error::Timeout)??;
        let response = send(sender, endpoint, query).await?;
        let status = response.status();
        let headers = response.headers();
        let fields: usize = headers
            .iter()
            .map(|(name, value)| name.as_str().len() + value.len())
            .sum();
        if fields > MAX_FIELD_BYTES {
            return Err(Error::TooLarge);
        }
        if status.is_redirection() {
            // Prowlarr may answer a download with a magnet link. Nothing is followed.
            if endpoint.api == Api::Prowlarr
                && let Some(to) = headers.get(header::LOCATION)
                && to.as_bytes().starts_with(b"magnet:")
            {
                return Ok((status, to.as_bytes().to_vec()));
            }
            return Err(Error::Redirect(status.as_u16()));
        }
        if matches!(status.as_u16(), 401 | 403) {
            return Err(Error::Refused(status.as_u16()));
        }
        if status == StatusCode::TOO_MANY_REQUESTS {
            *asked = headers
                .get(header::RETRY_AFTER)
                .and_then(|value| value.to_str().ok()?.parse().ok())
                .map(|seconds| Duration::from_secs(seconds).min(MAX_RETRY_AFTER));
            return Err(Error::Limited);
        }
        if headers
            .get_all(header::CONTENT_ENCODING)
            .iter()
            .any(|value| !value.as_bytes().eq_ignore_ascii_case(b"identity"))
        {
            return Err(Error::Encoding);
        }
        let declared = headers
            .get(header::CONTENT_LENGTH)
            .and_then(|value| value.to_str().ok()?.parse::<u64>().ok());
        if declared.is_some_and(|length| length > endpoint.limit as u64) {
            return Err(Error::TooLarge);
        }
        let body = read(response.into_body(), endpoint.limit).await?;
        drop(connection);
        Ok((status, body))
    }

    /// Looks the name up once, checks every answer and connects to one of them.
    async fn connect(
        &self,
        endpoint: &Endpoint,
        permits: &Permits,
    ) -> Result<(http1::SendRequest<Full<Bytes>>, Connection), Error> {
        let lookup = (self.resolve)(endpoint.host.clone(), endpoint.port);
        let held = Arc::clone(permits);
        // The system's lookup cannot be interrupted, so it keeps the permits until done.
        let addresses = tokio::spawn(async move {
            let found = lookup.await;
            drop(held);
            found
        })
        .await
        .map_err(|_| Error::Resolve)?
        .map_err(|_| Error::Resolve)?;
        if addresses.is_empty() {
            return Err(Error::Resolve);
        }
        if addresses.len() > MAX_ADDRESSES
            || !addresses
                .iter()
                .all(|found| address::allowed(found.ip(), endpoint.network))
        {
            return Err(Error::Address);
        }
        let mut stream = None;
        for found in addresses {
            if let Ok(connected) = TcpStream::connect(found).await {
                stream = Some(connected);
                break;
            }
        }
        let stream = stream.ok_or(Error::Connect)?;
        if !endpoint.tls {
            return handshake(stream).await;
        }
        let config = self.tls.clone().ok_or(Error::Tls)?;
        let name = ServerName::try_from(endpoint.host.clone()).map_err(|_| Error::Tls)?;
        let secured = TlsConnector::from(config)
            .connect(name, stream)
            .await
            .map_err(|_| Error::Tls)?;
        handshake(secured).await
    }
}

/// The only outbound request the server makes (ADR-014): a search of a development test
/// server on this computer. Plain HTTP to `127.0.0.1` and the given port at `/api`, with
/// no key. Nothing is looked up and no certificate root is loaded.
pub struct Fixture {
    client: Client,
    endpoint: Endpoint,
}

impl Fixture {
    pub fn new(port: NonZeroU16) -> Self {
        let port = port.get();
        let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
        let mut client = Client::with_roots(RootCertStore::empty());
        client.resolve = Arc::new(move |_, _| Box::pin(async move { Ok(vec![address]) }));
        client.deadlines = Deadlines {
            connect: Duration::from_secs(2),
            // Inside the server's own wait for unfinished requests when it stops.
            whole: Duration::from_secs(4),
        };
        let endpoint = Endpoint {
            tls: false,
            host: Ipv4Addr::LOCALHOST.to_string(),
            port,
            authority: address.to_string(),
            path: "/api".to_owned(),
            network: Network::Local,
            key: None,
            api: Api::Torznab,
            limit: torznab::MAX_BYTES,
            turn: Arc::new(Semaphore::new(1)),
            wait: Mutex::default(),
        };
        Self { client, endpoint }
    }

    /// One search at a time; a failure reply makes the next one wait.
    pub async fn search(&self, text: &str) -> Result<Results, Error> {
        self.client.search(&self.endpoint, text).await
    }
}

impl Default for Client {
    fn default() -> Self {
        Self::new()
    }
}

async fn handshake<S>(stream: S) -> Result<(http1::SendRequest<Full<Bytes>>, Connection), Error>
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let (sender, connection) = http1::Builder::new()
        .max_buf_size(HEAD_BUFFER)
        .max_headers(MAX_HEADERS)
        .handshake(TokioIo::new(stream))
        .await
        .map_err(|_| Error::Protocol)?;
    let driver = Connection(tokio::spawn(async move {
        // Its failure shows in the request or the body.
        let _ = connection.await;
    }));
    Ok((sender, driver))
}

async fn send(
    mut sender: http1::SendRequest<Full<Bytes>>,
    endpoint: &Endpoint,
    query: &str,
) -> Result<Response<Incoming>, Error> {
    let mut target = Zeroizing::new(if endpoint.api == Api::Torznab {
        format!("{}?{query}", endpoint.path)
    } else {
        format!("{}{query}", endpoint.path)
    });
    if let Some(key) = &endpoint.key
        && endpoint.api == Api::Torznab
    {
        target.push_str("&apikey=");
        target.push_str(&Zeroizing::new(encoded(key)));
    }
    let mut request = Request::get(target.as_str())
        .header(header::HOST, &endpoint.authority)
        .header(header::USER_AGENT, "Mediarr")
        .header(
            header::ACCEPT,
            match endpoint.api {
                Api::Torznab => "application/rss+xml, application/xml, text/xml",
                Api::Prowlarr | Api::Bearer => "application/json",
                Api::Images => "image/jpeg, image/png",
                Api::Session => "application/json, text/plain",
            },
        )
        .header(header::ACCEPT_ENCODING, "identity")
        .header(header::CONNECTION, "close")
        .body(Full::new(Bytes::new()))
        .map_err(|_| Error::Protocol)?;
    if let Some(key) = &endpoint.key
        && endpoint.api != Api::Torznab
    {
        let (name, text) = if endpoint.api == Api::Bearer {
            (
                header::AUTHORIZATION,
                Zeroizing::new(format!("Bearer {}", key.as_str())),
            )
        } else {
            (header::HeaderName::from_static("x-api-key"), key.clone())
        };
        let mut value = header::HeaderValue::from_str(&text).map_err(|_| Error::Protocol)?;
        value.set_sensitive(true);
        request.headers_mut().insert(name, value);
    }
    sender
        .send_request(request)
        .await
        .map_err(|_| Error::Protocol)
}

async fn read(mut body: Incoming, limit: usize) -> Result<Vec<u8>, Error> {
    let mut read = Vec::new();
    while let Some(frame) = body.frame().await {
        let frame = frame.map_err(|_| Error::Protocol)?;
        if let Ok(data) = frame.into_data() {
            if read.len() + data.len() > limit {
                return Err(Error::TooLarge);
            }
            read.extend_from_slice(&data);
        }
    }
    Ok(read)
}

/// Percent-encodes everything that is not unreserved.
pub(crate) fn encoded(text: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(text.len() * 3);
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte) {
            out.push(char::from(byte));
        } else {
            out.push('%');
            out.push(char::from(HEX[usize::from(byte >> 4)]));
            out.push(char::from(HEX[usize::from(byte & 15)]));
        }
    }
    out
}

/// The key as it might be echoed back. This catches an echo, not a disguise.
struct Secret {
    plain: Zeroizing<String>,
    encoded: Zeroizing<String>,
}

impl Secret {
    fn new(key: &str) -> Self {
        Self {
            plain: Zeroizing::new(key.to_ascii_lowercase()),
            encoded: Zeroizing::new(encoded(key).to_ascii_lowercase()),
        }
    }

    fn is_in(&self, text: &str) -> bool {
        let text = text.to_ascii_lowercase();
        text.contains(self.plain.as_str()) || text.contains(self.encoded.as_str())
    }
}

#[cfg(test)]
#[path = "outbound_tests.rs"]
mod tests;
