//! `keel_core::restore`: what a restored workspace holds, what a restore refuses without writing
//! anything, what it does with a workspace that is there already, and what a restore that is
//! killed or fails midway leaves. Every test works in temporary data folders it creates and
//! removes.

mod common;

mod restore {
    use std::cell::{Cell, RefCell};
    use std::collections::BTreeMap;
    use std::fs::{self, File, OpenOptions};
    use std::path::{Path, PathBuf};
    use std::process::{Child, Command, ExitStatus, Stdio};
    use std::rc::Rc;
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    use keel_core::{
        BackupOptions, Core, KeelError, Page, PersonKind, Query, QueryResult, RestoreOptions,
        RestoreReport, ValidationError, index_file_name, list_workspaces, restore, restore_hooked,
    };
    use keel_domain::WorkspaceId;
    use keel_store::test_support::on_lock_busy;
    use keel_store::{CURRENT_SCHEMA_VERSION, PeerPolicy, RestoreStage, Store};

    use crate::common::{
        TempDir, ahead_of_this_build, author, config, create_person, create_project, first_person,
    };

    const SET_ASIDE: RestoreOptions = RestoreOptions {
        set_aside_existing: true,
    };
    const REFUSE: RestoreOptions = RestoreOptions {
        set_aside_existing: false,
    };

    /// An attachment under the name its content gives it, and one under another name.
    const ADDRESSED: &str =
        "attachments/sha256/ab/cdef0000000000000000000000000000000000000000000000000000000000";
    const LOOSE: &str = "attachments/loose.txt";

    const CHILD_ENV: &str = "KEEL_TEST_RESTORE_CHILD";
    const CHILD_DATA_ENV: &str = "KEEL_TEST_RESTORE_DATA";
    const CHILD_FILE_ENV: &str = "KEEL_TEST_RESTORE_FILE";
    const CHILD_BACKUP_ENV: &str = "KEEL_TEST_RESTORE_BACKUP";
    const CHILD_STAGE_ENV: &str = "KEEL_TEST_RESTORE_STAGE";
    const WAIT: Duration = Duration::from_secs(60);

    /// The stages every restore passes; [`RestoreStage::ExistingSetAside`] comes after them
    /// when something is set aside.
    const STAGES: [RestoreStage; 4] = [
        RestoreStage::FolderLocked,
        RestoreStage::MarkerWritten,
        RestoreStage::SnapshotWritten,
        RestoreStage::FilesWritten,
    ];

    fn place(dir: &Path, entry: &str, content: &[u8]) {
        let path = dir.join(entry);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }

    fn add_person(core: &mut Core, name: &str) {
        let author = core.author();
        core.execute(&author, create_person(PersonKind::Human, name))
            .unwrap();
    }

    /// A data folder with one workspace, in the folder `home`, with history and two
    /// attachments.
    fn home(tmp: &TempDir) -> (PathBuf, PathBuf) {
        let data = tmp.path("source");
        let dir = data.join("workspaces").join("home");
        let mut core = Core::create(&dir, "Home", &first_person(), config(1, 100)).unwrap();
        let author = core.author();
        core.execute(&author, create_project("Keel", "KEEL"))
            .unwrap();
        add_person(&mut core, "Grace");
        drop(core);
        place(&dir, ADDRESSED, b"addressed");
        place(&dir, LOOSE, b"loose");
        (data, dir)
    }

    fn open(dir: &Path) -> Core {
        Core::open(dir, config(2, 900)).unwrap()
    }

    fn id_of(dir: &Path) -> WorkspaceId {
        let file = fs::read(dir.join("workspace.json")).unwrap();
        let value: serde_json::Value = serde_json::from_slice(&file).unwrap();
        value["workspace_id"].as_str().unwrap().parse().unwrap()
    }

    fn back_up(tmp: &TempDir, dir: &Path, name: &str, document_only: bool) -> PathBuf {
        let dest = tmp.path(name);
        open(dir)
            .backup(
                &dest,
                BackupOptions {
                    replace: false,
                    document_only,
                },
            )
            .unwrap();
        dest
    }

    fn history(core: &Core) -> QueryResult {
        core.query(&Query::Activity {
            since: None,
            page: Page::default(),
        })
        .unwrap()
    }

    /// Everything below `dir`, folders included, but the content of lock files (a held one
    /// cannot be read on Windows) and the shared-memory file of an index.
    fn tree(dir: &Path) -> BTreeMap<PathBuf, Option<Vec<u8>>> {
        fn walk(root: &Path, at: &Path, into: &mut BTreeMap<PathBuf, Option<Vec<u8>>>) {
            for entry in fs::read_dir(at).unwrap() {
                let path = entry.unwrap().path();
                let name = path.file_name().unwrap().to_string_lossy().into_owned();
                let shown = path.strip_prefix(root).unwrap().to_path_buf();
                if path.is_dir() {
                    into.insert(shown, None);
                    walk(root, &path, into);
                } else if path.extension().is_some_and(|ext| ext == "lock") {
                    into.insert(shown, Some(Vec::new()));
                } else if !name.ends_with("-shm") {
                    into.insert(shown, Some(fs::read(path).unwrap()));
                }
            }
        }
        let mut found = BTreeMap::new();
        if dir.exists() {
            walk(dir, dir, &mut found);
        }
        found
    }

