//! Listing the workspaces of a data folder (`keel_core::list_workspaces`). Every data folder here
//! is a temporary directory made by the test; none reads the environment or the real data folder.

mod common;

mod workspaces {
    use std::collections::BTreeMap;
    use std::fs;
    use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::time::{Duration, Instant, SystemTime};

    use keel_core::{
        Command, CompactionPolicy, Core, KeelError, Query, QueryResult, SteppingClock, Timestamp,
        Workspace, WorkspaceId, WorkspaceSummary, list_workspaces,
    };
    use keel_store::test_support::Migration;
    use keel_store::{CURRENT_SCHEMA_VERSION, CreateStage, PeerPolicy, Store};

    use crate::common::{
        TempDir, ahead_of_this_build, author, config, copy_dir, create, first_person,
    };

    /// The renames the writer makes while the workspace is listed.
    const LAST: usize = 150;

    const TO_NEXT_SCHEMA: &[Migration] = &[Migration {
        from: CURRENT_SCHEMA_VERSION,
        to: CURRENT_SCHEMA_VERSION + 1,
        name: "test-next-schema",
        apply: |_, _| Ok(()),
    }];

    fn data_dir(tmp: &TempDir) -> PathBuf {
        tmp.path("data")
    }

    fn folder(data: &Path, name: &str) -> PathBuf {
        data.join("workspaces").join(name)
    }

    fn workspace_row(core: &Core) -> Workspace {
        match core.query(&Query::Workspace).unwrap() {
            QueryResult::Workspace(Some(row)) => row,
            other => panic!("no workspace row: {other:?}"),
        }
    }

    fn rename(core: &mut Core, name: &str) {
        core.execute(
            &author(1),
            Command::RenameWorkspace {
                name: name.to_owned(),
            },
        )
        .unwrap();
    }

    /// A workspace called `name` in `workspaces/<folder>`, closed again; its ID.
    fn make(data: &Path, folder_name: &str, name: &str, seed: u64) -> WorkspaceId {
        let core = Core::create(
            &folder(data, folder_name),
            name,
            &first_person(),
            config(1, seed),
        )
        .unwrap();
        workspace_row(&core).id
    }

    /// Makes the workspace in `dir` one a newer Keel wrote: a client that knows one schema
    /// version more opens it and migrates it.
    fn make_newer(dir: &Path) {
        let (store, _) = Store::open_with_registry(
            dir,
            &PeerPolicy::new(author(1)),
            &ahead_of_this_build(TO_NEXT_SCHEMA),
            &SteppingClock::new(Timestamp::from_millis(1_770_000_000_000), 1),
        )
        .unwrap();
        drop(store);
    }

    /// Leaves the folder `dir` as a process killed at `stage` of a creation would: the creation
    /// is stopped there by unwinding out of its hook, which lets go of what it holds.
    fn abandon_creation(dir: &Path, stage: CreateStage) {
        let stopped = catch_unwind(AssertUnwindSafe(|| {
            Core::create_hooked(
                dir,
                "Never finished",
                &first_person(),
                config(1, 900),
                &|at| {
                    if at == stage {
                        resume_unwind(Box::new(()));
                    }
                },
            )
        }));
        assert!(
            stopped.is_err(),
            "the creation was not stopped at {stage:?}"
        );
    }

    fn newest_snapshot(dir: &Path) -> u64 {
        fs::read_dir(dir.join("doc"))
            .unwrap()
            .filter_map(|entry| {
                let name = entry.unwrap().file_name().into_string().unwrap();
                name.strip_prefix("snapshot-")?
                    .strip_suffix(".bin")?
                    .parse()
                    .ok()
            })
            .max()
            .unwrap()
    }

    fn names(listed: &[WorkspaceSummary]) -> Vec<Option<&str>> {
        listed.iter().map(|entry| entry.name.as_deref()).collect()
    }

    /// Everything under `root` that a listing must leave as it is: kind, size and modification
    /// time of every file and folder, and the bytes of every file but the lock files, which hold
    /// nothing and cannot be read while a store holds them.
    #[derive(Debug, PartialEq, Eq)]
    struct Entry {
        is_dir: bool,
        len: u64,
        modified: SystemTime,
        bytes: Option<Vec<u8>>,
    }

