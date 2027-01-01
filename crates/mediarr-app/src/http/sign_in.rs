//! The session routes and the protected resources (ADR-007 to ADR-009, ADR-017). The one
//! change to stored data made from here is the first account of a home network server.

use std::{sync::Arc, time::Duration};

use axum::{
    Json, Router,
    body::{Body, to_bytes},
    extract::{Path, Request, State},
    http::{HeaderMap, HeaderName, Method, StatusCode, Uri, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{delete, get, post},
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use zeroize::Zeroizing;

#[cfg(test)]
use super::ErrorEnvelope;
use super::library::Shelves;
use super::{
    ApiError, ErrorCode, Facts, TestSearch, downloads, no_store, prowlarr, search, titles,
};
use crate::{
    accounts::Rejected,
    auto::Auto,
    dbcheck::{self, DatabaseCheck, Outcome, Problem, Snapshot},
    downloads::Downloads,
    library::Library,
    modules::{self, CATALOG, SEARCH_FIXTURE_MODULE},
    prowlarr::Prowlarr,
    settings::{Settings, Source},
    signin::{self, Refusal, SetupRefusal, SignIn, Token},
    tmdb::Tmdb,
};

/// For local development, where a browser accepts `Secure` cookies over its own loopback.
const COOKIE: &str = "__Host-mediarr_session";
/// For a home network over plain HTTP, which cannot set a `Secure` cookie. A future
/// HTTPS mode must keep its own name and never accept this one.
const NETWORK_COOKIE: &str = "mediarr_session";
const CUSTOM_HEADER: HeaderName = HeaderName::from_static("x-mediarr-request");
const MAX_BODY: usize = 4096;
const BODY_TIME: Duration = Duration::from_secs(10);

pub(super) const fn error(status: StatusCode, code: ErrorCode, message: &'static str) -> ApiError {
    ApiError {
        status,
        code,
        message,
    }
}

const WRONG_ADDRESS: ApiError = error(
    StatusCode::FORBIDDEN,
    ErrorCode::RequestRefused,
    "This request did not come through Mediarr's own address.",
);
const WRONG_NETWORK_ADDRESS: ApiError = error(
    StatusCode::FORBIDDEN,
    ErrorCode::RequestRefused,
    "Open Mediarr by its IP address, such as http://192.168.1.10:8967, or add the name you used to MEDIARR_ALLOWED_HOSTS.",
);
const SETUP_REQUIRED: ApiError = error(
    StatusCode::UNAUTHORIZED,
    ErrorCode::SetupRequired,
    "Create the administrator account first.",
);
const UNAUTHORIZED: ApiError = error(
    StatusCode::UNAUTHORIZED,
    ErrorCode::Unauthorized,
    "Sign in to use this.",
);
pub(super) const INVALID_REQUEST: ApiError = error(
    StatusCode::BAD_REQUEST,
    ErrorCode::InvalidRequest,
    "The request could not be read.",
);
const SLOW_REQUEST: ApiError = error(
    StatusCode::REQUEST_TIMEOUT,
    ErrorCode::RequestTimeout,
    "The request took too long to arrive.",
);

pub(super) fn routes(
    state: Arc<SignIn>,
    settings: &Settings,
    facts: Facts,
    check: DatabaseCheck,
    test_search: TestSearch,
) -> Router {
    let offered = !matches!(test_search, TestSearch::Off);
    // Made once, so that a request has nothing to read.
    let view = Arc::new(Setup::new(settings, offered));
    let router = match test_search {
        TestSearch::On(fixture) => search::routes(fixture),
        TestSearch::Off | TestSearch::Offered => Router::new(),
    };
    let (read, start) = (check.clone(), check.clone());
    let indexers = Arc::new(Prowlarr::new(state.directory()));
    let tmdb = Arc::new(Tmdb::new(state.directory()));
    let library = state.store().map(|store| Arc::new(Library::new(store)));
    let grabs = Arc::new(Downloads::new(
        state.directory(),
        Arc::clone(&indexers),
        library.clone(),
    ));
    let shelves = library.map(|library| Shelves {
        library,
        tmdb: Arc::clone(&tmdb),
        downloads: Arc::clone(&grabs),
    });
    let router = match &shelves {
        Some(shelves) => {
            let auto = Arc::new(Auto::new(
                Arc::clone(&shelves.library),
                Arc::clone(&grabs),
                Arc::clone(&indexers),
                Arc::clone(&tmdb),
            ));
            // Without a runtime there is nothing to run it on, as when only describing.
            if tokio::runtime::Handle::try_current().is_ok() {
                Arc::clone(&auto).run();
            }
            router
                .merge(super::library::routes(shelves.clone()))
                .merge(super::auto::routes(auto))
        }
        None => router,
    };
    router
        .merge(prowlarr::routes(indexers, Arc::clone(&grabs)))
        .merge(downloads::routes(grabs, shelves))
        .merge(titles::routes(tmdb))
        // Only a home network server can lack an account, and so make one.
        .route("/api/v1/account", post(create_account))
        .route(
            "/api/v1/diagnostics/database-check",
            get(move |state, headers| check_state(state, headers, read.clone()))
                .post(move |state, headers| start_check(state, headers, start.clone())),
        )
        .route(
            "/api/v1/diagnostics/database-check/{id}",
            delete(move |state, headers, id| cancel_check(state, headers, id, check.clone())),
        )
        .route(
            "/api/v1/session",
            get(current).post(sign_in).delete(sign_out),
        )
        .route("/api/v1/sessions", delete(sign_out_everywhere))
        .route(
            "/api/v1/modules",
            get(move |state, headers| modules(state, headers, offered)),
        )
        .route(
            "/api/v1/system",
            get(move |state, headers| system(state, headers, facts)),
        )
        .route(
            "/api/v1/setup",
            get(move |state, headers| setup(state, headers, Arc::clone(&view))),
        )
        .route_layer(middleware::from_fn_with_state(Arc::clone(&state), guard))
        .with_state(state)
}

/// The header's value, if it was sent exactly once and is plain text.
fn only<'a>(headers: &'a HeaderMap, name: &HeaderName) -> Option<&'a str> {
    let mut values = headers.get_all(name).iter();
    let value = values.next()?.to_str().ok()?;
    values.next().is_none().then_some(value)
}

