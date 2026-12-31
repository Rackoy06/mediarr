//! Sign-in for the opt-in local development milestone (ADR-007).
//!
//! The account is read once, sessions and the failure count live in memory, and nothing
//! here writes to the database. It is not for remote or production use, and it makes no
//! claim to conform to NIST SP 800-63B.

use std::{
    fmt,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant, SystemTime},
};

use ctutils::CtEq;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use zeroize::Zeroizing;

use crate::{
    accounts,
    blocklist::{self, BlocklistError, Coverage},
    storage::{ChangeError, StorageError, Store},
};

/// The only name a browser may use: cookies set for it are not sent to `localhost`.
pub const HOST_NAME: &str = "mediarr.localhost";

pub const IDLE: Duration = Duration::from_secs(30 * 60);
pub const LIFETIME: Duration = Duration::from_secs(12 * 60 * 60);
pub const MAX_SESSIONS: usize = 8;
/// Failures before waiting starts.
pub const FREE_FAILURES: u32 = 5;
pub const MAX_DELAY: Duration = Duration::from_secs(15 * 60);
/// Failures after which sign-in stops until a restart.
pub const MAX_FAILURES: u32 = 100;

pub type Token = [u8; 32];

/// Both clocks: the monotonic one may stop during sleep, and the wall clock can be set.
#[derive(Debug, Clone, Copy)]
pub struct Now {
    pub monotonic: Instant,
    pub wall: SystemTime,
}

impl Now {
    pub fn read() -> Self {
        Self {
            monotonic: Instant::now(),
            wall: SystemTime::now(),
        }
    }

    /// The longer of the two; a wall clock set backwards counts as no time.
    fn since(self, then: Self) -> Duration {
        let wall = self.wall.duration_since(then.wall).unwrap_or_default();
        self.monotonic
            .saturating_duration_since(then.monotonic)
            .max(wall)
    }
}

struct Session {
    token: Token,
    created: Now,
    used: Now,
}

impl Session {
    fn live(&self, now: Now) -> bool {
        now.since(self.used) < IDLE && now.since(self.created) < LIFETIME
    }
}

/// Oldest first, never more than [`MAX_SESSIONS`].
#[derive(Default)]
struct Sessions(Vec<Session>);

impl Sessions {
    fn insert(&mut self, token: Token, now: Now) {
        self.0.retain(|session| session.live(now));
        if self.0.len() >= MAX_SESSIONS {
            self.0.remove(0);
        }
        self.0.push(Session {
            token,
            created: now,
            used: now,
        });
    }

    /// Whether the token is a live session, which then counts as used.
    fn touch(&mut self, token: &Token, now: Now) -> bool {
        self.0.retain(|session| session.live(now));
        let mut found = false;
        for session in &mut self.0 {
            if session.token.ct_eq(token).to_bool() {
                session.used = now;
                found = true;
            }
        }
        found
    }

    fn remove(&mut self, token: &Token) {
        self.0
            .retain(|session| !session.token.ct_eq(token).to_bool());
    }
}

/// Why nobody was signed in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// Another password is being checked.
    Busy,
    /// Too soon after failures; whole seconds to wait.
    Delayed(u64),
    /// Too many failures until the server restarts.
    Locked,
    /// Wrong name or password, or a password that may no longer be used, without
    /// saying which: telling them apart would confirm a guess.
    Invalid,
    /// The password could not be screened, or no session could be made.
    Unavailable,
}

/// One count for everyone: there is one account.
#[derive(Default)]
struct Throttle {
    failures: u32,
    blocked_until: Option<Instant>,
}

impl Throttle {
    /// Counts an attempt as failed before it is checked, so that none can outrun it.
    fn admit(&mut self, now: Instant) -> Result<(), Refusal> {
        if self.failures >= MAX_FAILURES {
            return Err(Refusal::Locked);
        }
        if let Some(until) = self.blocked_until
            && until > now
        {
            let left = until - now;
            return Err(Refusal::Delayed(
                left.as_secs() + u64::from(left.subsec_nanos() > 0),
            ));
        }
        self.failures += 1;
        if self.failures >= FREE_FAILURES {
            let doubled = 1u64 << (self.failures - FREE_FAILURES).min(20);
            self.blocked_until = Some(now + Duration::from_secs(doubled).min(MAX_DELAY));
        }
        Ok(())
    }
}

