//! Rules for user names and passwords, and how passwords are stored (ADR-005).
//!
//! Development only: the check for expected passwords is far smaller than a real
//! blocklist, which must be chosen before anyone can sign in.

use argon2::password_hash::{PasswordVerifier, phc::PasswordHash};
use argon2::{Algorithm, Argon2, Params, Version, password_hash::PasswordHasher};
use std::fmt;
use unicode_normalization::UnicodeNormalization;
use zeroize::Zeroizing;

/// Most bytes accepted from the terminal for one entry.
pub const MAX_INPUT_BYTES: usize = 1024;
/// Password length in code points, after normalisation.
pub const MIN_PASSWORD: usize = 15;
pub const MAX_PASSWORD: usize = 256;

/// Argon2id cost: the OWASP minimum, to be measured and tuned before a release.
pub const MEMORY_KIB: u32 = 19_456;
pub const ITERATIONS: u32 = 2;
pub const LANES: u32 = 1;
const HASH_BYTES: usize = 32;

/// Words someone might expect in a password for this product.
const EXPECTED: [&str; 4] = ["mediarr", "password", "administrator", "admin"];

/// Says which rule was broken, never what was entered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rejected {
    Username,
    TooShort,
    TooLong,
    ControlCharacter,
    Expected,
}

impl fmt::Display for Rejected {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Username => f.write_str("A user name is 3 to 32 of: a-z, 0-9, dot, _ and -."),
            Self::TooShort => write!(
                f,
                "The password needs at least {MIN_PASSWORD} characters. Spaces count."
            ),
            Self::TooLong => write!(
                f,
                "The password can be at most {MAX_PASSWORD} characters and {MAX_INPUT_BYTES} bytes."
            ),
            Self::ControlCharacter => {
                f.write_str("The password cannot contain control characters.")
            }
            Self::Expected => f.write_str("That password is too easy to guess."),
        }
    }
}

/// Returns the name as it is stored, in lower case.
pub fn username(entered: &str) -> Result<String, Rejected> {
    let valid = (3..=32).contains(&entered.len())
        && entered
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b));
    if valid {
        Ok(entered.to_ascii_lowercase())
    } else {
        Err(Rejected::Username)
    }
}

/// An entry in NFC, or `None` if it is too long to be a password.
pub fn normalised(entered: &str) -> Option<Zeroizing<String>> {
    // Bounded before normalising, which allocates.
    if entered.len() > MAX_INPUT_BYTES || entered.chars().count() > MAX_PASSWORD {
        return None;
    }
    // NFC at most triples the UTF-8 length, so the buffer is never moved and left behind.
    let mut normalised = Zeroizing::new(String::with_capacity(entered.len() * 3));
    normalised.extend(entered.nfc());
    Some(normalised)
}

/// Normalises a password to NFC and applies the rules. Nothing is trimmed or truncated.
pub fn password(entered: &str, username: &str) -> Result<Zeroizing<String>, Rejected> {
    let normalised = normalised(entered).ok_or(Rejected::TooLong)?;
    let length = normalised.chars().count();
    if normalised.chars().any(char::is_control) {
        Err(Rejected::ControlCharacter)
    } else if length < MIN_PASSWORD {
        Err(Rejected::TooShort)
    } else if length > MAX_PASSWORD || normalised.len() > MAX_INPUT_BYTES {
        Err(Rejected::TooLong)
    } else if expected(&normalised, username) {
        Err(Rejected::Expected)
    } else {
        Ok(normalised)
    }
}

/// One repeated character, counting digits, or nothing but expected words and digits.
fn expected(password: &str, username: &str) -> bool {
    let mut characters = password.chars();
    let first = characters.next();
    if characters.all(|c| Some(c) == first) {
        return true;
    }
    let plain = Zeroizing::new(
        password
            .chars()
            .filter(|c| c.is_alphanumeric())
            .flat_map(char::to_lowercase)
            .collect::<String>(),
    );
    let digits = plain.bytes().all(|b| b.is_ascii_digit());
    // A password of symbols alone has no letters or digits to judge.
    if !plain.is_empty()
        && digits
        && plain
            .as_bytes()
            .windows(2)
            .all(|pair| pair[1] == b'0' + (pair[0] - b'0' + 1) % 10)
    {
        return true;
    }
    // Whether each prefix splits into words and digits, and whether it used a word.
    let bytes = plain.as_bytes();
    let mut reached = vec![None::<bool>; bytes.len() + 1];
    reached[0] = Some(false);
    for start in 0..bytes.len() {
        let Some(used) = reached[start] else { continue };
        if bytes[start].is_ascii_digit() {
            *reached[start + 1].get_or_insert(false) |= used;
        }
        for word in EXPECTED.into_iter().chain([username]) {
            if bytes[start..].starts_with(word.as_bytes()) {
                reached[start + word.len()] = Some(true);
            }
        }
    }
    reached[bytes.len()] == Some(true)
}

fn hasher() -> Result<Argon2<'static>, argon2::Error> {
    let params = Params::new(MEMORY_KIB, ITERATIONS, LANES, Some(HASH_BYTES))?;
    Ok(Argon2::new(Algorithm::Argon2id, Version::V0x13, params))
}

/// The hashing failed, for example for lack of memory. Carries no input.
#[derive(Debug)]
pub struct HashFailed;