    fn tree(root: &Path) -> BTreeMap<PathBuf, Entry> {
        fn walk(root: &Path, at: &Path, into: &mut BTreeMap<PathBuf, Entry>) {
            for entry in fs::read_dir(at).unwrap() {
                let path = entry.unwrap().path();
                let meta = fs::symlink_metadata(&path).unwrap();
                let is_lock = path.extension().is_some_and(|ext| ext == "lock");
                let bytes = (meta.is_file() && !is_lock).then(|| fs::read(&path).unwrap());
                into.insert(
                    path.strip_prefix(root).unwrap().to_path_buf(),
                    Entry {
                        is_dir: meta.is_dir(),
                        len: meta.len(),
                        modified: meta.modified().unwrap(),
                        bytes,
                    },
                );
                if meta.is_dir() {
                    walk(root, &path, into);
                }
            }
        }
        let mut found = BTreeMap::new();
        walk(root, root, &mut found);
        found
    }

    #[test]
    fn list() {
        let tmp = TempDir::new();
        let data = data_dir(&tmp);
        // Two workspaces with the same name, so that the ID decides their order.
        let bravo = make(&data, "a-first", "Bravo", 1);
        let alpha = make(&data, "b-second", "Alpha", 2);
        let twin = make(&data, "c-twin", "Bravo", 3);
        let charlie = make(&data, "d-newer", "Charlie", 4);
        make_newer(&folder(&data, "d-newer"));
        // A workspace whose only snapshot is damaged: its document cannot be read.
        let broken = make(&data, "e-broken", "Delta", 5);
        let snapshot = folder(&data, "e-broken").join("doc").join("snapshot-1.bin");
        fs::write(&snapshot, b"not a snapshot").unwrap();
        // Folders that are not workspaces: empty, and left by a creation that did not finish at
        // each point where it has written something.
        fs::create_dir_all(folder(&data, "f-empty")).unwrap();
        abandon_creation(&folder(&data, "g-folder-locked"), CreateStage::FolderLocked);
        abandon_creation(&folder(&data, "h-marker"), CreateStage::MarkerWritten);
        abandon_creation(&folder(&data, "i-snapshot"), CreateStage::SnapshotWritten);
        abandon_creation(&folder(&data, "j-command"), CreateStage::CommandDurable);
        // And a file.
        fs::write(data.join("workspaces").join("k-file.txt"), b"not a folder").unwrap();

        let listed = list_workspaces(&data).unwrap();

        let mut twins = [bravo, twin];
        twins.sort();
        let ids: Vec<_> = listed.iter().map(|entry| entry.id).collect();
        assert_eq!(
            ids,
            [
                Some(alpha),
                Some(twins[0]),
                Some(twins[1]),
                Some(charlie),
                Some(broken)
            ]
        );
        assert_eq!(
            names(&listed),
            [
                Some("Alpha"),
                Some("Bravo"),
                Some("Bravo"),
                Some("Charlie"),
                None
            ]
        );
        let read_only: Vec<_> = listed.iter().map(|entry| entry.read_only).collect();
        assert_eq!(read_only, [false, false, false, true, false]);
        let dirs: Vec<_> = listed.iter().map(|entry| entry.dir.clone()).collect();
        assert_eq!(dirs[0], folder(&data, "b-second"));
        assert_eq!(dirs[3], folder(&data, "d-newer"));
        assert_eq!(dirs[4], folder(&data, "e-broken"));
        for entry in &listed[..4] {
            assert_eq!(entry.problem, None, "{entry:?}");
        }
        // The one that cannot be read says so, and the others were returned all the same.
        let problem = listed[4].problem.as_deref().unwrap();
        assert!(problem.contains("snapshot"), "{problem}");
        assert!(
            !problem.contains(&*data.to_string_lossy()),
            "the problem names the data folder: {problem}"
        );
    }

