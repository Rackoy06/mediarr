//! Generates `openapi.json` from the route types and holds it to what the server does.
//! These tests are not an OpenAPI validator: they compare the routes, methods, error
//! codes and response shapes, with the few schema keywords used.

use std::collections::BTreeSet;

use serde_json::Value;
use utoipa::{
    Modify, OpenApi as _,
    openapi::security::{ApiKey, ApiKeyValue, SecurityScheme},
};

use super::*;

const DOCUMENT: &str = include_str!("../../openapi.json");
const METHODS: [&str; 5] = ["GET", "POST", "PUT", "PATCH", "DELETE"];
const SOURCES: [&str; 8] = [
    include_str!("../http.rs"),
    include_str!("sign_in.rs"),
    include_str!("search.rs"),
    include_str!("prowlarr.rs"),
    include_str!("titles.rs"),
    include_str!("downloads.rs"),
    include_str!("library.rs"),
    include_str!("auto.rs"),
];
const CHECK_PATH: &str = "/api/v1/diagnostics/database-check";

fn document() -> Value {
    serde_json::from_str(DOCUMENT).unwrap()
}

/// Whether `value` fits `schema`, as far as this document's keywords go.
fn fits(document: &Value, schema: &Value, value: &Value) -> Result<(), String> {
    if let Some(choices) = schema["oneOf"].as_array() {
        let fitting = choices
            .iter()
            .filter(|choice| fits(document, choice, value).is_ok())
            .count();
        return (fitting == 1)
            .then_some(())
            .ok_or_else(|| format!("{value} fits {fitting} of {schema}"));
    }
    if let Some(name) = schema["$ref"].as_str() {
        return fits(document, document.pointer(&name[1..]).unwrap(), value);
    }
    let kind = match value {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(number) if number.is_u64() => "integer",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    };
    let allowed = match &schema["type"] {
        Value::String(one) => one == kind,
        Value::Array(several) => several.iter().any(|one| one == kind),
        _ => return Err(format!("no type in {schema}")),
    };
    if !allowed {
        return Err(format!("{value} is not {}", schema["type"]));
    }
    if let Some(choices) = schema["enum"].as_array()
        && !choices.contains(value)
    {
        return Err(format!("{value} is not one of {choices:?}"));
    }
    if let (Some(object), Some(properties)) = (value.as_object(), schema["properties"].as_object())
    {
        for required in schema["required"].as_array().unwrap() {
            if !object.contains_key(required.as_str().unwrap()) {
                return Err(format!("{required} is missing from {value}"));
            }
        }
        for (name, field) in object {
            let Some(described) = properties.get(name) else {
                return Err(format!("{name} is not described"));
            };
            fits(document, described, field)?;
        }
    }
    if let Some(items) = value.as_array() {
        for item in items {
            fits(document, &schema["items"], item)?;
        }
    }
    Ok(())
}

/// The reply must be a documented one for this operation, with the documented body.
pub(super) fn documented(path: &str, method: &str, reply: &Reply) {
    let document = document();
    let status = reply.status.as_u16().to_string();
    let response = &document["paths"][path][method.to_lowercase()]["responses"][&status];
    assert!(
        response.is_object(),
        "{method} {path} {status} {}",
        reply.body
    );
    let schema = &response["content"]["application/json"]["schema"];
    if schema.is_null() {
        assert!(reply.body.is_empty(), "{method} {path}: {}", reply.body);
        return;
    }
    let body: Value = serde_json::from_str(&reply.body).unwrap();
    if let Err(why) = fits(&document, schema, &body) {
        panic!("{method} {path} {status}: {why}");
    }
    // An error must use a code named for that status.
    if let Some(code) = body["error"]["code"].as_str() {
        let described = response["description"].as_str().unwrap();
        assert!(described.contains(code), "{method} {path} {status} {code}");
    }
}

