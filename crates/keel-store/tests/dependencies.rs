//! Dependencies in the document: the `dependencies` root map, how its rows read back, what a
//! row that is not whole does to a read, how the rows of two replicas merge, and that two
//! replicas that migrate the same version 4 document concurrently end with one map that holds
//! the rows each of them wrote.

mod common;

mod dependencies {
    use std::fs;
    use std::path::{Path, PathBuf};

    use keel_domain::{
        AuthorContext, Client, Dependency, DependencyId, DependencyKind, FixedClock, PeerId,
        PersonId, SeededIdSource, Timestamp, Tombstone, WorkspaceRead,
    };
    use keel_store::{CURRENT_SCHEMA_VERSION, PeerPolicy, Store, StoreError, WorkspaceDoc};

    use crate::common::{TempDir, commit, fork, id, meta, new_doc, node_id, sync};

    fn dependency(n: u32, from: u32, to: u32) -> Dependency {
        Dependency {
            id: id(0x7000 + n),
            from: node_id(from),
            to: node_id(to),
            kind: DependencyKind::FinishToStart,
            created_at: Timestamp::from_millis(1_000 + i64::from(n)),
            created_by: id::<PersonId>(0x10),
            tombstone: None,
        }
    }

    fn put(doc: &mut WorkspaceDoc, written: &Dependency, n: u32) {
        doc.put_dependency(written).unwrap();
        commit(doc, n);
    }

    /// The document with `edit` applied to its raw containers, the way another build that writes
    /// rows of its own shape would leave it.
    fn tampered(doc: &mut WorkspaceDoc, edit: impl FnOnce(&loro::LoroDoc)) -> WorkspaceDoc {
        let raw = loro::LoroDoc::new();
        raw.import(&doc.export_snapshot().unwrap()).unwrap();
        edit(&raw);
        raw.commit();
        WorkspaceDoc::from_snapshot(&raw.export(loro::ExportMode::Snapshot).unwrap()).unwrap()
    }

    #[test]
    fn a_dependency_reads_back_as_written() {
        let mut doc = new_doc(1);
        let live = dependency(1, 7, 8);
        let deleted = Dependency {
            tombstone: Some(Tombstone::new(
                Timestamp::from_millis(9_000),
                id::<PersonId>(0x10),
            )),
            ..dependency(2, 8, 7)
        };
        put(&mut doc, &live, 1);
        put(&mut doc, &deleted, 2);

        assert_eq!(doc.get_dependency(live.id).unwrap(), Some(live.clone()));
        assert_eq!(
            doc.get_dependency(deleted.id).unwrap(),
            Some(deleted.clone())
        );
        assert_eq!(doc.get_dependency(id(0x7777)).unwrap(), None);
        let stored = doc.dependencies().unwrap();
        assert_eq!(stored.dependencies, [live.clone(), deleted.clone()]);
        assert_eq!(stored.unreadable.len(), 0);

        // Each property is a key of its own in the row.
        let export = doc.canonical_export();
        assert_eq!(
            export["dependencies"][live.id.to_string()],
            serde_json::json!({
                "from": live.from.to_string(),
                "to": live.to.to_string(),
                "kind": "finish_to_start",
                "created_at": 1_001,
                "created_by": id::<PersonId>(0x10).to_string(),
            })
        );
        assert_eq!(
            export["dependencies"][deleted.id.to_string()]["deleted_at"],
            serde_json::json!(9_000)
        );

        // A document survives a snapshot round trip with its dependencies.
        let bytes = doc.export_snapshot().unwrap();
        let loaded = WorkspaceDoc::from_snapshot(&bytes).unwrap();
        assert_eq!(loaded.dependencies().unwrap(), stored);
        assert_eq!(loaded.canonical_export(), export);
    }

