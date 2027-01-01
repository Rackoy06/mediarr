//! Reads Torznab replies for `t=caps` and `t=search` (ADR-012). Pure: bytes in, typed
//! values out. It opens no connection and nothing in the server calls it yet.
//!
//! Every reply is untrusted. Only titles, category numbers and names, dates, sizes and
//! counts come out: never a link, an identifier or any text of an error.

use std::{collections::HashSet, fmt};

use roxmltree::{Document, Node, ParsingOptions};

/// Larger replies are refused before anything reads them.
pub const MAX_BYTES: usize = 2 * 1024 * 1024;
// Two costs inside the parser are bounded before it starts. Its duplicate check grows with
// the square of the attributes on one element; counting `=` bounds those.
const MAX_EQUALS: usize = 10_000;
// An element that declares a namespace copies every one it inherits, so declarations on
// one element times declaring children could take hundreds of megabytes.
const MAX_DECLARATIONS: usize = 512;
const MAX_NODES: u32 = 20_000;
const MAX_DEPTH: usize = 16;
pub const MAX_RELEASES: usize = 100;
const MAX_EXTENSIONS: usize = 128;
const MAX_CATEGORIES: usize = 200;
const MAX_ITEM_CATEGORIES: usize = 32;
const MAX_TITLE: usize = 512;
const MAX_NAME: usize = 100;
const MAX_IDENTIFIER: usize = 1024;
const EXTENSIONS: &str = "http://torznab.com/schemas/2015/feed";
/// Usenet indexers say the same things under this name.
const NEWZNAB: &str = "http://www.newznab.com/DTD/2010/feeds/attributes/";

/// Why a reply was not used. Holds nothing from the reply except an error's number.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParseError {
    TooLarge,
    /// Not UTF-8, or declared as something else.
    Encoding,
    DocumentType,
    /// Not one complete, well-formed document.
    Malformed,
    TooComplex,
    /// Well-formed, but not the reply that was asked for.
    Unexpected,
    /// The indexer answered with an error.
    Indexer(Option<u16>),
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLarge => f.write_str("the reply is too large"),
            Self::Encoding => f.write_str("the reply is not UTF-8"),
            Self::DocumentType => f.write_str("the reply declares a document type"),
            Self::Malformed => f.write_str("the reply is not complete, well-formed XML"),
            Self::TooComplex => f.write_str("the reply is too complex"),
            Self::Unexpected => f.write_str("the reply is not what was asked for"),
            Self::Indexer(Some(code)) => write!(f, "the indexer reported error {code}"),
            Self::Indexer(None) => f.write_str("the indexer reported an error"),
        }
    }
}