/// The `Host` of a request, if this server answers to it.
fn addressed<'a>(state: &SignIn, headers: &'a HeaderMap, uri: &Uri) -> Option<&'a str> {
    only(headers, &header::HOST).filter(|host| {
        state.addressed(host)
            && uri
                .authority()
                .is_none_or(|authority| authority.as_str() == *host)
    })
}

fn wrong_address(state: &SignIn) -> ApiError {
    if state.on_network() {
        WRONG_NETWORK_ADDRESS
    } else {
        WRONG_ADDRESS
    }
}

/// For a home network: nothing at all, pages included, is served under another name.
pub(super) async fn known_hosts(
    State(state): State<Arc<SignIn>>,
    request: Request,
    next: Next,
) -> Response {
    if addressed(&state, request.headers(), request.uri()).is_some() {
        return next.run(request).await;
    }
    let refusal = wrong_address(&state);
    if super::is_api_path(request.uri().path()) {
        refusal.into_response()
    } else {
        (refusal.status, no_store(), refusal.message).into_response()
    }
}

/// Refuses other host names, and changes asked for by other pages.
async fn guard(State(state): State<Arc<SignIn>>, request: Request, next: Next) -> Response {
    let headers = request.headers();
    let host = addressed(&state, headers, request.uri());
    let safe = [Method::GET, Method::HEAD].contains(request.method());
    let fetch_site = HeaderName::from_static("sec-fetch-site");
    let own_page = safe
        || (only(headers, &header::ORIGIN)
            .zip(host)
            .is_some_and(|(origin, host)| state.own_origin(host, origin))
            && only(headers, &CUSTOM_HEADER) == Some("1")
            && (!headers.contains_key(&fetch_site)
                || only(headers, &fetch_site) == Some("same-origin"))
            && (request.method() != Method::POST
                || only(headers, &header::CONTENT_TYPE) == Some("application/json")));
    if host.is_some() && own_page {
        next.run(request).await
    } else {
        wrong_address(&state).into_response()
    }
}