#[test]
fn the_shape_check_itself_refuses_what_it_should() {
    let document = document();
    let check = &document["components"]["schemas"]["Check"];
    let good = serde_json::json!({
        "id": null, "state": "not_run", "outcome": null, "problem": null, "seconds": null
    });
    assert_eq!(fits(&document, check, &good), Ok(()));
    for (field, wrong) in [
        ("state", serde_json::json!("paused")),
        ("seconds", serde_json::json!(-1)),
        ("id", serde_json::json!(7)),
        ("extra", serde_json::json!(true)),
    ] {
        let mut bad = good.clone();
        bad[field] = wrong;
        assert!(fits(&document, check, &bad).is_err(), "{field}");
    }
    let mut short = good.clone();
    short.as_object_mut().unwrap().remove("seconds");
    assert!(fits(&document, check, &short).is_err());
}

/// What no route type can say: the session cookie, and that no licence is chosen yet.
struct Session;

impl Modify for Session {
    fn modify(&self, document: &mut utoipa::openapi::OpenApi) {
        // The derive fills in an empty one from the package.
        document.info.license = None;
        let cookie = ApiKey::Cookie(ApiKeyValue::new("__Host-mediarr_session"));
        document
            .components
            .get_or_insert_default()
            .add_security_scheme("session", SecurityScheme::ApiKey(cookie));
    }
}

#[derive(utoipa::OpenApi)]
#[openapi(
    info(
        title = "Mediarr API",
        version = "v1",
        description = "Generated from the route types by contract_tests.rs. Nothing has been released, so it may still change. Every route except health exists only with a sign-in switched on, and answers with Cache-Control: no-store, except posters, which a browser may keep for a day. With MEDIARR_SIGNIN=lan the Host must be a private address, localhost or a listed name, and the session cookie is mediarr_session. With the development sign-in (MEDIARR_DEV_SIGNIN=1) the Host is mediarr.localhost:<port>, the cookie is __Host-mediarr_session and no account can be created. There is no CORS.",
    ),
    paths(
        crate::http::health,
        current,
        sign_in,
        sign_out,
        create_account,
        modules,
        setup,
        system,
        check_state,
        start_check,
        cancel_check,
        crate::http::search::search,
        crate::http::downloads::connection,
        crate::http::downloads::connect,
        crate::http::downloads::forget,
        crate::http::downloads::recategorise,
        crate::http::library::list,
        crate::http::library::add,
        crate::http::library::watch,
        crate::http::library::remove,
        crate::http::library::have,
        crate::http::auto::settings,
        crate::http::auto::choose,
        crate::http::auto::switch,
        crate::http::sign_in::sign_out_everywhere,
        crate::http::downloads::grab,
        crate::http::titles::connection,
        crate::http::titles::connect,
        crate::http::titles::forget,
        crate::http::titles::search,
        crate::http::titles::trending,
        crate::http::titles::seasons,
        crate::http::titles::episodes,
        crate::http::titles::poster,
        crate::http::titles::details,
        crate::http::titles::backdrop,
        crate::http::prowlarr::connection,
        crate::http::prowlarr::connect,
        crate::http::prowlarr::forget,
        crate::http::prowlarr::search,
    ),
    modifiers(&Session),
)]
struct Api;

fn generated() -> String {
    let mut text = serde_json::to_string_pretty(&Api::openapi()).unwrap();
    text.push('\n');
    text
}

/// Reads only, whatever the environment says.
#[test]
fn the_document_is_the_one_generated_from_the_routes() {
    let generated: Value = serde_json::from_str(&generated()).unwrap();
    assert!(generated == document(), "openapi.json is out of date");
}

/// Maintenance, not a check: replaces `openapi.json` in the source tree this was built
/// from. Run it only by name and only in a disposable copy of the source, then review
/// the difference before copying the file back:
/// `cargo test -p mediarr-app regenerate_openapi_document -- --ignored`.
#[test]
#[ignore = "writes openapi.json"]
fn regenerate_openapi_document() {
    let directory = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let target = directory.join("openapi.json");
    let found = std::fs::symlink_metadata(&target).unwrap();
    assert!(found.is_file(), "openapi.json is a link or not a file");
    // A new file renamed over the old one never writes through a second hard link.
    let new = directory.join("openapi.json.new");
    let mut file = std::fs::File::create_new(&new).unwrap();
    std::io::Write::write_all(&mut file, generated().as_bytes()).unwrap();
    drop(file);
    std::fs::rename(new, target).unwrap();
}

