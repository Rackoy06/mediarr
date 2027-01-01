//! Startup configuration, read from environment variables.

use std::{
    env, fmt, fs, io,
    net::{Ipv4Addr, Ipv6Addr, SocketAddr},
    num::NonZeroU16,
    path::{Path, PathBuf},
};

use crate::hosts::Allowed;

pub const CONFIG_DIR_VAR: &str = "MEDIARR_CONFIG_DIR";
pub const BIND_VAR: &str = "MEDIARR_BIND";
/// `lan` switches on sign-in for a home network (ADR-017).
pub const SIGN_IN_VAR: &str = "MEDIARR_SIGNIN";
/// Further names a browser may use for it, comma separated.
pub const ALLOWED_HOSTS_VAR: &str = "MEDIARR_ALLOWED_HOSTS";
/// `1` switches on sign-in for local development (ADR-007).
pub const DEV_SIGN_IN_VAR: &str = "MEDIARR_DEV_SIGNIN";
/// The port of a test server on this computer, for development only (ADR-014).
pub const SEARCH_FIXTURE_VAR: &str = "MEDIARR_DEV_SEARCH_FIXTURE_PORT";
/// Loopback, so a native run is not reachable from the network unless the user asks for it.
pub const DEFAULT_BIND: SocketAddr =
    SocketAddr::new(std::net::IpAddr::V4(Ipv4Addr::LOCALHOST), 8967);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    /// Canonical path of an existing, readable directory. Not known to be writable.
    pub directory: PathBuf,
    pub bind: SocketAddr,
}

/// Errors never carry the submitted value: it could hold a credential or control characters.
#[derive(Debug)]
pub enum ConfigError {
    DirectoryUnset,
    DirectoryNotAbsolute,
    DirectoryUnusable(io::Error),
    NotADirectory,
    InvalidBind,
    InvalidDevSignIn,
    DevSignInBind,
    InvalidSignIn,
    TwoSignIns,
    InvalidAllowedHosts,
    InvalidSearchFixture,
    SearchFixtureNeedsSignIn,
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DirectoryUnset => write!(
                f,
                "{CONFIG_DIR_VAR} is not set. Set it to an existing directory for Mediarr's data."
            ),
            Self::DirectoryNotAbsolute => {
                write!(f, "{CONFIG_DIR_VAR} must be an absolute path.")
            }
            Self::DirectoryUnusable(error) => write!(
                f,
                "Cannot read the directory named by {CONFIG_DIR_VAR}: {error}. Mediarr does not create it. Check the path, permissions and any mount."
            ),
            Self::NotADirectory => write!(f, "{CONFIG_DIR_VAR} must name a directory."),
            Self::InvalidDevSignIn => write!(f, "{DEV_SIGN_IN_VAR} must be 0 or 1."),
            Self::InvalidSignIn => write!(f, "{SIGN_IN_VAR} must be lan or off."),
            Self::TwoSignIns => write!(f, "Set only one of {SIGN_IN_VAR} and {DEV_SIGN_IN_VAR}."),
            Self::InvalidAllowedHosts => write!(
                f,
                "{ALLOWED_HOSTS_VAR} must be host names separated by commas, without ports."
            ),
            Self::DevSignInBind => write!(
                f,
                "{DEV_SIGN_IN_VAR} needs {BIND_VAR} to be 127.0.0.1 or [::1] with a fixed port, such as {DEFAULT_BIND}."
            ),
            Self::InvalidSearchFixture => write!(
                f,
                "{SEARCH_FIXTURE_VAR} must be a port number from 1 to 65535."
            ),
            Self::SearchFixtureNeedsSignIn => {
                write!(f, "{SEARCH_FIXTURE_VAR} needs {DEV_SIGN_IN_VAR}=1.")
            }
            Self::InvalidBind => write!(
                f,
                "{BIND_VAR} must be an IP address and port such as {DEFAULT_BIND}."
            ),
        }
    }
}

impl std::error::Error for ConfigError {}

impl Config {
    pub fn from_env() -> Result<Self, ConfigError> {
        let directory = env::var_os(CONFIG_DIR_VAR)
            .filter(|value| !value.is_empty())
            .ok_or(ConfigError::DirectoryUnset)?;
        Ok(Self {
            directory: validate_directory(Path::new(&directory))?,
            bind: bind_from_env()?,
        })
    }
}

pub fn bind_from_env() -> Result<SocketAddr, ConfigError> {
    match env::var_os(BIND_VAR) {
        None => Ok(DEFAULT_BIND),
        Some(value) => parse_bind(&value.to_string_lossy()),
    }
}

/// The names for a home network sign-in, if it is switched on: by `lan`, or by default in
/// the container image (ADR-017). `off` leaves only the status page.
pub fn network_sign_in(by_default: bool) -> Result<Option<Allowed>, ConfigError> {
    let value = env::var_os(SIGN_IN_VAR);
    let chosen = match value.as_ref().map(|value| value.to_str()) {
        None | Some(Some("")) if by_default => Some("lan"),
        None => Some("off"),
        Some(value) => value,
    };
    match chosen {
        Some("" | "off") => Ok(None),
        Some("lan") => {
            let names = env::var_os(ALLOWED_HOSTS_VAR).unwrap_or_default();
            names
                .to_str()
                .and_then(Allowed::new)
                .map(Some)
                .ok_or(ConfigError::InvalidAllowedHosts)
        }
        _ => Err(ConfigError::InvalidSignIn),
    }
}

