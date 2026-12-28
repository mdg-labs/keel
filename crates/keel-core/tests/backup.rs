//! `Core::backup`: what the backup file holds, that writing it changes nothing in the workspace,
//! and what a destination or a failure midway leaves. A backup is checked by unpacking it into a
//! new folder and opening that. Every test works in temporary directories it creates and removes.

mod common;

mod backup {
    use std::collections::BTreeMap;
    use std::fs::{self, File};
    use std::path::{Path, PathBuf};

    use keel_core::{
        BackupOptions, BackupReport, Core, KeelError, Page, PersonKind, Query, QueryResult,
        ValidationError, index_file_name,
    };
    use keel_domain::{FixedClock, SeededIdSource, SystemClock, Timestamp, WorkspaceId};
    use keel_store::test_support::{Migration, Registry};
    use keel_store::{BackupArchive, CURRENT_SCHEMA_VERSION, PeerPolicy, Store};

    use crate::common::{
        TempDir, author, config, create, create_person, create_project, people, person,
    };

    const FORCE: BackupOptions = BackupOptions {
        replace: true,
        document_only: false,
    };

    const BLOB: &[u8] = b"an attachment";

    fn backup(core: &mut Core, dest: &Path) -> BackupReport {
        core.backup(dest, BackupOptions::default()).unwrap()
    }

    fn add_person(core: &mut Core, name: &str) {
        let author = core.author();
        core.execute(&author, create_person(PersonKind::Human, name))
            .unwrap();
    }

    fn names(core: &Core) -> Vec<String> {
        people(core, true)
            .into_iter()
            .map(|person| person.display_name)
            .collect()
    }

    fn history(core: &Core) -> QueryResult {
        core.query(&Query::Activity {
            since: None,
            page: Page::default(),
        })
        .unwrap()
    }

    /// Unpacks the backup into the new workspace folder `dir`, the snapshot as its first one.
    fn unpack(backup: &Path, dir: &Path) {
        let mut archive = BackupArchive::open(backup).unwrap();
        for entry in archive.manifest().entries.clone() {
            let target = if entry.path == "doc/snapshot.bin" {
                dir.join("doc").join("snapshot-1.bin")
            } else {
                dir.join(&entry.path)
            };
            fs::create_dir_all(target.parent().unwrap()).unwrap();
            let mut file = File::create_new(target).unwrap();
            archive.read_entry(&entry.path, &mut file).unwrap();
        }
    }

    fn restored(tmp: &TempDir, backup: &Path, folder: &str) -> Core {
        let dir = tmp.path(folder);
        unpack(backup, &dir);
        Core::open(&dir, config(9, 900)).unwrap()
    }

    /// Every file of the folder with its content, but the lock files, which hold nothing, and
    /// the shared-memory file of the index, which SQLite maps.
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

    fn listing(dir: &Path) -> Vec<String> {
        let mut found: Vec<String> = fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        found.sort();
        found
    }