fn cookie_name(state: &SignIn) -> &'static str {
    if state.on_network() {
        NETWORK_COOKIE
    } else {
        COOKIE
    }
}

/// The session cookie, if exactly one was sent and it is well formed.
fn presented(state: &SignIn, headers: &HeaderMap) -> Option<Token> {
    let cookie = cookie_name(state);
    let mut found = headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .filter(|(name, _)| *name == cookie);
    let (_, value) = found.next()?;
    found
        .next()
        .is_none()
        .then(|| signin::from_hex(value))
        .flatten()
}

pub(super) fn session(state: &SignIn, headers: &HeaderMap) -> Result<Token, ApiError> {
    presented(state, headers)
        .filter(|token| state.authenticated(token))
        .ok_or(UNAUTHORIZED)
}

fn set_cookie(state: &SignIn, value: &str, age: u64) -> [(HeaderName, String); 1] {
    let name = cookie_name(state);
    let secure = if state.on_network() { "" } else { " Secure;" };
    [(
        header::SET_COOKIE,
        format!("{name}={value}; Path=/; Max-Age={age};{secure} HttpOnly; SameSite=Strict"),
    )]
}

#[cfg_attr(test, derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
enum Role {
    Admin,
}

#[cfg_attr(test, derive(utoipa::ToSchema))]
#[derive(Serialize)]
struct Account<'a> {
    username: &'a str,
    role: Role,
}

fn account(state: &SignIn) -> Json<Account<'_>> {
    // Sign-in starts only for an administrator.
    Json(Account {
        username: state.username(),
        role: Role::Admin,
    })
}

#[cfg_attr(test, derive(utoipa::ToSchema))]
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Credentials {
    username: String,
    password: String,
    /// Stay signed in on this browser until signing out, restarts included.
    #[serde(default)]
    remember: bool,
}

pub(super) async fn read<T: DeserializeOwned>(body: Body) -> Result<T, ApiError> {
    let bytes = tokio::time::timeout(BODY_TIME, to_bytes(body, MAX_BODY))
        .await
        .map_err(|_| SLOW_REQUEST)?
        .map_err(|_| INVALID_REQUEST)?;
    serde_json::from_slice(&bytes).map_err(|_| INVALID_REQUEST)
}

fn refused(refusal: Refusal) -> Response {
    let (status, code, message, wait) = match refusal {
        Refusal::Busy => (
            StatusCode::TOO_MANY_REQUESTS,
            ErrorCode::TooManyAttempts,
            "Another sign-in is being checked. Try again.",
            Some(1),
        ),
        Refusal::Delayed(seconds) => (
            StatusCode::TOO_MANY_REQUESTS,
            ErrorCode::TooManyAttempts,
            "Too many failed attempts. Wait, then try again.",
            Some(seconds),
        ),
        Refusal::Locked => (
            StatusCode::TOO_MANY_REQUESTS,
            ErrorCode::SignInStopped,
            "Too many failed attempts. Sign-in stays off until Mediarr restarts.",
            None,
        ),
        Refusal::Invalid => (
            StatusCode::UNAUTHORIZED,
            ErrorCode::InvalidCredentials,
            "Sign-in failed: the user name or password is wrong, or the password may no longer be used. If it keeps failing, stop Mediarr and run `mediarr admin reset-password`.",
            None,
        ),
        Refusal::Unavailable => (
            StatusCode::SERVICE_UNAVAILABLE,
            ErrorCode::SignInUnavailable,
            "Sign-in is not possible at the moment. See the server's log.",
            None,
        ),
    };
    let mut response = error(status, code, message).into_response();
    if let Some(seconds) = wait {
        response
            .headers_mut()
            .insert(header::RETRY_AFTER, seconds.into());
    }
    response
}