/// Whether sign-in for development is switched on. It is refused for any address but the two loopback
/// ones a `.localhost` name leads to, and for an automatic port: one port has to be taken
/// on both.
pub fn dev_sign_in(bind: SocketAddr) -> Result<bool, ConfigError> {
    let value = env::var_os(DEV_SIGN_IN_VAR);
    match value.as_ref().map(|value| value.to_str()) {
        None | Some(Some("" | "0")) => Ok(false),
        Some(Some("1")) => {
            let loopback = bind.ip() == Ipv4Addr::LOCALHOST || bind.ip() == Ipv6Addr::LOCALHOST;
            if loopback && bind.port() != 0 {
                Ok(true)
            } else {
                Err(ConfigError::DevSignInBind)
            }
        }
        Some(_) => Err(ConfigError::InvalidDevSignIn),
    }
}

/// The test server's port, if one was asked for. Digits only: no address can be given.
pub fn dev_search_fixture() -> Result<Option<NonZeroU16>, ConfigError> {
    match env::var_os(SEARCH_FIXTURE_VAR) {
        None => Ok(None),
        Some(value) => parse_port(value.to_str().unwrap_or("?")),
    }
}

fn parse_port(value: &str) -> Result<Option<NonZeroU16>, ConfigError> {
    if value.is_empty() {
        return Ok(None);
    }
    value
        .bytes()
        .all(|byte| byte.is_ascii_digit())
        .then(|| value.parse().ok())
        .flatten()
        .map(Some)
        .ok_or(ConfigError::InvalidSearchFixture)
}

fn parse_bind(value: &str) -> Result<SocketAddr, ConfigError> {
    value.parse().map_err(|_| ConfigError::InvalidBind)
}

/// Checks the directory without writing to it; storage writes to it afterwards.
fn validate_directory(path: &Path) -> Result<PathBuf, ConfigError> {
    let unusable = ConfigError::DirectoryUnusable;
    if !path.is_absolute() {
        return Err(ConfigError::DirectoryNotAbsolute);
    }
    let canonical = path.canonicalize().map_err(unusable)?;
    if !fs::metadata(&canonical).map_err(unusable)?.is_dir() {
        return Err(ConfigError::NotADirectory);
    }
    // Reading one entry also catches directories that can be opened but not listed.
    if let Some(entry) = fs::read_dir(&canonical).map_err(unusable)?.next() {
        entry.map_err(unusable)?;
    }
    Ok(canonical)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_test_server_is_a_port_number_and_nothing_else() {
        assert!(matches!(parse_port(""), Ok(None)));
        assert!(matches!(parse_port("8968"), Ok(Some(port)) if port.get() == 8968));
        for value in [
            "0",
            "65536",
            "+1",
            "-1",
            " 1",
            "1 ",
            "127.0.0.1:8968",
            "localhost",
            "http://x",
            "?",
        ] {
            assert!(parse_port(value).is_err(), "{value}");
        }
    }

    #[test]
    fn accepts_existing_directories_with_unusual_names() {
        let root = tempfile::tempdir().unwrap();
        for name in ["plain", "with spaces", "médiathèque 映画"] {
            let path = root.path().join(name);
            fs::create_dir(&path).unwrap();
            assert_eq!(
                validate_directory(&path).unwrap(),
                path.canonicalize().unwrap()
            );
        }
    }

    #[test]
    fn rejects_a_missing_directory_without_creating_it() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("missing");
        assert!(matches!(
            validate_directory(&path),
            Err(ConfigError::DirectoryUnusable(_))
        ));
        assert!(!path.exists());
    }

    #[test]
    fn rejects_files_and_relative_paths() {
        let file = tempfile::NamedTempFile::new().unwrap();
        assert!(matches!(
            validate_directory(file.path()),
            Err(ConfigError::NotADirectory)
        ));
        assert!(matches!(
            validate_directory(Path::new("config")),
            Err(ConfigError::DirectoryNotAbsolute)
        ));
    }

    #[cfg(unix)]
    #[test]
    fn rejects_an_unreadable_directory() {
        use std::os::unix::fs::PermissionsExt;
        let root = tempfile::tempdir().unwrap();
        fs::set_permissions(root.path(), fs::Permissions::from_mode(0o000)).unwrap();
        // Root ignores permission bits, so the check means nothing there.
        let bypasses_permissions = fs::read_dir(root.path()).is_ok();
        let result = validate_directory(root.path());
        fs::set_permissions(root.path(), fs::Permissions::from_mode(0o700)).unwrap();
        assert!(
            !bypasses_permissions,
            "run this test as an unprivileged user"
        );
        assert!(matches!(result, Err(ConfigError::DirectoryUnusable(_))));
    }

    #[test]
    fn default_address_is_loopback_port_8967() {
        assert_eq!(DEFAULT_BIND, SocketAddr::from(([127, 0, 0, 1], 8967)));
    }

    #[test]
    fn parses_only_an_address_with_a_port() {
        assert_eq!(
            parse_bind("0.0.0.0:9000").unwrap(),
            SocketAddr::from(([0, 0, 0, 0], 9000))
        );
        assert!(parse_bind("[::1]:9000").is_ok());
        for value in ["", "8967", "localhost:8967", "127.0.0.1", "127.0.0.1:70000"] {
            assert!(
                matches!(parse_bind(value), Err(ConfigError::InvalidBind)),
                "{value}"
            );
        }
    }
}
