//! The operator's qBittorrent (ADR-020), through its Web API. Mediarr signs in, looks a
//! torrent up by its hash and adds one. It changes, removes and creates nothing else.
//!
//! The address and password live in [`FILE`], which only its owner can read, and go to
//! that address only. The sign-in cookie is used once and not kept.

use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

use serde::{Deserialize, Serialize};
use tokio::sync::{OnceCell, OwnedSemaphorePermit, Semaphore};
use zeroize::Zeroizing;

use crate::{
    outbound::{self, Call, Client, Endpoint, Reply, encoded},
    secretfile::{self, Failed},
    torrent::{Hash, Payload, hex},
};

pub const FILE: &str = "qbittorrent.json";
const TEMPORARY: &str = "qbittorrent.json.tmp";
const MAX_FIELD: usize = 200;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    NotSet,
    /// The address, name, password or category cannot be used.
    Invalid,
    Busy,
    NotStored,
    /// The user name or password was not accepted.
    Refused,
    /// No category of that name exists in qBittorrent.
    NoCategory,
    /// It answered, but not as qBittorrent does.
    Failed,
    Outbound(outbound::Error),
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Stored {
    url: String,
    username: String,
    password: String,
    category: String,
}

pub struct Settings {
    pub url: String,
    username: String,
    password: Zeroizing<String>,
    /// Empty for qBittorrent's own default.
    pub category: String,
    endpoint: Endpoint,
}

/// Whether qBittorrent took a torrent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Added {
    Yes,
    /// It answered that it would not.
    No,
    /// Sent, and it cannot be told what became of it.
    Unknown,
}

type Current = Arc<Mutex<Option<Arc<Settings>>>>;

fn locked(current: &Current) -> MutexGuard<'_, Option<Arc<Settings>>> {
    current.lock().unwrap_or_else(PoisonError::into_inner)
}

fn form(pairs: &[(&str, &str)]) -> Vec<u8> {
    pairs
        .iter()
        .map(|(name, value)| format!("{name}={}", encoded(value)))
        .collect::<Vec<_>>()
        .join("&")
        .into_bytes()
}

fn multipart(boundary: &str, payload: &Payload, category: &str) -> Vec<u8> {
    let mut body = Vec::new();
    let mut part = |head: &str, value: &[u8]| {
        body.extend_from_slice(
            format!("--{boundary}\r\nContent-Disposition: form-data; {head}\r\n\r\n").as_bytes(),
        );
        body.extend_from_slice(value);
        body.extend_from_slice(b"\r\n");
    };
    match payload {
        Payload::Magnet(link) => part("name=\"urls\"", link.as_bytes()),
        // The name is fixed: nothing an indexer wrote names a file.
        Payload::File(bytes) => part(
            "name=\"torrents\"; filename=\"release.torrent\"\r\nContent-Type: application/x-bittorrent",
            bytes,
        ),
    }
    if !category.is_empty() {
        part("name=\"category\"", category.as_bytes());
    }
    body.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());
    body
}

/// The session cookie as qBittorrent named it.
fn cookie(reply: &Reply) -> Option<Zeroizing<String>> {
    reply
        .cookies
        .iter()
        .filter_map(|line| line.split(';').next())
        .find(|pair| {
            pair.split_once('=').is_some_and(|(name, value)| {
                (name == "SID" || name.starts_with("QBT_SID_")) && !value.is_empty()
            })
        })
        .map(|pair| Zeroizing::new(pair.to_owned()))
}

pub struct QBittorrent {
    directory: PathBuf,
    client: OnceCell<Arc<Client>>,
    current: Current,
    changing: Arc<Semaphore>,
    #[cfg(test)]
    pub(crate) loopback: bool,
}

impl QBittorrent {
    /// Reads the saved connection, if there is a usable one.
    pub fn new(directory: &Path) -> Self {
        let found = Self {
            directory: directory.to_owned(),
            client: OnceCell::new(),
            current: Current::default(),
            changing: Arc::new(Semaphore::new(1)),
            #[cfg(test)]
            loopback: false,
        };
        match secretfile::load::<Stored>(&directory.join(FILE)) {
            Ok(Some(stored)) => match found.settings(stored) {
                Ok(settings) => *locked(&found.current) = Some(Arc::new(settings)),
                Err(_) => tracing::warn!("{FILE} holds an unusable connection"),
            },
            Ok(None) => {}
            Err(error) => {
                tracing::warn!(%error, "{FILE} was not read; connect qBittorrent again");
            }
        }
        found
    }