#[cfg_attr(test, utoipa::path(
    post, path = "/api/v1/session",
    params(
        ("Origin" = String, Header, description = "Mediarr's own origin"),
        ("X-Mediarr-Request" = String, Header, description = "1")
    ),
    request_body = Credentials,
    responses(
        (status = 200, description = "Signed in; sets the session cookie", body = Account),
        (status = 400, description = "Error: invalid_request", body = ErrorEnvelope),
        (status = 401, description = "Error: invalid_credentials", body = ErrorEnvelope),
        (status = 403, description = "Error: request_refused", body = ErrorEnvelope),
        (status = 408, description = "Error: request_timeout", body = ErrorEnvelope),
        (status = 429, description = "Error: too_many_attempts, sign_in_stopped", body = ErrorEnvelope),
        (status = 503, description = "Error: sign_in_unavailable", body = ErrorEnvelope),
    ),
))]
async fn sign_in(State(state): State<Arc<SignIn>>, request: Request) -> Response {
    let (parts, body) = request.into_parts();
    let credentials: Credentials = match read(body).await {
        Ok(credentials) => credentials,
        Err(error) => return error.into_response(),
    };
    let username = Zeroizing::new(credentials.username);
    let password = Zeroizing::new(credentials.password);
    let signing = Arc::clone(&state).sign_in(username, password, credentials.remember);
    let token = match signing.await {
        Ok(token) => token,
        Err(refusal) => return refused(refusal),
    };
    signed_in(&state, &parts.headers, &token).await
}

async fn signed_in(state: &Arc<SignIn>, headers: &HeaderMap, token: &Token) -> Response {
    // A cookie that came with the request is never taken over, and ends here.
    if let Some(old) = presented(state, headers) {
        Arc::clone(state).sign_out(&old).await;
    }
    let age = state.remembered_for(token).unwrap_or(state.lifetime());
    let cookie = set_cookie(state, &signin::hex(token), age);
    (no_store(), cookie, account(state)).into_response()
}

#[cfg_attr(test, derive(utoipa::ToSchema))]
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FirstAccount {
    username: String,
    password: String,
    /// Stay signed in on this browser until signing out, restarts included.
    #[serde(default)]
    remember: bool,
}

fn setup_refused(refusal: SetupRefusal) -> Response {
    let (status, code, message) = match refusal {
        SetupRefusal::Busy => return refused(Refusal::Busy),
        SetupRefusal::AlreadySetUp => (
            StatusCode::CONFLICT,
            ErrorCode::AlreadySetUp,
            "There is already an account. Sign in with it.",
        ),
        SetupRefusal::Rejected(rejected) => (
            StatusCode::BAD_REQUEST,
            ErrorCode::AccountRefused,
            rule(rejected),
        ),
        SetupRefusal::Listed => (
            StatusCode::BAD_REQUEST,
            ErrorCode::AccountRefused,
            rule(Rejected::Expected),
        ),
        SetupRefusal::Unavailable => (
            StatusCode::SERVICE_UNAVAILABLE,
            ErrorCode::SignInUnavailable,
            "The account could not be created. See the server's log.",
        ),
    };
    error(status, code, message).into_response()
}

/// The words of [`Rejected`], as the API's errors need them: fixed text.
const fn rule(rejected: Rejected) -> &'static str {
    match rejected {
        Rejected::Username => "A user name is 3 to 32 of: a-z, 0-9, dot, _ and -.",
        Rejected::TooShort => "The password needs at least 15 characters. Spaces count.",
        Rejected::TooLong => "The password can be at most 256 characters and 1024 bytes.",
        Rejected::ControlCharacter => "The password cannot contain control characters.",
        Rejected::Expected => "That password is too easy to guess.",
    }
}

