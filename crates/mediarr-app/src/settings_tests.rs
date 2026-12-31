use super::*;
use std::fs;

/// Writes a file only its owner can change, whatever the umask of whoever runs the test.
fn write(path: impl AsRef<std::path::Path>, content: impl AsRef<[u8]>) {
    fs::write(&path, content).unwrap();
    #[cfg(unix)]
    fs::set_permissions(&path, std::os::unix::fs::PermissionsExt::from_mode(0o600)).unwrap();
}

/// Parses as the server does.
fn real(text: &str) -> Result<Settings, SettingsError> {
    parse(text.as_bytes(), |module| module.status.is_available())
}

/// Parses as a later build would, in which modules exist.
fn later(text: &str) -> Result<Settings, SettingsError> {
    parse(text.as_bytes(), |_| true)
}

#[test]
fn files_that_enable_nothing_are_accepted() {
    for text in [
        EXAMPLE,
        r#"{"version": 1}"#,
        r#"{"version": 1, "modules": {}}"#,
        "\r\n {\"modules\": {\"enabled\": []}, \"version\": 1} \r\n",
    ] {
        let settings = real(text).unwrap();
        assert_eq!(settings.source, Source::File, "{text}");
        assert!(settings.enabled.is_empty(), "{text}");
    }
}

#[test]
fn every_planned_module_is_refused_by_name() {
    for module in CATALOG {
        let text = format!(
            r#"{{"version": 1, "modules": {{"enabled": ["{}"]}}}}"#,
            module.id
        );
        assert!(
            matches!(real(&text), Err(SettingsError::UnavailableModule(id)) if id == module.id),
            "{}",
            module.id
        );
    }
}

