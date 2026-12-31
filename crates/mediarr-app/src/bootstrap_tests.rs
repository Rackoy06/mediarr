//! Parsing is tested everywhere; the file rules only mean something on Linux. Switching
//! from root needs a real container and is tested there.

use std::ffi::OsString;

use super::*;

const TABLE: &str = "\
22 1 8:1 / / rw,relatime - overlay overlay rw\n\
40 22 8:1 /var/lib/docker/volumes/trial/_data /config rw,relatime master:1 - ext4 /dev/sda1 rw\n\
41 22 0:50 / /memory rw - tmpfs tmpfs rw\n\
42 22 8:1 /x /configuration rw - xfs /dev/sdb1 rw\n\
43 40 0:51 / /config/inner rw - tmpfs tmpfs rw\n";

#[test]
fn only_an_exact_mount_point_counts() {
    assert_eq!(filesystem_at(TABLE, "/config"), Some("ext4"));
    assert_eq!(filesystem_at(TABLE, "/memory"), Some("tmpfs"));
    assert_eq!(filesystem_at(TABLE, "/conf"), None);
    assert_eq!(filesystem_at(TABLE, "/var/lib/docker"), None);
    assert_eq!(filesystem_at("", "/config"), None);
    assert_eq!(filesystem_at("40 22 8:1 / /config rw", "/config"), None);
}

#[test]
fn a_later_mount_covers_an_earlier_one() {
    let table = format!("{TABLE}44 40 0:52 / /config rw - tmpfs tmpfs rw\n");
    assert_eq!(filesystem_at(&table, "/config"), Some("tmpfs"));
}

#[test]
fn ids_are_positive_numbers_other_than_root() {
    let parse = |value: &str| parse_id("PUID", Some(OsString::from(value)));
    assert_eq!(parse_id("PUID", None).unwrap(), None);
    assert_eq!(parse("").unwrap(), None);
    assert_eq!(parse("568").unwrap(), Some(568));
    assert_eq!(parse("4294967294").unwrap(), Some(4_294_967_294));
    for wrong in [
        "0",
        "00",
        "-1",
        "+5",
        " 5",
        "5 ",
        "568:568",
        "abc",
        "4294967295",
        "4294967296",
    ] {
        assert!(
            matches!(parse(wrong), Err(BootstrapError::InvalidId("PUID"))),
            "{wrong}"
        );
    }
}

#[test]
fn nothing_of_root_may_remain() {
    let good = "Name:\tmediarr\nUid:\t568\t568\t568\t568\nGid:\t569\t569\t569\t569\n\
                Groups:\t \nCapInh:\t0000000000000000\nCapPrm:\t0000000000000000\n\
                CapEff:\t0000000000000000\nCapBnd:\t00000000a80425fb\nCapAmb:\t0000000000000000\n";
    assert!(is_only(good, 568, 569));
    assert!(is_only(
        &good.replace("Groups:\t ", "Groups:\t569 "),
        568,
        569
    ));
    for (from, to) in [
        ("Uid:\t568\t568\t568\t568", "Uid:\t568\t568\t0\t568"),
        ("Gid:\t569\t569\t569\t569", "Gid:\t0\t569\t569\t569"),
        ("Groups:\t ", "Groups:\t0 "),
        ("Groups:\t ", "Groups:\t569 999 "),
        ("CapPrm:\t0000000000000000", "CapPrm:\t0000000000000001"),
        ("CapEff:\t0000000000000000\n", ""),
    ] {
        assert!(!is_only(&good.replace(from, to), 568, 569), "{to}");
    }
    assert!(!is_only("", 568, 569));
}

#[cfg(target_os = "linux")]
mod linux {
    use std::{collections::BTreeMap, fs, os::unix::fs::symlink, path::Path};

    use super::super::*;

    fn contents(directory: &Path) -> BTreeMap<String, u64> {
        fs::read_dir(directory)
            .unwrap()
            .map(|entry| {
                let entry = entry.unwrap();
                (
                    entry.file_name().to_string_lossy().into_owned(),
                    fs::symlink_metadata(entry.path()).unwrap().len(),
                )
            })
            .collect()
    }

    fn refused(directory: &Path) -> BootstrapError {
        let before = contents(directory);
        let error = prepare_mounted(directory).unwrap_err();
        assert_eq!(contents(directory), before, "{error}");
        error
    }