    fn folders(dir: &Path) -> Vec<String> {
        let Ok(entries) = fs::read_dir(dir) else {
            return Vec::new();
        };
        let mut found: Vec<String> = entries
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        found.sort();
        found
    }

    /// The folders of the workspaces `list_workspaces` finds in `data`.
    fn listed(data: &Path) -> Vec<PathBuf> {
        list_workspaces(data)
            .unwrap()
            .into_iter()
            .map(|summary| summary.dir)
            .collect()
    }

    fn validation(result: Result<RestoreReport, KeelError>) -> ValidationError {
        match result {
            Err(KeelError::Validation(error)) => error,
            other => panic!("not a validation error: {other:?}"),
        }
    }

    fn assert_complete(dir: &Path) {
        assert!(dir.join("workspace.json").is_file(), "{}", dir.display());
        for gone in ["workspace.creating", "workspace.restoring"] {
            assert!(!dir.join(gone).exists(), "{gone} in {}", dir.display());
        }
        assert_eq!(fs::read(dir.join(ADDRESSED)).unwrap(), b"addressed");
        assert_eq!(fs::read(dir.join(LOOSE)).unwrap(), b"loose");
        let core = open(dir);
        assert!(!core.is_read_only());
    }

    #[test]
    fn a_restored_workspace_is_the_backed_up_one() {
        let tmp = TempDir::new();
        let (_, dir) = home(&tmp);
        let backup = back_up(&tmp, &dir, "home.keelbackup", false);
        let original = open(&dir);
        let export = original.canonical_export().unwrap();
        let activity = history(&original);
        drop(original);
        let data = tmp.path("target").join("not").join("there");

        let report = restore(&data, &backup, REFUSE).unwrap();

        let id = id_of(&dir);
        let restored = data.join("workspaces").join(format!("{id}-restored"));
        assert_eq!(
            report,
            RestoreReport {
                workspace_id: id,
                name: Some("Home".to_owned()),
                dir: restored.clone(),
                schema_version: CURRENT_SCHEMA_VERSION,
                read_only: false,
                attachments_in_backup: true,
                attachments: 2,
                set_aside: Vec::new(),
            }
        );
        assert_eq!(listed(&data), std::slice::from_ref(&restored));
        assert_eq!(
            fs::read(restored.join("workspace.json")).unwrap(),
            fs::read(dir.join("workspace.json")).unwrap()
        );
        assert!(!restored.join(index_file_name()).exists());
        assert!(!data.join("replaced").exists());
        let mut core = open(&restored);
        assert!(restored.join(index_file_name()).is_file());
        assert_eq!(core.canonical_export().unwrap(), export);
        assert_eq!(history(&core), activity);
        add_person(&mut core, "Edsger");
        drop(core);
        assert_complete(&restored);
    }

    fn crc32(bytes: &[u8]) -> u32 {
        !bytes.iter().fold(!0_u32, |mut crc, byte| {
            crc ^= u32::from(*byte);
            for _ in 0..8 {
                crc = (crc >> 1) ^ (0xEDB8_8320 & (crc & 1).wrapping_neg());
            }
            crc
        })
    }

    fn replace_all(bytes: &mut [u8], from: &[u8], to: &[u8]) -> usize {
        assert_eq!(from.len(), to.len());
        let mut found = 0;
        for at in 0..=bytes.len() - from.len() {
            if &bytes[at..at + from.len()] == from {
                bytes[at..at + from.len()].copy_from_slice(to);
                found += 1;
            }
        }
        found
    }

    fn position(bytes: &[u8], wanted: &[u8]) -> usize {
        bytes
            .windows(wanted.len())
            .position(|window| window == wanted)
            .unwrap()
    }

    /// Writes `backup` to `dest` with `from` replaced by `to` everywhere, with the zip checksum
    /// of the manifest (the last entry, stored uncompressed) made right again, so that only
    /// what the manifest says is wrong with the archive.
    fn patched(backup: &Path, dest: &Path, from: &str, to: &str) -> PathBuf {
        let mut bytes = fs::read(backup).unwrap();
        let manifest = |bytes: &[u8]| {
            // workspace.json starts the same way; the manifest is the later of the two.
            let opening = b"{\n  \"format_version\"";
            let start = bytes
                .windows(opening.len())
                .rposition(|window| window == opening)
                .unwrap();
            let end = start + position(&bytes[start..], b"PK\x01\x02");
            crc32(&bytes[start..end]).to_le_bytes()
        };
        let before = manifest(&bytes);
        assert!(
            replace_all(&mut bytes, from.as_bytes(), to.as_bytes()) > 0,
            "{from}"
        );
        let after = manifest(&bytes);
        if before != after {
            assert_eq!(replace_all(&mut bytes, &before, &after), 2);
        }
        fs::write(dest, bytes).unwrap();
        dest.to_path_buf()
    }

    /// Restoring `file` is refused with what `expected` accepts, into a data folder that does
    /// not exist, which stays away, and over the workspace it is a backup of, which stays
    /// untouched.
    fn assert_refused(
        tmp: &TempDir,
        source: &Path,
        file: &Path,
        expected: impl Fn(&ValidationError) -> bool,
    ) {
        let empty = tmp.path("empty");
        for (data, options) in [(empty.as_path(), REFUSE), (source, SET_ASIDE)] {
            let before = tree(data);
            let error = validation(restore(data, file, options));
            assert!(expected(&error), "{}: {error:?}", file.display());
            assert_eq!(tree(data), before, "{}", file.display());
        }
        assert!(!empty.exists());
    }

