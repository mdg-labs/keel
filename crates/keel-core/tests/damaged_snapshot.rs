//! A workspace whose newest snapshot is damaged while an older one still loads: what an open
//! through the core says of it and what it lets happen. Every test works in temporary directories
//! it creates and removes.

mod common;

mod damaged_snapshot {
    use std::collections::BTreeMap;
    use std::fs::{self, File};
    use std::path::{Path, PathBuf};

    use keel_core::{
        AgentIdentity, Audit, BackupOptions, Client, CompactionPolicy, Core, IdSourceExt,
        KeelError, PeerId, Person, PersonKind, Query, QueryResult, RestoreOptions, SYSTEM_PERSON,
        ValidationError, WorkspaceSummary, choose_workspace, list_workspaces, restore,
    };
    use keel_domain::{CommitMeta, FixedClock, SeededIdSource, Timestamp, WorkspaceId};
    use keel_store::test_support::Migration;
    use keel_store::{CURRENT_SCHEMA_VERSION, PeerPolicy, Store};
    use serde_json::json;

    use crate::common::{
        TempDir, ahead_of_this_build, author, config, create, create_person, create_project,
        first_person, people, person, projects,
    };

    /// The files of a workspace whose newest snapshot is damaged.
    struct Damaged {
        /// The snapshot that loads. It holds the project Shed.
        older: PathBuf,
        /// The damaged one. It is the only place that holds the project Garden.
        newest: PathBuf,
    }

    impl Damaged {
        fn name(path: &Path) -> String {
            path.file_name().unwrap().to_string_lossy().into_owned()
        }

        /// Asserts that `notice` names both files and says what may be missing.
        fn assert_told(&self, notice: &str) {
            let (older, newest) = (Self::name(&self.older), Self::name(&self.newest));
            assert!(
                notice.contains(&format!("the newest snapshot doc/{newest} is damaged"))
                    && notice.contains(&format!("opened from the older doc/{older}"))
                    && notice.contains("changes made after that older snapshot may be missing"),
                "{notice}"
            );
        }
    }

    fn compact(dir: &Path) -> PathBuf {
        let (mut store, _) = Store::open(dir, &PeerPolicy::new(author(3))).unwrap();
        let number = store.compact().unwrap().snapshot;
        dir.join("doc").join(format!("snapshot-{number}.bin"))
    }

    fn add_project(dir: &Path, name: &str, key: &str, seed: u64) {
        let mut core = Core::open(dir, config(1, seed)).unwrap();
        let by = core.author();
        core.execute(&by, create_project(name, key)).unwrap();
    }

    fn flip_a_byte(path: &Path) {
        let mut bytes = fs::read(path).unwrap();
        let middle = bytes.len() / 2;
        bytes[middle] ^= 0xff;
        fs::write(path, bytes).unwrap();
    }

    /// Writes a newer snapshot that holds Garden, puts the older one back and flips a byte of
    /// the newer one: the files a compaction that dies before it removes the older snapshot
    /// leaves, with the newest one damaged. `dir` holds a workspace with Shed.
    fn damage(dir: &Path) -> Damaged {
        let older = compact(dir);
        let older_bytes = fs::read(&older).unwrap();
        add_project(dir, "Garden", "GRD", 300);
        let newest = compact(dir);
        fs::write(&older, older_bytes).unwrap();
        flip_a_byte(&newest);
        Damaged { older, newest }
    }

    fn damaged(dir: &Path) -> Damaged {
        drop(create(dir));
        add_project(dir, "Shed", "SHED", 200);
        damage(dir)
    }

    fn names(core: &Core) -> Vec<String> {
        projects(core, true)
            .into_iter()
            .map(|node| node.title)
            .collect()
    }

    /// Every file of the folder with its content, but the lock files, which hold nothing.
    fn files(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
        fn walk(at: &Path, into: &mut BTreeMap<PathBuf, Vec<u8>>) {
            for entry in fs::read_dir(at).unwrap() {
                let path = entry.unwrap().path();
                let name = path.file_name().unwrap().to_string_lossy().into_owned();
                if path.is_dir() {
                    walk(&path, into);
                } else if path.extension().is_none_or(|ext| ext != "lock")
                    && !name.ends_with("-shm")
                {
                    into.insert(path.clone(), fs::read(path).unwrap());
                }
            }
        }
        let mut found = BTreeMap::new();
        walk(dir, &mut found);
        found
    }