    fn out(tmp: &TempDir) -> PathBuf {
        let dir = tmp.path("out");
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn place(dir: &Path, entry: &str, content: &[u8]) {
        let path = dir.join(entry);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }

    /// The entry name that the content of the entry `path` would have to have to match it.
    fn entry_of(report: &BackupReport, path: &str) -> String {
        let entry = report.entries.iter().find(|entry| entry.path == path);
        let entry = entry.unwrap_or_else(|| panic!("no entry {path}: {report:?}"));
        format!(
            "attachments/sha256/{}/{}",
            &entry.sha256[..2],
            &entry.sha256[2..]
        )
    }

    #[test]
    fn a_backup_holds_the_document_with_its_history_and_every_attachment() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut core = create(&dir);
        core.execute(&author(1), create_project("Keel", "KEEL"))
            .unwrap();
        add_person(&mut core, "Grace");
        place(&dir, "attachments/sha256/ab/not-its-hash", BLOB);
        place(&dir, "attachments/loose.txt", b"loose");
        let dest = out(&tmp).join("home.keelbackup");
        // Name one blob by what the backup says its checksum is, so that it matches.
        let first = backup(&mut core, &dest);
        let right_name = entry_of(&first, "attachments/sha256/ab/not-its-hash");
        place(&dir, &right_name, BLOB);

        let report = core.backup(&dest, FORCE).unwrap();

        assert_eq!(report.path, dest);
        assert_eq!(report.size, fs::metadata(&dest).unwrap().len());
        assert_eq!(report.version, core.version().unwrap());
        assert_eq!(report.schema_version, CURRENT_SCHEMA_VERSION);
        assert_eq!(report.left_out, []);
        assert_eq!(
            report.mismatched_attachments,
            [
                "attachments/loose.txt",
                "attachments/sha256/ab/not-its-hash"
            ]
        );
        let mut expected = vec![
            "workspace.json",
            "doc/snapshot.bin",
            "attachments/loose.txt",
            "attachments/sha256/ab/not-its-hash",
            right_name.as_str(),
        ];
        expected[2..].sort_unstable();
        let listed: Vec<&str> = report.entries.iter().map(|e| e.path.as_str()).collect();
        assert_eq!(listed, expected);
        assert_eq!(listing(&out(&tmp)), ["home.keelbackup"]);

        let archive = BackupArchive::open(&dest).unwrap();
        let manifest = archive.manifest();
        assert_eq!(manifest.format_version, 1);
        assert_eq!(manifest.workspace_name.as_deref(), Some("Home"));
        let workspace_file: serde_json::Value =
            serde_json::from_slice(&fs::read(dir.join("workspace.json")).unwrap()).unwrap();
        assert_eq!(
            workspace_file["workspace_id"],
            manifest.workspace_id.to_string()
        );
        assert_eq!(manifest.schema_version, CURRENT_SCHEMA_VERSION);
        assert!(manifest.created_at > Timestamp::from_millis(1_760_000_000_000));
        assert_eq!(manifest.keel_version, env!("CARGO_PKG_VERSION"));
        assert!(manifest.attachments);
        assert_eq!(manifest.entries.len(), report.entries.len());
        for (written, reported) in manifest.entries.iter().zip(&report.entries) {
            assert_eq!(
                (&written.path, written.size, written.sha256.as_str()),
                (&reported.path, reported.size, reported.sha256.as_str())
            );
        }

        let copy = restored(&tmp, &dest, "restored");
        assert_eq!(
            copy.canonical_export().unwrap(),
            core.canonical_export().unwrap()
        );
        assert_eq!(copy.version().unwrap(), report.version);
        assert_eq!(history(&copy), history(&core));
        assert_eq!(
            fs::read(tmp.path("restored").join(&right_name)).unwrap(),
            BLOB
        );
        assert_eq!(
            fs::read(tmp.path("restored").join("attachments/loose.txt")).unwrap(),
            b"loose"
        );
    }

    #[test]
    fn a_backup_of_the_document_only_leaves_the_attachments_out() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut core = create(&dir);
        place(&dir, "attachments/loose.txt", b"loose");
        let dest = out(&tmp).join("doc.keelbackup");
        let options = BackupOptions {
            replace: false,
            document_only: true,
        };

        let report = core.backup(&dest, options).unwrap();

