//! Product settings from `settings.json` in the configuration directory (ADR-008, stage A).
//!
//! The file is read, never written or created. No file means every default; a file that
//! is present but not exactly right is refused as a whole. Messages never repeat anything
//! from the file or the name of a file the user chose, so neither can leak into a log.

use std::{
    fmt,
    fs::{self, File},
    io::{self, Read},
    path::Path,
};

use serde::de::{Deserialize, Deserializer, Error as _, MapAccess, SeqAccess, Visitor};

use crate::{
    modules::{CATALOG, Module, SEARCH_FIXTURE_MODULE},
    storage::is_unlinked_file,
};

pub const FILE: &str = "settings.json";
pub const MAX_BYTES: u64 = 64 * 1024;
/// A complete file that enables nothing, shown with every refusal.
pub const EXAMPLE: &str = r#"{"version": 1, "modules": {"enabled": []}}"#;

const BYTE_ORDER_MARK: &[u8] = b"\xef\xbb\xbf";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Defaults,
    File,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    pub source: Source,
    /// Catalog IDs. Empty by default, and until some module is available.
    pub enabled: Vec<&'static str>,
}

#[derive(Debug)]
pub enum SettingsError {
    Unreadable(io::Error),
    Linked,
    NotAFile,
    /// Unix only: someone other than the owner could change it.
    Writable,
    TooLarge,
    Empty,
    ByteOrderMark,
    NotUtf8,
    Syntax {
        line: usize,
        column: usize,
    },
    RepeatedKey {
        line: usize,
        column: usize,
    },
    NotAnObject,
    Version,
    UnknownKey,
    ModulesShape,
    /// Positions count from 1.
    UnknownModule(usize),
    RepeatedModule(usize),
    UnavailableModule(&'static str),
}

impl SettingsError {
    fn problem(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unreadable(error) => write!(
                f,
                "it cannot be read ({error}). Check that it exists and its permissions"
            ),
            Self::Linked => write!(f, "it is a link. Put a separate copy of the file there"),
            Self::NotAFile => write!(f, "it is not a regular file"),
            Self::Writable => write!(
                f,
                "users other than its owner can write to it. Run `chmod go-w` on it"
            ),
            Self::TooLarge => write!(f, "it is larger than {MAX_BYTES} bytes"),
            Self::Empty => write!(f, "it is empty"),
            Self::ByteOrderMark => write!(
                f,
                "it starts with a byte-order mark. Save it as UTF-8 without one"
            ),
            Self::NotUtf8 => write!(f, "it is not UTF-8 text"),
            Self::Syntax { line, column } => write!(
                f,
                "it is not valid JSON at line {line}, column {column}. Comments and trailing commas are not allowed"
            ),
            Self::RepeatedKey { line, column } => write!(
                f,
                "a key appears twice in one object, at line {line}, column {column}"
            ),
            Self::NotAnObject => write!(f, "it must hold one object, in {{ }}"),
            Self::Version => write!(
                f,
                "\"version\" must be present and be the number 1, the only version this build reads"
            ),
            Self::UnknownKey => write!(
                f,
                "it has a key this build does not know. Only \"version\" and \"modules\", and inside \"modules\" only \"enabled\", are allowed"
            ),
            Self::ModulesShape => write!(
                f,
                "\"modules\" must be an object and \"modules\".\"enabled\" a list of module IDs in quotes"
            ),
            Self::UnknownModule(position) => write!(
                f,
                "entry {position} of \"enabled\" is not a module ID. `mediarr modules` lists them"
            ),
            Self::RepeatedModule(position) => {
                write!(f, "entry {position} of \"enabled\" repeats an earlier one")
            }
            Self::UnavailableModule(id) => write!(
                f,
                "the module `{id}` is planned and cannot be enabled yet. Remove it from \"enabled\""
            ),
        }
    }
}

impl fmt::Display for SettingsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "The settings are refused: ")?;
        self.problem(f)?;
        write!(
            f,
            ". Nothing was changed. A file that enables nothing:\n  {EXAMPLE}"
        )
    }
}

impl std::error::Error for SettingsError {}

/// The settings of a configuration directory. Only "there is no such file" gives the
/// defaults; every other failure is an error.
pub fn load(directory: &Path) -> Result<Settings, SettingsError> {
    load_with(directory, false)
}

/// As [`load`]. With `search_fixture`, the module that the test server stands in for
/// may be enabled too.
pub fn load_with(directory: &Path, search_fixture: bool) -> Result<Settings, SettingsError> {
    let path = directory.join(FILE);
    match fs::symlink_metadata(&path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Settings {
            source: Source::Defaults,
            enabled: Vec::new(),
        }),
        // A file that goes away after this is an error, not the defaults.
        found => validate(&path, found, search_fixture),
    }
}

/// Validates one file, which must exist, without changing anything.
pub fn check(path: &Path) -> Result<Settings, SettingsError> {
    check_with(path, false)
}

pub fn check_with(path: &Path, search_fixture: bool) -> Result<Settings, SettingsError> {
    validate(path, fs::symlink_metadata(path), search_fixture)
}

/// `found` describes `path` itself, without following a link.
fn validate(
    path: &Path,
    found: io::Result<fs::Metadata>,
    search_fixture: bool,
) -> Result<Settings, SettingsError> {
    let bytes = read(path, found)?;
    parse(&bytes, |module| {
        module.status.is_available() || (search_fixture && module.id == SEARCH_FIXTURE_MODULE)
    })
}