    fn create_grace(core: &mut Core) -> Result<(), KeelError> {
        let by = core.author();
        core.execute(&by, create_person(PersonKind::Human, "Grace"))
            .map(drop)
    }

    /// Asserts that `core` is the read-only open of `damaged`: it says so, and it refuses a
    /// command with that message.
    fn assert_fell_back(core: &mut Core, damaged: &Damaged) {
        assert!(core.is_read_only());
        assert_eq!(core.older_writer(), None);
        let notice = core.damaged_snapshot_notice().expect("a notice");
        damaged.assert_told(&notice);
        assert_eq!(names(core), ["Shed"]);

        let refused = create_grace(core).unwrap_err();

        assert_eq!(
            refused,
            KeelError::DamagedSnapshot {
                message: notice.clone(),
                doc_version: CURRENT_SCHEMA_VERSION,
                supported: CURRENT_SCHEMA_VERSION,
            }
        );
        assert_eq!(refused.to_string(), notice);
        assert_eq!(serde_json::to_value(&refused).unwrap()["kind"], "read_only");
        assert!(!core.index_is_current());
    }

    #[test]
    fn an_open_past_a_damaged_snapshot_says_so_and_writes_nothing() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let damaged = damaged(&dir);
        // What an interrupted write leaves, which an open that may write removes.
        let temporary = dir.join("doc").join("snapshot-9.bin.tmp");
        fs::write(&temporary, b"half").unwrap();
        let before = files(&dir);

        for seed in [400, 500] {
            let mut core = Core::open(&dir, config(1, seed)).unwrap();
            assert_fell_back(&mut core, &damaged);

            let content = tmp.path("attached.txt");
            fs::write(&content, b"attached").unwrap();
            assert!(matches!(
                core.store_blob(&content),
                Err(KeelError::DamagedSnapshot { .. })
            ));
            assert!(matches!(
                core.import_updates(b"anything"),
                Err(KeelError::DamagedSnapshot { .. })
            ));
            core.take_in_local_changes().unwrap();
            assert!(core.damaged_snapshot_notice().is_some());
        }

