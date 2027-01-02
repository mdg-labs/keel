//! Builds of different versions on one workspace: a build with a newer document schema that
//! opens a workspace an older build has open for writing migrates nothing and leaves that build's
//! index file alone, and the next open after the older build let go migrates. A build that is still
//! opening, with no peer slot yet, is not migrated under either. A build that is open read-only,
//! because an older one held it back or because the document is newer than it, stays open beside a
//! later migration.
//!
//! The older build is stood in for by what it holds: the workspace lock, the lock of its peer
//! slot and, for a build that records its schema version, the lock of that record. Every test
//! works in temporary directories it creates and removes.

mod common;

mod mixed_versions {
    use std::collections::BTreeMap;
    use std::fs::{self, File};
    use std::path::{Path, PathBuf};
    use std::sync::{Arc, Mutex};

    use keel_core::{
        AgentIdentity, Client, Core, KeelError, PersonKind, Query, QueryResult, WorkspaceSummary,
        index_file_name,
    };
    use keel_domain::{FixedClock, SeededIdSource, Timestamp, WorkspaceId};
    use keel_store::test_support::{Migration, Registry, on_lock_busy};
    use keel_store::{CURRENT_SCHEMA_VERSION, PeerPolicy, Store};

    use crate::common::{TempDir, author, config, create, create_person, person};

    /// The document schema version of the committed fixture, one the current build migrates.
    const OLDER: u32 = 4;

    fn workspace_id() -> WorkspaceId {
        "01900000-0000-7000-8000-000000000001".parse().unwrap()
    }

    /// A workspace folder whose document is the committed fixture of schema version 4.
    fn workspace_at_v4(dir: &Path) {
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("keel-store")
            .join("tests")
            .join("fixtures")
            .join("schema-v4.bin");
        let clock = FixedClock::new(Timestamp::from_millis(1_770_000_000_000));
        Store::create(dir, workspace_id(), &SeededIdSource::new(7), &clock).unwrap();
        fs::write(
            dir.join("doc").join("snapshot-1.bin"),
            fs::read(fixture).unwrap(),
        )
        .unwrap();
    }

    fn lock_file(path: &Path) -> File {
        File::options()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(path)
            .unwrap()
    }

    /// Another process that has the workspace open for writing, for as long as this lives.
    struct OtherProcess {
        _workspace: File,
        _peer: File,
        _record: Option<File>,
    }

    /// A process of `client` with the workspace lock and a peer slot. `records` is the schema
    /// version it shows it writes; the released builds show none.
    fn other_process(dir: &Path, client: &str, records: Option<u32>) -> OtherProcess {
        let slot = dir.join("doc").join("updates").join("12345");
        fs::create_dir_all(&slot).unwrap();
        fs::write(slot.join("owner"), format!("{client}\n{}\n", person(1))).unwrap();
        let workspace = lock_file(&dir.join("workspace.lock"));
        workspace.lock_shared().unwrap();
        let peer = lock_file(&slot.join("peer.lock"));
        peer.lock().unwrap();
        let record = records.map(|version| {
            let record = lock_file(&slot.join(format!("writes-v{version}.lock")));
            record.lock().unwrap();
            record
        });
        OtherProcess {
            _workspace: workspace,
            _peer: peer,
            _record: record,
        }
    }