    fn bad(reason: &'static str) -> impl Fn(&ValidationError) -> bool {
        move |error| match error {
            ValidationError::BadBackup { reason: found, .. } => found.contains(reason),
            _ => false,
        }
    }

    #[test]
    fn a_truncated_archive_is_refused_and_nothing_is_written() {
        let tmp = TempDir::new();
        let (data, dir) = home(&tmp);
        let backup = back_up(&tmp, &dir, "home.keelbackup", false);
        let whole = fs::read(&backup).unwrap();
        let cut = tmp.path("cut.keelbackup");
        for length in [0, 10, whole.len() / 2, whole.len() - 1] {
            fs::write(&cut, &whole[..length]).unwrap();
            assert_refused(&tmp, &data, &cut, bad(""));
        }
    }

    #[test]
    fn a_checksum_mismatch_is_refused_and_nothing_is_written() {
        let tmp = TempDir::new();
        let (data, dir) = home(&tmp);
        let backup = back_up(&tmp, &dir, "home.keelbackup", false);

        // The content differs from what the zip archive recorded.
        let mut bytes = fs::read(&backup).unwrap();
        assert_eq!(replace_all(&mut bytes, b"addressed", b"addresseD"), 1);
        let flipped = tmp.path("flipped.keelbackup");
        fs::write(&flipped, bytes).unwrap();
        assert_refused(&tmp, &data, &flipped, bad(""));

        // The archive is sound and the manifest has another checksum for an entry.
        let sha256 = keel_store::BackupArchive::open(&backup)
            .unwrap()
            .manifest()
            .entries
            .iter()
            .find(|entry| entry.path == LOOSE)
            .unwrap()
            .sha256
            .to_string();
        let other = format!(
            "{}{}",
            if sha256.starts_with('0') { "1" } else { "0" },
            &sha256[1..]
        );
        let mismatched = patched(&backup, &tmp.path("sum.keelbackup"), &sha256, &other);
        assert_refused(&tmp, &data, &mismatched, bad("size or checksum differs"));
    }

    #[test]
    fn a_newer_backup_format_is_refused_and_nothing_is_written() {
        let tmp = TempDir::new();
        let (data, dir) = home(&tmp);
        let backup = back_up(&tmp, &dir, "home.keelbackup", false);
        let id = id_of(&dir);
        let newer = patched(
            &backup,
            &tmp.path("newer.keelbackup"),
            &format!("\"format_version\": 1,\n  \"workspace_id\": \"{id}\",\n  \"workspace_name\""),
            &format!("\"format_version\": 2,\n  \"workspace_id\": \"{id}\",\n  \"workspace_name\""),
        );

        assert_refused(&tmp, &data, &newer, |error| {
            matches!(
                error,
                ValidationError::NewerBackup {
                    found: 2,
                    supported: 1
                }
            )
        });
    }

    #[test]
    fn a_backup_whose_parts_name_two_workspaces_is_refused_and_nothing_is_written() {
        let tmp = TempDir::new();
        let (data, dir) = home(&tmp);
        let backup = back_up(&tmp, &dir, "home.keelbackup", false);
        let id = id_of(&dir).to_string();
        let other = "01900000-0000-7000-8000-0000000000ff";
        // workspace.json is patched back, so only the manifest names another workspace than
        // the two entries it lists.
        let line = format!("\"workspace_id\": \"{id}\",\n  \"workspace_name\"");
        let changed = format!("\"workspace_id\": \"{other}\",\n  \"workspace_name\"");
        let mixed = patched(&backup, &tmp.path("mixed.keelbackup"), &line, &changed);

        assert_refused(&tmp, &data, &mixed, bad("the manifest names workspace"));
    }

    #[cfg(windows)]
    #[test]
    fn a_name_windows_cannot_keep_is_refused_and_nothing_is_written() {
        let tmp = TempDir::new();
        let (data, dir) = home(&tmp);
        place(&dir, "attachments/notes_", b"notes");
        let backup = back_up(&tmp, &dir, "home.keelbackup", false);
        let dotted = patched(
            &backup,
            &tmp.path("dotted.keelbackup"),
            "attachments/notes_",
            "attachments/notes.",
        );

        assert_refused(&tmp, &data, &dotted, bad("a name Windows cannot keep"));
    }

    #[test]
    fn a_backup_of_a_newer_document_restores_and_opens_read_only() {
        static TO_NEXT: &[keel_store::test_support::Migration] =
            &[keel_store::test_support::Migration {
                from: CURRENT_SCHEMA_VERSION,
                to: CURRENT_SCHEMA_VERSION + 1,
                name: "test-next-schema",
                apply: |_, _| Ok(()),
            }];
        let tmp = TempDir::new();
        let (_, dir) = home(&tmp);
        let clock = keel_domain::SystemClock;
        Store::open_with_registry(
            &dir,
            &PeerPolicy::new(author(3)),
            &ahead_of_this_build(TO_NEXT),
            &clock,
        )
        .unwrap();
        let backup = back_up(&tmp, &dir, "newer.keelbackup", false);
        let data = tmp.path("target");

        let report = restore(&data, &backup, REFUSE).unwrap();

        assert_eq!(report.schema_version, CURRENT_SCHEMA_VERSION + 1);
        assert!(report.read_only);
        let mut core = open(&report.dir);
        assert!(core.is_read_only());
        let author = core.author();
        let refused = core.execute(&author, create_person(PersonKind::Human, "Edsger"));
        assert!(
            matches!(refused, Err(KeelError::ReadOnly { .. })),
            "{refused:?}"
        );
    }