        let listed: Vec<&str> = report.entries.iter().map(|e| e.path.as_str()).collect();
        assert_eq!(listed, ["workspace.json", "doc/snapshot.bin"]);
        assert!(!BackupArchive::open(&dest).unwrap().manifest().attachments);
    }

    #[test]
    fn a_backup_holds_what_another_process_wrote_and_this_one_had_not_read() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut first = create(&dir);
        let mut second = Core::open(&dir, config(2, 200)).unwrap();
        add_person(&mut second, "Bea");
        assert!(!names(&first).contains(&"Bea".to_owned()));
        let dest = out(&tmp).join("home.keelbackup");

        let report = backup(&mut first, &dest);

        assert_eq!(report.version, second.version().unwrap());
        assert!(names(&restored(&tmp, &dest, "restored")).contains(&"Bea".to_owned()));
        // The backup did not take the record in behind the core's back: the core still learns
        // of it, and announces it, when it looks.
        assert!(!names(&first).contains(&"Bea".to_owned()));
        assert!(first.take_in_local_changes().unwrap().changed);
        assert!(names(&first).contains(&"Bea".to_owned()));
    }

    #[test]
    fn a_backup_writes_nothing_in_the_workspace_and_sends_no_event() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut first = create(&dir);
        let mut second = Core::open(&dir, config(2, 200)).unwrap();
        add_person(&mut second, "Bea");
        drop(second);
        let events = first.subscribe();
        let before = files(&dir);
        assert!(before.contains_key(&dir.join(index_file_name())));
        let (version, past) = (first.version().unwrap(), history(&first));

        backup(&mut first, &out(&tmp).join("home.keelbackup"));

        assert_eq!(files(&dir), before);
        assert_eq!(first.version().unwrap(), version);
        assert_eq!(history(&first), past);
        assert!(events.try_recv().is_none());
    }

    /// A migration from this build's schema version to the next one that changes nothing else.
    const TO_NEXT_SCHEMA: Migration = Migration {
        from: CURRENT_SCHEMA_VERSION,
        to: CURRENT_SCHEMA_VERSION + 1,
        name: "test-next-schema",
        apply: |_, _| Ok(()),
    };

    fn make_newer(dir: &Path) {
        let mut steps = Registry::shipped().migrations().to_vec();
        steps.push(TO_NEXT_SCHEMA);
        let registry = Registry::new(
            Box::leak(steps.into_boxed_slice()),
            CURRENT_SCHEMA_VERSION + 1,
        );
        Store::open_with_registry(dir, &PeerPolicy::new(author(3)), &registry, &SystemClock)
            .unwrap();
    }

    #[test]
    fn a_workspace_of_a_newer_keel_is_backed_up_and_left_as_it_is() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        drop(create(&dir));
        make_newer(&dir);
        let mut core = Core::open(&dir, config(1, 100)).unwrap();
        assert!(core.is_read_only());
        let before = files(&dir);
        let (version, past) = (core.version().unwrap(), history(&core));
        let dest = out(&tmp).join("home.keelbackup");

        let report = backup(&mut core, &dest);

        assert_eq!(report.schema_version, CURRENT_SCHEMA_VERSION + 1);
        assert_eq!(report.version, version);
        assert_eq!(files(&dir), before);
        assert_eq!(core.version().unwrap(), version);
        assert_eq!(history(&core), past);
        let copy = restored(&tmp, &dest, "restored");
        assert!(copy.is_read_only());
        assert_eq!(copy.version().unwrap(), version);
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

    #[test]
    fn a_workspace_an_older_build_holds_is_backed_up_without_being_migrated() {
        const OLDER: u32 = 4;
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let id: WorkspaceId = "01900000-0000-7000-8000-000000000001".parse().unwrap();
        let clock = FixedClock::new(Timestamp::from_millis(1_770_000_000_000));
        Store::create(&dir, id, &SeededIdSource::new(7), &clock).unwrap();
        fs::write(
            dir.join("doc").join("snapshot-1.bin"),
            include_bytes!("../../keel-store/tests/fixtures/schema-v4.bin"),
        )
        .unwrap();
        // The older build is stood in for by what it holds: the workspace lock and the lock of
        // its peer slot.
        let slot = dir.join("doc").join("updates").join("12345");
        fs::create_dir_all(&slot).unwrap();
        fs::write(slot.join("owner"), format!("mcp\n{}\n", person(1))).unwrap();
        let workspace = lock_file(&dir.join("workspace.lock"));
        workspace.lock_shared().unwrap();
        let peer = lock_file(&slot.join("peer.lock"));
        peer.lock().unwrap();
        let mut core = Core::open(&dir, config(1, 100)).unwrap();
        assert!(core.older_writer().is_some());
        let before = files(&dir);
        let version = core.version().unwrap();

        let report = backup(&mut core, &out(&tmp).join("home.keelbackup"));

        assert_eq!(report.schema_version, OLDER);
        assert_eq!(report.version, version);
        assert_eq!(files(&dir), before);
        assert!(core.older_writer().is_some());
    }

    #[test]
    fn a_write_that_fails_midway_leaves_no_file_under_the_destinations_name() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut core = create(&dir);
        place(&dir, "attachments/loose.txt", &vec![7; 200_000]);
        let out = out(&tmp);
        let size = backup(&mut core, &out.join("whole.keelbackup")).size;
        fs::remove_file(out.join("whole.keelbackup")).unwrap();
        let dest = out.join("home.keelbackup");

        // At the first byte, inside the snapshot, inside the attachment and at the very end.
        for after in [0, 100, size / 2, size - 1] {
            core.fail_next_backup_write(after);
            let failed = core.backup(&dest, BackupOptions::default());

            assert!(
                matches!(&failed, Err(KeelError::Storage(why)) if why.contains("no space left")),
                "after {after}: {failed:?}"
            );
            assert_eq!(listing(&out), Vec::<String>::new(), "after {after}");
        }

        fs::write(&dest, b"the backup of yesterday").unwrap();
        core.fail_next_backup_write(size / 2);
        core.backup(&dest, FORCE).unwrap_err();
        assert_eq!(listing(&out), ["home.keelbackup"]);
        assert_eq!(fs::read(&dest).unwrap(), b"the backup of yesterday");
        core.backup(&dest, FORCE).unwrap();
        BackupArchive::open(&dest).unwrap();
    }

    fn refused_destination(result: Result<BackupReport, KeelError>) -> String {
        match result {
            Err(KeelError::Validation(ValidationError::BackupDestination(why))) => why,
            other => panic!("not a refused destination: {other:?}"),
        }
    }

    #[test]
    fn a_file_at_the_destination_is_replaced_only_when_asked_to() {
        let tmp = TempDir::new();
        let mut core = create(&tmp.path("ws"));
        let out = out(&tmp);
        let dest = out.join("home.keelbackup");
        fs::write(&dest, b"keep me").unwrap();

        let why = refused_destination(core.backup(&dest, BackupOptions::default()));

        assert!(why.contains("exists already"), "{why}");
        assert_eq!(fs::read(&dest).unwrap(), b"keep me");
        assert_eq!(listing(&out), ["home.keelbackup"]);
        core.backup(&dest, FORCE).unwrap();
        BackupArchive::open(&dest).unwrap();
        assert_eq!(listing(&out), ["home.keelbackup"]);
    }

    #[test]
    fn a_destination_inside_the_workspace_folder_is_refused_and_nothing_is_replaced() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut core = create(&dir);
        let before = files(&dir);

        for inside in [
            dir.join("workspace.json"),
            dir.join("doc").join("snapshot-1.bin"),
            dir.join("attachments").join("home.keelbackup"),
            dir.join("doc").join("..").join("home.keelbackup"),
        ] {
            let why = refused_destination(core.backup(&inside, FORCE));
            assert!(why.contains("inside the workspace folder"), "{why}");
        }

        assert_eq!(files(&dir), before);
    }

    /// Makes `at` a link to the folder `to`: a junction on Windows, which needs no privilege.
    fn link_folder(at: &Path, to: &Path) {
        #[cfg(unix)]
        std::os::unix::fs::symlink(to, at).unwrap();
        #[cfg(windows)]
        {
            let made = std::process::Command::new("cmd")
                .args(["/C", "mklink", "/J"])
                .arg(at)
                .arg(to)
                .output()
                .unwrap();
            assert!(made.status.success(), "{made:?}");
        }
    }

    #[test]
    fn a_link_under_the_attachments_fails_the_backup_instead_of_being_followed() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut core = create(&dir);
        let elsewhere = tmp.path("elsewhere");
        place(&elsewhere, "private.txt", b"not part of the workspace");
        let dest = out(&tmp).join("home.keelbackup");

        let link = dir.join("attachments").join("link");
        link_folder(&link, &elsewhere);
        let below = core.backup(&dest, BackupOptions::default());

        fs::remove_dir(&link)
            .or_else(|_| fs::remove_file(&link))
            .unwrap();
        fs::remove_dir(dir.join("attachments")).unwrap();
        link_folder(&dir.join("attachments"), &elsewhere);
        let root = core.backup(&dest, BackupOptions::default());

        for failed in [below, root] {
            assert!(
                matches!(&failed, Err(KeelError::Storage(why)) if why.contains("links")),
                "{failed:?}"
            );
        }
        assert_eq!(listing(&out(&tmp)), Vec::<String>::new());
    }

    #[test]
    fn a_folder_that_holds_another_workspace_by_now_is_not_backed_up() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut core = create(&dir);
        let file = dir.join("workspace.json");
        let mut other: serde_json::Value =
            serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
        other["workspace_id"] = "01900000-0000-7000-8000-000000000099".into();
        fs::write(&file, serde_json::to_vec(&other).unwrap()).unwrap();

        let failed = core.backup(&out(&tmp).join("home.keelbackup"), FORCE);

        assert!(
            matches!(&failed, Err(KeelError::Storage(why)) if why.contains("not ")),
            "{failed:?}"
        );
        assert_eq!(listing(&out(&tmp)), Vec::<String>::new());
    }

    /// Compacts the workspace folder, which nothing else may have open, and returns the path of
    /// the snapshot that was written.
    fn compact(dir: &Path) -> PathBuf {
        let (mut store, _) = Store::open(dir, &PeerPolicy::new(author(3))).unwrap();
        let number = store.compact().unwrap().snapshot;
        dir.join("doc").join(format!("snapshot-{number}.bin"))
    }

    #[test]
    fn a_damaged_snapshot_newer_than_the_one_the_open_fell_back_to_fails_the_backup() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        drop(create(&dir));
        let older = compact(&dir);
        let older_bytes = fs::read(&older).unwrap();
        let mut core = Core::open(&dir, config(1, 300)).unwrap();
        add_person(&mut core, "Grace");
        drop(core);
        let newest = compact(&dir);
        // What a compaction that died before it removed the older snapshot leaves, with the
        // newest one damaged.
        fs::write(&older, older_bytes).unwrap();
        let mut bytes = fs::read(&newest).unwrap();
        let middle = bytes.len() / 2;
        bytes[middle] ^= 0xff;
        fs::write(&newest, bytes).unwrap();
        let mut core = Core::open(&dir, config(1, 400)).unwrap();
        assert!(!names(&core).contains(&"Grace".to_owned()));
        let out = out(&tmp);
        let dest = out.join("home.keelbackup");
        fs::write(&dest, b"the backup of yesterday").unwrap();

        let failed = core.backup(&dest, FORCE);

        let name = newest.file_name().unwrap().to_str().unwrap();
        assert!(
            matches!(&failed, Err(KeelError::Storage(why))
                if why.contains(name) && why.contains("damaged")),
            "{failed:?}"
        );
        assert_eq!(listing(&out), ["home.keelbackup"]);
        assert_eq!(fs::read(&dest).unwrap(), b"the backup of yesterday");
    }

    #[test]
    fn a_backup_says_what_of_a_damaged_log_it_does_not_hold() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut first = create(&dir);
        let mut second = Core::open(&dir, config(2, 200)).unwrap();
        add_person(&mut second, "Bea");
        let peer = second.peer_id().unwrap();
        drop(second);
        let segment = dir
            .join("doc")
            .join("updates")
            .join(peer.to_string())
            .join("0.seg");
        let mut bytes = fs::read(&segment).unwrap();
        *bytes.last_mut().unwrap() ^= 0xff;
        fs::write(&segment, bytes).unwrap();
        let dest = out(&tmp).join("home.keelbackup");

        let report = backup(&mut first, &dest);

        assert_eq!(report.left_out.len(), 1, "{report:?}");
        assert_eq!(report.left_out[0].peer, peer);
        assert_eq!(report.left_out[0].segment, 0);
        assert!(!names(&restored(&tmp, &dest, "restored")).contains(&"Bea".to_owned()));
    }

    #[test]
    fn a_backup_says_which_record_waits_for_predecessors_that_are_in_no_log() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut first = create(&dir);
        let mut second = Core::open(&dir, config(2, 200)).unwrap();
        add_person(&mut second, "Bea");
        add_person(&mut second, "Cy");
        let peer = second.peer_id().unwrap();
        drop(second);
        let segment = dir
            .join("doc")
            .join("updates")
            .join(peer.to_string())
            .join("0.seg");
        // Takes the first record out: a 56-byte segment header, then records of a length, a
        // checksum (4 bytes each) and that many bytes.
        let mut bytes = fs::read(&segment).unwrap();
        let length = u32::from_le_bytes(bytes[56..60].try_into().unwrap()) as usize;
        bytes.drain(56..56 + 8 + length);
        fs::write(&segment, bytes).unwrap();
        let dest = out(&tmp).join("home.keelbackup");

        let report = backup(&mut first, &dest);

        assert_eq!(report.left_out.len(), 1, "{report:?}");
        assert_eq!(
            (report.left_out[0].peer, report.left_out[0].offset),
            (peer, 56)
        );
        assert!(report.left_out[0].detail.contains("predecessors"));
        let held = names(&restored(&tmp, &dest, "restored"));
        assert!(!held.contains(&"Cy".to_owned()), "{held:?}");
    }
}