    /// Every file of the folder but the lock files, which hold nothing.
    fn files(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
        fn walk(at: &Path, into: &mut BTreeMap<PathBuf, Vec<u8>>) {
            for entry in fs::read_dir(at).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    walk(&path, into);
                } else if path.extension().is_none_or(|ext| ext != "lock") {
                    into.insert(path.clone(), fs::read(path).unwrap());
                }
            }
        }
        let mut found = BTreeMap::new();
        walk(dir, &mut found);
        found
    }

    fn schema_version(core: &Core) -> serde_json::Value {
        core.canonical_export().unwrap()["meta"]["schema_version"].clone()
    }

    /// The files the older build's index consists of, written as stand-ins.
    fn older_index(dir: &Path) {
        for name in ["index.sqlite", "index.sqlite-wal", "index.sqlite-shm"] {
            fs::write(dir.join(name), b"the older build's index").unwrap();
        }
    }

    /// Asserts that `core` is the read-only open of a workspace `writer` holds, that it changed
    /// no file since `before` and that it refuses a command with a message naming `name`.
    fn assert_held_back(
        core: &mut Core,
        dir: &Path,
        before: &BTreeMap<PathBuf, Vec<u8>>,
        writer: Client,
        name: &str,
    ) {
        assert!(core.is_read_only());
        assert_eq!(core.older_writer(), Some(writer));
        let notice = core.older_writer_notice().expect("a notice");
        assert!(notice.contains(name), "{notice}");
        assert_eq!(schema_version(core), OLDER);
        let author = core.author();
        let refused = core
            .execute(&author, create_person(PersonKind::Human, "Grace"))
            .unwrap_err();
        assert_eq!(
            refused,
            KeelError::OlderWriter {
                writer,
                doc_version: OLDER,
                supported: CURRENT_SCHEMA_VERSION,
            }
        );
        assert_eq!(refused.to_string(), notice);
        assert_eq!(serde_json::to_value(&refused).unwrap()["kind"], "read_only");
        // The people are read from the document; the index is not used.
        let people = core
            .query(&Query::ListPeople {
                include_deleted: false,
            })
            .unwrap();
        assert!(matches!(people, QueryResult::People(ref found) if !found.is_empty()));
        assert!(!core.index_is_current());
        assert_eq!(&files(dir), before, "something was written");
    }

    #[test]
    fn a_newer_build_neither_migrates_nor_touches_the_index_under_an_older_writer() {
        // A released build records nothing; a later one records the version it writes.
        for records in [None, Some(OLDER)] {
            let tmp = TempDir::new();
            let dir = tmp.path("ws");
            workspace_at_v4(&dir);
            let _older = other_process(&dir, "app", records);
            older_index(&dir);
            let before = files(&dir);

            let mut core = Core::open(&dir, config(1, 11)).unwrap();

            assert_held_back(&mut core, &dir, &before, Client::App, "the desktop app");
        }
    }

    #[test]
    fn an_agent_opens_a_workspace_an_older_build_holds_read_only() {
        for (client, name) in [(Client::Cli, "cli"), (Client::Mcp, "mcp")] {
            let tmp = TempDir::new();
            let dir = tmp.path("ws");
            workspace_at_v4(&dir);
            let _older = other_process(&dir, name, None);
            older_index(&dir);
            let before = files(&dir);
            let identity = AgentIdentity::new("Claude", client).unwrap();

            let mut core = Core::open_as_agent(&summary(&dir), &identity).unwrap();

            let shown = if client == Client::Cli {
                "(keel)"
            } else {
                "(keel-mcp)"
            };
            assert_held_back(&mut core, &dir, &before, client, shown);
        }
    }

    #[test]
    fn a_record_an_earlier_holder_left_does_not_count_for_the_one_that_holds_the_slot_now() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        workspace_at_v4(&dir);
        let _older = other_process(&dir, "app", None);
        fs::write(
            dir.join("doc")
                .join("updates")
                .join("12345")
                .join(format!("writes-v{CURRENT_SCHEMA_VERSION}.lock")),
            b"",
        )
        .unwrap();

        let core = Core::open(&dir, config(1, 11)).unwrap();

        assert_eq!(core.older_writer(), Some(Client::App));
        assert_eq!(schema_version(&core), OLDER);
    }

    fn summary(dir: &Path) -> WorkspaceSummary {
        WorkspaceSummary {
            id: Some(workspace_id()),
            dir: dir.to_path_buf(),
            name: None,
            read_only: false,
            damaged_snapshot: None,
            problem: None,
        }
    }

    /// Asserts that an open failed because another process keeps the workspace open.
    fn assert_in_use(opened: Result<Core, KeelError>) {
        match opened {
            Err(KeelError::Storage(message)) => {
                assert!(message.contains("has the workspace open"), "{message}");
            }
            Err(other) => panic!("{other:?}"),
            Ok(_) => panic!("the workspace opened"),
        }
    }

    #[test]
    fn a_holder_that_writes_this_schema_is_not_taken_for_an_older_writer() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        workspace_at_v4(&dir);
        let peer = other_process(&dir, "app", Some(CURRENT_SCHEMA_VERSION));

        // It keeps the workspace open, so it cannot be migrated; the open is not the read-only
        // one an older writer causes.
        assert_in_use(Core::open(&dir, config(1, 11)));
        drop(peer);

        let core = Core::open(&dir, config(1, 11)).unwrap();
        assert!(!core.is_read_only());
        assert_eq!(schema_version(&core), CURRENT_SCHEMA_VERSION);
    }

    #[test]
    fn an_older_build_that_has_not_taken_its_slot_yet_is_not_migrated_under() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        workspace_at_v4(&dir);
        // An older build between taking the workspace lock and taking its peer slot.
        let older = lock_file(&dir.join("workspace.lock"));
        older.lock_shared().unwrap();
        older_index(&dir);
        let before = files(&dir);
        let identity = AgentIdentity::new("Claude", Client::Mcp).unwrap();

        assert_in_use(Core::open(&dir, config(1, 11)));
        assert_in_use(Core::open_as_agent(&summary(&dir), &identity));
        assert_eq!(files(&dir), before, "something was written");

        drop(older);
        let core = Core::open_as_agent(&summary(&dir), &identity).unwrap();
        assert!(!core.is_read_only());
        assert_eq!(schema_version(&core), CURRENT_SCHEMA_VERSION);
    }

    #[test]
    fn an_older_build_that_takes_its_slot_while_the_open_waits_holds_the_migration_back() {
        for as_agent in [false, true] {
            let tmp = TempDir::new();
            let dir = tmp.path("ws");
            workspace_at_v4(&dir);
            let workspace = lock_file(&dir.join("workspace.lock"));
            workspace.lock_shared().unwrap();
            let older = Arc::new(Mutex::new(None));
            let (slot, other_dir) = (Arc::clone(&older), dir.clone());
            let _hook = on_lock_busy(move || {
                *slot.lock().unwrap() = Some(other_process(&other_dir, "app", None));
            });

            let core = if as_agent {
                let identity = AgentIdentity::new("Claude", Client::Mcp).unwrap();
                Core::open_as_agent(&summary(&dir), &identity)
            } else {
                Core::open(&dir, config(1, 11))
            }
            .unwrap();

            assert!(older.lock().unwrap().is_some(), "the open did not wait");
            assert!(core.is_read_only());
            assert_eq!(core.older_writer(), Some(Client::App));
            assert_eq!(schema_version(&core), OLDER);
        }
    }

    #[test]
    fn once_the_older_build_let_go_the_next_open_migrates_and_removes_its_index() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        workspace_at_v4(&dir);
        let older = other_process(&dir, "app", None);
        older_index(&dir);
        let mut held_back = Core::open(&dir, config(1, 11)).unwrap();
        assert!(held_back.is_read_only());
        drop(older);

        // The core that was held back stays read-only: a refused import does not open the
        // workspace again behind the caller's back.
        let refused = held_back.import_updates(b"anything").unwrap_err();
        assert!(
            matches!(refused, KeelError::OlderWriter { .. }),
            "{refused:?}"
        );
        assert_eq!(schema_version(&held_back), OLDER);
        drop(held_back);

        let mut core = Core::open(&dir, config(1, 11)).unwrap();

        assert!(!core.is_read_only());
        assert_eq!(core.older_writer(), None);
        assert_eq!(schema_version(&core), CURRENT_SCHEMA_VERSION);
        assert!(core.index_is_current());
        assert!(dir.join(index_file_name()).is_file());
        for name in ["index.sqlite", "index.sqlite-wal", "index.sqlite-shm"] {
            assert!(!dir.join(name).exists(), "{name} is still there");
        }
        let author = core.author();
        core.execute(&author, create_person(PersonKind::Human, "Grace"))
            .unwrap();
    }

    #[test]
    fn a_held_back_core_that_stays_open_does_not_stop_the_next_open_from_migrating() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        workspace_at_v4(&dir);
        let older = other_process(&dir, "app", None);
        older_index(&dir);
        let identity = AgentIdentity::new("Claude", Client::Mcp).unwrap();
        let mut held_back = Core::open_as_agent(&summary(&dir), &identity).unwrap();
        let mut also_held_back = Core::open(&dir, config(2, 12)).unwrap();
        assert!(held_back.is_read_only() && also_held_back.is_read_only());
        drop(older);

        let mut core = Core::open(&dir, config(1, 11)).unwrap();

        assert!(!core.is_read_only());
        assert_eq!(schema_version(&core), CURRENT_SCHEMA_VERSION);
        let author = core.author();
        core.execute(&author, create_person(PersonKind::Human, "Grace"))
            .unwrap();
        let written = files(&dir);

        // The cores that were held back read what the migrating one wrote and stay read-only.
        for held in [&mut held_back, &mut also_held_back] {
            assert!(held.take_in_local_changes().unwrap().changed);
            assert_eq!(schema_version(held), CURRENT_SCHEMA_VERSION);
            assert_eq!(
                held.canonical_export().unwrap(),
                core.canonical_export().unwrap()
            );
            assert!(held.is_read_only());
            let author = held.author();
            let refused = held
                .execute(&author, create_person(PersonKind::Human, "Hopper"))
                .unwrap_err();
            assert!(
                matches!(refused, KeelError::OlderWriter { .. }),
                "{refused:?}"
            );
        }
        assert_eq!(files(&dir), written, "a held-back core wrote");
    }

    #[test]
    fn a_core_migrates_beside_a_build_that_reads_a_document_newer_than_itself() {
        for as_agent in [false, true] {
            let tmp = TempDir::new();
            let dir = tmp.path("ws");
            workspace_at_v4(&dir);
            // The build of schema version 3, to which the document is newer.
            let oldest = Registry::new(&Registry::shipped().migrations()[..2], OLDER - 1);
            let clock = FixedClock::new(Timestamp::from_millis(1_770_000_000_000));
            let (mut reader, report) =
                Store::open_with_registry(&dir, &PeerPolicy::new(author(3)), &oldest, &clock)
                    .unwrap();
            assert!(report.read_only);

            let core = if as_agent {
                let identity = AgentIdentity::new("Claude", Client::Mcp).unwrap();
                Core::open_as_agent(&summary(&dir), &identity)
            } else {
                Core::open(&dir, config(1, 11))
            }
            .unwrap();

            assert!(!core.is_read_only());
            assert_eq!(schema_version(&core), CURRENT_SCHEMA_VERSION);
            reader.take_in_local_changes().unwrap();
            assert_eq!(
                reader.doc().schema_version().unwrap(),
                CURRENT_SCHEMA_VERSION
            );
        }
    }

    /// Steps past this build's schema version that change nothing else.
    const AHEAD: [Migration; 2] = [
        Migration {
            from: CURRENT_SCHEMA_VERSION,
            to: CURRENT_SCHEMA_VERSION + 1,
            name: "test-next-schema",
            apply: |_, _| Ok(()),
        },
        Migration {
            from: CURRENT_SCHEMA_VERSION + 1,
            to: CURRENT_SCHEMA_VERSION + 2,
            name: "test-schema-after-next",
            apply: |_, _| Ok(()),
        },
    ];

    /// A build `ahead` schema versions after this one opens the workspace, which migrates it, and
    /// ends.
    fn migrate_ahead(dir: &Path, ahead: u32) {
        let mut steps = Registry::shipped().migrations().to_vec();
        steps.extend_from_slice(&AHEAD[..ahead as usize]);
        // A test registry lives as long as the process.
        let registry = Registry::new(
            Box::leak(steps.into_boxed_slice()),
            CURRENT_SCHEMA_VERSION + ahead,
        );
        let clock = FixedClock::new(Timestamp::from_millis(1_770_000_000_000));
        Store::open_with_registry(dir, &PeerPolicy::new(author(3)), &registry, &clock).unwrap();
    }

    #[test]
    fn a_core_that_is_read_only_on_a_newer_document_keeps_no_share_and_follows_it() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        workspace_at_v4(&dir);
        migrate_ahead(&dir, 1);
        let identity = AgentIdentity::new("Claude", Client::Mcp).unwrap();
        let mut agent = Core::open_as_agent(&summary(&dir), &identity).unwrap();
        let mut app = Core::open(&dir, config(2, 12)).unwrap();

        // What a migrating open needs can be had while both stay open.
        let workspace = lock_file(&dir.join("workspace.lock"));
        workspace
            .try_lock()
            .expect("a read-only core keeps a share");
        drop(workspace);
        migrate_ahead(&dir, 2);
        let written = files(&dir);

        for held in [&mut agent, &mut app] {
            assert!(held.is_read_only());
            assert_eq!(held.older_writer(), None);
            // While a migration has the workspace to itself nothing is read.
            let exclusive = lock_file(&dir.join("workspace.lock"));
            exclusive.lock().unwrap();
            assert!(!held.take_in_local_changes().unwrap().changed);
            assert_eq!(schema_version(held), CURRENT_SCHEMA_VERSION + 1);
            drop(exclusive);

            assert!(held.take_in_local_changes().unwrap().changed);
            assert_eq!(schema_version(held), CURRENT_SCHEMA_VERSION + 2);
            let author = held.author();
            let refused = held
                .execute(&author, create_person(PersonKind::Human, "Hopper"))
                .unwrap_err();
            assert_eq!(
                refused,
                KeelError::ReadOnly {
                    doc_version: CURRENT_SCHEMA_VERSION + 2,
                    supported: CURRENT_SCHEMA_VERSION,
                }
            );
        }
        assert_eq!(files(&dir), written, "a read-only core wrote");
    }

    #[test]
    fn an_older_index_stays_while_another_process_writes_and_goes_once_it_has_let_go() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        drop(create(&dir));
        // The document is current, so only the index file tells the two builds apart.
        let older = other_process(&dir, "app", None);
        older_index(&dir);

        let core = Core::open(&dir, config(1, 11)).unwrap();

        assert!(!core.is_read_only());
        assert!(core.index_is_current());
        for name in ["index.sqlite", "index.sqlite-wal", "index.sqlite-shm"] {
            assert_eq!(
                fs::read(dir.join(name)).unwrap(),
                b"the older build's index",
                "{name}"
            );
        }
        drop(core);
        drop(older);

        let core = Core::open(&dir, config(1, 11)).unwrap();
        assert!(core.index_is_current());
        for name in ["index.sqlite", "index.sqlite-wal", "index.sqlite-shm"] {
            assert!(!dir.join(name).exists(), "{name} is still there");
        }
        assert_eq!(core.author(), author(1));
    }
}