/// Why sign-in cannot be switched on. Never contains anything secret.
#[derive(Debug)]
pub enum SetupError {
    Storage(StorageError),
    NoAccount,
    UnexpectedAccounts,
    UnacceptedHash,
    NoBlocklist,
    Blocklist(BlocklistError),
    Random,
}

impl fmt::Display for SetupError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Sign-in cannot be switched on: ")?;
        match self {
            Self::Storage(error) => write!(f, "{error}"),
            Self::NoAccount => f.write_str("there is no account. Run `mediarr admin create`."),
            Self::UnexpectedAccounts => {
                f.write_str("the database does not hold exactly one valid administrator.")
            }
            Self::UnacceptedHash => f.write_str(
                "the stored password hash is not in the accepted form. Run `mediarr admin reset-password`.",
            ),
            Self::NoBlocklist => write!(
                f,
                "it needs your own list of refused passwords in {} (docs/DATABASE.md).",
                blocklist::FILE
            ),
            Self::Blocklist(error) => write!(f, "{error}"),
            Self::Random => f.write_str("the operating system gave no random bytes."),
        }
    }
}

impl std::error::Error for SetupError {}

fn random() -> Option<Token> {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes).ok()?;
    Some(bytes)
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    // Nothing held here is left half changed by a panic.
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

pub struct SignIn {
    directory: PathBuf,
    username: String,
    hash: String,
    /// Checked when there is no matching account, so that both take the same work.
    dummy: String,
    host: String,
    origin: String,
    sessions: Mutex<Sessions>,
    throttle: Mutex<Throttle>,
    /// One verification at a time: each takes 19 MiB and a processor.
    verifier: Arc<Semaphore>,
}

impl SignIn {
    /// Reads the one account. `store` must be open on `directory`, and `port` be the one
    /// both loopback listeners will use.
    pub fn new(store: &Store, directory: &Path, port: u16) -> Result<Self, SetupError> {
        let administrator = store.administrator().map_err(|error| match error {
            ChangeError::NoAccount => SetupError::NoAccount,
            ChangeError::NotChanged(error) => SetupError::Storage(error),
            _ => SetupError::UnexpectedAccounts,
        })?;
        let username = administrator.username.clone();
        if accounts::username(&username).as_ref() != Ok(&username) {
            return Err(SetupError::UnexpectedAccounts);
        }
        let hash = store
            .password_hash(&administrator)
            .map_err(SetupError::Storage)?;
        if !accounts::accepted_hash(&hash) {
            return Err(SetupError::UnacceptedHash);
        }
        // Nothing matches an empty password, so this only checks the file.
        match blocklist::check(directory, "").map_err(SetupError::Blocklist)? {
            Coverage::File { .. } => {}
            Coverage::BuiltInOnly => return Err(SetupError::NoBlocklist),
        }
        let unused = random().ok_or(SetupError::Random)?;
        let dummy = accounts::hash(&hex(&unused)).map_err(|_| SetupError::Random)?;
        // Browsers leave out the default port.
        let host = match port {
            80 => HOST_NAME.to_owned(),
            _ => format!("{HOST_NAME}:{port}"),
        };
        Ok(Self {
            directory: directory.to_owned(),
            username,
            hash,
            dummy,
            origin: format!("http://{host}"),
            host,
            sessions: Mutex::default(),
            throttle: Mutex::default(),
            verifier: Arc::new(Semaphore::new(1)),
        })
    }

    pub fn host(&self) -> &str {
        &self.host
    }

    pub fn origin(&self) -> &str {
        &self.origin
    }

    pub fn username(&self) -> &str {
        &self.username
    }

    /// Checks a name and password and, if they may be used, starts a session.
    pub async fn sign_in(
        self: Arc<Self>,
        name: Zeroizing<String>,
        password: Zeroizing<String>,
    ) -> Result<Token, Refusal> {
        let permit = Arc::clone(&self).check(name, password).await?;
        self.issue(permit)
    }

