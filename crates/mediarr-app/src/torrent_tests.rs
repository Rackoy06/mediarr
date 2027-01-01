use super::*;

const HASH: &str = "0123456789abcdef0123456789abcdef01234567";

/// A one-file torrent with the given name and extra top-level entries.
fn torrent(before: &str, name: &str, after: &str) -> Vec<u8> {
    format!(
        "d{before}4:infod6:lengthi5e4:name{}:{name}12:piece lengthi16384e6:pieces20:aaaaaaaaaaaaaaaaaaaae{after}e",
        name.len()
    )
    .into_bytes()
}

#[test]
fn a_magnet_is_rebuilt_from_its_hash_name_and_trackers() {
    let found = magnet(&format!(
        "magnet:?xt=urn:btih:{HASH}&dn=A+name&tr=udp%3A%2F%2Ft.example%3A80&tr=file%3A%2F%2Fx&xl=5"
    ))
    .unwrap();
    assert_eq!(hex(&found.hash), HASH);
    assert_eq!(
        found.payload,
        Payload::Magnet(format!(
            "magnet:?xt=urn:btih:{HASH}&dn=A%20name&tr=udp%3A%2F%2Ft.example%3A80"
        ))
    );
    // The same hash written in base32.
    let short = magnet("magnet:?xt=urn:btih:AERUKZ4JVPG66AJDIVTYTK6N54ASGRLH").unwrap();
    assert_eq!(short.hash, found.hash);
}

#[test]
fn a_magnet_that_names_files_peers_or_another_kind_is_refused() {
    for extra in [
        "&ws=http://x",
        "&xs=http://x",
        "&as=http://x",
        "&x.pe=1.2.3.4:5",
        "&mt=x",
    ] {
        assert_eq!(
            magnet(&format!("magnet:?xt=urn:btih:{HASH}{extra}")),
            Err(Error::Unsupported),
            "{extra}"
        );
    }
    for text in [
        "magnet:?dn=x",
        "magnet:?xt=urn:btih:123",
        "http://example/x",
        "magnet:?xt=urn:btmh:1220aa",
    ] {
        assert!(magnet(text).is_err(), "{text}");
    }
}

#[test]
fn a_torrent_keeps_its_info_and_trackers_and_loses_web_seeds() {
    let data = torrent(
        "8:announce16:udp://t.example/",
        "film",
        "8:url-list14:http://seed/x/",
    );
    let found = file(&data).unwrap();
    let Payload::File(rebuilt) = &found.payload else {
        panic!("not a file");
    };
    let text = String::from_utf8(rebuilt.clone()).unwrap();
    assert!(text.contains("udp://t.example/"), "{text}");
    assert!(!text.contains("seed"), "{text}");
    // Rebuilding changes neither the identity nor a second reading.
    assert_eq!(file(rebuilt).unwrap().hash, found.hash);
    assert_eq!(file(&torrent("", "film", "")).unwrap().hash, found.hash);
}

#[test]
fn unsafe_or_unreadable_torrents_are_refused() {
    for name in ["..", "a/b", "a\\b", "c:", ""] {
        assert_eq!(
            file(&torrent("", name, "")),
            Err(Error::Unsupported),
            "{name}"
        );
    }
    let good = torrent("", "film", "");
    for data in [
        Vec::new(),
        b"de".to_vec(),
        b"<html>".to_vec(),
        good[..good.len() - 1].to_vec(),
        [good.clone(), b"x".to_vec()].concat(),
        "l".repeat(100).into_bytes(),
        // Keys out of order, so two readers could disagree.
        b"d4:infoi1e4:infoi2ee".to_vec(),
    ] {
        assert!(file(&data).is_err());
    }
}
