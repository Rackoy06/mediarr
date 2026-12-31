//! The mount table is read on every platform; the file rules only mean something on Linux.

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
fn init_elsewhere_keeps_a_file_with_the_markers_name() {
    for content in [b"the user's own".as_slice(), MARKER_CONTENT] {
        let directory = tempfile::tempdir().unwrap();
        let file = directory.path().join(MARKER);
        fs::write(&file, content).unwrap();

        assert!(check_mounted(directory.path()).is_ok());
        init(directory.path()).unwrap();

        assert_eq!(fs::read(&file).unwrap(), content);
        assert!(storage::open(directory.path()).is_ok());
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use std::{
        collections::BTreeMap,
        os::unix::fs::{PermissionsExt, symlink},
        path::PathBuf,
    };

    use tempfile::TempDir;

    use super::super::*;

    fn set_mode(path: &Path, mode: u32) {
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
    }

    fn write(path: PathBuf, content: &[u8]) {
        fs::write(&path, content).unwrap();
        set_mode(&path, 0o600);
    }

    /// What Docker leaves in a new named volume.
    fn new_volume() -> TempDir {
        let directory = tempfile::tempdir().unwrap();
        set_mode(directory.path(), 0o700);
        write(directory.path().join(MARKER), MARKER_CONTENT);
        directory
    }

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
    fn a_new_volume_gets_one_database() {
        let directory = new_volume();
        let path = directory.path();

        assert_eq!(prepare_mounted(path).unwrap(), Outcome::Created);
        assert!(!path.join(MARKER).exists());
        assert!(storage::open(path).is_ok());

        // A restart or a new container on the same volume.
        assert_eq!(prepare_mounted(path).unwrap(), Outcome::InUse);

        fs::remove_file(path.join(storage::DATABASE_FILE)).unwrap();
        assert!(matches!(refused(path), BootstrapError::Used));
    }

    #[test]
    fn a_directory_without_the_marker_is_never_initialised() {
        let directory = tempfile::tempdir().unwrap();
        set_mode(directory.path(), 0o700);
        assert!(matches!(refused(directory.path()), BootstrapError::Used));

        // What an interrupted first start leaves behind.
        write(directory.path().join(storage::LOCK_FILE), b"");
        fs::create_dir(directory.path().join(".inspect-1")).unwrap();
        assert!(matches!(refused(directory.path()), BootstrapError::Used));
    }

    #[test]
    fn anything_beside_the_marker_is_refused() {
        for name in [
            storage::DATABASE_FILE,
            "mediarr.db-wal",
            "settings.json",
            "notes.txt",
            ".inspect-1",
        ] {
            let directory = new_volume();
            write(directory.path().join(name), b"x");
            assert!(
                matches!(refused(directory.path()), BootstrapError::Unexpected),
                "{name}"
            );
        }

        for name in [storage::BACKUP_DIR, "lost+found"] {
            let directory = new_volume();
            fs::create_dir(directory.path().join(name)).unwrap();
            assert!(
                matches!(refused(directory.path()), BootstrapError::Unexpected),
                "{name}"
            );
        }

        // A lock file that is not the empty one Mediarr makes.
        let directory = new_volume();
        write(directory.path().join(storage::LOCK_FILE), b"x");
        assert!(matches!(
            refused(directory.path()),
            BootstrapError::Unexpected
        ));
    }

    #[test]
    fn an_unused_lock_file_does_not_stop_a_retry() {
        let directory = new_volume();
        write(directory.path().join(storage::LOCK_FILE), b"");
        assert_eq!(prepare_mounted(directory.path()).unwrap(), Outcome::Created);
    }

    #[test]
    fn a_changed_marker_is_refused() {
        let directory = new_volume();
        write(directory.path().join(MARKER), b"something else");
        assert!(matches!(refused(directory.path()), BootstrapError::Marker));

        let directory = new_volume();
        set_mode(&directory.path().join(MARKER), 0o640);
        assert!(matches!(refused(directory.path()), BootstrapError::Marker));
    }

    #[test]
    fn a_linked_marker_is_refused() {
        let elsewhere = tempfile::tempdir().unwrap();
        let target = elsewhere.path().join("target");
        write(target.clone(), MARKER_CONTENT);

        let directory = new_volume();
        let marker = directory.path().join(MARKER);
        fs::remove_file(&marker).unwrap();
        symlink(&target, &marker).unwrap();
        assert!(matches!(refused(directory.path()), BootstrapError::Marker));

        fs::remove_file(&marker).unwrap();
        fs::hard_link(&target, &marker).unwrap();
        assert!(matches!(refused(directory.path()), BootstrapError::Marker));
        assert_eq!(fs::read(&target).unwrap(), MARKER_CONTENT);
    }

    #[test]
    fn a_directory_others_can_reach_is_refused() {
        for mode in [0o755, 0o770, 0o701] {
            let directory = new_volume();
            set_mode(directory.path(), mode);
            assert!(
                matches!(refused(directory.path()), BootstrapError::NotPrivate),
                "{mode:o}"
            );
        }
    }

    #[test]
    fn a_running_instance_keeps_the_marker() {
        let directory = new_volume();
        let held = storage::lock(directory.path()).unwrap();
        assert!(matches!(
            refused(directory.path()),
            BootstrapError::Storage(StorageError::InUse)
        ));
        drop(held);
        assert_eq!(prepare_mounted(directory.path()).unwrap(), Outcome::Created);
    }

    #[test]
    fn init_in_a_marked_directory_uses_up_the_marker() {
        let directory = new_volume();
        init_marked(directory.path()).unwrap();
        assert!(!directory.path().join(MARKER).exists());

        fs::remove_file(directory.path().join(storage::DATABASE_FILE)).unwrap();
        assert!(matches!(refused(directory.path()), BootstrapError::Used));
    }

    #[test]
    fn init_keeps_a_marker_it_does_not_accept() {
        let directory = new_volume();
        write(directory.path().join(MARKER), b"something else");
        let before = contents(directory.path());
        assert!(matches!(
            init_marked(directory.path()),
            Err(BootstrapError::Marker)
        ));
        assert_eq!(contents(directory.path()), before);
    }

    #[test]
    fn init_keeps_the_marker_when_it_refuses_to_replace_a_database() {
        let directory = new_volume();
        write(directory.path().join(storage::DATABASE_FILE), b"x");
        assert!(matches!(
            init_marked(directory.path()),
            Err(BootstrapError::Storage(StorageError::AlreadyExists(_)))
        ));
        assert!(directory.path().join(MARKER).exists());
    }

    #[test]
    fn a_fresh_layout_needs_the_marker_to_be_there() {
        let directory = new_volume();
        fs::remove_file(directory.path().join(MARKER)).unwrap();
        for lock in [false, true] {
            if lock {
                write(directory.path().join(storage::LOCK_FILE), b"");
            }
            assert!(matches!(
                check_new(directory.path()),
                Err(BootstrapError::Used)
            ));
        }
    }

    #[test]
    fn only_the_image_directory_is_accepted() {
        let directory = new_volume();
        assert!(matches!(
            prepare(directory.path()),
            Err(BootstrapError::OtherDirectory)
        ));
    }
}