#[cfg_attr(test, utoipa::path(
    post, path = "/api/v1/account",
    params(
        ("Origin" = String, Header, description = "Mediarr's own origin"),
        ("X-Mediarr-Request" = String, Header, description = "1")
    ),
    request_body = FirstAccount,
    responses(
        (status = 200, description = "Created and signed in; sets the session cookie", body = Account),
        (status = 400, description = "Error: invalid_request, account_refused", body = ErrorEnvelope),
        (status = 403, description = "Error: request_refused", body = ErrorEnvelope),
        (status = 408, description = "Error: request_timeout", body = ErrorEnvelope),
        (status = 409, description = "Error: already_set_up", body = ErrorEnvelope),
        (status = 429, description = "Error: too_many_attempts", body = ErrorEnvelope),
        (status = 503, description = "Error: sign_in_unavailable", body = ErrorEnvelope),
    ),
))]
/// The first account only, on a home network server.
async fn create_account(State(state): State<Arc<SignIn>>, request: Request) -> Response {
    let (parts, body) = request.into_parts();
    let entered: FirstAccount = match read(body).await {
        Ok(entered) => entered,
        Err(error) => return error.into_response(),
    };
    let username = Zeroizing::new(entered.username);
    let password = Zeroizing::new(entered.password);
    let creating = Arc::clone(&state).create_first(username, password, entered.remember);
    match creating.await {
        Ok(token) => signed_in(&state, &parts.headers, &token).await,
        Err(refusal) => setup_refused(refusal),
    }
}

#[cfg_attr(test, utoipa::path(
    get, path = "/api/v1/session",
    security(("session" = [])),
    responses(
        (status = 200, description = "Signed in", body = Account),
        (status = 401, description = "Error: unauthorized, setup_required", body = ErrorEnvelope),
        (status = 403, description = "Error: request_refused", body = ErrorEnvelope),
    ),
))]
async fn current(State(state): State<Arc<SignIn>>, headers: HeaderMap) -> Response {
    if state.needs_setup() {
        return SETUP_REQUIRED.into_response();
    }
    match session(&state, &headers) {
        Ok(token) => match state.remembered_for(&token) {
            // Renewed, so that the browser's own limit does not end it.
            Some(age) => {
                let cookie = set_cookie(&state, &signin::hex(&token), age);
                (no_store(), cookie, account(&state)).into_response()
            }
            None => (no_store(), account(&state)).into_response(),
        },
        Err(error) => error.into_response(),
    }
}

#[cfg_attr(test, utoipa::path(
    delete, path = "/api/v1/session",
    security(("session" = [])),
    params(
        ("Origin" = String, Header, description = "Mediarr's own origin"),
        ("X-Mediarr-Request" = String, Header, description = "1")
    ),
    responses(
        (status = 204, description = "Signed out; clears the cookie"),
        (status = 503, description = "Error: sign_in_unavailable", body = ErrorEnvelope),
        (status = 401, description = "Error: unauthorized", body = ErrorEnvelope),
        (status = 403, description = "Error: request_refused", body = ErrorEnvelope),
    ),
))]
async fn sign_out(State(state): State<Arc<SignIn>>, headers: HeaderMap) -> Response {
    match session(&state, &headers) {
        Ok(token) => {
            let done = Arc::clone(&state).sign_out(&token).await;
            signed_out(&state, done)
        }
        Err(error) => error.into_response(),
    }
}

fn signed_out(state: &SignIn, done: bool) -> Response {
    if !done {
        return error(
            StatusCode::SERVICE_UNAVAILABLE,
            ErrorCode::SignInUnavailable,
            "Not signed out: the change could not be saved. See Mediarr's log.",
        )
        .into_response();
    }
    let cleared = set_cookie(state, "", 0);
    (StatusCode::NO_CONTENT, no_store(), cleared).into_response()
}