    #[test]
    fn a_row_that_is_not_whole_is_reported_and_the_others_are_read() {
        let mut doc = new_doc(1);
        let whole = dependency(1, 7, 8);
        put(&mut doc, &whole, 1);
        let (half, unknown, half_deleted) = (
            dependency(2, 7, 8),
            dependency(3, 7, 8),
            dependency(4, 7, 8),
        );
        for (written, n) in [(&unknown, 2), (&half_deleted, 3)] {
            put(&mut doc, written, n);
        }
        let loaded = tampered(&mut doc, |raw| {
            let root = raw.get_map("dependencies");
            // A row that holds only one end, as a merge with a writer that wrote less would
            // leave.
            let half_row = root
                .insert_container(&half.id.to_string(), loro::LoroMap::new())
                .unwrap();
            half_row.insert("from", half.from.to_string()).unwrap();
            // A row of a kind this build does not know.
            let Some(loro::ValueOrContainer::Container(loro::Container::Map(row))) =
                root.get(&unknown.id.to_string())
            else {
                panic!("a row");
            };
            row.insert("kind", "start_to_start").unwrap();
            // A deletion that has a time and no author.
            let Some(loro::ValueOrContainer::Container(loro::Container::Map(row))) =
                root.get(&half_deleted.id.to_string())
            else {
                panic!("a row");
            };
            row.insert("deleted_at", 5_i64).unwrap();
        });

        let stored = loaded.dependencies().unwrap();
        assert_eq!(stored.dependencies, std::slice::from_ref(&whole));
        let mut expected = vec![half.id, unknown.id, half_deleted.id];
        expected.sort();
        let reported: Vec<DependencyId> = stored.unreadable.iter().map(|row| row.id).collect();
        assert_eq!(reported, expected);
        assert!(stored.unreadable.iter().all(|row| !row.reason.is_empty()));
        assert!(
            loaded.get_dependency(half.id).is_err(),
            "asking for the unreadable row is an error, not an absent row"
        );
        assert_eq!(loaded.get_dependency(whole.id).unwrap(), Some(whole));
    }

    #[test]
    fn an_entry_that_is_not_a_row_or_has_no_dependency_id_is_left_out_and_reported() {
        let mut doc = new_doc(1);
        let target = dependency(1, 7, 8);
        put(&mut doc, &target, 1);

        let not_a_row = tampered(&mut doc, |raw| {
            raw.get_map("dependencies")
                .insert(&target.id.to_string(), "not a row")
                .unwrap();
        });
        assert!(matches!(
            not_a_row.get_dependency(target.id),
            Err(StoreError::Malformed {
                entity: "dependency",
                ..
            })
        ));
        let stored = not_a_row.dependencies().unwrap();
        assert_eq!(stored.dependencies, []);
        assert_eq!(stored.unreadable.len(), 1);
        assert_eq!(stored.unreadable[0].id, target.id);

        let bad_key = tampered(&mut doc, |raw| {
            raw.get_map("dependencies")
                .insert_container("not-an-id", loro::LoroMap::new())
                .unwrap();
        });
        let stored = bad_key.dependencies().unwrap();
        assert_eq!(stored.dependencies.len(), 1, "the other row is read");
        assert_eq!(stored.unreadable, [], "there is no ID to report it by");
        let reported: Vec<(&str, String)> = bad_key
            .unreadable()
            .into_iter()
            .map(|row| (row.entity, row.id))
            .collect();
        assert_eq!(reported, [("dependency", "not-an-id".to_owned())]);
    }

    #[test]
    fn rewriting_what_the_document_holds_adds_no_change() {
        let mut doc = new_doc(1);
        let written = dependency(1, 7, 8);
        put(&mut doc, &written, 1);
        doc.put_dependency(&written).unwrap();
        assert!(doc.commit(&meta(2)).unwrap().is_none());
        // Reading writes nothing either.
        doc.dependencies().unwrap();
        assert!(doc.commit(&meta(3)).unwrap().is_none());
    }

    #[test]
    fn dependencies_added_on_two_replicas_are_both_kept() {
        let mut origin = new_doc(1);
        assert!(origin.commit(&meta(0)).unwrap().is_none());
        let mut a = fork(&mut origin, 2);
        let mut b = fork(&mut origin, 3);
        // The same pair, added on both sides under two IDs: both rows stay, and it is the
        // reader of the rows that lists the pair once.
        let (from_a, from_b) = (dependency(1, 7, 8), dependency(2, 7, 8));
        put(&mut a, &from_a, 10);
        put(&mut b, &from_b, 11);
        sync(&mut a, &mut b);
        for doc in [&a, &b] {
            let stored = doc.dependencies().unwrap();
            assert_eq!(stored.dependencies, [from_a.clone(), from_b.clone()]);
        }
        assert_eq!(a.canonical_export(), b.canonical_export());
    }

    #[test]
    fn a_delete_and_an_unrelated_add_both_survive() {
        let mut origin = new_doc(1);
        let base = dependency(1, 7, 8);
        put(&mut origin, &base, 1);
        let mut a = fork(&mut origin, 2);
        let mut b = fork(&mut origin, 3);
        let deleted = Dependency {
            tombstone: Some(Tombstone::new(
                Timestamp::from_millis(9_000),
                id::<PersonId>(0x10),
            )),
            ..base.clone()
        };
        let added = dependency(2, 8, 7);
        put(&mut a, &deleted, 10);
        put(&mut b, &added, 11);
        sync(&mut a, &mut b);
        for doc in [&a, &b] {
            assert_eq!(
                doc.dependencies().unwrap().dependencies,
                [deleted.clone(), added.clone()]
            );
        }
        assert_eq!(a.canonical_export(), b.canonical_export());
    }

    // The folder and the fixture.

