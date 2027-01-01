use std::{
    env,
    error::Error,
    future::Future,
    io,
    path::Path,
    process::ExitCode,
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, Instant},
};

use mediarr_app::{
    admin, blocklist,
    bootstrap::{self, Outcome, Purpose},
    config::{self, BIND_VAR, CONFIG_DIR_VAR, Config, ConfigError, DEFAULT_BIND, DEV_SIGN_IN_VAR},
    dbcheck::DatabaseCheck,
    healthcheck,
    http::{self, TestSearch},
    modules,
    outbound::Fixture,
    server::{self, Limits, ShutdownOutcome},
    settings::{self, Settings, SettingsError},
    signin::{self, SignIn},
    storage,
};
use tokio::net::TcpListener;

/// The acknowledgement `recover` requires.
const ACCEPT_LOSS: &str = "--accept-possible-data-loss";

/// How long a stop waits for a running database check before leaving it to the exit.
const CHECK_STOP: Duration = Duration::from_secs(5);

/// Exit code for a mistake in arguments or configuration, as opposed to a runtime failure.
const USAGE_ERROR: u8 = 2;

fn main() -> ExitCode {
    let raw: Vec<_> = env::args_os().skip(1).collect();
    let arguments: Vec<_> = raw.iter().map(|a| a.to_str()).collect();
    // In the container image this leaves root before anything else is done, including the
    // reading of a named file. Only help, the version, the module list and mistakes, which
    // touch nothing, are answered as they are.
    let purpose = match arguments.as_slice() {
        [Some(bootstrap::FLAG | "init")] => Some(Purpose::Create),
        [] | [Some("healthcheck" | "inspect")] | [Some("config"), Some("check")] => {
            Some(Purpose::Use)
        }
        [Some("admin"), Some("create" | "reset-password")] => Some(Purpose::Use),
        [Some("recover"), Some(ACCEPT_LOSS)] => Some(Purpose::Use),
        [Some("config"), Some("check"), _] => Some(Purpose::File),
        _ => None,
    };
    if let Some(purpose) = purpose
        && let Err(error) = bootstrap::enter(purpose)
    {
        return fail(&error, 1);
    }
    // Taken as given: a file name need not be UTF-8.
    if let ([Some("config"), Some("check"), _], [_, _, file]) =
        (arguments.as_slice(), raw.as_slice())
    {
        return match config::dev_search_fixture() {
            Ok(port) => report_settings(settings::check_with(Path::new(file), port.is_some())),
            Err(error) => fail(&error, USAGE_ERROR),
        };
    }
    match arguments.as_slice() {
        [] => run(false),
        // The container image's default argument (ADR-016).
        [Some(bootstrap::FLAG)] => run(true),
        [Some("config"), Some("check")] => check_settings(),
        [Some("init")] => initialize(),
        [Some("healthcheck")] => check_health(),
        [Some("admin"), Some("create")] => create_admin(),
        [Some("admin"), Some("reset-password")] => reset_password(),
        // Static information: needs no configuration or database.
        [Some("modules")] => {
            print!("{}", modules::Listing);
            ExitCode::SUCCESS
        }
        [Some("inspect")] => inspect(),
        [Some("recover"), Some(ACCEPT_LOSS)] => recover(),
        [Some("recover")] => {
            eprintln!(
                "mediarr: recovery may leave out recent changes, and Mediarr cannot tell whether it did.\n\
                 Read docs/DATABASE.md, then run `mediarr recover {ACCEPT_LOSS}`."
            );
            ExitCode::from(USAGE_ERROR)
        }
        [Some("--version")] => {
            println!("mediarr {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        [Some("--help")] => {
            println!("{}", usage());
            ExitCode::SUCCESS
        }
        _ => {
            eprintln!("Unrecognised arguments.\n\n{}", usage());
            ExitCode::from(USAGE_ERROR)
        }
    }
}

fn usage() -> String {
    format!(
        "Usage: mediarr [init | {new_volume} | healthcheck | admin create | admin reset-password | config check [FILE] | modules | inspect | recover {ACCEPT_LOSS} | --version | --help]\n\n\
         With no argument, starts the server. `init` creates the database for a new\n\
         installation and never replaces one. `{new_volume}` is for the\n\
         container image: it also makes the database, but only in an empty /config mount.\n\
         `modules` lists the planned modules.\n\
         `config check` validates settings.json, or FILE, and changes nothing.\n\
         `admin create` makes the first account, typed at a terminal.\n\
         `admin reset-password` replaces its password, with the server stopped.\n\
         With the server stopped, `inspect` reports on the database without changing it,\n\
         and `recover` saves and then applies a log left by a crash.\n\n\
         Environment:\n  \
         {CONFIG_DIR_VAR}  Existing directory for Mediarr's data (required)\n  \
         {BIND_VAR}        Address and port to listen on (default {DEFAULT_BIND})\n  \
         {DEV_SIGN_IN_VAR}  1 for sign-in on this computer only, for development",
        new_volume = bootstrap::FLAG
    )
}

fn initialize() -> ExitCode {
    let config = match Config::from_env() {
        Ok(config) => config,
        Err(error) => return fail(&error, USAGE_ERROR),
    };
    match bootstrap::init(&config.directory) {
        Ok(()) => {
            println!("Created the database. Start Mediarr with `mediarr`.");
            ExitCode::SUCCESS
        }
        Err(error) => fail(&error, 1),
    }
}

fn check_settings() -> ExitCode {
    let config = match Config::from_env() {
        Ok(config) => config,
        Err(error) => return fail(&error, USAGE_ERROR),
    };
    match config::dev_search_fixture() {
        Ok(port) => report_settings(settings::load_with(&config.directory, port.is_some())),
        Err(error) => fail(&error, USAGE_ERROR),
    }
}

fn report_settings(loaded: Result<Settings, SettingsError>) -> ExitCode {
    match loaded {
        Ok(found) => {
            match found.source {
                settings::Source::Defaults => {
                    println!("No {}: every module is disabled.", settings::FILE);
                }
                settings::Source::File if found.enabled.is_empty() => {
                    println!("The settings are valid. Every module is disabled.");
                }
                settings::Source::File => {
                    println!(
                        "The settings are valid. Enabled: {}.",
                        found.enabled.join(", ")
                    );
                }
            }
            ExitCode::SUCCESS
        }
        Err(error) => fail(&error, USAGE_ERROR),
    }
}

/// Exits with success only if the offline storage checks pass and the log is empty or
/// absent. A start can still fail, for example on a read-only database or a busy port.
fn inspect() -> ExitCode {
    let config = match Config::from_env() {
        Ok(config) => config,
        Err(error) => return fail(&error, USAGE_ERROR),
    };
    match storage::inspect_offline(&config.directory) {
        Ok(found) => {
            println!("{found}");
            ExitCode::from(u8::from(!found.is_clean()))
        }
        Err(error) => fail(&error, 1),
    }
}

fn recover() -> ExitCode {
    let config = match Config::from_env() {
        Ok(config) => config,
        Err(error) => return fail(&error, USAGE_ERROR),
    };
    match storage::recover(&config.directory) {
        Ok(saved) => {
            println!(
                "Recovered. The original files are kept in {saved}. Recent changes may be missing."
            );
            ExitCode::SUCCESS
        }
        Err(error) => fail(&error, 1),
    }
}

fn create_admin() -> ExitCode {
    let config = match Config::from_env() {
        Ok(config) => config,
        Err(error) => return fail(&error, USAGE_ERROR),
    };
    match admin::create(&config.directory) {
        Ok(admin::Saved { name, coverage }) => {
            println!("Created the administrator `{name}`.");
            println!("{}", checked_against(coverage));
            ExitCode::SUCCESS
        }
        Err(error @ admin::AdminError::NotATerminal) => fail(&error, USAGE_ERROR),
        Err(error) => fail(&error, 1),
    }
}

fn reset_password() -> ExitCode {
    let config = match Config::from_env() {
        Ok(config) => config,
        Err(error) => return fail(&error, USAGE_ERROR),
    };
    match admin::reset_password(&config.directory) {
        Ok(admin::Saved { name, coverage }) => {
            println!("Reset the password of `{name}`.");
            println!("{}", checked_against(coverage));
            println!(
                "Backups and recovery sets made before now still hold the old password. Restoring one, or a recovery that loses this change, brings it back."
            );
            ExitCode::SUCCESS
        }
        Err(error @ admin::ResetError(admin::AdminError::NotATerminal)) => {
            fail(&error, USAGE_ERROR)
        }
        Err(error) => fail(&error, 1),
    }
}

fn checked_against(coverage: blocklist::Coverage) -> String {
    match coverage {
        blocklist::Coverage::BuiltInOnly => format!(
            "No {} file: the password was checked against a few built-in rules only.",
            blocklist::FILE
        ),
        blocklist::Coverage::File { entries } => format!(
            "The password was also checked against {} ({entries} lines).",
            blocklist::FILE
        ),
    }
}

fn check_health() -> ExitCode {
    let bind = match config::bind_from_env() {
        Ok(bind) => bind,
        Err(error) => return fail(&error, USAGE_ERROR),
    };
    if bind.port() == 0 {
        eprintln!(
            "mediarr: {BIND_VAR} has port 0, which is not a destination. Set it to the port the server reported in its log."
        );
        return ExitCode::from(USAGE_ERROR);
    }
    match healthcheck::run(bind) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => fail(&error, 1),
    }
}