/// Generation sees only what is listed above, so the source is read for the rest.
#[test]
fn every_path_in_the_source_is_in_the_document() {
    let mut paths = BTreeSet::new();
    for whole in SOURCES {
        // Tests name routes that do not exist, to see them refused.
        let source = whole.split("#[cfg(test)]\nmod ").next().unwrap();
        for piece in source.split("\"/api/v1/").skip(1) {
            paths.insert(format!("/api/v1/{}", piece.split('"').next().unwrap()));
        }
    }
    let described: BTreeSet<_> = document()["paths"]
        .as_object()
        .unwrap()
        .keys()
        .cloned()
        .collect();
    assert_eq!(paths, described);
}

#[tokio::test]
async fn each_path_accepts_exactly_the_documented_methods() {
    // With the test search on, so that its route exists.
    let server = server_with_search(1);
    let cookie = signed_in(&server).await;
    for (path, operations) in document()["paths"].as_object().unwrap() {
        let concrete = path
            .replace("{id}", "0000000000000000")
            .replace("{kind}", "movie")
            .replace("{number}", "1")
            .replace("{file}", "a.jpg");
        for method in METHODS {
            // Without a session, so that nothing is started, changed or signed out.
            let body = if method == "GET" { "" } else { "{}" };
            let reply = send(&server, method, &concrete, &[], body).await;
            let served = reply.status != StatusCode::METHOD_NOT_ALLOWED
                && reply.status != StatusCode::NOT_FOUND;
            assert_eq!(
                served,
                operations.get(method.to_lowercase()).is_some(),
                "{method} {path}: {}",
                reply.status
            );
            // Documented operations that need a session say so.
            if let Some(operation) = operations.get(method.to_lowercase()) {
                let needs = operation.get("security").is_some();
                assert_eq!(
                    reply.status == StatusCode::UNAUTHORIZED,
                    needs,
                    "{method} {path}"
                );
            }
        }
    }
    assert_eq!(
        status_with(&server, "/api/v1/session", &cookie).await,
        StatusCode::OK
    );
}