    fn clock() -> FixedClock {
        FixedClock::new(Timestamp::from_millis(1_770_000_000_000))
    }

    fn policy(person: u32) -> PeerPolicy {
        PeerPolicy::new(AuthorContext::new(
            id::<PersonId>(0x10 + person),
            Client::Cli,
        ))
    }

    fn v4_folder(tmp: &TempDir, name: &str) -> PathBuf {
        let dir = tmp.path(name);
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests")
            .join("fixtures")
            .join("schema-v4.bin");
        Store::create(&dir, id(1), &SeededIdSource::new(7), &clock()).unwrap();
        fs::write(
            dir.join("doc").join("snapshot-1.bin"),
            fs::read(fixture).unwrap(),
        )
        .unwrap();
        dir
    }

    fn copy_dir(from: &Path, to: &Path) {
        fs::create_dir_all(to).unwrap();
        for entry in fs::read_dir(from).unwrap() {
            let entry = entry.unwrap();
            let target = to.join(entry.file_name());
            if entry.file_type().unwrap().is_dir() {
                copy_dir(&entry.path(), &target);
            } else {
                fs::copy(entry.path(), target).unwrap();
            }
        }
    }

    fn peer_dir(dir: &Path, peer: PeerId) -> PathBuf {
        dir.join("doc").join("updates").join(peer.to_string())
    }

    #[test]
    fn two_replicas_that_migrate_one_v4_document_share_one_dependencies_map() {
        let tmp = TempDir::new();
        let (a, b) = (v4_folder(&tmp, "a"), v4_folder(&tmp, "b"));
        // Each replica migrates on its own, then writes a dependency of its own.
        let (mut store_a, report_a) = Store::open(&a, &policy(1)).unwrap();
        let (mut store_b, report_b) = Store::open(&b, &policy(2)).unwrap();
        assert_eq!(report_a.migrated.len(), 2);
        assert_eq!(report_b.migrated.len(), 2);
        let (from_a, from_b) = (dependency(1, 7, 8), dependency(2, 8, 7));
        store_a
            .command(&meta(1), |doc| doc.put_dependency(&from_a))
            .unwrap()
            .unwrap();
        store_b
            .command(&meta(2), |doc| doc.put_dependency(&from_b))
            .unwrap()
            .unwrap();
        drop((store_a, store_b));

        copy_dir(&peer_dir(&a, report_a.peer), &peer_dir(&b, report_a.peer));
        copy_dir(&peer_dir(&b, report_b.peer), &peer_dir(&a, report_b.peer));
        let (store_a, merged_a) = Store::open(&a, &policy(1)).unwrap();
        let (store_b, merged_b) = Store::open(&b, &policy(2)).unwrap();
        assert!(merged_a.migrated.is_empty() && merged_b.migrated.is_empty());
        assert_eq!(
            store_a.doc().schema_version().unwrap(),
            CURRENT_SCHEMA_VERSION
        );

        let export = store_a.doc().canonical_export();
        assert_eq!(export, store_b.doc().canonical_export());
        assert_eq!(
            store_a.doc().dependencies().unwrap().dependencies,
            [from_a, from_b],
            "both rows are in the one map"
        );
        assert_eq!(export["dependencies"].as_object().unwrap().len(), 2);
        assert_eq!(
            store_a.doc().nodes().unwrap().len(),
            8,
            "no entity was lost"
        );
    }

    #[test]
    fn dependencies_survive_a_close_a_compaction_and_a_reopen() {
        let tmp = TempDir::new();
        let dir = tmp.path("workspace");
        Store::create(&dir, id(1), &SeededIdSource::new(7), &clock()).unwrap();
        let (mut store, report) = Store::open(&dir, &policy(1)).unwrap();
        assert_eq!(report.migrated.len(), 0);
        let one = dependency(1, 7, 8);
        let deleted = Dependency {
            tombstone: Some(Tombstone::new(
                Timestamp::from_millis(9),
                id::<PersonId>(0x10),
            )),
            ..dependency(2, 8, 7)
        };
        for (n, written) in [(1, &one), (2, &deleted)] {
            store
                .command(&meta(n), |doc| doc.put_dependency(written))
                .unwrap()
                .unwrap();
        }
        let export = store.doc().canonical_export();
        assert_eq!(export["dependencies"].as_object().unwrap().len(), 2);

        store.compact().unwrap();
        assert_eq!(store.doc().canonical_export(), export);
        drop(store);

        let (store, report) = Store::open(&dir, &policy(1)).unwrap();
        assert!(report.migrated.is_empty() && !report.read_only);
        assert_eq!(store.doc().canonical_export(), export);
        assert_eq!(
            store.doc().dependencies().unwrap().dependencies,
            [one, deleted]
        );
    }
}
