//! The operator's own Prowlarr (ADR-018): where it is, its key, and a search of it.
//! Nothing is downloaded or grabbed, and no link from a reply is kept.
//!
//! The address and key live in [`FILE`], which only its owner can read. The key goes to
//! that address and nowhere else: a new address has to come with its key.

use std::{
    fmt, fs, io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

use serde::{Deserialize, Serialize};
use tokio::sync::{OnceCell, Semaphore};
use zeroize::Zeroizing;

use crate::{
    outbound::{self, Client, Endpoint, encoded},
    qbittorrent::Sort,
    secretfile::{self, Failed},
    torrent,
    torznab::ParseError,
};

pub const FILE: &str = "prowlarr.json";
const TEMPORARY: &str = "prowlarr.json.tmp";
const MAX_URL: usize = 512;
const MAX_RELEASES: usize = 200;
const MAX_TITLE: usize = 512;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    NotSet,
    /// The address is not a usable URL, or its key could not be sent.
    Address,
    /// Another change to the connection is under way.
    Busy,
    NotStored,
    Outbound(outbound::Error),
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Stored {
    url: String,
    api_key: String,
}

/// Where a release can be had from, through the connection that listed it. Never shown.
#[derive(Clone)]
pub struct Link {
    via: Arc<Connected>,
    to: To,
}

#[derive(Clone, PartialEq, Eq)]
enum To {
    Magnet(String),
    /// A download route of this Prowlarr, below its address.
    Route(String),
}

impl PartialEq for Link {
    fn eq(&self, other: &Self) -> bool {
        self.to == other.to
    }
}

impl Eq for Link {}

impl fmt::Debug for Link {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Link")
    }
}

/// Why a release's link gave no torrent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fetch {
    /// Prowlarr has been connected again since.
    Gone,
    Prowlarr(Error),
    Torrent(torrent::Error),
}

struct Connected {
    url: String,
    endpoint: Endpoint,
}

/// A release, with nothing that could be followed or downloaded.
#[derive(Debug, PartialEq, Eq)]
pub struct Release {
    pub title: String,
    pub indexer: String,
    pub size: Option<u64>,
    pub seeders: Option<u32>,
    /// Those still downloading: "peers".
    pub leechers: Option<u32>,
    pub age_days: Option<u32>,
    /// `None` where there is nothing a torrent client could take.
    pub link: Option<Link>,
    /// What its categories say it is, where they say.
    pub sort: Option<Sort>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Listed {
    protocol: Option<String>,
    download_url: Option<String>,
    magnet_url: Option<String>,
    title: Option<String>,
    indexer: Option<String>,
    size: Option<i64>,
    seeders: Option<i64>,
    leechers: Option<i64>,
    age: Option<i64>,
    categories: Option<Vec<Category>>,
}

#[derive(Deserialize)]
struct Category {
    id: i64,
}

/// By the standard Newznab numbers: 5070 is anime, the 2000s films, the 5000s television.
fn sort(categories: &[Category]) -> Option<Sort> {
    let any = |range: std::ops::Range<i64>| categories.iter().any(|one| range.contains(&one.id));
    if any(5070..5071) {
        Some(Sort::Anime)
    } else if any(2000..3000) {
        Some(Sort::Film)
    } else if any(5000..6000) {
        Some(Sort::Show)
    } else {
        None
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Status {
    app_name: String,
    version: String,
}

type Current = Arc<Mutex<Option<Arc<Connected>>>>;

fn locked(current: &Current) -> MutexGuard<'_, Option<Arc<Connected>>> {
    current.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Lets a test stop a save where a caller could leave it.
#[cfg(test)]
type Pause = (
    tokio::sync::oneshot::Sender<()>,
    std::sync::mpsc::Receiver<()>,
);

pub struct Prowlarr {
    directory: PathBuf,
    client: OnceCell<Arc<Client>>,
    current: Current,
    /// Held by whatever is changing the file and `current`, to the end of the change.
    changing: Arc<Semaphore>,
    #[cfg(test)]
    test_endpoint: Option<fn(&str, Zeroizing<String>) -> Endpoint>,
    #[cfg(test)]
    pause: Mutex<Option<Pause>>,
}

impl fmt::Debug for Prowlarr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Prowlarr")
    }
}

impl Prowlarr {
    /// Reads the saved connection, if there is a usable one.
    pub fn new(directory: &Path) -> Self {
        let mut prowlarr = Self {
            directory: directory.to_owned(),
            client: OnceCell::new(),
            current: Current::default(),
            changing: Arc::new(Semaphore::new(1)),
            #[cfg(test)]
            test_endpoint: None,
            #[cfg(test)]
            pause: Mutex::default(),
        };
        match secretfile::load::<Stored>(&directory.join(FILE)) {
            Ok(Some(stored)) => {
                let key = Zeroizing::new(stored.api_key);
                match prowlarr.endpoint(&stored.url, key) {
                    Ok(endpoint) => {
                        prowlarr.current = Arc::new(Mutex::new(Some(Arc::new(Connected {
                            url: stored.url,
                            endpoint,
                        }))));
                    }
                    Err(_) => tracing::warn!("{FILE} holds an unusable address or key"),
                }
            }
            Ok(None) => {}
            Err(error) => tracing::warn!(%error, "{FILE} was not read; connect Prowlarr again"),
        }
        prowlarr
    }

