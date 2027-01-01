//! Reads the two things that may be handed to a download client (ADR-020): a magnet link
//! and a `.torrent` file. Both are rebuilt from the few parts that are wanted, so that no
//! web seed, peer or file address in them reaches the client.

use sha1::{Digest, Sha1};

/// A torrent's identity: the SHA-1 of its `info` dictionary.
pub type Hash = [u8; 20];

pub const MAX_TORRENT: usize = 4 * 1024 * 1024;
const MAX_MAGNET: usize = 8 * 1024;
const MAX_TRACKERS: usize = 30;
const MAX_URL: usize = 512;
const MAX_DEPTH: usize = 12;
const MAX_ITEMS: usize = 200_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    /// Not a magnet or torrent that can be read.
    Invalid,
    /// A kind that is not handed on: version 2 or hybrid, web seeds, unsafe file names.
    Unsupported,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Prepared {
    pub hash: Hash,
    pub payload: Payload,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Payload {
    Magnet(String),
    File(Vec<u8>),
}

pub fn hex(hash: &Hash) -> String {
    hash.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn tracker(url: &str) -> bool {
    url.len() <= MAX_URL
        && url.bytes().all(|byte| byte.is_ascii_graphic())
        && ["http://", "https://", "udp://"]
            .iter()
            .any(|scheme| url.starts_with(scheme))
}

fn decoded(text: &str) -> Option<String> {
    let mut bytes = Vec::with_capacity(text.len());
    let mut rest = text.bytes();
    while let Some(byte) = rest.next() {
        bytes.push(match byte {
            b'+' => b' ',
            b'%' => {
                let digit = |byte: u8| char::from(byte).to_digit(16);
                let (high, low) = (digit(rest.next()?)?, digit(rest.next()?)?);
                u8::try_from(high * 16 + low).ok()?
            }
            other => other,
        });
    }
    String::from_utf8(bytes).ok()
}

fn encoded(text: &str) -> String {
    text.bytes()
        .map(|byte| {
            if byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte) {
                char::from(byte).to_string()
            } else {
                format!("%{byte:02X}")
            }
        })
        .collect()
}

/// 40 hexadecimal or 32 base32 characters.
fn hash_of(text: &str) -> Option<Hash> {
    let mut hash = [0; 20];
    let bytes = text.as_bytes();
    if bytes.len() == 40 {
        for (place, pair) in hash.iter_mut().zip(bytes.chunks(2)) {
            let digit = |byte: u8| char::from(byte).to_digit(16);
            *place = u8::try_from(digit(pair[0])? * 16 + digit(pair[1])?).ok()?;
        }
        return Some(hash);
    }
    if bytes.len() != 32 {
        return None;
    }
    let (mut held, mut bits, mut place) = (0u32, 0, 0);
    for byte in bytes {
        let value = match byte.to_ascii_uppercase() {
            letter @ b'A'..=b'Z' => letter - b'A',
            digit @ b'2'..=b'7' => digit - b'2' + 26,
            _ => return None,
        };
        held = (held << 5 | u32::from(value)) & 0xFFFF;
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            *hash.get_mut(place)? = u8::try_from(held >> bits & 0xFF).ok()?;
            place += 1;
        }
    }
    Some(hash)
}

