//! Every reply here was written for these tests. None was captured from a service or
//! copied from a specification, so passing shows nothing about any real indexer.

use super::*;

const NS: &str = EXTENSIONS;

fn feed(items: &str) -> Vec<u8> {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><rss version="2.0" xmlns:t="{NS}"><channel><title>Invented</title>{items}</channel></rss>"#
    )
    .into_bytes()
}

fn one(item: &str) -> Release {
    let mut found = results(&feed(&format!("<item>{item}</item>"))).unwrap();
    assert_eq!(found.releases.len(), 1);
    found.releases.remove(0)
}

fn attr(name: &str, value: &str) -> String {
    format!(r#"<t:attr name="{name}" value="{value}"/>"#)
}

#[test]
fn capabilities_are_read() {
    let reply = br#"<caps><limits max="40" default="90"/>
        <searching><search available="yes" supportedParams="q, season"/></searching>
        <categories><category id="7000" name="Paper boats">
          <subcat id="7010" name="Folded"/><subcat id="x" name="No number"/>
        </category><category id="8000"/></categories>
        <future><anything here="1"/></future></caps>"#;
    let found = capabilities(reply).unwrap();
    assert_eq!((found.limit_max, found.limit_default), (Some(40), Some(40)));
    assert!(found.text_search);
    assert_eq!(
        found.categories,
        [Category {
            id: 7000,
            name: "Paper boats".into(),
            subcategories: vec![(7010, "Folded".into())],
        }]
    );
}

#[test]
fn missing_capabilities_are_unknown_or_off() {
    let found = capabilities(b"<caps/>").unwrap();
    assert_eq!((found.limit_max, found.limit_default), (None, None));
    assert!(!found.text_search && found.categories.is_empty());
    for search in [
        r#"<search available="no" supportedParams="q"/>"#,
        r#"<search available="yes" supportedParams="season"/>"#,
        r#"<search supportedParams="q"/>"#,
    ] {
        let reply = format!("<caps><searching>{search}</searching></caps>");
        assert!(
            !capabilities(reply.as_bytes()).unwrap().text_search,
            "{search}"
        );
    }
}

#[test]
fn a_release_keeps_only_metadata() {
    let item = [
        "<title>Lantern Survey, volume 2</title>",
        "<guid>https://indexer.invalid/d/1?apikey=canary-key</guid>",
        "<link>https://indexer.invalid/get?apikey=canary-key</link>",
        "<description>canary-description</description>",
        "<pubDate>Tue, 05 Mar 2024 17:30:00 +0130</pubDate>",
        r#"<enclosure url="magnet:?xt=canary" length="5"/>"#,
        &attr("size", "1234"),
        &attr("seeders", "7"),
        &attr("leechers", "0"),
        &attr("peers", "7"),
        &attr("category", "7000"),
        &attr("category", "7010"),
        &attr("category", "7000"),
        &attr("magneturl", "magnet:?xt=canary"),
        &attr("invented", "canary-unknown"),
        r#"<other:thing xmlns:other="urn:invented"><other:deep value="canary"/></other:thing>"#,
    ]
    .concat();
    let release = one(&item);
    assert_eq!(
        release,
        Release {
            title: "Lantern Survey, volume 2".into(),
            categories: vec![7000, 7010],
            published: Some(1_709_654_400),
            size: Some(1234),
            seeders: Some(7),
            leechers: Some(0),
            peers: Some(7),
        }
    );
    assert!(!format!("{release:?}").contains("canary"));
}

#[test]
fn what_is_not_said_is_not_invented() {
    let release = one("<title>Bare</title>");
    assert!(release.categories.is_empty());
    assert_eq!((release.published, release.size), (None, None));
    assert_eq!(
        (release.seeders, release.leechers, release.peers),
        (None, None, None)
    );

    // Unusable values, and attributes of another namespace.
    let item = [
        "<title>Odd</title>",
        &attr("size", "99999999999999999999999"),
        &attr("seeders", "-1"),
        &attr("leechers", "1e3"),
        &attr("peers", " 4"),
        r#"<n:attr xmlns:n="urn:invented" name="size" value="5"/><attr name="size" value="6"/>"#,
    ]
    .concat();
    let release = one(&item);
    assert_eq!((release.size, release.seeders), (None, None));
    assert_eq!((release.leechers, release.peers), (None, None));
}

#[test]
fn titles_are_made_safe_to_show() {
    let release =
        one("<title> A&#10;line\u{202e}turned &amp; <![CDATA[<b>]]><!-- x -->end </title>");
    assert_eq!(release.title, "A lineturned & <b>end");
    assert_eq!(
        one(&format!("<title>{}</title>", "é".repeat(900)))
            .title
            .chars()
            .count(),
        512
    );

    let hostile = feed(
        "<item><title>see https://x.invalid/?apikey=canary</title></item>\
         <item><title>MAGNET:?xt=canary</title></item>\
         <item><title>x APIKEY=canary</title></item>\
         <item><title>\u{200b} </title></item><item/>\
         <item><title>Kept</title></item>",
    );
    let found = results(&hostile).unwrap();
    assert_eq!((found.releases.len(), found.unusable), (1, 5));
    assert!(!format!("{found:?}").contains("canary"));
}

#[test]
fn results_are_deduplicated_and_bounded() {
    let found = results(&feed("")).unwrap();
    assert!(found.releases.is_empty() && !found.truncated);

    let repeated = "<item><guid>same</guid><title>A</title></item>\
                    <item><guid>same</guid><title>B</title></item>\
                    <item><title>C</title></item><item><title>C</title></item>";
    assert_eq!(results(&feed(repeated)).unwrap().releases.len(), 3);

    let many = "<item><title>n</title></item>".repeat(MAX_RELEASES);
    assert!(!results(&feed(&many)).unwrap().truncated);
    let more = many + "<item><title>n</title></item>";
    let found = results(&feed(&more)).unwrap();
    assert_eq!(
        (found.releases.len(), found.truncated),
        (MAX_RELEASES, true)
    );
}

#[test]
fn an_error_reply_gives_its_number_and_no_text() {
    let reply = br#"<?xml version="1.0"?><error code="100" description="canary-key refused"/>"#;
    for found in [results(reply).map(drop), capabilities(reply).map(drop)] {
        let error = found.unwrap_err();
        assert_eq!(error, ParseError::Indexer(Some(100)));
        assert!(!format!("{error} {error:?}").contains("canary"));
    }
    for code in [r#"code="canary""#, r#"code="70000""#, r#"code="1000""#, ""] {
        let reply = format!("<error {code}/>");
        assert_eq!(results(reply.as_bytes()), Err(ParseError::Indexer(None)));
    }
}

#[test]
fn anything_but_one_complete_expected_document_is_refused() {
    let whole = feed("<item><title>A</title></item>");
    for cut in [1, 20, whole.len() / 2, whole.len() - 1] {
        assert_eq!(results(&whole[..cut]), Err(ParseError::Malformed), "{cut}");
    }
    for text in [
        "",
        "plain canary",
        "<caps/><caps/>",
        "<caps/>trailing",
        "<caps></other>",
        r#"<caps a="1" a="2"/>"#,
        "<caps>&unknown;</caps>",
    ] {
        assert_eq!(
            capabilities(text.as_bytes()),
            Err(ParseError::Malformed),
            "{text}"
        );
    }
    for text in [
        "<html/>",
        "<rss/>",
        "<rss><channel/><channel/></rss>",
        r#"<rss xmlns="urn:invented"><channel/></rss>"#,
        "<caps/>",
    ] {
        assert_eq!(
            results(text.as_bytes()),
            Err(ParseError::Unexpected),
            "{text}"
        );
    }
    assert_eq!(capabilities(b"<rss/>"), Err(ParseError::Unexpected));
}

#[test]
fn document_types_are_refused() {
    for text in [
        "<!DOCTYPE caps><caps/>",
        r#"<!DOCTYPE caps SYSTEM "file:///etc/passwd"><caps/>"#,
        r#"<!DOCTYPE caps [<!ENTITY a "aaaa"><!ENTITY b "&a;&a;">]><caps>&b;</caps>"#,
    ] {
        assert_eq!(
            capabilities(text.as_bytes()),
            Err(ParseError::DocumentType),
            "{text}"
        );
    }
}

#[test]
fn only_utf_8_is_read() {
    assert!(capabilities("\u{feff}<caps/>".as_bytes()).is_ok());
    assert!(capabilities(br#"<?xml version="1.0" encoding='utf-8'?><caps/>"#).is_ok());
    for reply in [
        &b"<caps>\xff</caps>"[..],
        br#"<?xml version="1.0" encoding="ISO-8859-1"?><caps/>"#,
        br#"<?xml version="1.0" encoding = 'UTF-16'?><caps/>"#,
    ] {
        assert_eq!(capabilities(reply), Err(ParseError::Encoding));
    }
}

#[test]
fn only_the_declaration_names_the_encoding() {
    for reply in [
        r#"<?xml-stylesheet href="a.xsl" encoding="latin1"?><caps/>"#,
        r#"<?xml-model encoding="UTF-16"?><caps/>"#,
        r#"<?xml version="1.0"?><?xml-stylesheet encoding="latin1"?><caps/>"#,
        r#"<?note encoding="latin1"?><caps/>"#,
    ] {
        assert!(capabilities(reply.as_bytes()).is_ok(), "{reply}");
    }
    for space in [" ", "\t", "\r\n"] {
        let reply = format!(r#"<?xml{space}version="1.0" encoding="latin1"?><caps/>"#);
        assert_eq!(
            capabilities(reply.as_bytes()),
            Err(ParseError::Encoding),
            "{space:?}"
        );
    }
}

#[test]
fn every_limit_refuses() {
    let padded = |length: usize| {
        let mut reply = b"<caps/>".to_vec();
        reply.resize(length, b' ');
        reply
    };
    assert!(capabilities(&padded(MAX_BYTES)).is_ok());
    assert_eq!(
        capabilities(&padded(MAX_BYTES + 1)),
        Err(ParseError::TooLarge)
    );

    let complex = |text: String| {
        assert_eq!(capabilities(text.as_bytes()), Err(ParseError::TooComplex));
    };
    let nested = |depth: usize| "<a>".repeat(depth) + &"</a>".repeat(depth);
    let allowed = format!("<caps>{}</caps>", nested(MAX_DEPTH - 1));
    assert!(capabilities(allowed.as_bytes()).is_ok());
    complex(format!("<caps>{}</caps>", nested(MAX_DEPTH)));
    complex(format!("<caps>{}</caps>", nested(9_000)));
    complex(format!(
        "<caps>{}</caps>",
        "<a/>".repeat(MAX_NODES as usize)
    ));
    complex(format!("<caps a=\"{}\"/>", "=".repeat(MAX_EQUALS)));
    let declarations = |count: usize| {
        let list: String = (0..count).map(|i| format!(" xmlns:p{i}=\"u\"")).collect();
        format!("<caps{list}/>")
    };
    assert!(capabilities(declarations(MAX_DECLARATIONS).as_bytes()).is_ok());
    complex(declarations(MAX_DECLARATIONS + 1));
    let categories = r#"<category id="1" name="n"/>"#.repeat(MAX_CATEGORIES + 1);
    complex(format!(
        "<caps><categories>{categories}</categories></caps>"
    ));

    let extensions = attr("x", "y").repeat(MAX_EXTENSIONS + 1);
    let reply = feed(&format!("<item>{extensions}</item>"));
    assert_eq!(results(&reply), Err(ParseError::TooComplex));
}

/// The most inherited declarations copied: half on the root, half on children.
#[test]
fn the_most_namespace_copying_allowed_is_read() {
    let half = MAX_DECLARATIONS / 2;
    let root: String = (0..half).map(|i| format!(" xmlns:p{i}=\"u\"")).collect();
    let children = r#"<a xmlns:q="v"/>"#.repeat(MAX_DECLARATIONS - half);
    let reply = format!("<caps{root}>{children}</caps>");
    assert!(capabilities(reply.as_bytes()).is_ok());
}

/// The dearest accepted input found: as many attributes on one element as the cap allows.
#[test]
fn the_most_attributes_allowed_are_read_quickly() {
    let attributes: String = (0..MAX_EQUALS).map(|i| format!(" a{i}=\"\"")).collect();
    let reply = format!("<caps{attributes}/>");
    let start = std::time::Instant::now();
    assert!(capabilities(reply.as_bytes()).is_ok());
    let took = start.elapsed();
    println!("{MAX_EQUALS} attributes: {took:?}");
    assert!(took.as_secs() < 10, "{took:?}");
}

#[test]
fn dates_are_read_or_left_unknown() {
    for (text, seconds) in [
        ("Thu, 01 Jan 1970 00:00:00 +0000", Some(0)),
        ("29 Feb 2024 12:00 GMT", Some(1_709_208_000)),
        ("Sun, 31 Dec 2023 23:00:00 -0100", Some(1_704_067_200)),
        ("29 Feb 2023 12:00:00 GMT", None),
        ("01 Foo 2024 12:00:00 GMT", None),
        ("01 Jan 2024 24:00:00 GMT", None),
        ("01 Jan 2024 12:00:00 +9999", None),
        ("01 Jan 2024 12:00:00 é", None),
        ("01 Jan 2024 12:00:00", None),
        ("2024-01-01T00:00:00Z", None),
        // Valid RFC 822 or 2822 that is outside what is read here.
        ("01 Jan 24 12:00:00 GMT", None),
        ("01 Jan 2024 12:00:00 EST", None),
        ("01 Jan 2024 12:00:00 GMT (note)", None),
        ("", None),
    ] {
        assert_eq!(date(text), seconds, "{text}");
    }
}