    fn endpoint(&self, url: &str, key: Zeroizing<String>) -> Result<Endpoint, Error> {
        #[cfg(test)]
        if let Some(make) = self.test_endpoint {
            return Ok(make(url, key));
        }
        if url.len() > MAX_URL {
            return Err(Error::Address);
        }
        Endpoint::prowlarr(url, key).map_err(|_| Error::Address)
    }

    fn current(&self) -> MutexGuard<'_, Option<Arc<Connected>>> {
        locked(&self.current)
    }

    /// The saved address. The key is never given out.
    pub fn url(&self) -> Option<String> {
        self.current().as_ref().map(|found| found.url.clone())
    }

    async fn client(&self) -> Result<Arc<Client>, Error> {
        // Reading the trusted certificates blocks.
        self.client
            .get_or_try_init(|| async {
                tokio::task::spawn_blocking(|| Arc::new(Client::patient()))
                    .await
                    .map_err(|_| Error::Outbound(outbound::Error::Protocol))
            })
            .await
            .cloned()
    }

    /// Asks Prowlarr for its status with this address and key, and saves them only if it
    /// answers. Returns its version.
    pub async fn connect(&self, url: &str, key: Zeroizing<String>) -> Result<String, Error> {
        let changing = Arc::clone(&self.changing)
            .try_acquire_owned()
            .map_err(|_| Error::Busy)?;
        let url = url.trim().trim_end_matches('/').to_owned();
        let key = Zeroizing::new(key.trim().to_owned());
        if key.is_empty() {
            return Err(Error::Address);
        }
        let endpoint = self.endpoint(&url, key.clone())?;
        let status = self
            .client()
            .await?
            .json(&endpoint, "/api/v1/system/status".to_owned(), |body| {
                let status: Status =
                    serde_json::from_slice(body).map_err(|_| ParseError::Unexpected)?;
                if status.app_name != "Prowlarr" {
                    return Err(ParseError::Unexpected);
                }
                Ok(status.version)
            })
            .await
            .map_err(Error::Outbound)?;
        let stored = Stored {
            url: url.clone(),
            api_key: key.to_string(),
        };
        let version: String = status
            .chars()
            .filter(|c| !c.is_control())
            .take(40)
            .collect();
        let version = if endpoint.echoes_key(&version) {
            String::new()
        } else {
            version
        };
        let connected = Arc::new(Connected { url, endpoint });
        let (directory, current) = (self.directory.clone(), Arc::clone(&self.current));
        #[cfg(test)]
        let pause = self.pause.lock().unwrap().take();
        // Owns the permit and both halves of the change, so that a caller who leaves
        // cannot part them or let another change in between.
        tokio::task::spawn_blocking(move || {
            let _changing = changing;
            #[cfg(test)]
            if let Some((entered, release)) = pause {
                let _ = entered.send(());
                let _ = release.recv();
            }
            match secretfile::save(&directory, FILE, TEMPORARY, &stored) {
                Ok(()) => {
                    *locked(&current) = Some(connected);
                    tracing::info!("connected to Prowlarr");
                    Ok(())
                }
                Err(Failed::Unchanged(error)) => {
                    tracing::error!(%error, "the Prowlarr connection was not saved");
                    Err(Error::NotStored)
                }
                Err(Failed::Unsure(error)) => {
                    // Neither address is certainly the saved one, so neither is used.
                    *locked(&current) = None;
                    tracing::error!(%error, "connect Prowlarr again: it may not be saved");
                    Err(Error::NotStored)
                }
            }
        })
        .await
        .map_err(|_| Error::NotStored)??;
        Ok(version)
    }

    /// Removes the saved address and key. Like a save, it finishes even if nobody waits.
    pub async fn forget(&self) -> Result<(), Error> {
        let changing = Arc::clone(&self.changing)
            .try_acquire_owned()
            .map_err(|_| Error::Busy)?;
        let (directory, current) = (self.directory.clone(), Arc::clone(&self.current));
        tokio::task::spawn_blocking(move || {
            let _changing = changing;
            match fs::remove_file(directory.join(FILE)) {
                Ok(()) => {}
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => {
                    tracing::error!(%error, "the Prowlarr connection was not removed");
                    return Err(Error::NotStored);
                }
            }
            *locked(&current) = None;
            secretfile::sync(&directory).map_err(|error| {
                tracing::error!(%error, "the removal may not be kept; disconnect again");
                Error::NotStored
            })
        })
        .await
        .map_err(|_| Error::NotStored)?
    }