fn run(new_volume: bool) -> ExitCode {
    let started = Instant::now();
    if new_volume && let Err(error) = bootstrap::refuse_root() {
        return fail(&error, 1);
    }
    let config = match Config::from_env() {
        Ok(config) => config,
        Err(error) => return fail(&error, USAGE_ERROR),
    };
    let fixture = match config::dev_search_fixture() {
        Ok(fixture) => fixture,
        Err(error) => return fail(&error, USAGE_ERROR),
    };
    // Before the database or a port is touched.
    let settings = match settings::load_with(&config.directory, fixture.is_some()) {
        Ok(settings) => settings,
        Err(error) => return fail(&error, USAGE_ERROR),
    };
    tracing_subscriber::fmt()
        .with_ansi(false)
        .with_writer(io::stderr)
        .init();
    tracing::info!(source = ?settings.source, enabled = settings.enabled.len(), "settings read");
    let sign_in = match config::dev_sign_in(config.bind) {
        Ok(sign_in) => sign_in,
        Err(error) => return fail(&error, USAGE_ERROR),
    };
    let network = match config::network_sign_in() {
        Ok(network) => network,
        Err(error) => return fail(&error, USAGE_ERROR),
    };
    if sign_in && network.is_some() {
        return fail(&ConfigError::TwoSignIns, USAGE_ERROR);
    }
    if fixture.is_some() && !sign_in {
        return fail(&ConfigError::SearchFixtureNeedsSignIn, USAGE_ERROR);
    }
    // Only when asked for, and only in an empty configuration mount.
    if new_volume {
        match bootstrap::prepare(&config.directory) {
            Ok(Outcome::Created) => {
                tracing::info!("empty configuration folder: created a database")
            }
            Ok(Outcome::InUse) => {}
            Err(error) => return fail(&error, 1),
        }
    }
    // Held until exit: it keeps the database open and other processes out.
    let opened = if sign_in || network.is_some() {
        storage::open_private(&config.directory)
    } else {
        storage::open(&config.directory)
    };
    let store = match opened {
        Ok(store) => store,
        Err(error) => return fail(&error, 1),
    };
    if let Some(backup) = &store.upgrade_backup {
        tracing::info!(%backup, "upgraded the database after backing it up in backups/");
    }
    let facts = http::Facts {
        started,
        schema_version: store.schema_version,
    };
    // Only signed-in administrators can ask for a check, and nothing runs until one does.
    let check = (sign_in || network.is_some()).then(|| DatabaseCheck::new(&store));
    // Shared with a home network sign-in, which may make the first account.
    let store = Arc::new(Mutex::new(store));
    let sign_in = match network {
        Some(allowed) => SignIn::lan(&store, &config.directory, allowed).map(|(sign_in, code)| {
            if let Some(code) = code {
                announce(&code);
            }
            Some(sign_in)
        }),
        None => sign_in
            .then(|| {
                let store = store.lock().unwrap_or_else(PoisonError::into_inner);
                SignIn::new(&store, &config.directory, config.bind.port())
            })
            .transpose(),
    };
    let sign_in = match sign_in {
        Ok(sign_in) => sign_in,
        Err(error) => return fail(&error, 1),
    };
    let sign_in = sign_in.zip(check.clone());
    // Nothing to search with unless both the test server and its module were asked for.
    let search = match fixture {
        None => TestSearch::Off,
        Some(port) if settings.enabled.contains(&modules::SEARCH_FIXTURE_MODULE) => {
            tracing::warn!(
                port = port.get(),
                "search of a development test server is on"
            );
            TestSearch::On(Arc::new(Fixture::new(port)))
        }
        Some(_) => TestSearch::Offered,
    };
    let started = start(&config, &settings, facts, sign_in, search);
    // Also after a failure. A check that will not stop keeps the directory locked until
    // the process ends.
    if let Some(check) = check {
        check.close();
        if !check.wait(CHECK_STOP) {
            tracing::warn!("the database check had not stopped and ends with the process");
        }
    }
    match started {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => fail(error.as_ref(), 1),
    }
}