        assert_eq!(files(&dir), before);
    }

    #[test]
    fn an_agent_is_told_of_a_damaged_snapshot_and_writes_no_person() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let damaged = damaged(&dir);
        let before = files(&dir);
        let id: serde_json::Value =
            serde_json::from_slice(&fs::read(dir.join("workspace.json")).unwrap()).unwrap();
        let workspace = WorkspaceSummary {
            id: Some(serde_json::from_value(id["workspace_id"].clone()).unwrap()),
            dir: dir.clone(),
            name: Some("Home".to_owned()),
            read_only: false,
            damaged_snapshot: None,
            problem: None,
        };

        for client in [Client::Cli, Client::Mcp] {
            let identity = AgentIdentity::new("Claude", client).unwrap();
            let mut core = Core::open_as_agent(&workspace, &identity).unwrap();

            assert_fell_back(&mut core, &damaged);
            assert_eq!(people(&core, true).len(), 1);
        }

        assert_eq!(files(&dir), before);
    }

    /// What a client reads of a workspace: the projects, the people, the items, a search for the
    /// first item's title and the activity.
    fn answers(core: &Core) -> Vec<QueryResult> {
        let ask = |query: serde_json::Value| {
            core.query(&serde_json::from_value::<Query>(query).unwrap())
                .unwrap()
        };
        let items = ask(json!({"type": "items"}));
        let QueryResult::Items(page) = &items else {
            panic!("not items: {items:?}");
        };
        let title = page.rows.first().expect("an item").node.title.clone();
        let search = ask(json!({"type": "search", "text": title}));
        assert!(
            matches!(&search, QueryResult::Items(found) if !found.rows.is_empty()),
            "{search:?}"
        );
        vec![
            ask(json!({"type": "list_projects"})),
            ask(json!({"type": "list_people"})),
            items,
            search,
            ask(json!({"type": "activity"})),
        ]
    }

    #[test]
    fn a_pending_migration_does_not_run_past_a_damaged_snapshot() {
        /// The schema version of the committed fixture, one the current build migrates.
        const OLDER: u32 = 4;

        let tmp = TempDir::new();
        let data = tmp.path("data");
        let dir = data.join("workspaces").join("home");
        let id: WorkspaceId = "01900000-0000-7000-8000-000000000001".parse().unwrap();
        let clock = FixedClock::new(Timestamp::from_millis(1_770_000_000_000));
        Store::create(&dir, id, &SeededIdSource::new(7), &clock).unwrap();
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("keel-store")
            .join("tests")
            .join("fixtures")
            .join("schema-v4.bin");
        fs::write(
            dir.join("doc").join("snapshot-1.bin"),
            fs::read(fixture).unwrap(),
        )
        .unwrap();
        // An older build at work, which holds the migration back on its own.
        let slot = dir.join("doc").join("updates").join("12345");
        fs::create_dir_all(&slot).unwrap();
        fs::write(slot.join("owner"), format!("app\n{}\n", person(1))).unwrap();
        let older_build = File::create(slot.join("peer.lock")).unwrap();
        older_build.lock().unwrap();
        let held_back = Core::open(&dir, config(1, 11)).unwrap();
        assert!(held_back.older_writer().is_some());
        let expected = answers(&held_back);
        drop(held_back);
        fs::write(dir.join("doc").join("snapshot-2.bin"), b"damaged").unwrap();
        let before = files(&dir);

        // With the older build at work and without it: closing it would not help, so it is not
        // what the open reports, and once it is gone nothing migrates either.
        for older_build in [Some(older_build), None] {
            let mut core = Core::open(&dir, config(1, 11)).unwrap();

            let notice = core.damaged_snapshot_notice().expect("a notice");
            assert!(notice.contains("doc/snapshot-2.bin"), "{notice}");
            assert_eq!(core.older_writer(), None);
            assert_eq!(
                core.canonical_export().unwrap()["meta"]["schema_version"],
                OLDER
            );
            assert_eq!(answers(&core), expected);
            assert!(!core.index_is_current());
            assert_eq!(
                create_grace(&mut core),
                Err(KeelError::DamagedSnapshot {
                    message: notice,
                    doc_version: OLDER,
                    supported: CURRENT_SCHEMA_VERSION,
                })
            );
            drop(core);
            assert_eq!(files(&dir), before);
            assert!(!data.join("backups").exists(), "no migration, no backup");
            drop(older_build);
        }
    }

    #[test]
    fn a_workspace_that_is_open_falls_back_when_it_is_read_again() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        drop(create(&dir));
        add_project(&dir, "Shed", "SHED", 200);
        compact(&dir);
        let mut core = Core::open(&dir, config(1, 400)).unwrap();
        assert_eq!(core.damaged_snapshot_notice(), None);
        // A newer snapshot that is damaged, as another process's compaction would have written
        // it: this core's next look reads it, fails and opens the workspace again.
        let newest = dir.join("doc").join("snapshot-9.bin");
        fs::write(&newest, b"damaged").unwrap();

        let failed = core.take_in_local_changes();

        assert!(
            matches!(&failed, Err(KeelError::Storage(why)) if why.contains("snapshot-9.bin")),
            "{failed:?}"
        );
        assert!(core.is_read_only());
        let notice = core.damaged_snapshot_notice().expect("a notice");
        assert!(notice.contains("doc/snapshot-9.bin"), "{notice}");
        assert!(matches!(
            create_grace(&mut core),
            Err(KeelError::DamagedSnapshot { .. })
        ));
        assert_eq!(fs::read(&newest).unwrap(), b"damaged");
    }

    #[test]
    fn the_listing_marks_the_workspace_and_a_name_it_cannot_tell_fails_with_the_reason() {
        let tmp = TempDir::new();
        let data = tmp.path("data");
        let dir = data.join("workspaces").join("home");
        drop(create(&dir));
        add_project(&dir, "Shed", "SHED", 200);
        let damaged = damage(&dir);
        let before = files(&dir);

        let listed = list_workspaces(&data).unwrap();

        assert!(listed[0].read_only);
        assert_eq!(listed[0].problem, None);
        let notice = listed[0].damaged_snapshot.clone().expect("a notice");
        damaged.assert_told(&notice);
        assert_eq!(
            Core::open(&dir, config(1, 400))
                .unwrap()
                .damaged_snapshot_notice(),
            Some(notice.clone())
        );
        // The older state's name chooses it; any other name may be the newer one.
        let name = listed[0].name.clone().expect("the older name");
        assert_eq!(choose_workspace(&data, Some(&name)).unwrap(), listed[0]);
        let refused = choose_workspace(&data, Some("Renamed since")).unwrap_err();
        assert!(
            matches!(
                &refused,
                KeelError::Validation(ValidationError::WorkspaceNameUnknown { .. })
            ),
            "{refused:?}"
        );
        let told = refused.to_string();
        assert!(
            told.contains("\"Renamed since\"") && told.contains(&format!("read-only: {notice}")),
            "{told}"
        );
        // The open and the lookups took and changed nothing of the folder.
        assert_eq!(files(&dir), before);
    }

    #[test]
    fn a_newest_snapshot_of_another_workspace_is_told_like_a_damaged_one() {
        let tmp = TempDir::new();
        let dir = tmp.path("data").join("workspaces").join("home");
        drop(create(&dir));
        add_project(&dir, "Shed", "SHED", 200);
        let foreign = tmp.path("foreign");
        drop(Core::create(&foreign, "Elsewhere", &first_person(), config(1, 900)).unwrap());
        fs::copy(
            foreign.join("doc").join("snapshot-1.bin"),
            dir.join("doc").join("snapshot-9.bin"),
        )
        .unwrap();
        let before = files(&dir);

        let mut core = Core::open(&dir, config(1, 400)).unwrap();

        assert!(core.is_read_only());
        assert_eq!(names(&core), ["Shed"]);
        let notice = core.damaged_snapshot_notice().expect("a notice");
        assert!(
            notice.contains("the newest snapshot doc/snapshot-9.bin belongs to another workspace"),
            "{notice}"
        );
        let refused = create_grace(&mut core).unwrap_err();
        assert!(
            matches!(&refused, KeelError::DamagedSnapshot { message, .. } if *message == notice),
            "{refused:?}"
        );
        drop(core);
        let data = tmp.path("data");
        let listed = list_workspaces(&data).unwrap();
        assert!(listed[0].read_only);
        assert_eq!(listed[0].damaged_snapshot, Some(notice));
        assert_eq!(files(&dir), before);

        // A backup holds the state that was loaded, and restoring it is the way back.
        let backup = tmp.path("home.keelbackup");
        Core::open(&dir, config(1, 450))
            .unwrap()
            .backup(&backup, BackupOptions::default())
            .unwrap();
        let options = RestoreOptions {
            set_aside_existing: true,
        };
        let restored = restore(&data, &backup, options).unwrap();
        let mut core = Core::open(&restored.dir, config(1, 500)).unwrap();
        assert_eq!(core.damaged_snapshot_notice(), None);
        assert_eq!(names(&core), ["Shed"]);
        create_grace(&mut core).unwrap();
    }

    #[test]
    fn a_command_whose_compaction_meets_another_workspaces_snapshot_leaves_it_and_tells() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        drop(create(&dir));
        add_project(&dir, "Shed", "SHED", 200);
        let policy = CompactionPolicy {
            max_records: 1,
            max_bytes: u64::MAX,
        };
        let mut core = Core::open(&dir, config(1, 400).with_compaction(policy)).unwrap();
        assert_eq!(core.damaged_snapshot_notice(), None);
        let foreign = tmp.path("foreign");
        drop(Core::create(&foreign, "Elsewhere", &first_person(), config(1, 900)).unwrap());
        let newest = dir.join("doc").join("snapshot-9.bin");
        fs::copy(foreign.join("doc").join("snapshot-1.bin"), &newest).unwrap();
        let foreign_bytes = fs::read(&newest).unwrap();
        let by = core.author();

        // The command is acknowledged; the compaction it triggers is what fails.
        core.execute(&by, create_project("Garden", "GRD")).unwrap();

        assert_eq!(core.compaction_attempts(), 1);
        assert!(core.is_read_only());
        let notice = core.damaged_snapshot_notice().expect("a notice");
        assert!(
            notice.contains("the newest snapshot doc/snapshot-9.bin belongs to another workspace"),
            "{notice}"
        );
        assert_eq!(names(&core), ["Shed", "Garden"]);
        let refused = create_grace(&mut core).unwrap_err();
        assert!(
            matches!(&refused, KeelError::DamagedSnapshot { message, .. } if *message == notice),
            "{refused:?}"
        );
        drop(core);
        assert_eq!(fs::read(&newest).unwrap(), foreign_bytes);
        assert_eq!(
            Core::open(&dir, config(1, 500))
                .unwrap()
                .damaged_snapshot_notice(),
            Some(notice)
        );
    }

    /// A core that is open on a workspace whose only snapshot holds the project Shed, and that
    /// compacts after every command. Returns it with that snapshot.
    fn open_to_compact(dir: &Path) -> (Core, PathBuf) {
        drop(create(dir));
        add_project(dir, "Shed", "SHED", 200);
        let base = compact(dir);
        let policy = CompactionPolicy {
            max_records: 1,
            max_bytes: u64::MAX,
        };
        let core = Core::open(dir, config(1, 400).with_compaction(policy)).unwrap();
        (core, base)
    }

    /// Puts a damaged snapshot above every other of `dir`, or with `foreign` one of another
    /// workspace, and returns its path and content.
    fn add_unusable_snapshot(tmp: &TempDir, dir: &Path, foreign: bool) -> (PathBuf, Vec<u8>) {
        let path = dir.join("doc").join("snapshot-9.bin");
        if foreign {
            let other = tmp.path("foreign");
            drop(Core::create(&other, "Elsewhere", &first_person(), config(1, 900)).unwrap());
            fs::copy(other.join("doc").join("snapshot-1.bin"), &path).unwrap();
        } else {
            fs::write(&path, b"damaged").unwrap();
        }
        let bytes = fs::read(&path).unwrap();
        (path, bytes)
    }

    fn snapshots(dir: &Path) -> Vec<String> {
        let mut found: Vec<String> = fs::read_dir(dir.join("doc"))
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|name| name.starts_with("snapshot-"))
            .collect();
        found.sort();
        found
    }

    /// Asserts that `core` kept the document with `projects` although its folder does not give
    /// it back: it serves it read-only and tells how to save it.
    fn assert_kept(core: &mut Core, projects: &[&str]) -> String {
        assert_eq!(names(core), projects);
        assert!(core.is_read_only());
        assert!(!core.index_is_current());
        let notice = core.damaged_snapshot_notice().expect("a notice");
        assert!(
            notice.contains("back up the workspace before closing Keel"),
            "{notice}"
        );
        let refused = create_grace(core).unwrap_err();
        assert!(
            matches!(&refused, KeelError::DamagedSnapshot { message, .. } if *message == notice),
            "{refused:?}"
        );
        notice
    }

    #[test]
    fn a_refused_compaction_keeps_the_document_its_folder_no_longer_holds() {
        for foreign in [false, true] {
            let tmp = TempDir::new();
            let data = tmp.path("data");
            let dir = data.join("workspaces").join("home");
            let (mut core, base) = open_to_compact(&dir);
            fs::remove_file(&base).unwrap();
            let (newest, newest_bytes) = add_unusable_snapshot(&tmp, &dir, foreign);
            let by = core.author();

            // The command is durable before the compaction runs, and stays acknowledged.
            let executed = core.execute(&by, create_project("Garden", "GRD")).unwrap();

            assert_eq!(core.compaction_attempts(), 1);
            assert_eq!(core.version().unwrap(), executed.version);
            assert_kept(&mut core, &["Shed", "Garden"]);
            // The file the compaction refused on does not fail the looks that follow.
            assert!(!core.take_in_local_changes().unwrap().changed);
            assert_kept(&mut core, &["Shed", "Garden"]);
            // Nothing was written above the file, and the file is as it was.
            assert_eq!(snapshots(&dir), ["snapshot-9.bin"]);
            assert_eq!(fs::read(&newest).unwrap(), newest_bytes);

            // A backup of the running core holds the whole document, and restoring it is the
            // way back.
            let backup = tmp.path("kept.keelbackup");
            core.backup(&backup, BackupOptions::default()).unwrap();
            drop(core);
            assert!(matches!(
                Core::open(&dir, config(1, 500)),
                Err(KeelError::Storage(why)) if why.contains("no snapshot loads")
            ));
            let options = RestoreOptions {
                set_aside_existing: true,
            };
            let restored = restore(&data, &backup, options).unwrap();
            let mut core = Core::open(&restored.dir, config(1, 600)).unwrap();
            assert_eq!(core.damaged_snapshot_notice(), None);
            assert_eq!(names(&core), ["Shed", "Garden"]);
            create_grace(&mut core).unwrap();
            let kept = restored.set_aside[0].join("doc").join("snapshot-9.bin");
            assert_eq!(fs::read(kept).unwrap(), newest_bytes);
        }
    }

    #[test]
    fn a_folder_that_gives_back_less_than_the_core_holds_does_not_replace_its_document() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        drop(create(&dir));
        let older = compact(&dir);
        let older_bytes = fs::read(&older).unwrap();
        add_project(&dir, "Shed", "SHED", 200);
        let base = compact(&dir);
        let policy = CompactionPolicy {
            max_records: 1,
            max_bytes: u64::MAX,
        };
        let mut core = Core::open(&dir, config(1, 400).with_compaction(policy)).unwrap();
        // An older snapshot, from before Shed, is what still loads.
        fs::remove_file(&base).unwrap();
        fs::write(&older, older_bytes).unwrap();
        add_unusable_snapshot(&tmp, &dir, false);
        let by = core.author();

        core.execute(&by, create_project("Garden", "GRD")).unwrap();

        assert_eq!(core.compaction_attempts(), 1);
        assert_kept(&mut core, &["Shed", "Garden"]);
    }

    /// A step to the schema version after the one this build understands.
    const TO_NEXT: &[Migration] = &[Migration {
        from: CURRENT_SCHEMA_VERSION,
        to: CURRENT_SCHEMA_VERSION + 1,
        name: "noop",
        apply: |_, _| Ok(()),
    }];

    /// A client one schema version ahead of this build migrates `dir`, writes the person `name`
    /// and ends. Returns the peer it wrote as.
    fn a_newer_build_writes_a_person(dir: &Path, name: &str) -> PeerId {
        let (mut newer, report) = Store::open_with_registry(
            dir,
            &PeerPolicy::new(author(2)),
            &ahead_of_this_build(TO_NEXT),
            &FixedClock::new(Timestamp::from_millis(1_770_000_000_000)),
        )
        .unwrap();
        let ids = SeededIdSource::new(500);
        let meta = CommitMeta::new(
            ids.next_id(),
            author(2),
            "create_person",
            Timestamp::from_millis(1_770_000_000_001),
        );
        newer
            .command(&meta, |doc| {
                doc.put_person(&Person {
                    id: ids.next_id(),
                    kind: PersonKind::Human,
                    display_name: name.to_owned(),
                    email: None,
                    audit: Audit::created(Timestamp::from_millis(1), SYSTEM_PERSON),
                    tombstone: None,
                })
            })
            .unwrap();
        report.peer
    }

    fn has_person(core: &Core, name: &str) -> bool {
        people(core, false)
            .iter()
            .any(|person| person.display_name == name)
    }

    #[test]
    fn a_folder_that_lost_what_a_compaction_took_in_does_not_replace_the_document() {
        let tmp = TempDir::new();
        let data = tmp.path("data");
        let dir = data.join("workspaces").join("home");
        let (mut core, _) = open_to_compact(&dir);
        let peer = a_newer_build_writes_a_person(&dir, "Newer");
        let by = core.author();
        // The compaction takes the newer schema version in and ends this core's writing.
        core.execute(&by, create_project("Garden", "GRD")).unwrap();
        assert_eq!(core.compaction_attempts(), 1);
        assert!(core.is_read_only());
        assert_eq!(core.damaged_snapshot_notice(), None);
        assert!(has_person(&core, "Newer"));
        // From outside: the newer build's log is damaged, and so is a newer snapshot.
        let segment = dir
            .join("doc")
            .join("updates")
            .join(peer.to_string())
            .join("0.seg");
        let mut bytes = fs::read(&segment).unwrap();
        bytes[80] ^= 0xff;
        fs::write(&segment, bytes).unwrap();
        add_unusable_snapshot(&tmp, &dir, false);

        let failed = core.take_in_local_changes();

        assert!(
            matches!(&failed, Err(KeelError::Storage(why)) if why.contains("snapshot-9.bin")),
            "{failed:?}"
        );
        assert!(has_person(&core, "Newer"));
        assert_kept(&mut core, &["Shed", "Garden"]);

        let backup = tmp.path("kept.keelbackup");
        core.backup(&backup, BackupOptions::default()).unwrap();
        drop(core);
        let options = RestoreOptions {
            set_aside_existing: true,
        };
        let restored = restore(&data, &backup, options).unwrap();
        let core = Core::open(&restored.dir, config(1, 600)).unwrap();
        assert!(has_person(&core, "Newer"));
        assert_eq!(names(&core), ["Shed", "Garden"]);
    }

    #[test]
    fn the_damage_of_a_log_that_an_open_gives_back_less_for_is_reported() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        drop(create(&dir));
        compact(&dir);
        // Shed and Barn are in the log of another person's peer only.
        let mut other = Core::open(&dir, config(2, 200)).unwrap();
        let by = other.author();
        other.execute(&by, create_project("Shed", "SHED")).unwrap();
        other.execute(&by, create_project("Barn", "BARN")).unwrap();
        let peer = other.peer_id().unwrap();
        drop(other);
        let policy = CompactionPolicy {
            max_records: 1,
            max_bytes: u64::MAX,
        };
        let mut core = Core::open(&dir, config(1, 400).with_compaction(policy)).unwrap();
        // A byte of the first record, past the segment's and the record's headers: damage that
        // is final, since a record follows it.
        let segment = dir
            .join("doc")
            .join("updates")
            .join(peer.to_string())
            .join("0.seg");
        let mut bytes = fs::read(&segment).unwrap();
        bytes[80] ^= 0xff;
        fs::write(&segment, bytes).unwrap();
        add_unusable_snapshot(&tmp, &dir, false);
        let by = core.author();

        core.execute(&by, create_project("Garden", "GRD")).unwrap();

        assert_kept(&mut core, &["Shed", "Barn", "Garden"]);
        let damage = core.take_in_local_changes().unwrap().damage;
        assert!(damage.iter().any(|found| found.peer == peer), "{damage:?}");
    }

    #[test]
    fn a_look_for_changes_that_fails_keeps_the_document_its_folder_no_longer_holds() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let (mut core, base) = open_to_compact(&dir);
        fs::remove_file(&base).unwrap();
        add_unusable_snapshot(&tmp, &dir, false);

        let failed = core.take_in_local_changes();

        assert!(
            matches!(&failed, Err(KeelError::Storage(why)) if why.contains("snapshot-9.bin")),
            "{failed:?}"
        );
        assert_kept(&mut core, &["Shed"]);
        assert!(!core.take_in_local_changes().unwrap().changed);
    }

    #[test]
    fn a_restore_is_the_way_back_to_a_workspace_that_can_be_written() {
        let tmp = TempDir::new();
        let data = tmp.path("data");
        let dir = data.join("workspaces").join("home");
        drop(create(&dir));
        add_project(&dir, "Shed", "SHED", 200);
        let backup = tmp.path("home.keelbackup");
        Core::open(&dir, config(1, 250))
            .unwrap()
            .backup(&backup, BackupOptions::default())
            .unwrap();
        let damaged = damage(&dir);
        let damaged_bytes = fs::read(&damaged.newest).unwrap();
        assert!(
            Core::open(&dir, config(1, 400))
                .unwrap()
                .damaged_snapshot_notice()
                .is_some()
        );

        let restored = restore(
            &data,
            &backup,
            RestoreOptions {
                set_aside_existing: true,
            },
        )
        .unwrap();

        let mut core = Core::open(&restored.dir, config(1, 500)).unwrap();
        assert_eq!(core.damaged_snapshot_notice(), None);
        assert_eq!(names(&core), ["Shed"]);
        create_grace(&mut core).unwrap();
        let kept = restored.set_aside[0]
            .join("doc")
            .join(damaged.newest.file_name().unwrap());
        assert_eq!(fs::read(kept).unwrap(), damaged_bytes);
        assert!(matches!(
            core.query(&Query::ListPeople {
                include_deleted: false
            })
            .unwrap(),
            QueryResult::People(found) if found.len() == 2
        ));
    }
}