/// The magnet again with its hash, name and web or UDP trackers only.
pub fn magnet(text: &str) -> Result<Prepared, Error> {
    let query = text.strip_prefix("magnet:?").ok_or(Error::Invalid)?;
    if text.len() > MAX_MAGNET || !text.bytes().all(|byte| byte.is_ascii_graphic()) {
        return Err(Error::Invalid);
    }
    let (mut hash, mut name, mut trackers) = (None, None, Vec::new());
    for part in query.split('&').filter(|part| !part.is_empty()) {
        let (key, value) = part.split_once('=').ok_or(Error::Invalid)?;
        let value = decoded(value).ok_or(Error::Invalid)?;
        match key.to_ascii_lowercase().as_str() {
            "xt" => {
                // A second hash, or a version 2 one, is not handed on.
                let found = value.strip_prefix("urn:btih:").ok_or(Error::Unsupported)?;
                if hash
                    .replace(hash_of(found).ok_or(Error::Invalid)?)
                    .is_some()
                {
                    return Err(Error::Unsupported);
                }
            }
            "dn" => name = Some(value),
            key if key == "tr" || key.starts_with("tr.") => {
                if tracker(&value) && trackers.len() < MAX_TRACKERS {
                    trackers.push(value);
                }
            }
            // Addresses of files, web seeds and peers.
            "xs" | "as" | "ws" | "mt" | "x.pe" => return Err(Error::Unsupported),
            _ => {}
        }
    }
    let hash = hash.ok_or(Error::Invalid)?;
    let mut rebuilt = format!("magnet:?xt=urn:btih:{}", hex(&hash));
    if let Some(name) = name {
        let name: String = name.chars().filter(|c| !c.is_control()).take(200).collect();
        rebuilt.push_str("&dn=");
        rebuilt.push_str(&encoded(&name));
    }
    for tracker in trackers {
        rebuilt.push_str("&tr=");
        rebuilt.push_str(&encoded(&tracker));
    }
    Ok(Prepared {
        hash,
        payload: Payload::Magnet(rebuilt),
    })
}

enum Value<'a> {
    Number(i64),
    Bytes(&'a [u8]),
    List(Vec<Value<'a>>),
    /// Each entry with the bytes its value was written as.
    Dictionary(Vec<(&'a [u8], Value<'a>, &'a [u8])>),
}

impl<'a> Value<'a> {
    fn get(&self, key: &str) -> Option<&Value<'a>> {
        match self {
            Self::Dictionary(entries) => entries
                .iter()
                .find(|(found, _, _)| *found == key.as_bytes())
                .map(|(_, value, _)| value),
            _ => None,
        }
    }

    fn text(&self) -> Option<&'a str> {
        match self {
            Self::Bytes(bytes) => std::str::from_utf8(bytes).ok(),
            _ => None,
        }
    }
}

struct Reader<'a> {
    data: &'a [u8],
    at: usize,
    items: usize,
}

impl<'a> Reader<'a> {
    fn next(&mut self) -> Option<u8> {
        self.data.get(self.at).copied()
    }

    /// Digits up to `end`, without leading zeros.
    fn number(&mut self, end: u8) -> Option<i64> {
        let left = self.data.get(self.at..)?;
        let length = left.iter().take(20).position(|byte| *byte == end)?;
        let text = std::str::from_utf8(&left[..length]).ok()?;
        let digits = text.strip_prefix('-').unwrap_or(text);
        if digits.is_empty()
            || !digits.bytes().all(|byte| byte.is_ascii_digit())
            || (digits.len() > 1 && digits.starts_with('0'))
        {
            return None;
        }
        self.at += length + 1;
        text.parse().ok()
    }

    fn bytes(&mut self) -> Option<&'a [u8]> {
        let length = usize::try_from(self.number(b':')?).ok()?;
        let end = self.at.checked_add(length)?;
        let found = self.data.get(self.at..end)?;
        self.at = end;
        Some(found)
    }

    fn value(&mut self, depth: usize) -> Option<Value<'a>> {
        self.items += 1;
        if depth > MAX_DEPTH || self.items > MAX_ITEMS {
            return None;
        }
        match self.next()? {
            b'i' => {
                self.at += 1;
                self.number(b'e').map(Value::Number)
            }
            b'l' => {
                self.at += 1;
                let mut list = Vec::new();
                while self.next()? != b'e' {
                    list.push(self.value(depth + 1)?);
                }
                self.at += 1;
                Some(Value::List(list))
            }
            b'd' => {
                self.at += 1;
                let mut entries: Vec<(&[u8], Value<'a>, &[u8])> = Vec::new();
                while self.next()? != b'e' {
                    let key = self.bytes()?;
                    // Sorted and unrepeated, so that every reader sees the same one.
                    if entries.last().is_some_and(|(last, _, _)| *last >= key) {
                        return None;
                    }
                    let start = self.at;
                    let value = self.value(depth + 1)?;
                    entries.push((key, value, &self.data[start..self.at]));
                }
                self.at += 1;
                Some(Value::Dictionary(entries))
            }
            b'0'..=b'9' => self.bytes().map(Value::Bytes),
            _ => None,
        }
    }
}