/// The one place the setup code is written: the server's own log output.
fn announce(code: &str) {
    eprintln!();
    eprintln!("  Mediarr setup code:  {code}");
    eprintln!("  Open Mediarr in a browser and enter it to create the administrator account.");
    eprintln!(
        "  It works once, for {} minutes. Restart Mediarr for a new one. Keep this log private.",
        signin::CODE_LIFETIME.as_secs() / 60
    );
    eprintln!();
}

fn fail(error: &dyn Error, code: u8) -> ExitCode {
    eprintln!("mediarr: {error}");
    if let Some(hint) = bootstrap::ownership_hint() {
        eprintln!("mediarr: {hint}");
    }
    ExitCode::from(code)
}

#[tokio::main]
async fn start(
    config: &Config,
    settings: &Settings,
    facts: http::Facts,
    sign_in: Option<(SignIn, DatabaseCheck)>,
    search: TestSearch,
) -> Result<(), Box<dyn Error>> {
    // Registered before listening, so an early stop request is not lost.
    let signal = shutdown_signal()?;
    let stopping = sign_in.as_ref().map(|(_, check)| check.clone());
    // A check is told to stop as soon as the server is, not after connections drain.
    let shutdown = async move {
        signal.await;
        if let Some(check) = stopping {
            check.close();
        }
    };
    let (listeners, router) = match sign_in {
        None => (vec![listen(config).await?], http::router()),
        Some((sign_in, check)) if sign_in.on_network() => {
            let listener = listen_on(config).await?;
            tracing::warn!(
                "sign-in for a home network is on; it is plain HTTP, so passwords and sessions can be read on the way"
            );
            (
                vec![listener],
                http::router_with_sign_in(Arc::new(sign_in), settings, facts, check, search),
            )
        }
        Some((sign_in, check)) => {
            // Both are taken before either serves anything.
            let listeners = server::bind_loopback(config.bind.port()).await?;
            tracing::warn!(
                url = sign_in.origin().unwrap_or_default(),
                "Mediarr is listening with sign-in for local development"
            );
            (
                listeners,
                http::router_with_sign_in(Arc::new(sign_in), settings, facts, check, search),
            )
        }
    };

    match server::serve_all(listeners, router, shutdown, Limits::default()).await {
        ShutdownOutcome::Drained => tracing::info!("Mediarr stopped"),
        ShutdownOutcome::TimedOut => {
            tracing::warn!("Mediarr stopped before some connections finished");
        }
    }
    Ok(())
}