impl std::error::Error for ParseError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Capabilities {
    /// Most results one search may ask for, when the indexer says.
    pub limit_max: Option<u32>,
    /// Never above `limit_max`.
    pub limit_default: Option<u32>,
    /// Whether it offers a search by free text.
    pub text_search: bool,
    pub categories: Vec<Category>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Category {
    pub id: u32,
    pub name: String,
    pub subcategories: Vec<(u32, String)>,
}

/// One result. `None` means the indexer did not say, or said nothing usable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    pub title: String,
    pub categories: Vec<u32>,
    /// Seconds since 1970, UTC.
    pub published: Option<i64>,
    pub size: Option<u64>,
    pub seeders: Option<u32>,
    pub leechers: Option<u32>,
    pub peers: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Results {
    pub releases: Vec<Release>,
    /// Items left out for having no title that may be shown.
    pub unusable: usize,
    /// Whether more items followed the limit.
    pub truncated: bool,
}

pub fn capabilities(reply: &[u8]) -> Result<Capabilities, ParseError> {
    let document = document(reply)?;
    let root = envelope(&document, "caps")?;

    let limits = child(root, "limits");
    let limit = |name| {
        limits
            .and_then(|node| number(node.attribute(name)?))
            .filter(|&limit: &u32| limit > 0)
    };
    let limit_max = limit("max");
    let limit_default = limit("default").map(|value| limit_max.map_or(value, |max| value.min(max)));

    let text_search = child(root, "searching")
        .and_then(|node| child(node, "search"))
        .is_some_and(|node| {
            node.attribute("available") == Some("yes")
                && node
                    .attribute("supportedParams")
                    .is_none_or(|list| list.split(',').any(|one| one.trim() == "q"))
        });

    let mut categories = Vec::new();
    let mut seen = 0;
    let listed = child(root, "categories").into_iter();
    for node in listed.flat_map(|list| children(list, "category")) {
        let mut subcategories = Vec::new();
        for sub in children(node, "subcat") {
            seen += 1;
            subcategories.extend(named(sub));
        }
        seen += 1;
        if seen > MAX_CATEGORIES {
            return Err(ParseError::TooComplex);
        }
        if let Some((id, name)) = named(node) {
            categories.push(Category {
                id,
                name,
                subcategories,
            });
        }
    }

    Ok(Capabilities {
        limit_max,
        limit_default,
        text_search,
        categories,
    })
}

pub fn results(reply: &[u8]) -> Result<Results, ParseError> {
    let document = document(reply)?;
    let root = envelope(&document, "rss")?;
    let mut channels = children(root, "channel");
    let (Some(channel), None) = (channels.next(), channels.next()) else {
        return Err(ParseError::Unexpected);
    };

    let mut found = Results {
        releases: Vec::new(),
        unusable: 0,
        truncated: false,
    };
    // Held only while this reply is read; identifiers are never returned.
    let mut identifiers = HashSet::new();
    for (index, item) in children(channel, "item").enumerate() {
        if index == MAX_RELEASES {
            found.truncated = true;
            break;
        }
        let identifier = child(item, "guid")
            .map(text)
            .filter(|id| !id.is_empty() && id.len() <= MAX_IDENTIFIER);
        if identifier.is_some_and(|id| !identifiers.insert(id)) {
            continue;
        }
        match release(item)? {
            Some(release) => found.releases.push(release),
            None => found.unusable += 1,
        }
    }
    Ok(found)
}

fn release(item: Node<'_, '_>) -> Result<Option<Release>, ParseError> {
    let mut release = Release {
        title: String::new(),
        categories: Vec::new(),
        published: child(item, "pubDate").and_then(|node| date(&text(node))),
        size: None,
        seeders: None,
        leechers: None,
        peers: None,
    };
    let extensions = item.children().filter(|node| {
        node.has_tag_name((EXTENSIONS, "attr")) || node.has_tag_name((NEWZNAB, "attr"))
    });
    for (index, node) in extensions.enumerate() {
        if index == MAX_EXTENSIONS {
            return Err(ParseError::TooComplex);
        }
        let Some(value) = node.attribute("value") else {
            continue;
        };
        // The first usable value wins. Unknown names are skipped.
        match node.attribute("name") {
            Some("size") => release.size = release.size.or_else(|| number(value)),
            Some("seeders") => release.seeders = release.seeders.or_else(|| number(value)),
            Some("leechers") => release.leechers = release.leechers.or_else(|| number(value)),
            Some("peers") => release.peers = release.peers.or_else(|| number(value)),
            Some("category") => {
                if let Some(id) = number(value)
                    && !release.categories.contains(&id)
                    && release.categories.len() < MAX_ITEM_CATEGORIES
                {
                    release.categories.push(id);
                }
            }
            _ => {}
        }
    }
    // The feed's own size, where no attribute gave one.
    release.size = release.size.or_else(|| {
        child(item, "size")
            .and_then(|node| number(text(node).trim()))
            .or_else(|| {
                child(item, "enclosure")
                    .and_then(|node| node.attribute("length"))
                    .and_then(number)
                    .filter(|&length| length > 0)
            })
    });
    let title = child(item, "title").and_then(|node| shown(&text(node), MAX_TITLE));
    Ok(title.map(|title| Release { title, ..release }))
}

/// Parses one bounded document.
fn document(reply: &[u8]) -> Result<Document<'_>, ParseError> {
    if reply.len() > MAX_BYTES {
        return Err(ParseError::TooLarge);
    }
    let text = std::str::from_utf8(reply).map_err(|_| ParseError::Encoding)?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    if declared_encoding(text).is_some_and(|name| !name.eq_ignore_ascii_case("utf-8")) {
        return Err(ParseError::Encoding);
    }
    if text.bytes().filter(|&byte| byte == b'=').count() > MAX_EQUALS
        || text.match_indices("xmlns").nth(MAX_DECLARATIONS).is_some()
    {
        return Err(ParseError::TooComplex);
    }
    let options = ParsingOptions {
        allow_dtd: false,
        nodes_limit: MAX_NODES,
        ..ParsingOptions::default()
    };
    let document = Document::parse_with_options(text, options).map_err(|error| match error {
        roxmltree::Error::DtdDetected => ParseError::DocumentType,
        roxmltree::Error::NodesLimitReached | roxmltree::Error::AttributesLimitReached => {
            ParseError::TooComplex
        }
        _ => ParseError::Malformed,
    })?;

    let mut open = vec![(document.root(), 0)];
    while let Some((node, depth)) = open.pop() {
        if depth > MAX_DEPTH {
            return Err(ParseError::TooComplex);
        }
        open.extend(node.children().map(|child| (child, depth + 1)));
    }
    Ok(document)
}

/// The encoding named by the XML declaration, if there is one that names it.
fn declared_encoding(text: &str) -> Option<&str> {
    let after = text.strip_prefix("<?xml")?;
    // `<?xml-stylesheet ..?>` and the like are ordinary instructions, not the declaration.
    if !after.starts_with([' ', '\t', '\r', '\n']) {
        return None;
    }
    let declaration = after.split_once("?>")?.0;
    let value = declaration.split_once("encoding")?.1;
    let value = value.trim_start().strip_prefix('=')?.trim_start();
    let quote = value.chars().next()?;
    value.get(1..)?.split(quote).next()
}