    fn settings(&self, stored: Stored) -> Result<Settings, Error> {
        let password = Zeroizing::new(stored.password);
        let fits = |text: &str| text.len() <= MAX_FIELD && !text.chars().any(char::is_control);
        if stored.url.len() > 512
            || stored.username.is_empty()
            || password.is_empty()
            || ![&stored.username, password.as_str(), &stored.category]
                .iter()
                .all(|text| fits(text))
        {
            return Err(Error::Invalid);
        }
        #[cfg_attr(not(test), allow(unused_mut))]
        let mut endpoint = Endpoint::session(&stored.url).map_err(|_| Error::Invalid)?;
        #[cfg(test)]
        if self.loopback {
            endpoint.allow_loopback();
        }
        Ok(Settings {
            url: stored.url,
            username: stored.username,
            password,
            category: stored.category,
            endpoint,
        })
    }

    /// Keeps the connection from changing, as a change keeps a send from starting.
    pub fn hold(&self) -> Result<OwnedSemaphorePermit, Error> {
        Arc::clone(&self.changing)
            .try_acquire_owned()
            .map_err(|_| Error::Busy)
    }

    /// Keeps the connection from changing, as a change keeps a send from starting.
    pub fn current(&self) -> Option<Arc<Settings>> {
        locked(&self.current).clone()
    }

    async fn client(&self) -> Result<Arc<Client>, Error> {
        // Reading the trusted certificates blocks.
        self.client
            .get_or_try_init(|| async {
                tokio::task::spawn_blocking(|| Arc::new(Client::new()))
                    .await
                    .map_err(|_| Error::Failed)
            })
            .await
            .cloned()
    }

    async fn call(&self, settings: &Settings, call: Call) -> Result<Reply, Error> {
        self.client()
            .await?
            .call(&settings.endpoint, call)
            .await
            .map_err(Error::Outbound)
    }

    async fn get(
        &self,
        settings: &Settings,
        session: &Zeroizing<String>,
        target: String,
    ) -> Result<Vec<u8>, Error> {
        let reply = self
            .call(
                settings,
                Call {
                    target,
                    cookie: Some(session.clone()),
                    body: None,
                },
            )
            .await?;
        if reply.status == 200 {
            Ok(reply.body)
        } else {
            Err(Error::Failed)
        }
    }

    /// Signs in and checks that the Web API answers. The cookie that worked.
    async fn sign_in(&self, settings: &Settings) -> Result<Zeroizing<String>, Error> {
        let body = form(&[
            ("username", &settings.username),
            ("password", &settings.password),
        ]);
        let reply = self
            .call(
                settings,
                Call {
                    target: "/api/v2/auth/login".to_owned(),
                    cookie: None,
                    body: Some(("application/x-www-form-urlencoded".to_owned(), body)),
                },
            )
            .await?;
        // Before 5.2 a wrong password is also answered 200, with "Fails.".
        if matches!(reply.status, 401 | 403) || reply.body.starts_with(b"Fails") {
            return Err(Error::Refused);
        }
        if !matches!(reply.status, 200 | 204) {
            return Err(Error::Failed);
        }
        let session = cookie(&reply).ok_or(Error::Failed)?;
        let version = self
            .get(settings, &session, "/api/v2/app/webapiVersion".to_owned())
            .await?;
        if !version.first().is_some_and(u8::is_ascii_digit) {
            return Err(Error::Failed);
        }
        Ok(session)
    }