/// The listener for the ordinary server, without sign-in.
async fn listen(config: &Config) -> Result<TcpListener, Box<dyn Error>> {
    let listener = listen_on(config).await?;
    if !listener.local_addr()?.ip().is_loopback() {
        tracing::warn!(
            "Mediarr has no sign-in for other devices and accepts connections from them"
        );
    }
    Ok(listener)
}

async fn listen_on(config: &Config) -> Result<TcpListener, Box<dyn Error>> {
    let listener = TcpListener::bind(config.bind)
        .await
        .map_err(|error| format!("Cannot listen on {}: {error}", config.bind))?;
    let address = listener.local_addr()?;
    if address.ip().is_unspecified() {
        // A wildcard address is not something a browser can open.
        tracing::info!(%address, "Mediarr is listening");
    } else {
        tracing::info!(%address, url = %format_args!("http://{address}"), "Mediarr is listening");
    }
    Ok(listener)
}

#[cfg(unix)]
fn shutdown_signal() -> io::Result<impl Future<Output = ()>> {
    use tokio::signal::unix::{SignalKind, signal};
    let mut terminate = signal(SignalKind::terminate())?;
    let mut interrupt = signal(SignalKind::interrupt())?;
    Ok(async move {
        tokio::select! {
            _ = terminate.recv() => {}
            _ = interrupt.recv() => {}
        }
    })
}

#[cfg(windows)]
fn shutdown_signal() -> io::Result<impl Future<Output = ()>> {
    use tokio::signal::windows;
    let mut ctrl_c = windows::ctrl_c()?;
    let mut ctrl_break = windows::ctrl_break()?;
    let mut close = windows::ctrl_close()?;
    let mut shutdown = windows::ctrl_shutdown()?;
    Ok(async move {
        tokio::select! {
            _ = ctrl_c.recv() => {}
            _ = ctrl_break.recv() => {}
            _ = close.recv() => {}
            _ = shutdown.recv() => {}
        }
    })
}
