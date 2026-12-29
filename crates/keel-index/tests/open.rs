//! Opening the index file: what it reports for a missing, damaged, outdated or current file, and
//! that replacing a damaged one touches that file and its sidecars only.

mod common;

mod open {
    use std::fs;

    use keel_index::{
        INDEX_SCHEMA_VERSION, Index, IndexError, IndexState, RebuildReason, has_superseded_indexes,
        index_file_name, remove_superseded_indexes,
    };
    use rusqlite::Connection;

    use crate::common::{Rng, TempDir, canonical_dump, generate, token, value_rows};

    fn garbage(len: usize) -> Vec<u8> {
        let mut rng = Rng::new(99);
        (0..len).map(|_| rng.next_u64().to_be_bytes()[0]).collect()
    }

    #[test]
    fn corrupt_file() {
        let generated = generate(60);
        let doc = &generated.doc;
        let dir = TempDir::new();
        let path = dir.path("index.sqlite");
        let neighbour = dir.path("index.sqlite.bak");
        let unrelated = dir.path("notes.txt");
        fs::write(&neighbour, b"keep me").unwrap();
        fs::write(&unrelated, b"keep me too").unwrap();
        // The copy an earlier damaged file left is replaced.
        fs::write(dir.path("index.sqlite.corrupt"), b"older").unwrap();
        let junk = garbage(20_000);
        fs::write(&path, &junk).unwrap();

        let (mut index, state) = Index::open(&path, &token(doc)).unwrap();
        assert_eq!(state, IndexState::NeedsRebuild(RebuildReason::Corrupt));
        // The damaged file was moved aside as it was, and a new index took its place.
        assert_eq!(fs::read(dir.path("index.sqlite.corrupt")).unwrap(), junk);
        assert_eq!(index.doc_version().unwrap(), None);
        // Nothing else in the directory was touched.
        assert_eq!(fs::read(&neighbour).unwrap(), b"keep me");
        assert_eq!(fs::read(&unrelated).unwrap(), b"keep me too");

        index.rebuild_from(doc, &token(doc)).unwrap();
        drop(index);
        let conn = Connection::open(&path).unwrap();
        assert_eq!(value_rows(&conn).len(), generated.valid_values.len());
        drop(conn);

        // The rebuilt index equals one built from the same document in a clean directory.
        let clean = dir.path("clean.sqlite");
        let (mut reference, _) = Index::open(&clean, &token(doc)).unwrap();
        reference.rebuild_from(doc, &token(doc)).unwrap();
        drop(reference);
        assert_eq!(canonical_dump(&path), canonical_dump(&clean));

        let (_, state) = Index::open(&path, &token(doc)).unwrap();
        assert_eq!(state, IndexState::Fresh);
    }

    #[test]
    fn a_truncated_file_is_corrupt() {
        let generated = generate(60);
        let doc = &generated.doc;
        let dir = TempDir::new();
        let path = dir.path("index.sqlite");
        let (mut index, _) = Index::open(&path, &token(doc)).unwrap();
        index.rebuild_from(doc, &token(doc)).unwrap();
        drop(index);
        let bytes = fs::read(&path).unwrap();
        fs::write(&path, &bytes[..bytes.len() / 2]).unwrap();

        let (_, state) = Index::open(&path, &token(doc)).unwrap();
        assert_eq!(state, IndexState::NeedsRebuild(RebuildReason::Corrupt));
        assert!(dir.path("index.sqlite.corrupt").exists());
    }

    #[test]
    fn a_damaged_page_is_corrupt() {
        let generated = generate(200);
        let doc = &generated.doc;
        let dir = TempDir::new();
        let path = dir.path("index.sqlite");
        let (mut index, _) = Index::open(&path, &token(doc)).unwrap();
        index.rebuild_from(doc, &token(doc)).unwrap();
        drop(index);
        // The header and the page count stay valid; pages in the middle are overwritten.
        let mut bytes = fs::read(&path).unwrap();
        let middle = bytes.len() / 2 / 4096 * 4096;
        bytes[middle..middle + 3 * 4096].fill(0xA5);
        fs::write(&path, &bytes).unwrap();

        let (_, state) = Index::open(&path, &token(doc)).unwrap();
        assert_eq!(state, IndexState::NeedsRebuild(RebuildReason::Corrupt));
        assert_eq!(fs::read(dir.path("index.sqlite.corrupt")).unwrap(), bytes);
    }