#[cfg_attr(test, utoipa::path(
    delete, path = "/api/v1/sessions",
    description = "Signs out every browser, remembered ones too.",
    security(("session" = [])),
    params(
        ("Origin" = String, Header, description = "Mediarr's own origin"),
        ("X-Mediarr-Request" = String, Header, description = "1")
    ),
    responses(
        (status = 204, description = "Signed out everywhere; clears the cookie"),
        (status = 401, description = "Error: unauthorized", body = ErrorEnvelope),
        (status = 403, description = "Error: request_refused", body = ErrorEnvelope),
        (status = 503, description = "Error: sign_in_unavailable", body = ErrorEnvelope),
    ),
))]
async fn sign_out_everywhere(State(state): State<Arc<SignIn>>, headers: HeaderMap) -> Response {
    match session(&state, &headers) {
        Ok(_) => {
            let done = Arc::clone(&state).sign_out_everywhere().await;
            signed_out(&state, done)
        }
        Err(error) => error.into_response(),
    }
}

#[cfg_attr(test, derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
enum ModuleStatus {
    Planned,
    /// A development test server stands in; this is not support for the module.
    TestFixture,
}

#[cfg_attr(test, derive(utoipa::ToSchema))]
#[derive(Serialize)]
struct Module {
    id: &'static str,
    name: &'static str,
    status: ModuleStatus,
    available: bool,
}

impl Module {
    fn new(module: &modules::Module, offered: bool) -> Self {
        let fixture = offered && module.id == SEARCH_FIXTURE_MODULE;
        Self {
            id: module.id,
            name: module.name,
            status: match module.status {
                _ if fixture => ModuleStatus::TestFixture,
                modules::Status::Planned => ModuleStatus::Planned,
            },
            available: fixture || module.status.is_available(),
        }
    }
}

#[cfg_attr(test, derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
enum SettingsSource {
    Defaults,
    File,
}

/// What may be said about the settings: no path and nothing of the file itself.
#[cfg_attr(test, derive(utoipa::ToSchema))]
#[derive(Serialize)]
struct Setup {
    source: SettingsSource,
    modules: Vec<SetupModule>,
}

#[cfg_attr(test, derive(utoipa::ToSchema))]
#[derive(Serialize)]
struct SetupModule {
    id: &'static str,
    name: &'static str,
    status: ModuleStatus,
    available: bool,
    enabled: bool,
}

impl Setup {
    fn new(settings: &Settings, offered: bool) -> Self {
        Self {
            source: match settings.source {
                Source::Defaults => SettingsSource::Defaults,
                Source::File => SettingsSource::File,
            },
            modules: CATALOG
                .iter()
                .map(|module| {
                    let enabled = settings.enabled.contains(&module.id);
                    let Module {
                        id,
                        name,
                        status,
                        available,
                    } = Module::new(module, offered);
                    SetupModule {
                        id,
                        name,
                        status,
                        available,
                        enabled,
                    }
                })
                .collect(),
        }
    }
}

#[cfg_attr(test, utoipa::path(
    get, path = "/api/v1/modules",
    security(("session" = [])),
    responses(
        (status = 200, description = "The planned catalog", body = Vec<Module>),
        (status = 401, description = "Error: unauthorized", body = ErrorEnvelope),
        (status = 403, description = "Error: request_refused", body = ErrorEnvelope),
    ),
))]
async fn modules(State(state): State<Arc<SignIn>>, headers: HeaderMap, offered: bool) -> Response {
    if let Err(error) = session(&state, &headers) {
        return error.into_response();
    }
    let modules: Vec<_> = CATALOG
        .iter()
        .map(|module| Module::new(module, offered))
        .collect();
    (no_store(), Json(modules)).into_response()
}

#[cfg_attr(test, derive(utoipa::ToSchema))]
#[derive(Serialize)]
struct System {
    version: &'static str,
    /// Whole seconds since this process started, by the monotonic clock.
    uptime_seconds: u64,
    schema_version: u32,
}