/// One part of a file's path: nothing that leaves the folder it is put in.
fn name(value: &Value<'_>) -> bool {
    value.text().is_some_and(|part| {
        !matches!(part, "" | "." | "..")
            && part.len() <= 255
            && !part.contains(['/', '\\', '\0', ':'])
            && !part.chars().any(char::is_control)
    })
}

fn safe(info: &Value<'_>) -> Result<(), Error> {
    if info.get("meta version").is_some() || info.get("symlink path").is_some() {
        return Err(Error::Unsupported);
    }
    let pieces = match info.get("pieces") {
        Some(Value::Bytes(pieces)) => pieces.len(),
        _ => return Err(Error::Invalid),
    };
    if pieces == 0
        || pieces % 20 != 0
        || !matches!(info.get("piece length"), Some(Value::Number(length)) if *length > 0)
    {
        return Err(Error::Invalid);
    }
    if !info.get("name").is_some_and(name) {
        return Err(Error::Unsupported);
    }
    let linked = |value: &Value<'_>| {
        value.get("symlink path").is_some()
            || value
                .get("attr")
                .and_then(Value::text)
                .is_some_and(|attr| attr.contains('l'))
    };
    if linked(info) {
        return Err(Error::Unsupported);
    }
    match (info.get("length"), info.get("files")) {
        (Some(Value::Number(length)), None) if *length >= 0 => Ok(()),
        (None, Some(Value::List(files))) if !files.is_empty() => {
            for file in files {
                let path = match file.get("path") {
                    Some(Value::List(path)) if !path.is_empty() => path,
                    _ => return Err(Error::Invalid),
                };
                if linked(file) || !path.iter().all(name) {
                    return Err(Error::Unsupported);
                }
                if !matches!(file.get("length"), Some(Value::Number(length)) if *length >= 0) {
                    return Err(Error::Invalid);
                }
            }
            Ok(())
        }
        _ => Err(Error::Invalid),
    }
}

/// The file again with its trackers and `info` only, the latter byte for byte.
pub fn file(data: &[u8]) -> Result<Prepared, Error> {
    if data.len() > MAX_TORRENT {
        return Err(Error::Invalid);
    }
    let mut reader = Reader {
        data,
        at: 0,
        items: 0,
    };
    let root = reader.value(0).ok_or(Error::Invalid)?;
    if reader.at != data.len() {
        return Err(Error::Invalid);
    }
    let Value::Dictionary(entries) = &root else {
        return Err(Error::Invalid);
    };
    let (_, info, raw) = entries
        .iter()
        .find(|(key, _, _)| *key == b"info")
        .ok_or(Error::Invalid)?;
    safe(info)?;
    let mut trackers: Vec<&str> = Vec::new();
    let listed = match root.get("announce-list") {
        Some(Value::List(tiers)) => tiers.as_slice(),
        _ => &[],
    };
    let listed = listed.iter().flat_map(|tier| match tier {
        Value::List(tier) => tier.as_slice(),
        _ => &[],
    });
    for found in root.get("announce").into_iter().chain(listed) {
        if let Some(url) = found.text()
            && tracker(url)
            && trackers.len() < MAX_TRACKERS
            && !trackers.contains(&url)
        {
            trackers.push(url);
        }
    }
    let mut rebuilt = b"d".to_vec();
    let text = |rebuilt: &mut Vec<u8>, value: &str| {
        rebuilt.extend_from_slice(format!("{}:{value}", value.len()).as_bytes());
    };
    if let Some(first) = trackers.first() {
        text(&mut rebuilt, "announce");
        text(&mut rebuilt, first);
        text(&mut rebuilt, "announce-list");
        rebuilt.push(b'l');
        for url in &trackers {
            rebuilt.push(b'l');
            text(&mut rebuilt, url);
            rebuilt.push(b'e');
        }
        rebuilt.push(b'e');
    }
    text(&mut rebuilt, "info");
    rebuilt.extend_from_slice(raw);
    rebuilt.push(b'e');
    Ok(Prepared {
        hash: Sha1::digest(raw).into(),
        payload: Payload::File(rebuilt),
    })
}

#[cfg(test)]
#[path = "torrent_tests.rs"]
mod tests;