/// The root, if it is the one asked for. An error reply is recognised for either call.
fn envelope<'a, 'input>(
    document: &'a Document<'input>,
    expected: &str,
) -> Result<Node<'a, 'input>, ParseError> {
    let root = document.root_element();
    if is(root, "error") {
        let code = root.attribute("code").and_then(number::<u16>);
        return Err(ParseError::Indexer(code.filter(|code| *code <= 999)));
    }
    is(root, expected)
        .then_some(root)
        .ok_or(ParseError::Unexpected)
}

/// An element of this name outside any namespace.
fn is(node: Node<'_, '_>, name: &str) -> bool {
    node.is_element() && node.tag_name().namespace().is_none() && node.tag_name().name() == name
}

fn children<'a, 'input: 'a>(
    node: Node<'a, 'input>,
    name: &'static str,
) -> impl Iterator<Item = Node<'a, 'input>> {
    node.children().filter(move |child| is(*child, name))
}

fn child<'a, 'input: 'a>(node: Node<'a, 'input>, name: &'static str) -> Option<Node<'a, 'input>> {
    children(node, name).next()
}

/// All the text directly inside an element.
fn text(node: Node<'_, '_>) -> String {
    node.children()
        .filter(Node::is_text)
        .filter_map(|child| child.text())
        .collect::<String>()
        .trim()
        .to_owned()
}

fn named(node: Node<'_, '_>) -> Option<(u32, String)> {
    let id = number(node.attribute("id")?)?;
    Some((id, shown(node.attribute("name")?, MAX_NAME)?))
}

/// Plain digits only, and only if the value fits.
fn number<T: std::str::FromStr>(text: &str) -> Option<T> {
    let digits = !text.is_empty() && text.len() <= 20 && text.bytes().all(|b| b.is_ascii_digit());
    digits.then(|| text.parse().ok()).flatten()
}

/// Text fit to show: one line, no control or direction-changing characters, bounded, and
/// nothing that looks like a link. This is tidiness for display, not secret redaction: a
/// key written another way passes. A client that holds a key needs its own rule.
fn shown(text: &str, limit: usize) -> Option<String> {
    let cleaned: String = text
        .chars()
        .map(|c| if c.is_whitespace() { ' ' } else { c })
        .filter(|&c| {
            !c.is_control()
                && !matches!(c, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}'
                    | '\u{2060}'..='\u{2069}' | '\u{feff}')
        })
        .collect();
    let words: Vec<_> = cleaned.split_whitespace().collect();
    let line = words.join(" ");
    let lower = line.to_ascii_lowercase();
    if lower.contains("://") || lower.contains("magnet:") || lower.contains("apikey=") {
        return None;
    }
    let line: String = line.chars().take(limit).collect();
    (!line.is_empty()).then_some(line)
}

/// The part of RFC 822 and 2822 dates read here, for years 1970 to 9999:
/// `[Day, ]D Mon YYYY HH:MM[:SS] ZONE`, with `ZONE` as `+hhmm`, `-hhmm`, `GMT`, `UT`,
/// `UTC` or `Z`, and English month names written as `Jan`. The day name is not checked.
/// Two-digit years, other zone names, comments and anything else are left unknown.
fn date(text: &str) -> Option<i64> {
    if text.len() > 40 {
        return None;
    }
    let text = text.split_once(", ").map_or(text, |(_, rest)| rest);
    let mut parts = text.split_ascii_whitespace();
    let day: i64 = number(parts.next()?)?;
    let month = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let name = parts.next()?;
    let month = month.iter().position(|one| *one == name)? as i64 + 1;
    let year: i64 = number(parts.next()?)?;
    let mut clock = parts.next()?.split(':');
    let hour: i64 = number(clock.next()?)?;
    let minute: i64 = number(clock.next()?)?;
    let second: i64 = clock.next().map_or(Some(0), number)?;
    let zone = parts.next()?;
    let offset = match zone {
        "GMT" | "UT" | "UTC" | "Z" => 0,
        _ => {
            let (sign, digits) = match zone.split_at_checked(1)? {
                ("+", digits) => (1, digits),
                ("-", digits) => (-1, digits),
                _ => return None,
            };
            let value: i64 = number(digits).filter(|_| digits.len() == 4)?;
            let (hours, minutes) = (value / 100, value % 100);
            if hours > 23 || minutes > 59 {
                return None;
            }
            sign * (hours * 3600 + minutes * 60)
        }
    };
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let length = match month {
        2 => 28 + i64::from(leap),
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    };
    let more = clock.next().is_some() || parts.next().is_some();
    if more || !(1970..=9999).contains(&year) || day < 1 || day > length {
        return None;
    }
    if hour > 23 || minute > 59 || second > 60 {
        return None;
    }
    // Days since 1970, counting years from March so that the leap day comes last.
    let y = year - i64::from(month <= 2);
    let of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let days = y * 365 + y / 4 - y / 100 + y / 400 + of_year - 719_468;
    Some(days * 86_400 + hour * 3600 + minute * 60 + second - offset)
}

#[cfg(test)]
#[path = "torznab_tests.rs"]
mod tests;