    #[test]
    fn an_empty_directory_gets_one_database() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path();

        assert_eq!(prepare_mounted(path).unwrap(), Outcome::Created);
        assert!(storage::open(path).is_ok());
        assert_eq!(prepare_mounted(path).unwrap(), Outcome::InUse);

        // A lost database is not a new installation. A clean stop leaves only the lock.
        fs::remove_file(path.join(storage::DATABASE_FILE)).unwrap();
        for name in contents(path)
            .keys()
            .filter(|name| *name != storage::LOCK_FILE)
        {
            fs::remove_file(path.join(name)).unwrap();
        }
        assert_eq!(contents(path).len(), 1);
        assert!(matches!(refused(path), BootstrapError::Unexpected));
    }

    #[test]
    fn anything_in_the_directory_is_left_alone() {
        for name in [
            "movie.mkv",
            "settings.json",
            "mediarr.db-wal",
            ".inspect-1",
            "lost+found",
        ] {
            let directory = tempfile::tempdir().unwrap();
            fs::write(directory.path().join(name), b"x").unwrap();
            assert!(
                matches!(refused(directory.path()), BootstrapError::Unexpected),
                "{name}"
            );
        }

        let directory = tempfile::tempdir().unwrap();
        fs::create_dir(directory.path().join(storage::BACKUP_DIR)).unwrap();
        assert!(matches!(
            refused(directory.path()),
            BootstrapError::Unexpected
        ));
    }

    #[test]
    fn a_lock_file_already_there_is_never_a_first_start() {
        // As an earlier build or an interrupted start leaves it, and as a link.
        let directory = tempfile::tempdir().unwrap();
        let lock = directory.path().join(storage::LOCK_FILE);
        fs::write(&lock, b"").unwrap();
        assert!(matches!(
            refused(directory.path()),
            BootstrapError::Unexpected
        ));
        assert!(matches!(
            init_empty(directory.path()),
            Err(BootstrapError::Unexpected)
        ));

        fs::remove_file(&lock).unwrap();
        symlink("/dev/null", &lock).unwrap();
        assert!(matches!(
            refused(directory.path()),
            BootstrapError::Unexpected
        ));
    }

    #[test]
    fn only_the_start_that_makes_the_lock_goes_on() {
        let directory = tempfile::tempdir().unwrap();
        let held = storage::create_lock(directory.path()).unwrap();
        assert!(matches!(
            storage::create_lock(directory.path()),
            Err(StorageError::InUse)
        ));
        assert!(matches!(
            refused(directory.path()),
            BootstrapError::Unexpected
        ));
        drop(held);
        // Released, but still there.
        assert!(matches!(
            refused(directory.path()),
            BootstrapError::Unexpected
        ));
    }

    #[test]
    fn starts_at_the_same_moment_make_one_database() {
        for _ in 0..20 {
            let directory = tempfile::tempdir().unwrap();
            let gate = std::sync::Barrier::new(4);
            let created = std::thread::scope(|scope| {
                let starts: Vec<_> = (0..4)
                    .map(|_| {
                        scope.spawn(|| {
                            gate.wait();
                            prepare_mounted(directory.path())
                        })
                    })
                    .collect();
                starts
                    .into_iter()
                    .filter_map(|start| start.join().unwrap().ok())
                    .filter(|outcome| *outcome == Outcome::Created)
                    .count()
            });
            assert_eq!(created, 1);
            assert!(storage::open(directory.path()).is_ok());
        }
    }

    #[test]
    fn explicit_init_in_the_image_refuses_other_files() {
        let directory = tempfile::tempdir().unwrap();
        fs::write(directory.path().join("movie.mkv"), b"x").unwrap();
        let before = contents(directory.path());
        assert!(matches!(
            init_empty(directory.path()),
            Err(BootstrapError::Unexpected)
        ));
        assert_eq!(contents(directory.path()), before);

        fs::remove_file(directory.path().join("movie.mkv")).unwrap();
        init_empty(directory.path()).unwrap();
        assert!(matches!(
            init_empty(directory.path()),
            Err(BootstrapError::Storage(StorageError::AlreadyExists(_)))
        ));
    }

    #[test]
    fn only_the_image_directory_is_accepted() {
        let directory = tempfile::tempdir().unwrap();
        assert!(matches!(
            prepare(directory.path()),
            Err(BootstrapError::OtherDirectory)
        ));
    }
}