fn read(path: &Path, found: io::Result<fs::Metadata>) -> Result<Vec<u8>, SettingsError> {
    // Looked at before opening, so that a link is not followed and a pipe not waited on.
    // Someone able to swap the file between the two could as well edit it.
    acceptable(&found.map_err(SettingsError::Unreadable)?)?;
    let file = File::open(path).map_err(SettingsError::Unreadable)?;
    acceptable(&file.metadata().map_err(SettingsError::Unreadable)?)?;
    let mut bytes = Vec::new();
    // One byte more than allowed shows a file that grew after it was measured.
    file.take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(SettingsError::Unreadable)?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(SettingsError::TooLarge);
    }
    Ok(bytes)
}

fn acceptable(found: &fs::Metadata) -> Result<(), SettingsError> {
    if found.file_type().is_symlink() {
        return Err(SettingsError::Linked);
    }
    if !found.is_file() {
        return Err(SettingsError::NotAFile);
    }
    // Hard links, which only Unix reports.
    if !is_unlinked_file(found) {
        return Err(SettingsError::Linked);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if found.permissions().mode() & 0o022 != 0 {
            return Err(SettingsError::Writable);
        }
    }
    if found.len() > MAX_BYTES {
        return Err(SettingsError::TooLarge);
    }
    Ok(())
}

fn parse(bytes: &[u8], available: impl Fn(&Module) -> bool) -> Result<Settings, SettingsError> {
    if bytes.is_empty() {
        return Err(SettingsError::Empty);
    }
    if bytes.starts_with(BYTE_ORDER_MARK) {
        return Err(SettingsError::ByteOrderMark);
    }
    let text = std::str::from_utf8(bytes).map_err(|_| SettingsError::NotUtf8)?;
    // `serde_json` messages can quote the input, so only the position is kept.
    let document: Json = serde_json::from_str(text).map_err(|error| {
        let (line, column) = (error.line(), error.column());
        // `Json` takes every type, so the only complaint of its own is a repeated key.
        if error.is_data() {
            SettingsError::RepeatedKey { line, column }
        } else {
            SettingsError::Syntax { line, column }
        }
    })?;

    let Json::Object(entries) = document else {
        return Err(SettingsError::NotAnObject);
    };
    // Checked first, so that a later format is reported as that and not as unknown keys.
    if !entries
        .iter()
        .any(|(key, value)| key == "version" && matches!(value, Json::Whole(1)))
    {
        return Err(SettingsError::Version);
    }
    let mut enabled = Vec::new();
    for (key, value) in &entries {
        match key.as_str() {
            "version" => {}
            "modules" => enabled = modules(value, &available)?,
            _ => return Err(SettingsError::UnknownKey),
        }
    }
    Ok(Settings {
        source: Source::File,
        enabled,
    })
}

fn modules(
    value: &Json,
    available: &impl Fn(&Module) -> bool,
) -> Result<Vec<&'static str>, SettingsError> {
    let Json::Object(entries) = value else {
        return Err(SettingsError::ModulesShape);
    };
    let mut enabled = Vec::new();
    for (key, value) in entries {
        if key != "enabled" {
            return Err(SettingsError::UnknownKey);
        }
        let Json::List(ids) = value else {
            return Err(SettingsError::ModulesShape);
        };
        for (position, id) in (1..).zip(ids) {
            let Json::Text(id) = id else {
                return Err(SettingsError::ModulesShape);
            };
            let module = CATALOG
                .iter()
                .find(|module| module.id == id)
                .ok_or(SettingsError::UnknownModule(position))?;
            if enabled.contains(&module.id) {
                return Err(SettingsError::RepeatedModule(position));
            }
            if !available(module) {
                return Err(SettingsError::UnavailableModule(module.id));
            }
            enabled.push(module.id);
        }
    }
    Ok(enabled)
}

/// Any JSON value, refusing a repeated key. A derived struct would also accept a list in
/// place of an object, and `serde_json::Value` keeps the last of two equal keys.
/// Nesting is bounded by `serde_json`.
enum Json {
    Object(Vec<(String, Json)>),
    List(Vec<Json>),
    Text(String),
    /// A number written without sign, fraction or exponent.
    Whole(u64),
    Other,
}

impl<'de> Deserialize<'de> for Json {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(JsonVisitor)
    }
}

struct JsonVisitor;

impl<'de> Visitor<'de> for JsonVisitor {
    type Value = Json;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("JSON")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Json, A::Error> {
        let mut entries: Vec<(String, Json)> = Vec::new();
        let mut seen = std::collections::HashSet::new();
        while let Some((key, value)) = map.next_entry::<String, Json>()? {
            if !seen.insert(key.clone()) {
                return Err(A::Error::custom("repeated key"));
            }
            entries.push((key, value));
        }
        Ok(Json::Object(entries))
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Json, A::Error> {
        let mut items = Vec::new();
        while let Some(item) = seq.next_element()? {
            items.push(item);
        }
        Ok(Json::List(items))
    }

    fn visit_str<E>(self, value: &str) -> Result<Json, E> {
        Ok(Json::Text(value.to_owned()))
    }

    fn visit_u64<E>(self, value: u64) -> Result<Json, E> {
        Ok(Json::Whole(value))
    }

    fn visit_i64<E>(self, _: i64) -> Result<Json, E> {
        Ok(Json::Other)
    }

    fn visit_f64<E>(self, _: f64) -> Result<Json, E> {
        Ok(Json::Other)
    }

    fn visit_bool<E>(self, _: bool) -> Result<Json, E> {
        Ok(Json::Other)
    }

    fn visit_unit<E>(self) -> Result<Json, E> {
        Ok(Json::Other)
    }
}

#[cfg(test)]
#[path = "settings_tests.rs"]
mod tests;