    #[test]
    fn a_workspace_that_is_there_already_is_refused_and_named() {
        let tmp = TempDir::new();
        let (data, dir) = home(&tmp);
        let backup = back_up(&tmp, &dir, "home.keelbackup", false);
        let before = tree(&data);

        let error = validation(restore(&data, &backup, REFUSE));

        assert_eq!(
            error,
            ValidationError::WorkspaceExists {
                workspace: id_of(&dir).to_string(),
                name: Some("Home".to_owned()),
                folders: vec![dir.display().to_string()],
            }
        );
        let message = error.to_string();
        assert!(message.contains("\"Home\""), "{message}");
        assert!(message.contains(&dir.display().to_string()), "{message}");
        assert_eq!(tree(&data), before);
    }

    #[test]
    fn setting_the_existing_workspace_aside_moves_it_whole_and_restores() {
        let tmp = TempDir::new();
        let (data, dir) = home(&tmp);
        let backup = back_up(&tmp, &dir, "home.keelbackup", false);
        // What came after the backup is only in the folder that is replaced.
        add_person(&mut open(&dir), "Later");
        place(&dir, "attachments/later.txt", b"later");
        let id = id_of(&dir).to_string();
        let before = tree(&dir);

        let report = restore(&data, &backup, SET_ASIDE).unwrap();

        let [aside] = &report.set_aside[..] else {
            panic!("{report:?}");
        };
        assert_eq!(aside.parent(), Some(data.join("replaced").as_path()));
        let name = aside.file_name().unwrap().to_str().unwrap();
        let time = name.strip_prefix(&format!("{id}-")).unwrap();
        assert!(time.parse::<i64>().unwrap() > 1_600_000_000_000, "{name}");
        assert_eq!(tree(aside), before);
        assert!(!dir.exists());
        let first = data.join("workspaces").join(format!("{id}-restored"));
        assert_eq!(report.dir, first);
        assert_eq!(listed(&data), std::slice::from_ref(&report.dir));
        assert!(!report.dir.join("attachments").join("later.txt").exists());
        assert_complete(&report.dir);

        // Again, over the restored folder.
        let again = restore(&data, &backup, SET_ASIDE).unwrap();
        assert_eq!(
            again.dir,
            data.join("workspaces").join(format!("{id}-restored-2"))
        );
        assert_eq!(again.set_aside.len(), 1);
        assert_ne!(again.set_aside, report.set_aside);
        assert_eq!(listed(&data), std::slice::from_ref(&again.dir));
        assert_eq!(tree(aside), before);
        assert_complete(&again.dir);
    }

    #[test]
    fn every_folder_that_holds_the_workspace_is_set_aside() {
        let tmp = TempDir::new();
        let (data, dir) = home(&tmp);
        let backup = back_up(&tmp, &dir, "home.keelbackup", false);
        let copy = data.join("workspaces").join("copy");
        crate::common::copy_dir(&dir, &copy);

        let error = validation(restore(&data, &backup, REFUSE));
        let ValidationError::WorkspaceExists { folders: held, .. } = error else {
            panic!("{error:?}");
        };
        assert_eq!(
            held,
            [copy.display().to_string(), dir.display().to_string()]
        );

        let report = restore(&data, &backup, SET_ASIDE).unwrap();
        assert_eq!(report.set_aside.len(), 2);
        assert_eq!(listed(&data), std::slice::from_ref(&report.dir));
        assert_eq!(folders(&data.join("replaced")).len(), 2);
    }

    #[test]
    fn a_damaged_folder_named_by_the_workspace_is_set_aside_not_overwritten() {
        let tmp = TempDir::new();
        let (_, dir) = home(&tmp);
        let backup = back_up(&tmp, &dir, "home.keelbackup", false);
        let id = id_of(&dir).to_string();
        let as_restored = format!("{id}-restored");
        for (case, name, damage) in [
            ("unreadable", &id, Some(b"not json".as_slice())),
            ("missing", &id, None),
            ("restored", &as_restored, Some(b"not json".as_slice())),
        ] {
            let data = tmp.path(case);
            let damaged = data.join("workspaces").join(name);
            crate::common::copy_dir(&dir, &damaged);
            match damage {
                Some(bytes) => fs::write(damaged.join("workspace.json"), bytes).unwrap(),
                None => fs::remove_file(damaged.join("workspace.json")).unwrap(),
            }
            let before = tree(&damaged);

            let error = validation(restore(&data, &backup, REFUSE));
            assert!(
                matches!(error, ValidationError::WorkspaceExists { .. }),
                "{case}: {error:?}"
            );
            assert_eq!(tree(&damaged), before, "{case}");

            let report = restore(&data, &backup, SET_ASIDE).unwrap();
            assert_eq!(tree(&report.set_aside[0]), before, "{case}");
            // The new folder is made while the damaged one is still there.
            let beside = data.join("workspaces").join(if name == &id {
                as_restored.clone()
            } else {
                format!("{id}-restored-2")
            });
            assert_eq!(report.dir, beside, "{case}");
            assert_eq!(listed(&data), [beside], "{case}");
            assert_complete(&report.dir);
        }
    }

