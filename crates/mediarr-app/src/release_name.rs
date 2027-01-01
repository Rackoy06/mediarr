//! Whether a release is, without doubt, the film or episode wanted (ADR-022). Anything
//! unclear is no match.

/// Sources never taken: filmed in a cinema, or copies sent out before release.
const REFUSED: [&str; 16] = [
    "cam",
    "camrip",
    "hdcam",
    "hqcam",
    "ts",
    "hdts",
    "telesync",
    "tsrip",
    "tc",
    "hdtc",
    "telecine",
    "scr",
    "screener",
    "dvdscr",
    "bdscr",
    "workprint",
];
const HEIGHTS: [(&str, u32); 5] = [
    ("2160p", 2160),
    ("4k", 2160),
    ("1080p", 1080),
    ("720p", 720),
    ("480p", 480),
];

#[derive(Debug, Clone, Copy)]
pub enum Wanted<'a> {
    Film {
        title: &'a str,
        year: u16,
    },
    Episode {
        title: &'a str,
        year: Option<u16>,
        season: u32,
        episode: u32,
    },
}

/// Lower-case words of letters and digits; apostrophes join, `&` reads as `and`.
fn words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .replace(['\'', '\u{2019}'], "")
        .replace('&', " and ")
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_owned)
        .collect()
}

/// `e05`, or a bare number: another episode in the same release.
fn another_episode(word: &str) -> bool {
    let digits = word.strip_prefix('e').unwrap_or(word);
    (1..=3).contains(&digits.len()) && digits.bytes().all(|byte| byte.is_ascii_digit())
}

/// The picture height of a release that is the one wanted.
pub fn matches(release: &str, wanted: Wanted<'_>) -> Option<u32> {
    let found = words(release);
    let title = words(match wanted {
        Wanted::Film { title, .. } | Wanted::Episode { title, .. } => title,
    });
    if title.is_empty() || !found.starts_with(&title) {
        return None;
    }
    let mut rest = &found[title.len()..];
    match wanted {
        Wanted::Film { year, .. } => {
            if rest.first()? != &year.to_string() {
                return None;
            }
            rest = &rest[1..];
        }
        Wanted::Episode {
            year,
            season,
            episode,
            ..
        } => {
            if year.is_some_and(|year| rest.first() == Some(&year.to_string())) {
                rest = &rest[1..];
            }
            if rest.first()? != &format!("s{season:02}e{episode:02}") {
                return None;
            }
            rest = &rest[1..];
            if rest.first().is_some_and(|word| another_episode(word)) {
                return None;
            }
        }
    }
    if rest.iter().any(|word| REFUSED.contains(&word.as_str())) {
        return None;
    }
    let mut heights = rest.iter().filter_map(|word| {
        HEIGHTS
            .iter()
            .find(|(name, _)| name == word)
            .map(|(_, height)| *height)
    });
    let height = heights.next()?;
    heights.all(|other| other == height).then_some(height)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_very_film_or_episode_is_matched() {
        let film = Wanted::Film {
            title: "Made Up: The Film",
            year: 2001,
        };
        assert_eq!(
            matches("Made.Up.The.Film.2001.1080p.WEB-DL.x264-GRP", film),
            Some(1080)
        );
        for other in [
            "Made Up The Film 2002 1080p",
            "Made Up The Film Returns 2001 1080p",
            "The Made Up The Film 2001 1080p",
            "Made Up The Film 2001",
            "Made Up The Film 2001 1080p HDCAM",
            "Made Up The Film 2001 TS 1080p",
            "Made Up The Film 2001 720p 1080p",
            "Made Up The Film 1080p",
        ] {
            assert_eq!(matches(other, film), None, "{other}");
        }
        let episode = Wanted::Episode {
            title: "Some Show",
            year: Some(2020),
            season: 2,
            episode: 3,
        };
        assert_eq!(matches("Some.Show.S02E03.720p", episode), Some(720));
        assert_eq!(
            matches("Some Show 2020 S02E03 Title 2160p", episode),
            Some(2160)
        );
        for other in [
            "Some Show S02E04 720p",
            "Some Show S02 720p",
            "Some Show S02E03E04 720p",
            "Some Show S02E03-E04 720p",
            "Some Show S02E03 04 720p",
            "Some Show UK S02E03 720p",
            "[Grp] Some Show - 15 720p",
        ] {
            assert_eq!(matches(other, episode), None, "{other}");
        }
    }
}