    #[test]
    fn a_current_index_that_lacks_a_table_is_corrupt() {
        let generated = generate(30);
        let doc = &generated.doc;
        let dir = TempDir::new();
        let path = dir.path("index.sqlite");
        let (mut index, _) = Index::open(&path, &token(doc)).unwrap();
        index.rebuild_from(doc, &token(doc)).unwrap();
        drop(index);
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch("DROP TABLE field_values").unwrap();
        drop(conn);

        // The file passes the integrity check and records the current schema version, but a
        // query against it would fail.
        let (index, state) = Index::open(&path, &token(doc)).unwrap();
        assert_eq!(state, IndexState::NeedsRebuild(RebuildReason::Corrupt));
        assert_eq!(index.doc_version().unwrap(), None);
        drop(index);
        assert!(dir.path("index.sqlite.corrupt").exists());
    }

    #[test]
    fn a_database_that_is_not_the_index_is_moved_aside() {
        let dir = TempDir::new();
        let path = dir.path("index.sqlite");
        let other = Connection::open(&path).unwrap();
        other
            .execute_batch("CREATE TABLE precious (a TEXT); INSERT INTO precious VALUES ('x');")
            .unwrap();
        drop(other);

        let (index, state) = Index::open(&path, b"v1").unwrap();
        assert_eq!(state, IndexState::NeedsRebuild(RebuildReason::Corrupt));
        drop(index);
        let kept = Connection::open(dir.path("index.sqlite.corrupt")).unwrap();
        let value: String = kept
            .query_row("SELECT a FROM precious", [], |row| row.get(0))
            .unwrap();
        assert_eq!(value, "x");
    }

    #[test]
    fn stale_sidecars_of_a_corrupt_file_do_not_reach_the_new_index() {
        let generated = generate(30);
        let doc = &generated.doc;
        let dir = TempDir::new();
        let path = dir.path("index.sqlite");
        fs::write(&path, garbage(9_000)).unwrap();
        fs::write(dir.path("index.sqlite-wal"), garbage(5_000)).unwrap();
        fs::write(dir.path("index.sqlite-shm"), garbage(5_000)).unwrap();

        let (mut index, state) = Index::open(&path, &token(doc)).unwrap();
        assert_eq!(state, IndexState::NeedsRebuild(RebuildReason::Corrupt));
        index.rebuild_from(doc, &token(doc)).unwrap();
        drop(index);
        let (_, state) = Index::open(&path, &token(doc)).unwrap();
        assert_eq!(state, IndexState::Fresh);
    }

    #[test]
    fn a_file_that_cannot_be_moved_aside_is_an_error() {
        let dir = TempDir::new();
        let path = dir.path("index.sqlite");
        let junk = garbage(9_000);
        fs::write(&path, &junk).unwrap();
        // A directory where the damaged file would go makes the move fail.
        fs::create_dir(dir.path("index.sqlite.corrupt")).unwrap();

        let err = Index::open(&path, b"v1").unwrap_err();
        assert!(matches!(err, IndexError::Io { .. }), "{err}");
        assert_eq!(
            fs::read(&path).unwrap(),
            junk,
            "the damaged file is still there"
        );
    }