    #[test]
    fn another_workspace_in_the_folder_of_that_name_is_left_alone() {
        let tmp = TempDir::new();
        let (_, dir) = home(&tmp);
        let backup = back_up(&tmp, &dir, "home.keelbackup", false);
        let id = id_of(&dir).to_string();
        let data = tmp.path("target");
        let taken = data.join("workspaces").join(format!("{id}-restored"));
        drop(Core::create(&taken, "Other", &first_person(), config(1, 7)).unwrap());
        let before = tree(&taken);

        let report = restore(&data, &backup, SET_ASIDE).unwrap();

        assert_eq!(report.set_aside, Vec::<PathBuf>::new());
        assert_eq!(
            report.dir,
            data.join("workspaces").join(format!("{id}-restored-2"))
        );
        assert_eq!(tree(&taken), before);
    }

    #[test]
    fn a_backup_of_the_document_only_restores_the_document_and_no_attachments() {
        let tmp = TempDir::new();
        let (data, dir) = home(&tmp);
        let backup = back_up(&tmp, &dir, "document.keelbackup", true);
        let export = open(&dir).canonical_export().unwrap();

        let report = restore(&data, &backup, SET_ASIDE).unwrap();

        assert!(!report.attachments_in_backup);
        assert_eq!(report.attachments, 0);
        assert_eq!(
            folders(&report.dir.join("attachments")),
            Vec::<String>::new()
        );
        assert_eq!(open(&report.dir).canonical_export().unwrap(), export);
        // The attachments are not carried over: they stay with the folder that held them.
        let aside = &report.set_aside[0];
        assert_eq!(fs::read(aside.join(ADDRESSED)).unwrap(), b"addressed");
        assert_eq!(fs::read(aside.join(LOOSE)).unwrap(), b"loose");
    }

    #[test]
    fn the_backup_before_a_migration_restores() {
        let tmp = TempDir::new();
        let data = tmp.path("data");
        let dir = data.join("workspaces").join("old");
        let core = Core::create(&dir, "Home", &first_person(), config(1, 100)).unwrap();
        drop(core);
        fs::write(
            dir.join("doc").join("snapshot-9.bin"),
            include_bytes!("../../keel-store/tests/fixtures/schema-v4.bin"),
        )
        .unwrap();
        // The fixture is the document of another workspace, so the folder takes its ID.
        let id = keel_store::WorkspaceDoc::from_snapshot(include_bytes!(
            "../../keel-store/tests/fixtures/schema-v4.bin"
        ))
        .unwrap()
        .workspace_id()
        .unwrap();
        let file = fs::read_to_string(dir.join("workspace.json")).unwrap();
        fs::write(
            dir.join("workspace.json"),
            file.replace(&id_of(&dir).to_string(), &id.to_string()),
        )
        .unwrap();
        drop(open(&dir));
        let [written] = &folders(&data.join("backups").join(id.to_string()))[..] else {
            panic!("no backup before the migration");
        };

        let report = restore(
            &tmp.path("target"),
            &data.join("backups").join(id.to_string()).join(written),
            REFUSE,
        )
        .unwrap();

        assert_eq!(report.schema_version, 4);
        assert!(!report.read_only);
        assert!(!report.attachments_in_backup);
        assert!(!open(&report.dir).is_read_only());
    }

    fn lock(path: &Path, shared: bool) -> File {
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(path)
            .unwrap();
        if shared {
            file.try_lock_shared().unwrap();
        } else {
            file.try_lock().unwrap();
        }
        file
    }

    fn assert_in_use(data: &Path, backup: &Path, dir: &Path) {
        let before = tree(data);
        let error = validation(restore(data, backup, SET_ASIDE));
        let ValidationError::WorkspaceInUse { folder, reason } = &error else {
            panic!("{error:?}");
        };
        assert_eq!(folder, &dir.display().to_string());
        assert!(reason.contains("has it open"), "{reason}");
        assert_eq!(tree(data), before);
    }

    #[test]
    fn a_workspace_another_process_has_open_is_not_set_aside() {
        let tmp = TempDir::new();
        let (data, dir) = home(&tmp);
        let backup = back_up(&tmp, &dir, "home.keelbackup", false);
        let ready = tmp.path("ready");
        let child = spawn_child("hold", &data, &ready, &backup, None);
        wait_for(&ready);

        assert_in_use(&data, &backup, &dir);

        drop(child);
        restore(&data, &backup, SET_ASIDE).unwrap();
    }

    /// Whatever a holder holds counts: the share of the workspace lock every open has, a
    /// read-only one included, and a peer slot.
    #[test]
    fn either_lock_of_a_holder_keeps_the_workspace_where_it_is() {
        let tmp = TempDir::new();
        let (data, dir) = home(&tmp);
        let backup = back_up(&tmp, &dir, "home.keelbackup", false);

        let shared = lock(&dir.join("workspace.lock"), true);
        assert_in_use(&data, &backup, &dir);
        drop(shared);

        let peer = fs::read_dir(dir.join("doc").join("updates"))
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        let slot = lock(&peer.join("peer.lock"), false);
        assert_in_use(&data, &backup, &dir);
        drop(slot);

        restore(&data, &backup, SET_ASIDE).unwrap();
    }