#[tokio::test]
async fn live_replies_have_the_documented_shapes() {
    let server = server();
    // Ends only when asked to, so that a running and a refused state can be seen.
    let check = DatabaseCheck::with_work(std::time::Duration::from_secs(30), |stop| {
        loop {
            if let Some(outcome) = stop.outcome() {
                return outcome;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    });
    let (router, cookie) = checking(&server, check.clone()).await;
    let session = [("cookie", Some(cookie.as_str()))];
    let call = async |method: &str, path: &str| {
        let body = if method == "POST" { "{}" } else { "" };
        send_to(&router, request(method, path, &session, body), body).await
    };

    for path in [
        "/api/v1/health",
        "/api/v1/session",
        "/api/v1/modules",
        "/api/v1/setup",
        "/api/v1/system",
        CHECK_PATH,
    ] {
        documented(path, "GET", &call("GET", path).await);
    }
    let started = call("POST", CHECK_PATH).await;
    documented(CHECK_PATH, "POST", &started);
    documented(CHECK_PATH, "POST", &call("POST", CHECK_PATH).await);
    let id = field(&started.body, "id").as_str().unwrap().to_owned();
    let one = format!("{CHECK_PATH}/{{id}}");
    let stale = call("DELETE", &format!("{CHECK_PATH}/0000000000000000")).await;
    documented(&one, "DELETE", &stale);
    documented(
        &one,
        "DELETE",
        &call("DELETE", &format!("{CHECK_PATH}/{id}")).await,
    );
    assert!(check.wait(std::time::Duration::from_secs(10)));
    documented(CHECK_PATH, "GET", &call("GET", CHECK_PATH).await);
    check.close();
    documented(CHECK_PATH, "POST", &call("POST", CHECK_PATH).await);

    let signing_in = credentials("sam", "not the password at all");
    let builder = request("POST", "/api/v1/session", &[], &signing_in);
    documented(
        "/api/v1/session",
        "POST",
        &send_to(&router, builder, signing_in).await,
    );
    let builder = request("POST", "/api/v1/session", &[], "nonsense");
    documented(
        "/api/v1/session",
        "POST",
        &send_to(&router, builder, "nonsense").await,
    );
    let elsewhere = [("host", Some("localhost:8967"))];
    let builder = request("GET", "/api/v1/system", &elsewhere, "");
    documented(
        "/api/v1/system",
        "GET",
        &send_to(&router, builder, "").await,
    );
    documented(
        "/api/v1/session",
        "DELETE",
        &call("DELETE", "/api/v1/session").await,
    );
    documented(
        "/api/v1/system",
        "GET",
        &call("GET", "/api/v1/system").await,
    );
}

#[tokio::test]
async fn test_search_replies_have_the_documented_shapes() {
    use searching::{PATH, RSS, fake, reply};
    for answer in [reply("200 OK", RSS), reply("429 Too Many Requests", "")] {
        let fake = fake(Some(answer)).await;
        let server = server_with_search(fake.port);
        let cookie = signed_in(&server).await;
        let changes = [("cookie", Some(cookie.as_str()))];
        // The second search after a refusal is told to wait.
        for body in [r#"{"query":"a"}"#, r#"{"query":"a"}"#, r#"{"query":""}"#] {
            let found = send(&server, "POST", PATH, &changes, body).await;
            documented(PATH, "POST", &found);
        }
    }
}

#[tokio::test]
async fn sign_in_refusals_have_the_documented_shapes() {
    let server = server();
    let replied = |reply: &Reply, status: StatusCode| {
        assert_eq!(reply.status, status, "{}", reply.body);
        documented("/api/v1/session", "POST", reply);
    };
    for _ in 0..signin::FREE_FAILURES {
        let reply = attempt(&server, "sam", WRONG).await;
        replied(&reply, StatusCode::UNAUTHORIZED);
    }
    server
        .sign_in
        .restart_delay(std::time::Duration::from_secs(60));
    let delayed = attempt(&server, "sam", PASSWORD).await;
    replied(&delayed, StatusCode::TOO_MANY_REQUESTS);

    // A list that has gone since the start refuses everyone.
    let other = super::server();
    std::fs::remove_file(list(&other)).unwrap();
    let unavailable = attempt(&other, "sam", PASSWORD).await;
    replied(&unavailable, StatusCode::SERVICE_UNAVAILABLE);
}

#[tokio::test(start_paused = true)]
async fn a_body_that_is_given_up_has_the_documented_shape() {
    let server = server();
    let builder = request("POST", "/api/v1/session", &[], "{");
    let reply = send_to(&server.router, builder, Body::from_stream(Never)).await;
    assert_eq!(reply.status, StatusCode::REQUEST_TIMEOUT);
    documented("/api/v1/session", "POST", &reply);
}

/// Two types of one name would share one schema in the document, and one would be described
/// with the other's fields.
#[test]
fn every_schema_in_the_source_has_its_own_name() {
    let mut names = BTreeSet::new();
    for source in SOURCES {
        for piece in source.split("derive(utoipa::ToSchema)").skip(1) {
            // The first struct or enum after the derive is the type it belongs to.
            let mut words = piece.split(|c: char| !c.is_ascii_alphanumeric() && c != '_');
            words.find(|word| matches!(*word, "struct" | "enum"));
            let name = words.find(|word| !word.is_empty()).unwrap();
            assert!(names.insert(name), "two schemas are called {name}");
        }
    }
}