/// Hashes with a fresh salt from the operating system, as a PHC string.
pub fn hash(password: &str) -> Result<String, HashFailed> {
    let hash = hasher()
        .map_err(|_| HashFailed)?
        .hash_password(password.as_bytes())
        .map_err(|_| HashFailed)?;
    Ok(hash.to_string())
}

/// Whether a stored hash has exactly the form and cost [`hash`] writes. Anything else is
/// refused before it can demand its own cost.
pub fn accepted_hash(stored: &str) -> bool {
    // The one accepted form is far shorter than this.
    if stored.len() > 128 {
        return false;
    }
    let Ok(parsed) = PasswordHash::new(stored) else {
        return false;
    };
    parsed.algorithm.as_str() == "argon2id"
        && parsed.version == Some(Version::V0x13.into())
        && parsed.params.as_str() == format!("m={MEMORY_KIB},t={ITERATIONS},p={LANES}")
        && parsed.salt.is_some_and(|salt| salt.len() == 16)
        && parsed.hash.is_some_and(|hash| hash.len() == HASH_BYTES)
}

/// Whether a normalised password matches an accepted stored hash.
pub fn matches(password: &str, stored: &str) -> bool {
    if !accepted_hash(stored) {
        return false;
    }
    let Ok(parsed) = PasswordHash::new(stored) else {
        return false;
    };
    hasher().is_ok_and(|hasher| hasher.verify_password(password.as_bytes(), &parsed).is_ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOOD: &str = "correct horse battery staple";

    #[test]
    fn user_names_are_limited_ascii_and_lowercased() {
        assert_eq!(username("Sam.O_k-9").unwrap(), "sam.o_k-9");
        assert_eq!(username(&"a".repeat(32)).unwrap().len(), 32);
        for bad in [
            "",
            "ab",
            &"a".repeat(33),
            "sam smith",
            "s@m",
            "sâm",
            "sam\n",
        ] {
            assert_eq!(username(bad), Err(Rejected::Username), "{bad:?}");
        }
    }

    fn check(entered: &str) -> Result<usize, Rejected> {
        password(entered, "sam").map(|p| p.chars().count())
    }

    /// Text of a given length that is not a repeated character.
    fn varied(length: usize, alphabet: &str) -> String {
        alphabet.chars().cycle().take(length).collect()
    }

    #[test]
    fn password_length_counts_code_points_after_normalising() {
        assert_eq!(check(&varied(14, "qzvk ")), Err(Rejected::TooShort));
        assert_eq!(check(&varied(15, "qzvk ")), Ok(15));
        assert_eq!(check(&varied(256, "qzvk")), Ok(256));
        assert_eq!(check(&varied(257, "qzvk")), Err(Rejected::TooLong));
        // Four bytes each: 256 fit in the byte limit exactly.
        assert_eq!(check(&varied(256, "🦀🐙")), Ok(256));
        assert_eq!(check(&varied(15, "éàü")), Ok(15));
        // Fifteen entered code points that compose into fourteen.
        let decomposed = format!("e\u{301}{}", varied(13, "qzvk"));
        assert_eq!(check(&decomposed), Err(Rejected::TooShort));
        assert_eq!(check(&"é".repeat(600)), Err(Rejected::TooLong));
    }

    #[test]
    fn equivalent_unicode_entries_are_the_same_password() {
        let composed = password("caf\u{e9} under the sea", "sam").unwrap();
        let decomposed = password("cafe\u{301} under the sea", "sam").unwrap();
        assert_eq!(*composed, *decomposed);
        assert!(matches(&decomposed, &hash(&composed).unwrap()));
    }

    #[test]
    fn spaces_are_kept_and_control_characters_refused() {
        assert_eq!(
            *password("  padded phrase  ", "sam").unwrap(),
            "  padded phrase  "
        );
        for bad in ["tab\tinside the phrase", "escape\u{1b}inside phrase"] {
            assert_eq!(check(bad), Err(Rejected::ControlCharacter), "{bad:?}");
        }
    }

    #[test]
    fn expected_passwords_are_refused() {
        for bad in [
            "aaaaaaaaaaaaaaaa",
            "                ",
            "123456789012345",
            "mediarr mediarr mediarr",
            "Password-Password-1",
            "Administrator2026!",
            "sam-sam-sam-sam-sam",
            "admin admin 123456",
        ] {
            assert_eq!(check(bad), Err(Rejected::Expected), "{bad}");
        }
        // No composition rules: digits alone and words inside longer phrases are fine.
        for good in [
            "314159265358979",
            "my password is a long story",
            "!?#$%!?#$%!?#$%",
            GOOD,
        ] {
            assert!(check(good).is_ok(), "{good}");
        }
    }

    #[test]
    fn hashes_use_the_stated_cost_and_a_fresh_salt() {
        let first = hash(GOOD).unwrap();
        let second = hash(GOOD).unwrap();
        assert!(
            first.starts_with("$argon2id$v=19$m=19456,t=2,p=1$"),
            "{first}"
        );
        assert_ne!(first, second);
        assert!(matches(GOOD, &first) && matches(GOOD, &second));
        assert!(!matches("correct horse battery stapler", &first));
        assert!(!matches(GOOD, "not a hash"));
    }
}