    #[test]
    fn a_probe_that_fails_counts_as_held() {
        let tmp = TempDir::new();
        let (data, dir) = home(&tmp);
        let backup = back_up(&tmp, &dir, "home.keelbackup", false);
        // A file where the peer slots are makes the slots impossible to list.
        fs::remove_dir_all(dir.join("doc").join("updates")).unwrap();
        fs::write(dir.join("doc").join("updates"), b"").unwrap();
        let before = tree(&data);

        let error = validation(restore(&data, &backup, SET_ASIDE));

        let ValidationError::WorkspaceInUse { reason, .. } = &error else {
            panic!("{error:?}");
        };
        assert!(reason.contains("cannot be told"), "{reason}");
        assert_eq!(tree(&data), before);
    }

    #[test]
    fn a_restore_that_is_running_holds_its_folder_and_the_one_it_replaces() {
        let tmp = TempDir::new();
        let (data, dir) = home(&tmp);
        let backup = back_up(&tmp, &dir, "home.keelbackup", false);
        for (target, options) in [(tmp.path("empty"), REFUSE), (data, SET_ASIDE)] {
            let ran = Cell::new(false);
            restore_hooked(&target, &backup, options, &|stage| {
                if stage != RestoreStage::FilesWritten {
                    return;
                }
                let again = restore(&target, &backup, options);
                assert!(
                    matches!(
                        again,
                        Err(KeelError::Storage(_)
                            | KeelError::Validation(ValidationError::WorkspaceInUse { .. }))
                    ),
                    "{again:?}"
                );
                ran.set(true);
            })
            .unwrap();
            assert!(ran.get());
            assert_eq!(listed(&target).len(), 1);
        }
    }

    /// Another restore finished between the look for the workspace and the new folder's lock.
    #[test]
    fn a_workspace_that_appears_while_the_folder_is_claimed_is_refused() {
        let tmp = TempDir::new();
        let (_, dir) = home(&tmp);
        let backup = back_up(&tmp, &dir, "home.keelbackup", false);
        let data = tmp.path("target");
        let other = data.join("workspaces").join("other");

        let error = validation(restore_hooked(&data, &backup, REFUSE, &|stage| {
            if stage == RestoreStage::FolderLocked {
                crate::common::copy_dir(&dir, &other);
            }
        }));

        assert!(
            matches!(error, ValidationError::WorkspaceExists { .. }),
            "{error:?}"
        );
        assert_eq!(listed(&data), std::slice::from_ref(&other));
        let claimed = data
            .join("workspaces")
            .join(format!("{}-restored", id_of(&dir)));
        assert_eq!(folders(&claimed), ["workspace.lock"]);
    }

    #[test]
    fn a_restore_that_fails_leaves_only_the_lock_file_and_the_next_one_takes_the_folder() {
        let tmp = TempDir::new();
        let (source, dir) = home(&tmp);
        let backup = back_up(&tmp, &dir, "home.keelbackup", false);
        let name = format!("{}-restored", id_of(&dir));
        for (data, options, mut left) in [
            (tmp.path("empty"), REFUSE, Vec::new()),
            (source, SET_ASIDE, vec!["home".to_owned()]),
        ] {
            let workspaces = data.join("workspaces");
            let folder = workspaces.join(&name);
            let listed_before = if data.exists() {
                listed(&data)
            } else {
                Vec::new()
            };
            let failed = restore_hooked(&data, &backup, options, &|stage| {
                if stage == RestoreStage::SnapshotWritten {
                    // An attachment is in the way of the copy of the backup's.
                    place(&folder, LOOSE, b"in the way");
                }
            });

            assert!(matches!(failed, Err(KeelError::Storage(_))), "{failed:?}");
            assert_eq!(folders(&folder), ["workspace.lock"]);
            left.insert(0, name.clone());
            assert_eq!(folders(&workspaces), left);
            assert_eq!(listed(&data), listed_before);

            // The leftover is not the workspace being there, and the next restore takes it.
            let report = restore(&data, &backup, options).unwrap();
            assert_eq!(report.dir, folder);
            assert_eq!(report.set_aside.len(), listed_before.len());
            assert_complete(&folder);
        }
    }

    /// A restore fails while a second waits for its folder, and a third takes the folder before
    /// the second looks again: the second has to see that the folder is held.
    #[test]
    fn a_restore_that_waited_through_a_failed_one_still_sees_who_holds_the_folder() {
        let tmp = TempDir::new();
        let (_, dir) = home(&tmp);
        let backup = back_up(&tmp, &dir, "home.keelbackup", false);
        let data = tmp.path("target");
        let folder = data
            .join("workspaces")
            .join(format!("{}-restored", id_of(&dir)));
        let (holds, held) = mpsc::channel();
        let (fail, failing) = mpsc::channel::<()>();
        let first = {
            let (data, backup, folder) = (data.clone(), backup.clone(), folder.clone());
            std::thread::spawn(move || {
                restore_hooked(&data, &backup, REFUSE, &|stage| {
                    if stage == RestoreStage::SnapshotWritten {
                        // An attachment is in the way of the copy of the backup's.
                        place(&folder, LOOSE, b"in the way");
                        holds.send(()).unwrap();
                        failing.recv_timeout(WAIT).unwrap();
                    }
                })
            })
        };
        held.recv_timeout(WAIT).unwrap();
        let third = Rc::new(RefCell::new(None));
        let taken = Rc::clone(&third);
        let lock_file = folder.join("workspace.lock");
        let _hook = on_lock_busy(move || {
            fail.send(()).unwrap();
            let failed = first.join().unwrap();
            assert!(matches!(failed, Err(KeelError::Storage(_))), "{failed:?}");
            fs::create_dir_all(lock_file.parent().unwrap()).unwrap();
            *taken.borrow_mut() = Some(lock(&lock_file, false));
        });

        let second = restore(&data, &backup, REFUSE);

        assert!(third.borrow().is_some(), "the second restore did not wait");
        assert!(matches!(second, Err(KeelError::Storage(_))), "{second:?}");
        assert_eq!(folders(&folder), ["workspace.lock"]);
    }