    /// Saves the connection if it signs in and its category, if any, is there.
    pub async fn connect(
        &self,
        url: &str,
        username: &str,
        password: Zeroizing<String>,
        category: &str,
    ) -> Result<(), Error> {
        let changing = Arc::clone(&self.changing)
            .try_acquire_owned()
            .map_err(|_| Error::Busy)?;
        let stored = Stored {
            url: url.trim().trim_end_matches('/').to_owned(),
            username: username.trim().to_owned(),
            password: password.to_string(),
            category: category.trim().to_owned(),
        };
        let settings = self.settings(Stored {
            url: stored.url.clone(),
            username: stored.username.clone(),
            password: password.to_string(),
            category: stored.category.clone(),
        })?;
        let session = self.sign_in(&settings).await?;
        self.category(&settings, &session).await?;
        let (directory, current) = (self.directory.clone(), Arc::clone(&self.current));
        tokio::task::spawn_blocking(move || {
            let _changing = changing;
            match secretfile::save(&directory, FILE, TEMPORARY, &stored) {
                Ok(()) => {
                    *locked(&current) = Some(Arc::new(settings));
                    Ok(())
                }
                Err(Failed::Unchanged(error) | Failed::Unsure(error)) => {
                    tracing::error!(%error, "the qBittorrent connection was not saved");
                    Err(Error::NotStored)
                }
            }
        })
        .await
        .map_err(|_| Error::NotStored)?
    }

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
                    tracing::error!(%error, "the qBittorrent connection was not removed");
                    return Err(Error::NotStored);
                }
            }
            *locked(&current) = None;
            secretfile::sync(&directory).map_err(|_| Error::NotStored)
        })
        .await
        .map_err(|_| Error::NotStored)?
    }

    /// Signs in for a lookup or an addition.
    pub async fn session(&self, settings: &Settings) -> Result<Zeroizing<String>, Error> {
        self.sign_in(settings).await
    }

    /// An error where the chosen category is no longer in qBittorrent.
    pub async fn category(
        &self,
        settings: &Settings,
        session: &Zeroizing<String>,
    ) -> Result<(), Error> {
        if settings.category.is_empty() {
            return Ok(());
        }
        let listed = self
            .get(settings, session, "/api/v2/torrents/categories".to_owned())
            .await?;
        let listed: serde_json::Map<String, serde_json::Value> =
            serde_json::from_slice(&listed).map_err(|_| Error::Failed)?;
        if listed.contains_key(&settings.category) {
            Ok(())
        } else {
            Err(Error::NoCategory)
        }
    }

    /// Whether qBittorrent lists a torrent with this hash.
    pub async fn has(
        &self,
        settings: &Settings,
        session: &Zeroizing<String>,
        hash: &Hash,
    ) -> Result<bool, Error> {
        let listed = self
            .get(
                settings,
                session,
                format!("/api/v2/torrents/info?hashes={}", hex(hash)),
            )
            .await?;
        let listed: Vec<serde::de::IgnoredAny> =
            serde_json::from_slice(&listed).map_err(|_| Error::Failed)?;
        Ok(!listed.is_empty())
    }

    /// Sends it once. An error means nothing was sent; anything after is in [`Added`].
    pub async fn add(
        &self,
        settings: &Settings,
        session: &Zeroizing<String>,
        payload: &Payload,
    ) -> Result<Added, Error> {
        let mut random = [0; 16];
        getrandom::fill(&mut random).map_err(|_| Error::Failed)?;
        let boundary: String = random.iter().map(|byte| format!("{byte:02x}")).collect();
        let call = Call {
            target: "/api/v2/torrents/add".to_owned(),
            cookie: Some(session.clone()),
            body: Some((
                format!("multipart/form-data; boundary={boundary}"),
                multipart(&boundary, payload, &settings.category),
            )),
        };
        let client = self.client().await?;
        Ok(match client.call(&settings.endpoint, call).await {
            Ok(reply) if matches!(reply.status, 401 | 403 | 409 | 415) => Added::No,
            Ok(reply) if reply.body.starts_with(b"Fails") => Added::No,
            Ok(reply) if matches!(reply.status, 200 | 202) => Added::Yes,
            // These happen before anything is sent.
            Err(
                error @ (outbound::Error::Busy
                | outbound::Error::Resolve
                | outbound::Error::Address
                | outbound::Error::Connect
                | outbound::Error::Tls),
            ) => return Err(Error::Outbound(error)),
            _ => Added::Unknown,
        })
    }
}
