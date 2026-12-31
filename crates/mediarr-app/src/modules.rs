//! The capabilities Mediarr is planned to offer, from section 2 of the specification.
//!
//! This is a description only. Nothing here enables, configures or runs a module, and the
//! catalog deliberately records no dependencies between modules.

use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// Specified, with no implementation.
    Planned,
}

impl Status {
    pub fn label(self) -> &'static str {
        match self {
            Self::Planned => "planned",
        }
    }

    pub fn is_available(self) -> bool {
        match self {
            Self::Planned => false,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Module {
    /// Permanent. Never rename or reuse one.
    pub id: &'static str,
    pub name: &'static str,
    /// What the module is meant to do, including choices it is meant to offer.
    pub planned_scope: &'static str,
    pub status: Status,
}

const fn planned(id: &'static str, name: &'static str, planned_scope: &'static str) -> Module {
    Module {
        id,
        name,
        planned_scope,
        status: Status::Planned,
    }
}

/// The module the development search fixture stands in for. In the catalog it stays
/// planned: a test server is not indexer support (ADR-014).
pub const SEARCH_FIXTURE_MODULE: &str = "indexers";

pub const CATALOG: &[Module] = &[
    planned(
        "movies",
        "Movies",
        "Native movie management, including anime films",
    ),
    planned(
        "television",
        "Television",
        "Native series and episode management, including anime numbering",
    ),
    planned(
        "shoko",
        "Shoko library provider",
        "Observe Shoko and acquire missing media, never managing its files",
    ),
    planned("music", "Music", "Artists, albums, releases and tracks"),
    planned(
        "books",
        "Books",
        "Authors, works and editions; ebooks and audiobooks",
    ),
    planned(
        "indexers",
        "Indexers",
        "Native indexer management, or an external Prowlarr",
    ),
    planned(
        "subtitles",
        "Subtitles",
        "Native subtitle workflows, or an external subtitle service",
    ),
    planned(
        "quality-sync",
        "Quality synchronisation",
        "Versioned quality and custom format rules with preview and sync",
    ),
    planned(
        "requests",
        "Discovery and requests",
        "A built-in restricted request portal, or a compatible external client",
    ),
];

/// The catalog as text for the command line.
pub struct Listing;

impl fmt::Display for Listing {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let available = CATALOG
            .iter()
            .filter(|module| module.status.is_available())
            .count();
        writeln!(
            f,
            "{available} of {} modules are available. A planned module does nothing yet.\n",
            CATALOG.len()
        )?;
        writeln!(f, "{:<14}{:<9}PLANNED SCOPE", "ID", "STATUS")?;
        for module in CATALOG {
            writeln!(
                f,
                "{:<14}{:<9}{}: {}",
                module.id,
                module.status.label(),
                module.name,
                module.planned_scope
            )?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn ids_are_unique_and_well_formed() {
        let ids: HashSet<_> = CATALOG.iter().map(|module| module.id).collect();
        assert_eq!(ids.len(), CATALOG.len());
        for id in ids {
            assert!(!id.is_empty() && id.len() < 14, "{id}");
            assert!(
                id.bytes().all(|b| b.is_ascii_lowercase() || b == b'-'),
                "{id}"
            );
        }
    }

    /// Changing this list breaks anything that stored an ID. Add to it; do not edit it.
    #[test]
    fn ids_are_stable() {
        let ids: Vec<_> = CATALOG.iter().map(|module| module.id).collect();
        assert_eq!(
            ids,
            [
                "movies",
                "television",
                "shoko",
                "music",
                "books",
                "indexers",
                "subtitles",
                "quality-sync",
                "requests",
            ]
        );
    }

    #[test]
    fn nothing_is_reported_as_available() {
        for module in CATALOG {
            assert_eq!(module.status, Status::Planned, "{}", module.id);
            assert!(!module.status.is_available(), "{}", module.id);
        }
        let listing = Listing.to_string();
        assert!(
            listing.starts_with("0 of 9 modules are available."),
            "{listing}"
        );
        for module in CATALOG {
            let row = listing
                .lines()
                .find(|line| line.split_whitespace().next() == Some(module.id))
                .unwrap();
            assert_eq!(row.split_whitespace().nth(1), Some("planned"), "{row}");
        }
    }
}
