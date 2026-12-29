//! The blob store through the store's API: where a blob goes, that it is written once, and what
//! is refused. Every test works in a temporary directory it creates and removes.

mod common;

mod blobs {
    use std::fs;
    use std::path::{Path, PathBuf};

    use keel_domain::{
        AuthorContext, Client, FixedClock, PersonId, SeededIdSource, Sha256Hex, Timestamp,
    };
    use keel_store::{PeerPolicy, Store, StoreError};

    use crate::common::{TempDir, id};

    /// SHA-256 of `abc`.
    const ABC: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

    fn open(tmp: &TempDir) -> (Store, PathBuf) {
        let dir = tmp.path("ws");
        let clock = FixedClock::new(Timestamp::from_millis(1_760_000_000_000));
        Store::create(&dir, id(1), &SeededIdSource::new(7), &clock).unwrap();
        let author = AuthorContext::new(id::<PersonId>(0x10), Client::Cli);
        let store = Store::open(&dir, &PeerPolicy::new(author)).unwrap().0;
        (store, dir)
    }

    fn source(tmp: &TempDir, content: &[u8]) -> PathBuf {
        let path = tmp.path("source.txt");
        fs::write(&path, content).unwrap();
        path
    }

    fn temporaries(dir: &Path) -> usize {
        fs::read_dir(dir)
            .unwrap()
            .filter(|entry| {
                let name = entry.as_ref().unwrap().file_name();
                name.to_string_lossy().ends_with(".tmp")
            })
            .count()
    }

    #[test]
    fn a_blob_is_stored_under_its_digest() {
        let tmp = TempDir::new();
        let (mut store, dir) = open(&tmp);
        let sha256: Sha256Hex = ABC.parse().unwrap();
        assert_eq!(store.blob_size(&sha256).unwrap(), None);
        assert!(store.open_blob(&sha256).unwrap().is_none());

        let stored = store.store_blob(&source(&tmp, b"abc"), 3).unwrap();

        assert_eq!(stored, Some((sha256.clone(), 3)));
        let path = dir.join("attachments/sha256/ba").join(&ABC[2..]);
        assert_eq!(fs::read(path).unwrap(), b"abc");
        assert_eq!(store.blob_size(&sha256).unwrap(), Some(3));
        let content = std::io::read_to_string(store.open_blob(&sha256).unwrap().unwrap()).unwrap();
        assert_eq!(content, "abc");
        assert_eq!(temporaries(&dir), 0);
    }

    #[test]
    fn a_blob_that_is_there_is_not_written_again() {
        let tmp = TempDir::new();
        let (mut store, dir) = open(&tmp);
        let from = source(&tmp, b"abc");
        store.store_blob(&from, 3).unwrap();
        let path = dir.join("attachments/sha256/ba").join(&ABC[2..]);
        // Stands for the stored file, to tell whether it is replaced.
        fs::write(&path, b"was here").unwrap();

        let again = store.store_blob(&from, 3).unwrap();

        assert_eq!(
            again.map(|(sha256, _)| sha256.to_string()),
            Some(ABC.to_owned())
        );
        assert_eq!(fs::read(&path).unwrap(), b"was here");
        assert_eq!(temporaries(&dir), 0);
    }

    #[test]
    fn a_file_over_the_limit_and_one_that_is_no_file_are_not_stored() {
        let tmp = TempDir::new();
        let (mut store, dir) = open(&tmp);
        assert_eq!(store.store_blob(&source(&tmp, b"abcd"), 3).unwrap(), None);
        for no_file in [tmp.path("nothing"), dir.clone()] {
            let failed = store.store_blob(&no_file, 3);
            assert!(matches!(failed, Err(StoreError::Io { .. })), "{failed:?}");
        }
        assert_eq!(fs::read_dir(dir.join("attachments")).unwrap().count(), 0);
        assert_eq!(temporaries(&dir), 0);
    }
}