#[cfg_attr(test, utoipa::path(
    get, path = "/api/v1/system",
    security(("session" = [])),
    responses(
        (status = 200, description = "Values held in memory", body = System),
        (status = 401, description = "Error: unauthorized", body = ErrorEnvelope),
        (status = 403, description = "Error: request_refused", body = ErrorEnvelope),
    ),
))]
/// Only what is held in memory: no file, database or operating system is asked.
async fn system(State(state): State<Arc<SignIn>>, headers: HeaderMap, facts: Facts) -> Response {
    if let Err(error) = session(&state, &headers) {
        return error.into_response();
    }
    let system = System {
        version: env!("CARGO_PKG_VERSION"),
        uptime_seconds: facts.started.elapsed().as_secs(),
        schema_version: facts.schema_version,
    };
    (no_store(), Json(system)).into_response()
}

#[cfg_attr(test, utoipa::path(
    get, path = "/api/v1/setup",
    security(("session" = [])),
    responses(
        (status = 200, description = "Settings as read at start", body = Setup),
        (status = 401, description = "Error: unauthorized", body = ErrorEnvelope),
        (status = 403, description = "Error: request_refused", body = ErrorEnvelope),
    ),
))]
async fn setup(State(state): State<Arc<SignIn>>, headers: HeaderMap, view: Arc<Setup>) -> Response {
    if let Err(error) = session(&state, &headers) {
        return error.into_response();
    }
    (no_store(), Json(view.as_ref())).into_response()
}

const CHECK_RUNNING: ApiError = error(
    StatusCode::CONFLICT,
    ErrorCode::CheckRunning,
    "A database check has not ended yet.",
);
const NO_SUCH_CHECK: ApiError = error(
    StatusCode::CONFLICT,
    ErrorCode::NoSuchCheck,
    "That database check is not running.",
);
const CHECK_UNAVAILABLE: ApiError = error(
    StatusCode::SERVICE_UNAVAILABLE,
    ErrorCode::CheckUnavailable,
    "A database check cannot be started now.",
);

#[cfg_attr(test, derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
enum CheckState {
    NotRun,
    Running,
    Stopping,
    Finished,
}

#[cfg_attr(test, derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
enum CheckOutcome {
    NoProblems,
    ProblemsFound,
    Cancelled,
    TimedOut,
    CouldNotCheck,
}

#[cfg_attr(test, derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
enum CheckProblem {
    Damaged,
    ForeignKey,
    Unrecognised,
}

/// Categories only: nothing SQLite said, and no path.
#[cfg_attr(test, derive(utoipa::ToSchema))]
#[derive(Serialize)]
struct Check {
    /// Text, because the number does not fit exactly in a JavaScript number.
    #[cfg_attr(test, schema(required = true))]
    id: Option<String>,
    state: CheckState,
    #[cfg_attr(test, schema(required = true))]
    outcome: Option<CheckOutcome>,
    #[cfg_attr(test, schema(required = true))]
    problem: Option<CheckProblem>,
    #[cfg_attr(test, schema(required = true))]
    seconds: Option<u64>,
}

impl From<Snapshot> for Check {
    fn from(found: Snapshot) -> Self {
        let (state, outcome) = match found.state {
            dbcheck::State::NotRun => (CheckState::NotRun, None),
            dbcheck::State::Running => (CheckState::Running, None),
            dbcheck::State::Stopping => (CheckState::Stopping, None),
            dbcheck::State::Finished(outcome) => (CheckState::Finished, Some(outcome)),
        };
        let problem = match outcome {
            Some(Outcome::ProblemsFound(problem)) => Some(match problem {
                Problem::Damaged => CheckProblem::Damaged,
                Problem::ForeignKey => CheckProblem::ForeignKey,
                Problem::Unrecognised => CheckProblem::Unrecognised,
            }),
            _ => None,
        };
        Self {
            id: found.id.map(|id| format!("{id:016x}")),
            state,
            outcome: outcome.map(|outcome| match outcome {
                Outcome::NoProblems => CheckOutcome::NoProblems,
                Outcome::ProblemsFound(_) => CheckOutcome::ProblemsFound,
                Outcome::Cancelled => CheckOutcome::Cancelled,
                Outcome::TimedOut => CheckOutcome::TimedOut,
                Outcome::CouldNotCheck => CheckOutcome::CouldNotCheck,
            }),
            problem,
            seconds: found.seconds,
        }
    }
}