    #[test]
    fn a_step_that_fails_after_the_move_moves_the_workspace_back() {
        let tmp = TempDir::new();
        let (data, dir) = home(&tmp);
        let backup = back_up(&tmp, &dir, "home.keelbackup", false);
        let id = id_of(&dir).to_string();
        let before = tree(&dir);
        let moved = Cell::new(false);

        let failed = restore_hooked(&data, &backup, SET_ASIDE, &|stage| {
            if stage == RestoreStage::ExistingSetAside {
                assert!(!dir.exists());
                moved.set(true);
                // With no marker to rename, the commit point fails.
                let new = data.join("workspaces").join(format!("{id}-restored"));
                fs::remove_file(new.join("workspace.creating")).unwrap();
            }
        });

        assert!(matches!(failed, Err(KeelError::Storage(_))), "{failed:?}");
        assert!(moved.get());
        assert_eq!(tree(&dir), before);
        assert_eq!(listed(&data).first(), Some(&dir));
        assert_eq!(folders(&data.join("replaced")), Vec::<String>::new());
    }

    /// Windows renames no folder a file of which is open, which is what a program that has an
    /// attachment open does.
    #[cfg(windows)]
    #[test]
    fn a_folder_that_cannot_be_moved_leaves_every_folder_where_it_was() {
        let tmp = TempDir::new();
        let (data, dir) = home(&tmp);
        let backup = back_up(&tmp, &dir, "home.keelbackup", false);
        // Moved before `home`, by the order of the names.
        let copy = data.join("workspaces").join("copy");
        crate::common::copy_dir(&dir, &copy);
        let before = (tree(&copy), tree(&dir));
        let open_file = File::open(dir.join(LOOSE)).unwrap();

        let failed = restore(&data, &backup, SET_ASIDE);

        let Err(KeelError::Storage(message)) = &failed else {
            panic!("{failed:?}");
        };
        assert!(message.contains("could not be moved"), "{message}");
        assert_eq!((tree(&copy), tree(&dir)), before);
        let claimed = data
            .join("workspaces")
            .join(format!("{}-restored", id_of(&dir)));
        assert_eq!(folders(&claimed), ["workspace.lock"]);
        assert_eq!(listed(&data), [copy, dir]);
        assert_eq!(folders(&data.join("replaced")), Vec::<String>::new());
        drop(open_file);
        restore(&data, &backup, SET_ASIDE).unwrap();
    }

    struct Guard(Child);