    /// Admits one attempt and verifies it. Success hands back the permit, so that no
    /// other attempt can be counted before this one has cleared the count.
    async fn check(
        self: Arc<Self>,
        name: Zeroizing<String>,
        password: Zeroizing<String>,
    ) -> Result<OwnedSemaphorePermit, Refusal> {
        let permit = Arc::clone(&self.verifier)
            .try_acquire_owned()
            .map_err(|_| Refusal::Busy)?;
        locked(&self.throttle).admit(Instant::now())?;
        // The work owns the permit: a client that leaves does not free it early.
        tokio::task::spawn_blocking(move || self.verify(&name, &password).map(|()| permit))
            .await
            .unwrap_or(Err(Refusal::Unavailable))
    }

    fn issue(&self, permit: OwnedSemaphorePermit) -> Result<Token, Refusal> {
        let token = random().ok_or(Refusal::Unavailable)?;
        locked(&self.sessions).insert(token, Now::read());
        // Only an issued session clears the count.
        *locked(&self.throttle) = Throttle::default();
        drop(permit);
        tracing::info!("signed in");
        Ok(token)
    }

    /// Slow: run off the async threads. Every attempt does the same work, whether or not
    /// the name or password is right: one pass over the whole list, then one hash.
    fn verify(&self, name: &str, password: &str) -> Result<(), Refusal> {
        let known = accounts::username(name).is_ok_and(|name| name == self.username);
        let normalised = accounts::normalised(password);
        // Stands in for an entry too long to be a password. No line can be empty.
        let entered = normalised.as_ref().map_or("", |text| text.as_str());
        let listed = match blocklist::check(&self.directory, entered) {
            Ok(Coverage::File { .. }) => false,
            Err(BlocklistError::Listed) => true,
            // Refused whatever was entered, so this says nothing about it.
            Ok(Coverage::BuiltInOnly) | Err(_) => {
                tracing::warn!("sign-in refused: the password blocklist cannot be used");
                return Err(Refusal::Unavailable);
            }
        };
        let stored = match &normalised {
            Some(_) if known => &self.hash,
            _ => &self.dummy,
        };
        let verified = accounts::matches(entered, stored);
        // The rules may have changed since the password was chosen.
        let allowed = accounts::password(password, &self.username).is_ok();
        if known && normalised.is_some() && verified && allowed && !listed {
            return Ok(());
        }
        tracing::warn!(failures = locked(&self.throttle).failures, "sign-in failed");
        Err(Refusal::Invalid)
    }

    /// Whether the token is a live session, which then counts as used.
    pub fn authenticated(&self, token: &Token) -> bool {
        locked(&self.sessions).touch(token, Now::read())
    }

    /// Ages every session past the idle limit, so that route tests need not wait.
    #[cfg(test)]
    pub(crate) fn expire_sessions(&self) {
        for session in &mut locked(&self.sessions).0 {
            session.used.wall -= IDLE;
        }
    }

    /// Starts an earned delay again from now. A delay is counted from when the attempt
    /// was admitted, and a slow build can spend all of it checking that password.
    #[cfg(test)]
    pub(crate) fn restart_delay(&self, delay: Duration) {
        let mut throttle = locked(&self.throttle);
        assert!(throttle.blocked_until.is_some(), "no delay has been earned");
        throttle.blocked_until = Some(Instant::now() + delay);
    }

    pub fn sign_out(&self, token: &Token) {
        locked(&self.sessions).remove(token);
        tracing::info!("signed out");
    }
}

pub fn hex(token: &Token) -> String {
    token.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Exactly the form [`hex`] writes.
pub fn from_hex(text: &str) -> Option<Token> {
    let lower = |b: u8| b.is_ascii_digit() || (b'a'..=b'f').contains(&b);
    if text.len() != 64 || !text.bytes().all(lower) {
        return None;
    }
    let mut token = [0; 32];
    for (index, byte) in token.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&text[index * 2..index * 2 + 2], 16).ok()?;
    }
    Some(token)
}

#[cfg(test)]
#[path = "signin_tests.rs"]
mod tests;