    #[test]
    fn list_while_open() {
        let tmp = TempDir::new();
        let data = data_dir(&tmp);
        let dir = folder(&data, "home");
        // Every third command is followed by a compaction.
        let mut core = Core::create(
            &dir,
            "Home",
            &first_person(),
            config(1, 100).with_compaction(CompactionPolicy {
                max_records: 3,
                max_bytes: u64::MAX,
            }),
        )
        .unwrap();
        rename(&mut core, "Held open");

        let listed = list_workspaces(&data).unwrap();
        assert_eq!(names(&listed), [Some("Held open")]);
        assert_eq!(listed[0].id, Some(workspace_row(&core).id));
        assert_eq!(listed[0].problem, None);
        assert!(!listed[0].read_only);

        // The core that holds the workspace keeps writing, and compacting, afterwards.
        let snapshot = newest_snapshot(&dir);
        for n in 0..12 {
            rename(&mut core, &format!("After {n}"));
        }
        assert!(
            newest_snapshot(&dir) > snapshot,
            "the open core did not compact after the listing"
        );
        assert_eq!(workspace_row(&core).name, "After 11");
        let listed = list_workspaces(&data).unwrap();
        assert_eq!(names(&listed), [Some("After 11")]);
        drop(core);

        // What the open core wrote is what the folder holds.
        let reopened = Core::open(&dir, config(1, 101)).unwrap();
        assert_eq!(workspace_row(&reopened).name, "After 11");
    }