    pub async fn search(&self, text: &str) -> Result<Vec<Release>, Error> {
        let connected = self.current().clone().ok_or(Error::NotSet)?;
        let target = format!(
            "/api/v1/search?type=search&limit=100&query={}",
            encoded(text)
        );
        let listed = self
            .client()
            .await?
            .json(&connected.endpoint, target, releases)
            .await
            .map_err(Error::Outbound)?;
        let mut found: Vec<Release> = listed
            .into_iter()
            .map(|(mut release, sources)| {
                release.link = sources.and_then(|sources| link(&connected, sources));
                release
            })
            .collect();
        found.retain(|release| {
            !connected.endpoint.echoes_key(&release.title)
                && !connected.endpoint.echoes_key(&release.indexer)
        });
        Ok(found)
    }
}

impl Prowlarr {
    /// The torrent behind a release, read and rebuilt.
    pub async fn fetch(&self, link: &Link) -> Result<torrent::Prepared, Fetch> {
        let current = self.current().clone();
        if !current.is_some_and(|current| Arc::ptr_eq(&current, &link.via)) {
            return Err(Fetch::Gone);
        }
        let found = match &link.to {
            To::Magnet(text) => torrent::magnet(text),
            To::Route(route) => self
                .client()
                .await
                .map_err(Fetch::Prowlarr)?
                .json(&link.via.endpoint, route.clone(), |body| {
                    Ok(match std::str::from_utf8(body) {
                        Ok(text) if text.starts_with("magnet:") => torrent::magnet(text),
                        _ => torrent::file(body),
                    })
                })
                .await
                .map_err(|error| Fetch::Prowlarr(Error::Outbound(error)))?,
        };
        found.map_err(Fetch::Torrent)
    }
}

/// `url` as a download route of the Prowlarr at `base`: `/{indexer}/download?...`.
fn route(base: &str, url: &str) -> Option<String> {
    let rest = url.strip_prefix(base)?.strip_prefix('/')?;
    let (number, query) = rest.split_once("/download?")?;
    (!number.is_empty()
        && number.bytes().all(|byte| byte.is_ascii_digit())
        && rest.len() <= 8192
        && query
            .bytes()
            .all(|byte| byte.is_ascii_graphic() && byte != b'#'))
    .then(|| format!("/{rest}"))
}

/// A magnet is preferred; otherwise only Prowlarr's own download route will do.
fn link(connected: &Arc<Connected>, sources: Sources) -> Option<Link> {
    let all = [sources.magnet, sources.download];
    let magnet = all
        .iter()
        .flatten()
        .find(|url| url.starts_with("magnet:"))
        .cloned()
        .map(To::Magnet);
    let to = magnet.or_else(|| {
        all.iter()
            .flatten()
            .find_map(|url| route(&connected.url, url))
            .map(To::Route)
    })?;
    Some(Link {
        via: Arc::clone(connected),
        to,
    })
}

struct Sources {
    magnet: Option<String>,
    download: Option<String>,
}

/// Text that is safe to show: no control characters, no longer than `most`.
fn shown(text: Option<String>, most: usize) -> String {
    let text = text.unwrap_or_default();
    let clean: String = text
        .chars()
        .filter(|c| !c.is_control())
        .take(most)
        .collect();
    // A link where a name belongs could carry a key.
    if clean.contains("://") || clean.starts_with("magnet:") {
        return String::new();
    }
    clean.trim().to_owned()
}

/// The best seeded first, of those that have a title. A torrent keeps its addresses.
fn releases(body: &[u8]) -> Result<Vec<(Release, Option<Sources>)>, ParseError> {
    let listed: Vec<Listed> = serde_json::from_slice(body).map_err(|_| ParseError::Unexpected)?;
    let mut found: Vec<(Release, Option<Sources>)> = listed
        .into_iter()
        .filter_map(|release| {
            let title = shown(release.title, MAX_TITLE);
            let sources = (release.protocol.as_deref() == Some("torrent")).then_some(Sources {
                magnet: release.magnet_url,
                download: release.download_url,
            });
            (!title.is_empty()).then(|| {
                let shown = Release {
                    title,
                    indexer: shown(release.indexer, 100),
                    size: release.size.and_then(|size| u64::try_from(size).ok()),
                    seeders: release.seeders.and_then(|count| u32::try_from(count).ok()),
                    leechers: release.leechers.and_then(|count| u32::try_from(count).ok()),
                    age_days: release.age.and_then(|age| u32::try_from(age).ok()),
                    link: None,
                    sort: sort(&release.categories.unwrap_or_default()),
                };
                (shown, sources)
            })
        })
        .collect();
    found.sort_by_key(|(release, _)| std::cmp::Reverse(release.seeders));
    found.truncate(MAX_RELEASES);
    Ok(found)
}

#[cfg(test)]
#[path = "prowlarr_tests.rs"]
pub(crate) mod tests;