    impl Drop for Guard {
        fn drop(&mut self) {
            // Killing by handle never touches another process.
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    fn spawn_child(
        role: &str,
        data: &Path,
        file: &Path,
        backup: &Path,
        stage: Option<RestoreStage>,
    ) -> Guard {
        let mut command = Command::new(std::env::current_exe().unwrap());
        command
            .args(["--exact", "restore::child_process", "--nocapture"])
            .env(CHILD_ENV, role)
            .env(CHILD_DATA_ENV, data)
            .env(CHILD_FILE_ENV, file)
            .env(CHILD_BACKUP_ENV, backup)
            .stdin(Stdio::null())
            .stdout(Stdio::null());
        if let Some(stage) = stage {
            command.env(CHILD_STAGE_ENV, format!("{stage:?}"));
        }
        Guard(command.spawn().unwrap())
    }

    fn wait_exit(child: &mut Guard) -> ExitStatus {
        let deadline = Instant::now() + WAIT;
        loop {
            if let Some(status) = child.0.try_wait().unwrap() {
                return status;
            }
            assert!(Instant::now() < deadline, "the child did not exit in time");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn wait_for(path: &Path) {
        let deadline = Instant::now() + WAIT;
        while !path.exists() {
            assert!(Instant::now() < deadline, "the child did not get there");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Writes a file another process reads, whole or not at all.
    fn publish(path: &Path, text: &str) {
        let temp = path.with_extension("partial");
        fs::write(&temp, text).unwrap();
        fs::rename(temp, path).unwrap();
    }

    /// The body of a child process; a plain run of the test binary skips it.
    #[test]
    fn child_process() {
        let Ok(role) = std::env::var(CHILD_ENV) else {
            return;
        };
        let path = |name: &str| {
            PathBuf::from(std::env::var_os(name).unwrap_or_else(|| panic!("{name} is not set")))
        };
        let data = path(CHILD_DATA_ENV);
        let file = path(CHILD_FILE_ENV);
        match role.as_str() {
            // Has the workspace open until it is killed.
            "hold" => {
                let core = open(&data.join("workspaces").join("home"));
                publish(&file, "open");
                std::thread::sleep(WAIT);
                drop(core);
            }
            // Restores and dies without any cleanup when it reaches the stage, after
            // publishing the stage it died at.
            "abort_at" => {
                let wanted = std::env::var(CHILD_STAGE_ENV).unwrap();
                let hook = move |at: RestoreStage| {
                    if format!("{at:?}") == wanted {
                        publish(&file, &wanted);
                        std::process::abort();
                    }
                };
                let result = restore_hooked(&data, &path(CHILD_BACKUP_ENV), SET_ASIDE, &hook);
                panic!("the restore was meant to stop: {result:?}");
            }
            other => panic!("unknown child role {other}"),
        }
    }

    fn kill_at(tmp: &TempDir, data: &Path, backup: &Path, stage: RestoreStage) {
        let marker = tmp.path(&format!("marker-{stage:?}"));
        let _ = fs::remove_file(&marker);
        let mut child = spawn_child("abort_at", data, &marker, backup, Some(stage));
        assert!(
            !wait_exit(&mut child).success(),
            "the child was meant to abort at {stage:?}"
        );
        assert_eq!(
            fs::read_to_string(&marker).ok(),
            Some(format!("{stage:?}")),
            "the child did not abort at {stage:?}"
        );
    }

    /// The only folder under `workspaces/` is an unfinished restore: it is no workspace.
    fn assert_unfinished(data: &Path, folder: &Path) {
        assert!(!folder.join("workspace.json").exists());
        let opened = Core::open(folder, config(2, 901));
        assert!(matches!(opened, Err(KeelError::Storage(_))));
        assert_eq!(listed(data), Vec::<PathBuf>::new());
    }

    #[test]
    fn a_killed_restore_leaves_no_workspace_and_the_next_one_clears_it() {
        let tmp = TempDir::new();
        let (_, dir) = home(&tmp);
        let backup = back_up(&tmp, &dir, "home.keelbackup", false);
        let id = id_of(&dir).to_string();
        let name = format!("{id}-restored");
        for stage in STAGES {
            let data = tmp.path(&format!("data-{stage:?}"));
            let folder = data.join("workspaces").join(&name);
            // Twice, so that the second starts from what the first left.
            kill_at(&tmp, &data, &backup, stage);
            kill_at(&tmp, &data, &backup, stage);
            assert_unfinished(&data, &folder);
            if stage == RestoreStage::FilesWritten {
                assert_eq!(fs::read(folder.join(LOOSE)).unwrap(), b"loose");
            }

            let report = restore(&data, &backup, REFUSE).unwrap();

            assert_eq!(report.dir, folder, "{stage:?}");
            assert_eq!(
                folders(&data.join("workspaces")),
                std::slice::from_ref(&name)
            );
            assert_complete(&folder);
        }
    }

    #[test]
    fn a_creation_clears_what_a_killed_restore_left() {
        let tmp = TempDir::new();
        let (_, dir) = home(&tmp);
        let backup = back_up(&tmp, &dir, "home.keelbackup", false);
        let data = tmp.path("data");
        let folder = data
            .join("workspaces")
            .join(format!("{}-restored", id_of(&dir)));
        kill_at(&tmp, &data, &backup, RestoreStage::FilesWritten);
        assert_eq!(fs::read(folder.join(LOOSE)).unwrap(), b"loose");

        drop(Core::create(&folder, "Fresh", &first_person(), config(1, 7)).unwrap());

        assert_eq!(listed(&data), std::slice::from_ref(&folder));
        assert_eq!(folders(&folder.join("attachments")), Vec::<String>::new());
        assert!(!folder.join("workspace.restoring").exists());
    }

    #[test]
    fn a_restore_killed_before_the_move_leaves_the_existing_workspace_in_place() {
        let tmp = TempDir::new();
        let (data, dir) = home(&tmp);
        let backup = back_up(&tmp, &dir, "home.keelbackup", false);
        let before = tree(&dir);
        for stage in STAGES {
            kill_at(&tmp, &data, &backup, stage);
            assert_eq!(tree(&dir), before, "{stage:?}");
            assert_eq!(listed(&data), std::slice::from_ref(&dir), "{stage:?}");
        }

        let report = restore(&data, &backup, SET_ASIDE).unwrap();

        // The next restore took the folder the killed ones left.
        let name = format!("{}-restored", id_of(&report.dir));
        assert_eq!(folders(&data.join("workspaces")), [name]);
        assert_eq!(tree(&report.set_aside[0]), before);
        assert_complete(&report.dir);
    }

    #[test]
    fn a_restore_killed_between_the_move_and_its_commit_keeps_both_findable() {
        let tmp = TempDir::new();
        let (data, dir) = home(&tmp);
        let backup = back_up(&tmp, &dir, "home.keelbackup", false);
        let before = tree(&dir);

        kill_at(&tmp, &data, &backup, RestoreStage::ExistingSetAside);

        // No workspace is listed, and the replaced folder is whole.
        let folder = data
            .join("workspaces")
            .join(format!("{}-restored", id_of(&replaced_folder(&data))));
        assert_unfinished(&data, &folder);
        let aside = folders(&data.join("replaced"));
        assert_eq!(aside.len(), 1);
        assert_eq!(tree(&data.join("replaced").join(&aside[0])), before);

        let report = restore(&data, &backup, REFUSE).unwrap();
        assert_eq!(report.dir, folder);
        assert_complete(&folder);
        assert_eq!(tree(&data.join("replaced").join(&aside[0])), before);
    }

    /// The one folder under `replaced/` of `data`.
    fn replaced_folder(data: &Path) -> PathBuf {
        let replaced = data.join("replaced");
        replaced.join(&folders(&replaced)[0])
    }
}