    #[test]
    fn schema_version_bump() {
        let generated = generate(30);
        let doc = &generated.doc;
        let dir = TempDir::new();
        let path = dir.path("index.sqlite");
        let version = token(doc);

        let (mut index, state) = Index::open(&path, &version).unwrap();
        assert_eq!(state, IndexState::NeedsRebuild(RebuildReason::Missing));
        index.rebuild_from(doc, &version).unwrap();
        drop(index);

        // At the document's version: fresh.
        let (index, state) = Index::open(&path, &version).unwrap();
        assert_eq!(state, IndexState::Fresh);
        drop(index);

        // Another document version: behind, carrying the version the index reflects.
        let (index, state) = Index::open(&path, b"another version").unwrap();
        assert_eq!(state, IndexState::Behind(version.clone()));
        drop(index);

        // An older schema version: discarded.
        let conn = Connection::open(&path).unwrap();
        conn.execute(
            "UPDATE index_meta SET index_schema_version = ?1",
            [INDEX_SCHEMA_VERSION - 1],
        )
        .unwrap();
        drop(conn);
        let (index, state) = Index::open(&path, &version).unwrap();
        assert_eq!(
            state,
            IndexState::NeedsRebuild(RebuildReason::SchemaVersion)
        );
        assert_eq!(
            index.doc_version().unwrap(),
            None,
            "the old content is gone"
        );
        drop(index);
        assert!(
            !dir.path("index.sqlite.corrupt").exists(),
            "an outdated index is not damage"
        );

        // A new index nobody rebuilt yet is incomplete, never fresh.
        let (index, state) = Index::open(&path, &version).unwrap();
        assert_eq!(state, IndexState::NeedsRebuild(RebuildReason::Incomplete));
        drop(index);

        // A deleted file: missing.
        fs::remove_file(&path).unwrap();
        let _ = fs::remove_file(dir.path("index.sqlite-wal"));
        let _ = fs::remove_file(dir.path("index.sqlite-shm"));
        let (mut index, state) = Index::open(&path, &version).unwrap();
        assert_eq!(state, IndexState::NeedsRebuild(RebuildReason::Missing));
        index.rebuild_from(doc, &version).unwrap();
        drop(index);
        let (_, state) = Index::open(&path, &version).unwrap();
        assert_eq!(state, IndexState::Fresh);
    }

    #[test]
    fn the_index_files_of_earlier_schema_versions_are_removed_and_no_others() {
        let dir = TempDir::new();
        let folder = dir.path("");
        let current = index_file_name();
        assert_eq!(current, format!("index-v{INDEX_SCHEMA_VERSION}.sqlite"));
        let earlier = [
            "index.sqlite".to_owned(),
            format!("index-v{}.sqlite", INDEX_SCHEMA_VERSION - 1),
        ];
        let kept = [
            current,
            format!("index-v{}.sqlite", INDEX_SCHEMA_VERSION + 1),
            "index.sqlite.corrupt".to_owned(),
        ];
        assert!(!has_superseded_indexes(&folder));
        for name in &earlier {
            for suffix in ["", "-wal", "-shm"] {
                fs::write(dir.path(&format!("{name}{suffix}")), b"old").unwrap();
            }
        }
        for name in &kept {
            fs::write(dir.path(name), b"kept").unwrap();
        }
        assert!(has_superseded_indexes(&folder));

        remove_superseded_indexes(&folder).unwrap();

        assert!(!has_superseded_indexes(&folder));
        for name in &earlier {
            for suffix in ["", "-wal", "-shm"] {
                let file = format!("{name}{suffix}");
                assert!(!dir.path(&file).exists(), "{file} is still there");
            }
        }
        for name in &kept {
            assert_eq!(fs::read(dir.path(name)).unwrap(), b"kept", "{name}");
        }
    }

    #[test]
    fn a_stale_write_ahead_log_without_its_database_is_discarded() {
        let dir = TempDir::new();
        let path = dir.path("index.sqlite");
        fs::write(dir.path("index.sqlite-wal"), garbage(5_000)).unwrap();
        fs::write(dir.path("index.sqlite-shm"), garbage(5_000)).unwrap();

        let (_, state) = Index::open(&path, b"v1").unwrap();
        assert_eq!(state, IndexState::NeedsRebuild(RebuildReason::Missing));
    }
}
