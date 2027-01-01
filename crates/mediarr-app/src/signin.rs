//! Sign-in, switched on either for a home network (ADR-017) or for local development
//! (ADR-007). Neither makes a claim to conform to NIST SP 800-63B.
//!
//! Sessions and the failure count live in memory. A session the person asked to be
//! remembered is also written to [`REMEMBERED`], as a digest of its token, so that it
//! outlasts a restart; it ends only when they sign out or the password changes. The
//! other write here is the first account of a home network installation.

use std::{
    fmt,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard, OnceLock, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant, SystemTime},
};

use ctutils::CtEq;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use zeroize::Zeroizing;

use crate::{
    accounts::{self, Rejected},
    blocklist::{self, BlocklistError, Coverage},
    hosts::{self, Allowed},
    secretfile::{self, Failed},
    storage::{ChangeError, CreateError, StorageError, Store},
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

pub const LAN_IDLE: Duration = Duration::from_secs(7 * 24 * 60 * 60);
pub const LAN_LIFETIME: Duration = Duration::from_secs(30 * 24 * 60 * 60);
/// Short, and with no stop: any device on the network could otherwise keep the owner out.
pub const LAN_MAX_DELAY: Duration = Duration::from_secs(60);

/// How long sessions last and how failures are slowed.
#[derive(Debug, Clone, Copy)]
struct Policy {
    idle: Duration,
    lifetime: Duration,
    max_delay: Duration,
    stops: bool,
}

const LOCAL: Policy = Policy {
    idle: IDLE,
    lifetime: LIFETIME,
    max_delay: MAX_DELAY,
    stops: true,
};

const LAN: Policy = Policy {
    idle: LAN_IDLE,
    lifetime: LAN_LIFETIME,
    max_delay: LAN_MAX_DELAY,
    stops: false,
};

impl Default for Policy {
    fn default() -> Self {
        LOCAL
    }
}

pub type Token = [u8; 32];

pub const REMEMBERED: &str = "sessions.json";
const REMEMBERED_TEMPORARY: &str = "sessions.json.tmp";
/// How long a browser is asked to keep a remembered cookie: as long as browsers allow.
/// It is renewed each time the page is opened.
const REMEMBERED_COOKIE: u64 = 400 * 24 * 60 * 60;

/// What is written down: neither entry can be used to sign in.
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Remembered {
    sessions: Vec<Kept>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Kept {
    token: String,
    /// Of the password hash, so that a new password voids the session.
    account: String,
}

/// What a write of [`REMEMBERED`] is to leave out and then forget.
#[derive(Clone, Copy)]
enum Leave {
    Nothing,
    One(Token),
    All,
}

impl Leave {
    fn out(self, digest: &Token) -> bool {
        match self {
            Self::Nothing => false,
            Self::One(one) => one == *digest,
            Self::All => true,
        }
    }
}

fn digest(bytes: &[u8]) -> Token {
    Sha256::digest(bytes).into()
}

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
    /// The digest of the token, which is all that is held of it.
    token: Token,
    created: Now,
    used: Now,
    /// Asked to be remembered: it does not run out.
    kept: bool,
}

impl Session {
    fn live(&self, now: Now, policy: Policy) -> bool {
        self.kept || now.since(self.used) < policy.idle && now.since(self.created) < policy.lifetime
    }
}

/// Oldest first, never more than [`MAX_SESSIONS`].
#[derive(Default)]
struct Sessions(Vec<Session>, Policy);

impl Sessions {
    /// Whether a remembered one had to make room.
    fn insert(&mut self, token: Token, now: Now, kept: bool) -> bool {
        let policy = self.1;
        self.0.retain(|session| session.live(now, policy));
        let mut dropped = false;
        if self.0.len() >= MAX_SESSIONS {
            // A remembered one goes only when all are.
            let oldest = self.0.iter().position(|session| !session.kept);
            dropped = self.0.remove(oldest.unwrap_or(0)).kept;
        }
        self.0.push(Session {
            token: digest(&token),
            created: now,
            used: now,
            kept,
        });
        dropped
    }

    /// Whether the token is a live session, which then counts as used.
    fn touch(&mut self, token: &Token, now: Now) -> bool {
        let policy = self.1;
        self.0.retain(|session| session.live(now, policy));
        let token = digest(token);
        let mut found = false;
        for session in &mut self.0 {
            if session.token.ct_eq(&token).to_bool() {
                session.used = now;
                found = true;
            }
        }
        found
    }

    fn remove(&mut self, token: &Token) {
        let token = digest(token);
        self.0
            .retain(|session| !session.token.ct_eq(&token).to_bool());
    }

    fn kept(&self, token: &Token) -> bool {
        let token = digest(token);
        self.0
            .iter()
            .any(|session| session.kept && session.token.ct_eq(&token).to_bool())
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
    policy: Policy,
}

impl Throttle {
    /// Counts an attempt as failed before it is checked, so that none can outrun it.
    fn admit(&mut self, now: Instant) -> Result<(), Refusal> {
        if self.policy.stops && self.failures >= MAX_FAILURES {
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
        self.failures = self.failures.saturating_add(1);
        self.delay(now);
        Ok(())
    }

    /// Starts the delay the count has earned from `now`.
    fn delay(&mut self, now: Instant) {
        if self.failures >= FREE_FAILURES {
            let doubled = 1u64 << (self.failures - FREE_FAILURES).min(20);
            self.blocked_until =
                Some(now + Duration::from_secs(doubled).min(self.policy.max_delay));
        }
    }

    fn clear(&mut self) {
        self.failures = 0;
        self.blocked_until = None;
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

/// Why the first account was not made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SetupRefusal {
    Busy,
    AlreadySetUp,
    /// The name or password breaks a rule.
    Rejected(Rejected),
    /// The password is in the operator's list.
    Listed,
    Unavailable,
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

struct Account {
    username: String,
    hash: String,
}

/// What a browser may call this server.
enum Address {
    /// One name on this computer (ADR-007).
    Local { host: String, origin: String },
    /// Private addresses and the operator's names (ADR-017).
    Lan(Allowed),
}

/// What makes the first account: only where there was none at start.
struct First {
    store: Arc<Mutex<Store>>,
    /// Set after a write whose outcome is unknown.
    uncertain: AtomicBool,
}

pub struct SignIn {
    directory: PathBuf,
    /// The open database, for what is kept beside sign-in.
    store: OnceLock<Arc<Mutex<Store>>>,
    account: OnceLock<Account>,
    first: Option<First>,
    /// Checked when there is no matching account, so that both take the same work.
    dummy: String,
    address: Address,
    policy: Policy,
    sessions: Mutex<Sessions>,
    /// One writer of [`REMEMBERED`] at a time, each writing what is then current.
    writing: Mutex<()>,
    throttle: Mutex<Throttle>,
    /// One verification at a time: each takes 19 MiB and a processor.
    verifier: Arc<Semaphore>,
}

/// The one account, if it is as this version makes it.
fn stored_account(store: &Store) -> Result<Account, SetupError> {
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
    Ok(Account { username, hash })
}

/// The sessions written down for this account. An unreadable file signs nobody in.
fn remembered(directory: &Path, account: &Account) -> Vec<Session> {
    let stored = match secretfile::load::<Remembered>(&directory.join(REMEMBERED)) {
        Ok(Some(stored)) => stored,
        Ok(None) => return Vec::new(),
        Err(error) => {
            tracing::warn!(%error, "{REMEMBERED} was not read; sign in again");
            return Vec::new();
        }
    };
    let account = hex(&digest(account.hash.as_bytes()));
    let now = Now::read();
    stored
        .sessions
        .into_iter()
        .filter(|kept| kept.account == account)
        .filter_map(|kept| from_hex(&kept.token))
        .take(MAX_SESSIONS)
        .map(|token| Session {
            token,
            created: now,
            used: now,
            kept: true,
        })
        .collect()
}

/// Nothing matches an empty password, so this only checks the file.
fn blocklist_file(directory: &Path) -> Result<Coverage, SetupError> {
    blocklist::check(directory, "").map_err(SetupError::Blocklist)
}

impl SignIn {
    /// Reads the one account, for local development. `store` must be open on `directory`,
    /// and `port` be the one both loopback listeners will use.
    pub fn new(store: &Store, directory: &Path, port: u16) -> Result<Self, SetupError> {
        let account = stored_account(store)?;
        if let Coverage::BuiltInOnly = blocklist_file(directory)? {
            return Err(SetupError::NoBlocklist);
        }
        // Browsers leave out the default port.
        let host = match port {
            80 => HOST_NAME.to_owned(),
            _ => format!("{HOST_NAME}:{port}"),
        };
        let address = Address::Local {
            origin: format!("http://{host}"),
            host,
        };
        Self::build(directory, Some(account), None, address, LOCAL)
    }

    /// For a home network. Where there is no account at all, the first request to make
    /// one is accepted (ADR-017). A list of refused passwords is used if present, but not
    /// required.
    pub fn lan(
        store: &Arc<Mutex<Store>>,
        directory: &Path,
        allowed: Allowed,
    ) -> Result<Self, SetupError> {
        let (account, first) = {
            let opened = locked(store);
            if opened.has_account().map_err(SetupError::Storage)? {
                (Some(stored_account(&opened)?), None)
            } else {
                let first = First {
                    store: Arc::clone(store),
                    uncertain: AtomicBool::new(false),
                };
                (None, Some(first))
            }
        };
        blocklist_file(directory)?;
        Self::build(directory, account, first, Address::Lan(allowed), LAN)
    }

    fn build(
        directory: &Path,
        account: Option<Account>,
        first: Option<First>,
        address: Address,
        policy: Policy,
    ) -> Result<Self, SetupError> {
        let unused = random().ok_or(SetupError::Random)?;
        let dummy = accounts::hash(&hex(&unused)).map_err(|_| SetupError::Random)?;
        let mut sessions = Sessions(Vec::new(), policy);
        if let Some(account) = &account {
            sessions.0 = remembered(directory, account);
        }
        Ok(Self {
            directory: directory.to_owned(),
            store: OnceLock::new(),
            account: account.map_or_else(OnceLock::new, OnceLock::from),
            first,
            dummy,
            address,
            policy,
            sessions: Mutex::new(sessions),
            writing: Mutex::default(),
            throttle: Mutex::new(Throttle {
                policy,
                ..Throttle::default()
            }),
            verifier: Arc::new(Semaphore::new(1)),
        })
    }

    /// Hands over the open database. Without it there is no library.
    pub fn attach(&self, store: Arc<Mutex<Store>>) {
        let _ = self.store.set(store);
    }

    pub fn store(&self) -> Option<Arc<Mutex<Store>>> {
        self.store.get().cloned()
    }

    /// The configuration directory.
    pub fn directory(&self) -> &Path {
        &self.directory
    }

    /// The one origin of the development sign-in.
    pub fn origin(&self) -> Option<&str> {
        match &self.address {
            Address::Local { origin, .. } => Some(origin),
            Address::Lan(_) => None,
        }
    }

    /// Whether this is the sign-in for a home network.
    pub fn on_network(&self) -> bool {
        matches!(self.address, Address::Lan(_))
    }

    /// Whether a browser may call this server `host`.
    pub fn addressed(&self, host: &str) -> bool {
        match &self.address {
            Address::Local { host: own, .. } => host == own,
            Address::Lan(allowed) => {
                hosts::authority(host).is_some_and(|found| allowed.permits(found.host))
            }
        }
    }

    /// Whether `origin` is the page at `host`, which [`SignIn::addressed`] has accepted.
    pub fn own_origin(&self, host: &str, origin: &str) -> bool {
        match &self.address {
            Address::Local { origin: own, .. } => origin == own,
            Address::Lan(_) => origin.strip_prefix("http://").is_some_and(|origin| {
                hosts::authority(origin).is_some_and(|page| hosts::authority(host) == Some(page))
            }),
        }
    }

    /// The signed-in name. Empty before there is an account, when nobody can be signed in.
    pub fn username(&self) -> &str {
        self.account.get().map_or("", |account| &account.username)
    }

    /// Whether the first account is still to be made.
    pub fn needs_setup(&self) -> bool {
        self.first.is_some() && self.account.get().is_none()
    }

    /// Seconds a session cookie is kept.
    pub fn lifetime(&self) -> u64 {
        self.policy.lifetime.as_secs()
    }

    /// Makes the first account and signs it in.
    pub async fn create_first(
        self: Arc<Self>,
        name: Zeroizing<String>,
        password: Zeroizing<String>,
        remember: bool,
    ) -> Result<Token, SetupRefusal> {
        // Shared with sign-in: one hash at a time, and one creation.
        let permit = Arc::clone(&self.verifier)
            .try_acquire_owned()
            .map_err(|_| SetupRefusal::Busy)?;
        let state = Arc::clone(&self);
        let permit = tokio::task::spawn_blocking(move || {
            state.first_account(&name, &password).map(|()| permit)
        })
        .await
        .unwrap_or(Err(SetupRefusal::Unavailable))?;
        self.start(permit, remember)
            .await
            .map_err(|_| SetupRefusal::Unavailable)
    }

    /// Slow: run off the async threads, holding the permit.
    fn first_account(&self, name: &str, password: &str) -> Result<(), SetupRefusal> {
        if self.account.get().is_some() {
            return Err(SetupRefusal::AlreadySetUp);
        }
        let first = self.first.as_ref().ok_or(SetupRefusal::AlreadySetUp)?;
        if first.uncertain.load(Ordering::Relaxed) {
            return Err(SetupRefusal::Unavailable);
        }
        let name = accounts::username(name).map_err(SetupRefusal::Rejected)?;
        let password = accounts::password(password, &name).map_err(SetupRefusal::Rejected)?;
        match blocklist::check(&self.directory, &password) {
            Ok(_) => {}
            Err(BlocklistError::Listed) => return Err(SetupRefusal::Listed),
            Err(error) => {
                tracing::warn!(%error, "no account was made");
                return Err(SetupRefusal::Unavailable);
            }
        }
        let hash = accounts::hash(&password).map_err(|_| SetupRefusal::Unavailable)?;
        let created = locked(&first.store).create_first_account(&name, &hash);
        match created {
            Ok(()) => {
                // Only one creation runs at a time, so this is the first to set it.
                let _ = self.account.set(Account {
                    username: name,
                    hash,
                });
                tracing::info!("created the first account");
                Ok(())
            }
            Err(CreateError::NotCreated(error)) => {
                tracing::error!(%error, "no account was made");
                Err(SetupRefusal::Unavailable)
            }
            Err(error) => {
                // It may exist: nothing more is written until a restart has read it.
                first.uncertain.store(true, Ordering::Relaxed);
                tracing::error!(%error, "restart Mediarr before trying again");
                Err(SetupRefusal::Unavailable)
            }
        }
    }

    /// Checks a name and password and, if they may be used, starts a session.
    pub async fn sign_in(
        self: Arc<Self>,
        name: Zeroizing<String>,
        password: Zeroizing<String>,
        remember: bool,
    ) -> Result<Token, Refusal> {
        let permit = Arc::clone(&self).check(name, password).await?;
        self.start(permit, remember).await
    }

    async fn start(
        self: Arc<Self>,
        permit: OwnedSemaphorePermit,
        remember: bool,
    ) -> Result<Token, Refusal> {
        let (token, dropped) = self.issue(permit, remember)?;
        // The session stands either way; only outlasting a restart is lost.
        if (remember || dropped) && !self.persist(Leave::Nothing).await {
            tracing::warn!("signed in, but it will not be remembered after a restart");
        }
        Ok(token)
    }

    /// Writes down the remembered sessions, without those being signed out, and forgets
    /// those only once that is done. False, and nothing forgotten, where it could not be.
    async fn persist(self: Arc<Self>, leave: Leave) -> bool {
        tokio::task::spawn_blocking(move || {
            let _writing = locked(&self.writing);
            let Some(account) = self.account.get() else {
                return false;
            };
            let account = hex(&digest(account.hash.as_bytes()));
            let sessions = locked(&self.sessions)
                .0
                .iter()
                .filter(|session| session.kept && !leave.out(&session.token))
                .map(|session| Kept {
                    token: hex(&session.token),
                    account: account.clone(),
                })
                .collect();
            let stored = Remembered { sessions };
            match secretfile::save(&self.directory, REMEMBERED, REMEMBERED_TEMPORARY, &stored) {
                Ok(()) => {
                    locked(&self.sessions)
                        .0
                        .retain(|session| !leave.out(&session.token));
                    true
                }
                Err(Failed::Unchanged(error) | Failed::Unsure(error)) => {
                    tracing::error!(%error, "the remembered sign-ins were not saved");
                    false
                }
            }
        })
        .await
        .unwrap_or(false)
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
        tokio::task::spawn_blocking(move || {
            let checked = self.verify(&name, &password);
            // On a network the delay is not to be used up by the check itself.
            if checked.is_err() && self.on_network() {
                locked(&self.throttle).delay(Instant::now());
            }
            checked.map(|()| permit)
        })
        .await
        .unwrap_or(Err(Refusal::Unavailable))
    }

    fn issue(
        &self,
        permit: OwnedSemaphorePermit,
        remember: bool,
    ) -> Result<(Token, bool), Refusal> {
        let token = random().ok_or(Refusal::Unavailable)?;
        let dropped = locked(&self.sessions).insert(token, Now::read(), remember);
        // Only an issued session clears the count.
        locked(&self.throttle).clear();
        drop(permit);
        tracing::info!("signed in");
        Ok((token, dropped))
    }

    /// Slow: run off the async threads. Every attempt does the same work, whether or not
    /// the name or password is right: one pass over the whole list, then one hash.
    fn verify(&self, name: &str, password: &str) -> Result<(), Refusal> {
        let account = self.account.get();
        let known = accounts::username(name)
            .is_ok_and(|name| account.is_some_and(|account| name == account.username));
        let normalised = accounts::normalised(password);
        // Stands in for an entry too long to be a password. No line can be empty.
        let entered = normalised.as_ref().map_or("", |text| text.as_str());
        let listed = match blocklist::check(&self.directory, entered) {
            Ok(Coverage::File { .. }) => false,
            Ok(Coverage::BuiltInOnly) if self.on_network() => false,
            Err(BlocklistError::Listed) => true,
            // Refused whatever was entered, so this says nothing about it.
            Ok(Coverage::BuiltInOnly) | Err(_) => {
                tracing::warn!("sign-in refused: the password blocklist cannot be used");
                return Err(Refusal::Unavailable);
            }
        };
        let stored = match (&normalised, account) {
            (Some(_), Some(account)) if known => &account.hash,
            _ => &self.dummy,
        };
        let verified = accounts::matches(entered, stored);
        // The rules may have changed since the password was chosen.
        let allowed = accounts::password(password, self.username()).is_ok();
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
            session.used.wall -= self.policy.idle;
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

    /// False where a remembered session could not be struck from the file. It then stays
    /// signed in, so that it can be tried again.
    pub async fn sign_out(self: Arc<Self>, token: &Token) -> bool {
        let kept = locked(&self.sessions).kept(token);
        let done = if kept {
            self.persist(Leave::One(digest(token))).await
        } else {
            locked(&self.sessions).remove(token);
            true
        };
        if done {
            tracing::info!("signed out");
        }
        done
    }

    /// Ends every session, on every browser.
    pub async fn sign_out_everywhere(self: Arc<Self>) -> bool {
        let done = self.persist(Leave::All).await;
        if done {
            tracing::info!("signed out everywhere");
        }
        done
    }

    /// Seconds to keep this session's cookie, where it was asked to be remembered.
    pub fn remembered_for(&self, token: &Token) -> Option<u64> {
        locked(&self.sessions)
            .kept(token)
            .then_some(REMEMBERED_COOKIE)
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