    /// Sets the flag when it drops.
    struct StopOnDrop<'a>(&'a AtomicBool);

    impl Drop for StopOnDrop<'_> {
        fn drop(&mut self) {
            self.0.store(true, Ordering::SeqCst);
        }
    }

    #[test]
    fn a_writer_that_unwinds_stops_the_lister() {
        let done = AtomicBool::new(false);
        let stopped_by_the_writer = AtomicBool::new(false);
        let outcome = catch_unwind(AssertUnwindSafe(|| {
            std::thread::scope(|scope| {
                scope.spawn(|| {
                    // Bounded, so that a guard that does not stop it fails the test instead of
                    // hanging it.
                    let deadline = Instant::now() + Duration::from_secs(20);
                    while !done.load(Ordering::SeqCst) && Instant::now() < deadline {
                        std::thread::sleep(Duration::from_millis(1));
                    }
                    stopped_by_the_writer.store(done.load(Ordering::SeqCst), Ordering::SeqCst);
                });
                let _stop = StopOnDrop(&done);
                panic!("the writer failed");
            });
        }));
        assert!(outcome.is_err());
        assert!(stopped_by_the_writer.load(Ordering::SeqCst));
    }

    #[test]
    fn list_while_open_and_compacting() {
        let tmp = TempDir::new();
        let data = data_dir(&tmp);
        let dir = folder(&data, "home");
        let mut core = Core::create(
            &dir,
            "N0000",
            &first_person(),
            config(1, 100).with_compaction(CompactionPolicy {
                max_records: 3,
                max_bytes: u64::MAX,
            }),
        )
        .unwrap();
        // The index of the last rename that was acknowledged.
        let acknowledged = AtomicUsize::new(0);
        let done = AtomicBool::new(false);
        // The clean listings that began after the first rename was acknowledged and ended before
        // the last was: made while the writer was at work.
        let while_writing = AtomicUsize::new(0);

        let (clean, with_problem) = std::thread::scope(|scope| {
            let lister = scope.spawn(|| {
                let (mut clean, mut with_problem) = (0_usize, 0_usize);
                while !done.load(Ordering::SeqCst) {
                    let floor = acknowledged.load(Ordering::SeqCst);
                    let listed = list_workspaces(&data).unwrap();
                    let ceiling = acknowledged.load(Ordering::SeqCst);
                    assert_eq!(listed.len(), 1, "{listed:?}");
                    if listed[0].problem.is_some() {
                        assert_eq!(listed[0].name, None, "{:?}", listed[0]);
                        with_problem += 1;
                        continue;
                    }
                    // A name the writer had acknowledged before the listing began, or a later
                    // one: never an older one, as a read of a snapshot without the records a
                    // compaction removed would give.
                    let name = listed[0].name.as_deref().unwrap();
                    let index: usize = name.strip_prefix('N').unwrap().parse().unwrap();
                    assert!(
                        index >= floor,
                        "listed {name} after {floor} was acknowledged"
                    );
                    clean += 1;
                    if floor >= 1 && ceiling < LAST {
                        while_writing.fetch_add(1, Ordering::SeqCst);
                    }
                }
                (clean, with_problem)
            });
            // Stops the lister when the writer is done and also when it unwinds, so that a
            // rename that panics fails the test instead of leaving the scope waiting for a
            // lister that never stops.
            let stop = StopOnDrop(&done);
            for n in 1..=LAST {
                if n == LAST {
                    // The last rename waits for a clean listing made while the writer was at
                    // work, so that the writer cannot finish before the lister has had its
                    // chance (the lister ending, or the time running out, lets it go on, and
                    // the assertion below fails).
                    let deadline = Instant::now() + Duration::from_secs(30);
                    while while_writing.load(Ordering::SeqCst) == 0
                        && !lister.is_finished()
                        && Instant::now() < deadline
                    {
                        std::thread::sleep(Duration::from_millis(1));
                    }
                }
                rename(&mut core, &format!("N{n:04}"));
                acknowledged.store(n, Ordering::SeqCst);
            }
            drop(stop);
            lister.join().unwrap()
        });
        let while_writing = while_writing.load(Ordering::SeqCst);
        eprintln!(
            "listings while writing: {clean} clean ({while_writing} of them between the first and \
             the last rename), {with_problem} with a problem"
        );
        assert!(
            while_writing > 0,
            "no clean listing began after the first rename and ended before the last, while the \
             core was writing"
        );
        // The compactions went on all the same: one about every third command.
        assert!(
            newest_snapshot(&dir) >= (LAST / 6) as u64,
            "the open core compacted only up to snapshot {}",
            newest_snapshot(&dir)
        );
        let listed = list_workspaces(&data).unwrap();
        assert_eq!(names(&listed), [Some(format!("N{LAST:04}").as_str())]);
        assert_eq!(listed[0].problem, None);
    }

    #[test]
    fn list_writes_nothing() {
        let tmp = TempDir::new();
        let data = data_dir(&tmp);
        make(&data, "a-closed", "Closed", 1);
        make(&data, "b-newer", "Newer", 2);
        make_newer(&folder(&data, "b-newer"));
        abandon_creation(&folder(&data, "c-marker"), CreateStage::MarkerWritten);
        abandon_creation(&folder(&data, "d-folder-locked"), CreateStage::FolderLocked);
        fs::create_dir_all(folder(&data, "e-empty")).unwrap();
        fs::write(data.join("workspaces").join("f-file.txt"), b"stray").unwrap();
        let broken = folder(&data, "g-broken");
        copy_dir(&folder(&data, "a-closed"), &broken);
        fs::write(broken.join("doc").join("snapshot-1.bin"), b"damaged").unwrap();
        // A workspace that a core has open, with its index and log in whatever state that
        // leaves them.
        let mut open = Core::create(
            &folder(&data, "h-open"),
            "Open",
            &first_person(),
            config(1, 3),
        )
        .unwrap();
        rename(&mut open, "Open and renamed");

        let before = tree(&data);
        let listed = list_workspaces(&data).unwrap();
        let after = tree(&data);

        assert_eq!(
            names(&listed),
            [
                Some("Closed"),
                Some("Newer"),
                Some("Open and renamed"),
                None
            ]
        );
        assert!(
            before.len() > 20,
            "the folder is not much of a test: {before:#?}"
        );
        assert_eq!(
            before.keys().collect::<Vec<_>>(),
            after.keys().collect::<Vec<_>>(),
            "the listing added or removed a file or folder"
        );
        for (path, entry) in &before {
            assert_eq!(entry, &after[path], "{} changed", path.display());
        }
        drop(open);
    }

    #[test]
    fn list_of_a_data_folder_without_workspaces_is_empty() {
        let tmp = TempDir::new();
        let data = data_dir(&tmp);
        // The data folder does not exist.
        assert_eq!(list_workspaces(&data).unwrap(), []);
        // It exists, and holds no `workspaces` folder.
        fs::create_dir_all(&data).unwrap();
        fs::write(data.join("workspaces.lock"), b"").unwrap();
        assert_eq!(list_workspaces(&data).unwrap(), []);
        // Nor does that folder hold anything.
        fs::create_dir_all(data.join("workspaces")).unwrap();
        assert_eq!(list_workspaces(&data).unwrap(), []);
        assert!(!data.join("workspaces").join("anything").exists());
    }

    #[test]
    fn list_of_a_workspaces_folder_that_cannot_be_listed_is_an_error() {
        let tmp = TempDir::new();
        let data = data_dir(&tmp);
        fs::create_dir_all(&data).unwrap();
        // A file where the folder belongs is not a data folder without workspaces.
        fs::write(data.join("workspaces"), b"a file").unwrap();
        let listed = list_workspaces(&data);
        assert!(matches!(listed, Err(KeelError::Storage(_))), "{listed:?}");
    }

    #[test]
    fn list_takes_the_id_from_workspace_json_and_not_from_the_folder_name() {
        let tmp = TempDir::new();
        let data = data_dir(&tmp);
        let id = make(&data, "named-anything", "Moved", 1);
        let listed = list_workspaces(&data).unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].id, Some(id));
        assert_eq!(listed[0].dir, folder(&data, "named-anything"));
    }

    #[test]
    fn list_reads_a_workspace_whose_log_ends_inside_a_record() {
        let tmp = TempDir::new();
        let data = data_dir(&tmp);
        let dir = folder(&data, "torn");
        let mut core = create(&dir);
        rename(&mut core, "Before the tear");
        drop(core);
        // What a writer that died mid-append leaves: a record's length and checksum, and not
        // all of its bytes.
        let peers = dir.join("doc").join("updates");
        let peer = fs::read_dir(&peers)
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        let segment = fs::read_dir(&peer)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .find(|path| path.extension().is_some_and(|ext| ext == "seg"))
            .unwrap();
        let mut bytes = fs::read(&segment).unwrap();
        bytes.extend_from_slice(&[200, 0, 0, 0, 1, 2, 3, 4, 9, 9, 9]);
        fs::write(&segment, &bytes).unwrap();

        let listed = list_workspaces(&data).unwrap();
        assert_eq!(names(&listed), [Some("Before the tear")]);
        assert_eq!(listed[0].problem, None);
        // The tail is left as it was found.
        assert_eq!(fs::read(&segment).unwrap(), bytes);
    }

    #[test]
    fn list_reports_a_workspace_file_it_cannot_use() {
        let tmp = TempDir::new();
        let data = data_dir(&tmp);
        let good = make(&data, "a-good", "Good", 1);
        for (folder_name, content) in [
            ("b-garbage", b"{ not json".to_vec()),
            ("c-no-version", br#"{"workspace_id": "x"}"#.to_vec()),
            (
                "d-newer-format",
                br#"{"format_version": 99, "workspace_id": "x", "created_at": 1}"#.to_vec(),
            ),
            // Past the size limit and no JSON at all; the size test below pads a valid file.
            ("e-spaces", vec![b' '; 100_000]),
        ] {
            let dir = folder(&data, folder_name);
            copy_dir(&folder(&data, "a-good"), &dir);
            fs::write(dir.join("workspace.json"), content).unwrap();
        }

        let listed = list_workspaces(&data).unwrap();

        assert_eq!(listed.len(), 5);
        assert_eq!(listed[0].id, Some(good));
        assert_eq!(listed[0].name.as_deref(), Some("Good"));
        for (entry, folder_name) in
            listed[1..]
                .iter()
                .zip(["b-garbage", "c-no-version", "d-newer-format", "e-spaces"])
        {
            assert_eq!(entry.dir, folder(&data, folder_name));
            assert_eq!(
                (entry.id, &entry.name, entry.read_only),
                (None, &None, false)
            );
            let problem = entry.problem.as_deref().unwrap();
            assert!(problem.len() < 300, "{problem}");
            assert!(
                !problem.contains(&*data.to_string_lossy()),
                "the problem names the data folder: {problem}"
            );
        }
        assert!(
            listed[3].problem.as_deref().unwrap().contains("newer Keel"),
            "{:?}",
            listed[3].problem
        );
    }

    #[test]
    fn list_and_open_refuse_a_workspace_file_past_the_size_limit() {
        let tmp = TempDir::new();
        let data = data_dir(&tmp);
        let id = make(&data, "a-original", "Padded", 1);
        let original = fs::read(folder(&data, "a-original").join("workspace.json")).unwrap();
        // The same valid file, padded with whitespace to the limit and to one byte past it.
        let limit = 64 * 1024;
        for (folder_name, len) in [("b-at-limit", limit), ("c-past-limit", limit + 1)] {
            let dir = folder(&data, folder_name);
            copy_dir(&folder(&data, "a-original"), &dir);
            let mut bytes = original.clone();
            bytes.resize(len, b' ');
            fs::write(dir.join("workspace.json"), bytes).unwrap();
        }

        let listed = list_workspaces(&data).unwrap();

        assert_eq!(listed.len(), 3);
        for entry in &listed[..2] {
            assert_eq!(entry.id, Some(id));
            assert_eq!(entry.name.as_deref(), Some("Padded"));
            assert_eq!(entry.problem, None);
        }
        assert_eq!(listed[2].dir, folder(&data, "c-past-limit"));
        assert_eq!(listed[2].id, None);
        assert_eq!(
            listed[2].problem.as_deref(),
            Some("workspace.json is not valid: larger than 65536 bytes")
        );

        // Opening agrees: the file at the limit opens, the one past it is refused by size.
        Core::open(&folder(&data, "b-at-limit"), config(1, 7)).unwrap();
        let refused = Core::open(&folder(&data, "c-past-limit"), config(1, 8)).err();
        let Some(KeelError::Storage(message)) = refused else {
            panic!("not refused: {refused:?}");
        };
        assert!(message.contains("larger than 65536 bytes"), "{message}");
    }

    #[test]
    fn list_reports_a_folder_that_holds_files_but_no_workspace_file() {
        let tmp = TempDir::new();
        let data = data_dir(&tmp);
        make(&data, "a-good", "Good", 1);
        // A workspace that lost its `workspace.json` is not mistaken for an empty folder.
        let lost = folder(&data, "b-lost");
        copy_dir(&folder(&data, "a-good"), &lost);
        fs::remove_file(lost.join("workspace.json")).unwrap();
        // Nor is a folder of somebody else's files.
        let other = folder(&data, "c-other");
        fs::create_dir_all(&other).unwrap();
        fs::write(other.join("notes.txt"), b"mine").unwrap();

        let listed = list_workspaces(&data).unwrap();

        assert_eq!(listed.len(), 3);
        assert_eq!(listed[0].name.as_deref(), Some("Good"));
        for entry in &listed[1..] {
            assert_eq!(entry.id, None);
            assert!(
                entry
                    .problem
                    .as_deref()
                    .unwrap()
                    .contains("no workspace.json"),
                "{entry:?}"
            );
        }
    }

    /// A directory link: a junction on Windows (no privilege needed), a symbolic link elsewhere.
    fn link_dir(target: &Path, link: &Path) {
        #[cfg(unix)]
        let made = std::os::unix::fs::symlink(target, link).is_ok();
        #[cfg(windows)]
        let made = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(link)
            .arg(target)
            .output()
            .is_ok_and(|output| output.status.success());
        assert!(made, "cannot make a link at {}", link.display());
    }

    #[test]
    fn list_does_not_follow_links() {
        let tmp = TempDir::new();
        let data = data_dir(&tmp);
        let elsewhere = TempDir::new();
        make(&data, "a-good", "Good", 1);
        // A workspace outside the data folder, which a link in it points to.
        make(&elsewhere.path("data"), "outside", "Outside", 2);
        link_dir(
            &folder(&elsewhere.path("data"), "outside"),
            &folder(&data, "b-linked"),
        );
        // A workspace whose log folder is a link to a folder elsewhere.
        let hollow = folder(&data, "c-doc-linked");
        copy_dir(&folder(&data, "a-good"), &hollow);
        let doc_elsewhere = elsewhere.path("doc");
        copy_dir(&hollow.join("doc"), &doc_elsewhere);
        fs::remove_dir_all(hollow.join("doc")).unwrap();
        link_dir(&doc_elsewhere, &hollow.join("doc"));

        let listed = list_workspaces(&data).unwrap();

        assert_eq!(listed.len(), 3);
        assert_eq!(listed[0].name.as_deref(), Some("Good"));
        for entry in &listed[1..] {
            assert_eq!(entry.name, None, "{entry:?}");
            assert!(
                entry.problem.as_deref().unwrap().contains("link"),
                "{entry:?}"
            );
        }
        // The workspace behind the link is not reported by its name, and the link is still
        // there: it was neither followed nor removed.
        assert!(folder(&data, "b-linked").join("workspace.json").exists());
    }

    #[test]
    fn the_summary_is_a_string_on_the_wire() {
        let tmp = TempDir::new();
        let data = data_dir(&tmp);
        let id = make(&data, "home", "Home", 1);
        let listed = list_workspaces(&data).unwrap();
        let wire = serde_json::to_value(&listed[0]).unwrap();
        assert_eq!(wire["dir"], folder(&data, "home").to_str().unwrap());
        assert_eq!(wire["id"], id.to_string());
        assert_eq!(wire["name"], "Home");
        assert_eq!(wire["read_only"], false);
        assert_eq!(wire["problem"], serde_json::Value::Null);
        let back: WorkspaceSummary = serde_json::from_value(wire).unwrap();
        assert_eq!(back, listed[0]);
    }
}