fn check_reply(status: StatusCode, found: Result<Snapshot, dbcheck::Refused>) -> Response {
    match found {
        Ok(found) => (status, no_store(), Json(Check::from(found))).into_response(),
        Err(dbcheck::Refused::Busy) => CHECK_RUNNING.into_response(),
        Err(dbcheck::Refused::NoSuchCheck) => NO_SUCH_CHECK.into_response(),
        Err(dbcheck::Refused::Closed | dbcheck::Refused::Unavailable) => {
            CHECK_UNAVAILABLE.into_response()
        }
    }
}

#[cfg_attr(test, utoipa::path(
    get, path = "/api/v1/diagnostics/database-check",
    security(("session" = [])),
    responses(
        (status = 200, description = "State of the one check since start", body = Check),
        (status = 401, description = "Error: unauthorized", body = ErrorEnvelope),
        (status = 403, description = "Error: request_refused", body = ErrorEnvelope),
    ),
))]
async fn check_state(
    State(state): State<Arc<SignIn>>,
    headers: HeaderMap,
    check: DatabaseCheck,
) -> Response {
    if let Err(error) = session(&state, &headers) {
        return error.into_response();
    }
    check_reply(StatusCode::OK, Ok(check.snapshot()))
}

#[cfg_attr(test, utoipa::path(
    post, path = "/api/v1/diagnostics/database-check",
    security(("session" = [])),
    params(
        ("Origin" = String, Header, description = "Mediarr's own origin"),
        ("X-Mediarr-Request" = String, Header, description = "1")
    ),
    request_body(content = Object, description = "Any JSON object; not read"),
    responses(
        (status = 202, description = "Started", body = Check),
        (status = 401, description = "Error: unauthorized", body = ErrorEnvelope),
        (status = 403, description = "Error: request_refused", body = ErrorEnvelope),
        (status = 409, description = "Error: check_running", body = ErrorEnvelope),
        (status = 503, description = "Error: check_unavailable", body = ErrorEnvelope),
    ),
))]
/// The body is not read: there is nothing to choose.
async fn start_check(
    State(state): State<Arc<SignIn>>,
    headers: HeaderMap,
    check: DatabaseCheck,
) -> Response {
    if let Err(error) = session(&state, &headers) {
        return error.into_response();
    }
    check_reply(StatusCode::ACCEPTED, check.start())
}

#[cfg_attr(test, utoipa::path(
    delete, path = "/api/v1/diagnostics/database-check/{id}",
    security(("session" = [])),
    params(
        ("id" = String, Path, pattern = "^[0-9a-f]{16}$"),
        ("Origin" = String, Header, description = "Mediarr's own origin"),
        ("X-Mediarr-Request" = String, Header, description = "1")
    ),
    responses(
        (status = 202, description = "Asked to stop", body = Check),
        (status = 401, description = "Error: unauthorized", body = ErrorEnvelope),
        (status = 403, description = "Error: request_refused", body = ErrorEnvelope),
        (status = 409, description = "Error: no_such_check", body = ErrorEnvelope),
    ),
))]
async fn cancel_check(
    State(state): State<Arc<SignIn>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    check: DatabaseCheck,
) -> Response {
    if let Err(error) = session(&state, &headers) {
        return error.into_response();
    }
    // Exactly the form that was issued.
    let issued = u64::from_str_radix(&id, 16)
        .ok()
        .filter(|number| format!("{number:016x}") == id);
    let found = issued.map_or(Err(dbcheck::Refused::NoSuchCheck), |id| check.cancel(id));
    check_reply(StatusCode::ACCEPTED, found)
}

#[cfg(test)]
#[path = "sign_in_tests.rs"]
mod tests;