#[test]
fn available_modules_would_be_taken_in_the_order_given() {
    let settings = later(r#"{"version": 1, "modules": {"enabled": ["shoko", "movies"]}}"#).unwrap();
    assert_eq!(settings.enabled, ["shoko", "movies"]);
}

#[test]
fn anything_not_exactly_right_is_refused() {
    use SettingsError as E;
    type Expected = fn(&SettingsError) -> bool;
    let syntax: Expected = |e| matches!(e, E::Syntax { .. });
    let repeated: Expected = |e| matches!(e, E::RepeatedKey { .. });
    let object: Expected = |e| matches!(e, E::NotAnObject);
    let version: Expected = |e| matches!(e, E::Version);
    let key: Expected = |e| matches!(e, E::UnknownKey);
    let shape: Expected = |e| matches!(e, E::ModulesShape);
    let cases: &[(&str, Expected)] = &[
        ("", |e| matches!(e, E::Empty)),
        ("\u{feff}{\"version\": 1}", |e| {
            matches!(e, E::ByteOrderMark)
        }),
        (" ", syntax),
        ("{", syntax),
        (r#"{"version": 1,}"#, syntax),
        (r#"{"version": 1} // comment"#, syntax),
        (r#"{"version": 1}{}"#, syntax),
        (r#"{"version": 1, "version": 1}"#, repeated),
        (
            r#"{"version": 1, "modules": {"enabled": [], "enabled": []}}"#,
            repeated,
        ),
        (r#"[1, {"enabled": []}]"#, object),
        ("null", object),
        ("{}", version),
        (r#"{"version": 2}"#, version),
        (r#"{"version": 2, "new": true}"#, version),
        (r#"{"version": "1"}"#, version),
        (r#"{"version": 1.0}"#, version),
        (r#"{"version": null}"#, version),
        (r#"{"version": 1, "extra": 0}"#, key),
        (r#"{"version": 1, "Modules": {}}"#, key),
        (r#"{"version": 1, "modules": {"mode": "manage"}}"#, key),
        (r#"{"version": 1, "shoko": {"mode": "manage"}}"#, key),
        (r#"{"version": 1, "modules": {"path": "x"}}"#, key),
        (r#"{"version": 1, "modules": null}"#, shape),
        (r#"{"version": 1, "modules": [[]]}"#, shape),
        (r#"{"version": 1, "modules": {"enabled": null}}"#, shape),
        (r#"{"version": 1, "modules": {"enabled": "movies"}}"#, shape),
        (r#"{"version": 1, "modules": {"enabled": [1]}}"#, shape),
        (
            r#"{"version": 1, "modules": {"enabled": ["Movies"]}}"#,
            |e| matches!(e, E::UnknownModule(1)),
        ),
        (
            r#"{"version": 1, "modules": {"enabled": ["movies", "movies"]}}"#,
            |e| matches!(e, E::RepeatedModule(2)),
        ),
    ];
    for (text, expected) in cases {
        // As a later build reads it, so that availability does not mask another fault.
        let error = later(text).unwrap_err();
        assert!(expected(&error), "{text:?}: {error:?}");
        assert!(real(text).is_err(), "{text:?}");
    }
    assert!(matches!(
        parse(b"{\"version\": 1}\xff", |_| true),
        Err(E::NotUtf8)
    ));
    let deep = "[".repeat(10_000);
    assert!(matches!(later(&deep), Err(E::Syntax { .. })));
}

#[test]
fn messages_show_a_fix_and_repeat_nothing_from_the_file() {
    let marker = "canary-7391";
    for text in [
        format!(r#"{{"version": 1, "{marker}": 1}}"#),
        format!(r#"{{"version": "{marker}"}}"#),
        format!(r#"{{"version": 1, "modules": {{"enabled": ["{marker}"]}}}}"#),
        format!(r#"{{"version": 1, "modules": "{marker}"}}"#),
        format!(r#"{{"{marker}": 1, "{marker}": 2}}"#),
        format!(r#"{{"version": 1 {marker}"#),
    ] {
        let error = real(&text).unwrap_err();
        let shown = format!("{error} {error:?}");
        assert!(!shown.contains("canary"), "{shown}");
        assert!(shown.contains(EXAMPLE), "{shown}");
    }
}

#[test]
fn only_a_missing_file_gives_the_defaults_and_nothing_is_created() {
    let root = tempfile::tempdir().unwrap();
    let settings = load(root.path()).unwrap();
    assert_eq!(settings.source, Source::Defaults);
    assert!(settings.enabled.is_empty());
    assert_eq!(fs::read_dir(root.path()).unwrap().count(), 0);
    // A candidate the user named has to exist.
    assert!(matches!(
        check(&root.path().join(FILE)),
        Err(SettingsError::Unreadable(_))
    ));

    write(root.path().join(FILE), EXAMPLE);
    assert_eq!(load(root.path()).unwrap().source, Source::File);
}

#[test]
fn the_size_limit_is_exact() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join(FILE);
    let mut text = EXAMPLE.to_owned();
    text.push_str(&" ".repeat(MAX_BYTES as usize - text.len()));
    write(&path, &text);
    assert!(load(root.path()).is_ok());
    text.push(' ');
    write(&path, &text);
    assert!(matches!(load(root.path()), Err(SettingsError::TooLarge)));
}

#[test]
fn a_directory_in_its_place_is_refused() {
    let root = tempfile::tempdir().unwrap();
    fs::create_dir(root.path().join(FILE)).unwrap();
    assert!(matches!(load(root.path()), Err(SettingsError::NotAFile)));
}

/// Windows allows links only to some accounts; without that right this checks nothing
/// there and says so.
#[test]
fn a_link_is_refused_even_to_a_valid_file_or_to_nothing() {
    #[cfg(unix)]
    use std::os::unix::fs::symlink;
    #[cfg(windows)]
    use std::os::windows::fs::symlink_file as symlink;

    let root = tempfile::tempdir().unwrap();
    let target = root.path().join("target.json");
    write(&target, EXAMPLE);
    let link = root.path().join(FILE);
    if let Err(error) = symlink(&target, &link) {
        if cfg!(unix) {
            panic!("{error}");
        }
        eprintln!("NOT VERIFIED: this account cannot create links: {error}");
        return;
    }
    assert!(matches!(load(root.path()), Err(SettingsError::Linked)));
    fs::remove_file(&target).unwrap();
    assert!(matches!(load(root.path()), Err(SettingsError::Linked)));
}

/// Windows does not report the number of links here, so there the file is accepted.
#[test]
fn a_second_hard_link_is_refused_where_it_can_be_seen() {
    let root = tempfile::tempdir().unwrap();
    let target = root.path().join("target.json");
    write(&target, EXAMPLE);
    fs::hard_link(&target, root.path().join(FILE)).unwrap();
    let loaded = load(root.path());
    let checked = check(&target);
    if cfg!(unix) {
        assert!(matches!(loaded, Err(SettingsError::Linked)), "{loaded:?}");
        assert!(matches!(checked, Err(SettingsError::Linked)), "{checked:?}");
    } else {
        assert!(loaded.is_ok() && checked.is_ok());
    }
}

#[cfg(unix)]
#[test]
fn a_file_others_can_write_is_refused() {
    use std::os::unix::fs::PermissionsExt;
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join(FILE);
    write(&path, EXAMPLE);
    for (mode, allowed) in [(0o600, true), (0o644, true), (0o620, false), (0o602, false)] {
        fs::set_permissions(&path, fs::Permissions::from_mode(mode)).unwrap();
        assert_eq!(load(root.path()).is_ok(), allowed, "{mode:o}");
    }
}

#[test]
fn only_the_test_search_makes_indexers_enableable() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join(FILE);
    let content = r#"{"version":1,"modules":{"enabled":["indexers"]}}"#;
    write(&path, content.as_bytes());
    assert!(matches!(
        load(directory.path()),
        Err(SettingsError::UnavailableModule("indexers"))
    ));
    assert!(check(&path).is_err());
    let found = load_with(directory.path(), true).unwrap();
    assert_eq!(found.enabled, ["indexers"]);
    assert!(check_with(&path, true).is_ok());
    write(&path, br#"{"version":1,"modules":{"enabled":["movies"]}}"#);
    assert!(load_with(directory.path(), true).is_err());
}
