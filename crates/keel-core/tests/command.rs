//! The command layer: one commit per command, nothing written by a command that fails, durable
//! acknowledgements, change events, determinism, exchanging updates with another replica, the
//! read-only mode and compaction.
//!
//! Every test works in a temporary directory it creates and removes. `ack_is_durable` starts
//! this test binary again, running only `child_process`, which does what the `KEEL_CORE_CHILD`
//! variable names, with the folder and the file it works on in variables of their own; the
//! child is killed and waited for when its guard drops.

mod command {
    use std::cell::{Cell, RefCell};
    use std::collections::{BTreeMap, BTreeSet};
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::process::{Child, Command as Process, Stdio};
    use std::rc::Rc;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

    use keel_core::{
        AuthorContext, ChangeEvent, ChangedEntity, Client, Command, CompactionPolicy, Core,
        CoreConfig, Executed, KeelError, NewPerson, PeerId, PeerInfo, Person, PersonId, PersonKind,
        Query, QueryResult, SYSTEM_PERSON, SeededIdSource, SeededPeerIds, SteppingClock,
        Subscription, Timestamp, ValidationError, Version, Workspace,
    };
    use keel_domain::CommitMeta;
    use keel_store::test_support::{Migration, on_lock_busy};
    use keel_store::{ChangeId, PeerPolicy, Store};

    /// The role of a child process and the number of its writer, as `role|writer`.
    const CHILD_ENV: &str = "KEEL_CORE_CHILD";
    /// The workspace folder a child opens, a path of its own so that no character of it is read
    /// as a separator.
    const CHILD_DIR_ENV: &str = "KEEL_CORE_CHILD_DIR";
    /// The file a child publishes its result to.
    const CHILD_OUT_ENV: &str = "KEEL_CORE_CHILD_OUT";
    /// The name a child renames the workspace to.
    const CHILD_NAME_ENV: &str = "KEEL_CORE_CHILD_NAME";
    const WAIT: Duration = Duration::from_secs(60);

    // ---- helpers -------------------------------------------------------------------------

    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let path = std::env::temp_dir().join(format!(
                "keel-core-{}-{}-{nanos}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&path).unwrap();
            Self(path)
        }

        fn path(&self, name: &str) -> PathBuf {
            self.0.join(name)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            // The directory was made by `new` and is this test's own.
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn person(n: u32) -> PersonId {
        format!("01900000-0000-7000-8000-{:012x}", 0x10 + n)
            .parse()
            .unwrap()
    }

    fn author(n: u32) -> AuthorContext {
        AuthorContext::new(person(n), Client::Cli)
    }

    /// A configuration with a stepping clock and seeded IDs: the same `n` and `seed` give the
    /// same timestamps and IDs.
    fn config(n: u32, seed: u64) -> CoreConfig {
        CoreConfig::new(author(n))
            .with_clock(SteppingClock::new(
                Timestamp::from_millis(1_760_000_000_000),
                1_000,
            ))
            .with_ids(SeededIdSource::new(seed))
            .with_peer_ids(SeededPeerIds::new(seed))
    }

    fn first_person() -> NewPerson {
        NewPerson {
            display_name: "Ada".to_owned(),
            email: None,
        }
    }

    fn create(dir: &Path, name: &str) -> Core {
        Core::create(dir, name, &first_person(), config(1, 100)).unwrap()
    }

    fn rename(name: &str) -> Command {
        Command::RenameWorkspace {
            name: name.to_owned(),
        }
    }

    fn batch(commands: Vec<Command>) -> Command {
        Command::Batch { commands }
    }

    fn workspace(core: &Core) -> Workspace {
        match core.query(&Query::Workspace).unwrap() {
            QueryResult::Workspace(Some(row)) => row,
            other => panic!("no workspace row: {other:?}"),
        }
    }

    fn name_of(core: &Core) -> String {
        workspace(core).name
    }

    fn peers(core: &Core) -> Vec<PeerInfo> {
        match core.query(&Query::Peers).unwrap() {
            QueryResult::Peers(peers) => peers,
            other => panic!("not peers: {other:?}"),
        }
    }

    /// Every file of the folder with its bytes, except the lock files, which hold nothing and
    /// cannot be read while a store holds them.
    fn folder_state(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
        fn walk(root: &Path, at: &Path, into: &mut BTreeMap<PathBuf, Vec<u8>>) {
            for entry in fs::read_dir(at).unwrap() {
                let entry = entry.unwrap();
                if entry.file_type().unwrap().is_dir() {
                    walk(root, &entry.path(), into);
                } else if entry.path().extension().is_none_or(|ext| ext != "lock") {
                    let relative = entry.path().strip_prefix(root).unwrap().to_path_buf();
                    into.insert(relative, fs::read(entry.path()).unwrap());
                }
            }
        }
        let mut found = BTreeMap::new();
        walk(dir, dir, &mut found);
        found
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

    /// The newest snapshot number in the folder.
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

    /// The commits `peer` made, oldest first, read back from the folder with the core closed.
    fn commits_of(dir: &Path, writer: u32, peer: PeerId) -> Vec<CommitMeta> {
        let (store, _) = Store::open(dir, &PeerPolicy::new(author(writer))).unwrap();
        let mut found: Vec<CommitMeta> = Vec::new();
        let mut counter = 0;
        while let Some(meta) = store
            .doc()
            .read_commit_meta(ChangeId { peer, counter })
            .unwrap()
        {
            if found.last() != Some(&meta) {
                found.push(meta);
            }
            counter += 1;
        }
        found
    }

    fn events(subscription: &Subscription) -> Vec<ChangeEvent> {
        std::iter::from_fn(|| subscription.try_recv()).collect()
    }

    fn names(count: usize) -> Vec<String> {
        (0..count).map(|n| format!("Workspace {n}")).collect()
    }

    // ---- child processes -------------------------------------------------------------------

    struct Guard(Child);

    impl Drop for Guard {
        fn drop(&mut self) {
            // The child may have exited already; killing it by handle never touches another
            // process.
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    fn spawn_child(role: &str, writer: u32, dir: &Path, out: &Path, name: &str) -> Guard {
        let child = Process::new(std::env::current_exe().unwrap())
            .args(["--exact", "command::child_process", "--nocapture"])
            .env(CHILD_ENV, format!("{role}|{writer}"))
            .env(CHILD_DIR_ENV, dir)
            .env(CHILD_OUT_ENV, out)
            .env(CHILD_NAME_ENV, name)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        Guard(child)
    }

    fn wait_exit(child: &mut Guard) -> std::process::ExitStatus {
        let deadline = Instant::now() + WAIT;
        loop {
            if let Some(status) = child.0.try_wait().unwrap() {
                return status;
            }
            assert!(Instant::now() < deadline, "the child did not exit in time");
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
        let Ok(spec) = std::env::var(CHILD_ENV) else {
            return;
        };
        let (role, writer) = spec.split_once('|').unwrap();
        let writer: u32 = writer.parse().unwrap();
        let dir = PathBuf::from(std::env::var_os(CHILD_DIR_ENV).unwrap());
        let out = PathBuf::from(std::env::var_os(CHILD_OUT_ENV).unwrap());
        let mut core = Core::open(&dir, CoreConfig::new(author(writer))).unwrap();
        match role {
            // Reports the name this fresh process reads.
            "read_name" => publish(&out, &name_of(&core)),
            // Acknowledges one command, says so, and dies without any cleanup.
            "rename_then_abort" => {
                let name = std::env::var(CHILD_NAME_ENV).unwrap();
                core.execute(&author(writer), rename(&name)).unwrap();
                publish(&out, "acknowledged");
                std::process::abort();
            }
            other => panic!("unknown child role {other}"),
        }
    }

    // ---- the criteria ----------------------------------------------------------------------

    #[test]
    fn one_commit_per_command() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut core = create(&dir, "First");
        let peer = core.peer_id().unwrap();
        let executed: Vec<Executed> = names(50)
            .into_iter()
            .map(|name| core.execute(&author(1), rename(&name)).unwrap())
            .collect();
        let last_updated = workspace(&core).audit.updated_at;
        drop(core);

        let changes: Vec<_> = executed.iter().map(|done| done.change.unwrap()).collect();
        let mut distinct = changes.clone();
        distinct.sort_by_key(|change| change.counter);
        distinct.dedup();
        assert_eq!(distinct.len(), 50, "50 commands, 50 changes");

        let commits = commits_of(&dir, 1, peer);
        // The creation names the workspace in its own command, then the 50.
        assert_eq!(commits.len(), 51);
        let (_, mine) = commits.split_at(1);
        let mut last_ts = None;
        for (done, meta) in executed.iter().zip(mine) {
            assert_eq!(meta.command_id, done.command_id);
            assert_eq!(meta.author, person(1));
            assert_eq!(meta.client, Client::Cli);
            assert_eq!(meta.command, "rename_workspace");
            assert!(last_ts < Some(meta.ts), "timestamps advance");
            last_ts = Some(meta.ts);
        }
        assert_eq!(last_ts, Some(last_updated));
        // The change each execution reports is the commit that holds its metadata.
        let (store, _) = Store::open(&dir, &PeerPolicy::new(author(1))).unwrap();
        for (done, change) in executed.iter().zip(&changes) {
            let meta = store
                .doc()
                .read_commit_meta(ChangeId {
                    peer: change.peer,
                    counter: change.counter,
                })
                .unwrap()
                .unwrap();
            assert_eq!(meta.command_id, done.command_id);
        }
    }

    #[test]
    fn invalid_command_writes_nothing() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut core = create(&dir, "Home");
        let subscription = core.subscribe();
        let version = core.version().unwrap();
        let export = core.canonical_export().unwrap();
        let files = folder_state(&dir);

        for invalid in [rename(""), rename("  \t"), batch(Vec::new())] {
            let err = core.execute(&author(1), invalid).unwrap_err();
            assert!(matches!(err, KeelError::Validation(_)), "{err:?}");
        }
        assert_eq!(
            core.execute(&author(1), rename("")),
            Err(KeelError::Validation(ValidationError::Workspace(
                keel_domain::WorkspaceError::EmptyName
            )))
        );
        assert_eq!(
            core.execute(&author(1), batch(vec![batch(vec![rename("Nested")])])),
            Err(KeelError::Validation(ValidationError::NestedBatch))
        );

        assert_eq!(core.version().unwrap(), version);
        assert_eq!(core.canonical_export().unwrap(), export);
        assert_eq!(folder_state(&dir), files, "no update file was written");
        assert_eq!(events(&subscription), []);
        // A refused command leaves the core fully usable.
        assert!(
            core.execute(&author(1), rename("Work"))
                .unwrap()
                .change
                .is_some()
        );
        assert_eq!(name_of(&core), "Work");
    }

    #[test]
    fn apply_failure_leaves_no_ops() {
        for steps_written in [1, 2] {
            let tmp = TempDir::new();
            let dir = tmp.path("ws");
            let mut core = create(&dir, "Original");
            let peer = core.peer_id().unwrap();
            let subscription = core.subscribe();
            let version = core.version().unwrap();
            let export = core.canonical_export().unwrap();
            let files = folder_state(&dir);

            // The hook fails the apply step after `steps_written` of the two steps were
            // written, before the commit.
            core.fail_next_command_after(steps_written);
            let failed = core.execute(&author(1), batch(vec![rename("Half"), rename("Done")]));
            assert!(matches!(failed, Err(KeelError::Storage(_))), "{failed:?}");
            assert_eq!(core.version().unwrap(), version);
            assert_eq!(core.canonical_export().unwrap(), export);
            assert_eq!(folder_state(&dir), files, "nothing reached the log");
            assert_eq!(events(&subscription), []);
            assert_eq!(name_of(&core), "Original");

            // The failed command left no pending writes for a later commit to pick up: asking
            // for the name the document has is a command that changes nothing. With the
            // failed writes pending the document would hold another name and this would commit.
            let again = core.execute(&author(1), rename("Original")).unwrap();
            assert_eq!(again.change, None);
            assert_eq!(folder_state(&dir), files);

            let after = core.execute(&author(1), rename("After")).unwrap();
            assert!(after.change.is_some());
            drop(core);

            // After reopening, none of the failed command's operations are visible, and no
            // commit holds them: the creation and `After` are the only commits.
            let core = Core::open(&dir, config(1, 100)).unwrap();
            assert_eq!(name_of(&core), "After");
            drop(core);
            let commits = commits_of(&dir, 1, peer);
            assert_eq!(commits.len(), 2);
            assert_eq!(commits[1].command_id, after.command_id);
        }
    }

    /// A copy of the slot's `peer.lock` handle, kept open across the failed command, holds the
    /// lock after the core dropped its store, as a child process spawned by another thread does
    /// on Unix. Taking a clone of the handle makes the same late release on Windows, where a
    /// lock lives as long as any duplicate of the handle that took it.
    #[test]
    fn the_reopen_after_a_failure_waits_for_the_slot_it_released() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut core = create(&dir, "Original");
        let peer = core.peer_id().unwrap();
        let files = folder_state(&dir);

        let held = Rc::new(RefCell::new(core.duplicate_peer_lock().unwrap()));
        assert!(
            held.borrow().is_some(),
            "the core writes, so it holds a slot"
        );
        let released = Rc::new(Cell::new(false));
        let (late, ran) = (held.clone(), released.clone());
        // The release happens from inside the reopen's wait for the slot: the first attempt
        // that finds the lock held runs this, so no scheduling decides whether it is late.
        let _hook = on_lock_busy(move || {
            drop(late.borrow_mut().take());
            ran.set(true);
        });

        core.fail_next_command_after(1);
        let failed = core.execute(&author(1), batch(vec![rename("Half"), rename("Done")]));
        assert!(matches!(failed, Err(KeelError::Storage(_))), "{failed:?}");

        assert!(released.get(), "the reopen waited for the slot's lock");
        assert_eq!(
            core.peer_id().unwrap(),
            peer,
            "the core writes as its peer again"
        );
        assert_eq!(folder_state(&dir), files, "no peer directory was made");
        let after = core.execute(&author(1), rename("After")).unwrap();
        assert!(after.change.is_some());
        drop(core);
        let commits = commits_of(&dir, 1, peer);
        assert_eq!(commits.len(), 2);
        assert_eq!(commits[1].command_id, after.command_id);
    }

    #[test]
    fn the_reopen_after_a_failure_gives_up_on_a_slot_that_stays_held() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut core = create(&dir, "Original");
        let peer = core.peer_id().unwrap();
        let version = core.version().unwrap();
        let export = core.canonical_export().unwrap();
        let files = folder_state(&dir);

        // Another holder of the lock that does not let go.
        let held = core.duplicate_peer_lock().unwrap().expect("a slot is held");
        core.fail_next_command_after(1);
        let started = Instant::now();
        let failed = core.execute(&author(1), batch(vec![rename("Half"), rename("Done")]));
        let waited = started.elapsed();
        assert!(matches!(failed, Err(KeelError::Storage(_))), "{failed:?}");

        // The wait is short and bounded, and what follows is a new slot, not an error.
        assert!(waited >= Duration::from_millis(200), "waited {waited:?}");
        assert!(waited < Duration::from_secs(5), "waited {waited:?}");
        assert_ne!(core.peer_id().unwrap(), peer);
        assert_eq!(core.version().unwrap(), version);
        assert_eq!(core.canonical_export().unwrap(), export);
        assert_ne!(folder_state(&dir), files, "the core wrote as a new peer");
        let after = core.execute(&author(1), rename("After")).unwrap();
        assert!(after.change.is_some());
        assert_eq!(name_of(&core), "After");
        drop(held);
    }

    #[test]
    fn batch_all_or_nothing() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut core = create(&dir, "Home");
        let peer = core.peer_id().unwrap();
        let version = core.version().unwrap();
        let export = core.canonical_export().unwrap();
        let files = folder_state(&dir);

        let third_is_invalid = batch(vec![rename("One"), rename("Two"), rename(" ")]);
        let err = core.execute(&author(1), third_is_invalid).unwrap_err();
        assert!(matches!(err, KeelError::Validation(_)), "{err:?}");
        assert_eq!(core.version().unwrap(), version);
        assert_eq!(core.canonical_export().unwrap(), export);
        assert_eq!(folder_state(&dir), files);
        assert_eq!(name_of(&core), "Home");

        let valid = batch(vec![rename("One"), rename("Two"), rename("Three")]);
        let done = core.execute(&author(1), valid).unwrap();
        assert!(done.change.is_some());
        assert_eq!(name_of(&core), "Three");
        drop(core);

        // The creation and the batch: the three renames are one commit.
        let commits = commits_of(&dir, 1, peer);
        assert_eq!(commits.len(), 2);
        assert_eq!(commits[1].command_id, done.command_id);
        assert_eq!(commits[1].command, "batch");
    }

    #[test]
    fn ack_is_durable() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut core = create(&dir, "Before");
        core.execute(&author(1), rename("Acknowledged")).unwrap();

        // A fresh process, while this one still has the workspace open and has not shut down
        // in any way, reads what was acknowledged.
        let seen = tmp.path("seen");
        let mut child = spawn_child("read_name", 2, &dir, &seen, "");
        assert!(wait_exit(&mut child).success());
        assert_eq!(fs::read_to_string(&seen).unwrap(), "Acknowledged");
        drop(core);

        // A process that dies right after the acknowledgement loses nothing.
        let ack = tmp.path("ack");
        let mut child = spawn_child(
            "rename_then_abort",
            3,
            &dir,
            &ack,
            "Written by a process that died",
        );
        assert!(
            !wait_exit(&mut child).success(),
            "the child was meant to abort"
        );
        assert_eq!(fs::read_to_string(&ack).unwrap(), "acknowledged");
        let core = Core::open(&dir, config(1, 100)).unwrap();
        assert_eq!(name_of(&core), "Written by a process that died");
    }

    #[test]
    fn execute_returns_the_entities_it_wrote() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut core = create(&dir, "Home");
        let workspace_id = workspace(&core).id;
        let seen = core.subscribe();
        let new_person = |name: &str| Command::CreatePerson {
            kind: PersonKind::Human,
            display_name: name.to_owned(),
            email: None,
        };
        let new_project = |name: &str, prefix: &str| Command::CreateProject {
            name: name.to_owned(),
            key_prefix: prefix.to_owned(),
            workflow: None,
        };

        // A client finds what it created without looking it up by name.
        let done = core.execute(&author(1), new_person("Bob")).unwrap();
        let [ChangedEntity::Person(bob)] = done.created.as_slice() else {
            panic!("not one created person: {:?}", done.created);
        };
        assert_eq!(done.changed, done.created);
        let listed = match core
            .query(&Query::ListPeople {
                include_deleted: false,
            })
            .unwrap()
        {
            QueryResult::People(people) => people,
            other => panic!("not people: {other:?}"),
        };
        assert!(listed.iter().any(|person| person.id == *bob));

        let done = core
            .execute(&author(1), new_project("Alpha", "ABC"))
            .unwrap();
        let [ChangedEntity::Project(alpha)] = done.created.as_slice() else {
            panic!("not one created project: {:?}", done.created);
        };
        assert!(matches!(
            core.query(&Query::GetProject { id: *alpha }).unwrap(),
            QueryResult::Project(Some(_))
        ));

        // A batch reports each created entity, in the order its commands made them.
        let done = core
            .execute(
                &author(1),
                batch(vec![
                    new_person("Cy"),
                    new_project("Beta", "DEF"),
                    new_person("Di"),
                ]),
            )
            .unwrap();
        let kinds: Vec<&str> = done
            .created
            .iter()
            .map(|entity| match entity {
                ChangedEntity::Person(_) => "person",
                ChangedEntity::Project(_) => "project",
                other => panic!("unexpected {other:?}"),
            })
            .collect();
        assert_eq!(kinds, ["person", "project", "person"]);
        assert_eq!(done.changed, done.created);

        // Changing an entity that exists reports it as changed and not as created, and the
        // event carries what the result carries.
        events(&seen);
        let done = core.execute(&author(1), rename("Renamed")).unwrap();
        assert_eq!(done.created.len(), 0);
        assert_eq!(done.changed, [ChangedEntity::Workspace(workspace_id)]);
        let done = core
            .execute(&author(1), Command::DeletePerson { id: *bob })
            .unwrap();
        assert_eq!(done.created.len(), 0);
        assert_eq!(done.changed, [ChangedEntity::Person(*bob)]);
        let received = events(&seen);
        assert_eq!(received.len(), 2);
        assert_eq!(received[1].entities, done.changed);

        // A command that changes nothing reports nothing, and says so by having no commit.
        let none = core.execute(&author(1), rename("Renamed")).unwrap();
        assert!(none.change.is_none() && none.created.is_empty() && none.changed.is_empty());
        assert_eq!(events(&seen).len(), 0);
    }

    #[test]
    fn events_after_success_only() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut core = create(&dir, "Home");
        let workspace_id = workspace(&core).id;
        let first = core.subscribe();
        let second = core.subscribe();

        let done = core.execute(&author(1), rename("Renamed")).unwrap();
        for subscription in [&first, &second] {
            let received = events(subscription);
            assert_eq!(
                received,
                [ChangeEvent {
                    command_id: Some(done.command_id),
                    entities: vec![ChangedEntity::Workspace(workspace_id)],
                    version: done.version.clone(),
                }]
            );
        }
        assert_eq!(done.version, core.version().unwrap());

        // A command that fails validation, one that fails while writing and one that changes
        // nothing send nothing.
        assert!(core.execute(&author(1), rename("")).is_err());
        core.fail_next_command_after(1);
        assert!(core.execute(&author(1), rename("Lost")).is_err());
        assert_eq!(
            core.execute(&author(1), rename("Renamed")).unwrap().change,
            None
        );
        assert!(events(&first).is_empty() && events(&second).is_empty());

        // A batch is one event, naming each entity once.
        let done = core
            .execute(&author(1), batch(vec![rename("A"), rename("B")]))
            .unwrap();
        let received = events(&first);
        assert_eq!(received.len(), 1);
        assert_eq!(received[0].command_id, Some(done.command_id));
        assert_eq!(
            received[0].entities,
            [ChangedEntity::Workspace(workspace_id)]
        );

        // A subscriber that went away does not stop the others.
        drop(second);
        core.execute(&author(1), rename("C")).unwrap();
        assert_eq!(events(&first).len(), 1);
        drop(core);
        assert_eq!(first.recv(), None, "the core is gone");
    }

    #[test]
    fn deterministic() {
        let tmp = TempDir::new();
        let run = |name: &str| {
            let dir = tmp.path(name);
            let mut core = create(&dir, "Deterministic");
            let peer = core.peer_id().unwrap();
            for command in [
                rename("One"),
                batch(vec![rename("Two"), rename("Three")]),
                rename("Three"),
                rename(""),
                rename("Four"),
            ] {
                let _ = core.execute(&author(1), command);
            }
            let export = core.canonical_export().unwrap();
            drop(core);
            (export, commits_of(&dir, 1, peer))
        };
        let (first, first_commits) = run("first");
        let (second, second_commits) = run("second");
        assert_eq!(first.to_string(), second.to_string());
        assert_eq!(first_commits, second_commits);
        assert_eq!(
            first_commits.len(),
            4,
            "the creation, One, the batch and Four"
        );
    }

    #[test]
    fn exchange_updates() {
        let tmp = TempDir::new();
        let a_dir = tmp.path("a");
        let creator = create(&a_dir, "Shared");
        let created_as = creator.peer_id().unwrap();
        drop(creator);
        let b_dir = tmp.path("b");
        copy_dir(&a_dir, &b_dir);

        let mut a = Core::open(&a_dir, config(1, 1)).unwrap();
        let mut b = Core::open(&b_dir, config(2, 2)).unwrap();
        assert_ne!(a.peer_id().unwrap(), b.peer_id().unwrap());
        let seen_by_a = a.subscribe();
        let seen_by_b = b.subscribe();

        a.execute(&author(1), rename("From A")).unwrap();
        a.execute(&author(1), batch(vec![rename("A again"), rename("A last")]))
            .unwrap();
        b.execute(&author(2), rename("From B")).unwrap();
        assert_ne!(a.canonical_export().unwrap(), b.canonical_export().unwrap());
        events(&seen_by_a);
        events(&seen_by_b);

        let for_b = a.export_updates_since(&b.version().unwrap()).unwrap();
        let for_a = b.export_updates_since(&a.version().unwrap()).unwrap();
        let into_b = b.import_updates(&for_b).unwrap();
        let into_a = a.import_updates(&for_a).unwrap();
        assert!(into_a.changed && into_b.changed && !into_a.pending);
        assert_eq!(a.canonical_export().unwrap(), b.canonical_export().unwrap());
        assert_eq!(a.version().unwrap(), b.version().unwrap());
        // The creation's peer, and the peer each core wrote as: `a` takes the creator's slot
        // again when it is free, and a new one otherwise.
        let rows = peers(&a);
        let recorded: BTreeSet<PeerId> = rows.iter().map(|row| row.peer).collect();
        assert_eq!(rows.len(), recorded.len(), "one row for each peer");
        assert_eq!(
            recorded,
            BTreeSet::from([created_as, a.peer_id().unwrap(), b.peer_id().unwrap()]),
            "the peers that committed are recorded"
        );
        assert_eq!(rows, peers(&b));

        // An import sends one event, which names no command.
        let received = events(&seen_by_a);
        assert_eq!(received.len(), 1);
        assert_eq!(received[0].command_id, None);
        assert_eq!(received[0].version, into_a.version);

        // The same blob again changes nothing: not the document, not the folder, no event.
        let export = a.canonical_export().unwrap();
        let files = folder_state(&a_dir);
        let again = a.import_updates(&for_a).unwrap();
        assert!(!again.changed && !again.pending);
        assert_eq!(a.canonical_export().unwrap(), export);
        assert_eq!(folder_state(&a_dir), files);
        assert_eq!(events(&seen_by_a), []);

        // What was imported survives a restart.
        drop((a, b));
        let a = Core::open(&a_dir, config(1, 1)).unwrap();
        assert_eq!(a.canonical_export().unwrap(), export);
        let b = Core::open(&b_dir, config(2, 2)).unwrap();
        assert_eq!(b.canonical_export().unwrap(), export);
    }

    #[test]
    fn imports_that_must_not_be_merged_are_refused() {
        let tmp = TempDir::new();
        let a_dir = tmp.path("a");
        let mut a = create(&a_dir, "Home");
        let mut other = Core::create(
            &tmp.path("other"),
            "Another workspace",
            &first_person(),
            config(2, 7),
        )
        .unwrap();
        let subscription = a.subscribe();
        let version = a.version().unwrap();
        let export = a.canonical_export().unwrap();
        let files = folder_state(&a_dir);

        let foreign = other.export_updates_since(&Version::empty()).unwrap();
        let mut damaged = a.export_updates_since(&Version::empty()).unwrap();
        damaged[24] ^= 0xff;
        for blob in [foreign, damaged, vec![1, 2, 3], Vec::new()] {
            let err = a.import_updates(&blob).unwrap_err();
            assert!(
                matches!(
                    err,
                    KeelError::Validation(ValidationError::InvalidUpdates(_))
                ),
                "{err:?}"
            );
        }
        assert_eq!(a.version().unwrap(), version);
        assert_eq!(a.canonical_export().unwrap(), export);
        assert_eq!(folder_state(&a_dir), files);
        assert_eq!(events(&subscription), []);
        assert!(a.execute(&author(1), rename("Still works")).is_ok());
    }

    #[test]
    fn a_waiting_update_is_refused_and_cannot_raise_the_schema_version_later() {
        let tmp = TempDir::new();
        let a_dir = tmp.path("a");
        drop(create(&a_dir, "Shared"));
        let b_dir = tmp.path("b");
        copy_dir(&a_dir, &b_dir);

        // B changes the name (C1); a client that knows the next schema version then migrates B (C2,
        // which depends on C1).
        let mut b = Core::open(&b_dir, config(2, 2)).unwrap();
        b.execute(&author(2), rename("From B")).unwrap();
        drop(b);
        let (mut store, _) = Store::open(&b_dir, &PeerPolicy::new(author(2))).unwrap();
        let after_c1 = store.doc().version().unwrap();
        let c1 = store
            .export_updates_since(&keel_store::Version::empty())
            .unwrap();
        drop(store);
        let (mut newer, report) = Store::open_with_registry(
            &b_dir,
            &PeerPolicy::new(author(2)),
            &ahead(TO_V2),
            &SteppingClock::new(Timestamp::from_millis(1_770_000_000_000), 1),
        )
        .unwrap();
        assert_eq!(report.migrated.len(), 1);
        let c2 = newer.export_updates_since(&after_c1).unwrap();
        drop(newer);

        let mut a = Core::open(&a_dir, config(1, 1)).unwrap();
        let subscription = a.subscribe();
        let version = a.version().unwrap();
        let export = a.canonical_export().unwrap();
        let files = folder_state(&a_dir);

        // C2 first: it waits for C1, so it is refused and nothing is written.
        let err = a.import_updates(&c2).unwrap_err();
        assert!(
            matches!(
                err,
                KeelError::Validation(ValidationError::InvalidUpdates(_))
            ),
            "{err:?}"
        );
        assert_eq!(a.version().unwrap(), version);
        assert_eq!(a.canonical_export().unwrap(), export);
        assert_eq!(folder_state(&a_dir), files);
        assert_eq!(events(&subscription), []);

        // C1 and then C2: C2 is refused for raising the schema version, and the core still writes
        // a document of the version it understands.
        assert!(a.import_updates(&c1).unwrap().changed);
        let expected = KeelError::ReadOnly {
            doc_version: keel_store::CURRENT_SCHEMA_VERSION + 1,
            supported: keel_store::CURRENT_SCHEMA_VERSION,
        };
        assert_eq!(a.import_updates(&c2), Err(expected));
        assert!(!a.is_read_only());
        assert_eq!(name_of(&a), "From B");
        a.execute(&author(1), rename("From A")).unwrap();
        drop(a);
        let a = Core::open(&a_dir, config(1, 1)).unwrap();
        assert!(!a.is_read_only());
        assert_eq!(name_of(&a), "From A");
    }

    /// The registry of a client one schema version ahead of this build: the steps this build
    /// ships, then `step`.
    fn ahead(step: &'static [Migration]) -> keel_store::test_support::Registry {
        let mut steps = keel_store::test_support::Registry::shipped()
            .migrations()
            .to_vec();
        steps.extend_from_slice(step);
        // A test registry lives as long as the process.
        keel_store::test_support::Registry::new(
            Box::leak(steps.into_boxed_slice()),
            keel_store::CURRENT_SCHEMA_VERSION + 1,
        )
    }

    const TO_V2: &[Migration] = &[Migration {
        from: keel_store::CURRENT_SCHEMA_VERSION,
        to: keel_store::CURRENT_SCHEMA_VERSION + 1,
        name: "test-add-person",
        apply: |doc, context| {
            doc.put_person(&Person {
                id: context.derived_id("test-add-person"),
                kind: PersonKind::Agent,
                display_name: "Migrated".to_owned(),
                email: None,
                audit: keel_domain::Audit::created(Timestamp::from_millis(1), SYSTEM_PERSON),
                tombstone: None,
            })
        },
    }];

    #[test]
    fn newer_schema_is_read_only() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        drop(create(&dir, "Newer"));
        // A client that knows the next schema version migrates the workspace.
        let (newer, report) = Store::open_with_registry(
            &dir,
            &PeerPolicy::new(author(1)),
            &ahead(TO_V2),
            &SteppingClock::new(Timestamp::from_millis(1_770_000_000_000), 1),
        )
        .unwrap();
        assert_eq!(report.migrated.len(), 1);
        drop(newer);
        let files = folder_state(&dir);

        let mut core = Core::open(&dir, config(2, 5)).unwrap();
        assert!(core.is_read_only());
        let subscription = core.subscribe();
        // Queries work.
        assert_eq!(name_of(&core), "Newer");
        let export = core.canonical_export().unwrap();
        let blob = core.export_updates_since(&Version::empty()).unwrap();
        // Every command is refused, valid or not, and so is an import.
        let expected = KeelError::ReadOnly {
            doc_version: keel_store::CURRENT_SCHEMA_VERSION + 1,
            supported: keel_store::CURRENT_SCHEMA_VERSION,
        };
        for command in [rename("Written"), rename(""), batch(vec![rename("One")])] {
            assert_eq!(core.execute(&author(2), command), Err(expected.clone()));
        }
        assert_eq!(core.import_updates(&blob), Err(expected));
        assert_eq!(core.canonical_export().unwrap(), export);
        assert_eq!(events(&subscription), []);
        drop(core);
        assert_eq!(folder_state(&dir), files, "no file of the folder changed");
    }

    #[test]
    fn noop_command() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let core = create(&dir, "Same");
        let peer = core.peer_id().unwrap();

        // A second person opens the workspace; the commands below are theirs.
        let mut other = Core::open(&dir, config(2, 9)).unwrap();
        let other_events = other.subscribe();
        let version = other.version().unwrap();
        let export = other.canonical_export().unwrap();
        let files = folder_state(&dir);
        assert_eq!(peers(&other).len(), 1);

        // The command is valid and succeeds without a commit: no change, no event, no file
        // written, and the peer is not recorded by a commit that does not exist.
        let done = other.execute(&author(2), rename("Same")).unwrap();
        assert_eq!(done.change, None);
        assert_eq!(done.version, version);
        let done = other
            .execute(&author(2), batch(vec![rename("Same"), rename("Same")]))
            .unwrap();
        assert_eq!(done.change, None);
        assert_eq!(other.version().unwrap(), version);
        assert_eq!(other.canonical_export().unwrap(), export);
        assert_eq!(folder_state(&dir), files);
        assert_eq!(events(&other_events), []);
        assert_eq!(peers(&other).len(), 1);

        // Each step of a batch is judged against what the steps before it wrote: renaming away
        // and back is two writes and one commit, and the document ends as it began.
        let done = other
            .execute(&author(2), batch(vec![rename("Away"), rename("Same")]))
            .unwrap();
        assert!(done.change.is_some());
        assert_eq!(name_of(&other), "Same");
        assert_eq!(events(&other_events).len(), 1);
        assert_eq!(peers(&other).len(), 2, "the first commit records the peer");
        drop((other, core));
        assert_eq!(commits_of(&dir, 1, peer).len(), 1);
    }

    #[test]
    fn the_first_commit_of_a_peer_records_it() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut core = create(&dir, "Home");
        let peer = core.peer_id().unwrap();
        let row = peers(&core);
        assert_eq!(row.len(), 1);
        assert_eq!(row[0].peer, peer);
        assert_eq!(row[0].person, person(1));
        assert_eq!(row[0].client, Client::Cli);
        assert_eq!(row[0].device_label, "local");
        core.execute(&author(1), rename("Again")).unwrap();
        assert_eq!(peers(&core), row, "later commits leave the row as it is");
    }

    // ---- compaction ------------------------------------------------------------------------

    fn small_log() -> CompactionPolicy {
        CompactionPolicy {
            max_records: 10,
            max_bytes: u64::MAX,
        }
    }

    #[test]
    fn compaction_follows_the_threshold_and_keeps_the_state() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut core = Core::create(
            &dir,
            "Home",
            &first_person(),
            config(1, 3).with_compaction(small_log()),
        )
        .unwrap();
        let subscription = core.subscribe();
        assert_eq!(newest_snapshot(&dir), 1);
        for name in names(25) {
            core.execute(&author(1), rename(&name)).unwrap();
        }
        assert!(newest_snapshot(&dir) >= 2, "the log passed its threshold");
        assert_eq!(
            events(&subscription).len(),
            25,
            "a compaction sends no event"
        );
        let export = core.canonical_export().unwrap();
        let version = core.version().unwrap();
        drop(core);

        let core = Core::open(&dir, config(1, 3)).unwrap();
        assert_eq!(core.canonical_export().unwrap(), export);
        assert_eq!(core.version().unwrap(), version);
        assert_eq!(name_of(&core), "Workspace 24");
    }

    #[test]
    fn a_compaction_that_cannot_run_never_fails_the_command() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut core = Core::create(
            &dir,
            "Home",
            &first_person(),
            config(1, 3).with_compaction(small_log()),
        )
        .unwrap();
        // Another process (a second core) has the workspace open, so it cannot be compacted.
        let other = Core::open(&dir, config(2, 4)).unwrap();
        for name in names(25) {
            assert!(
                core.execute(&author(1), rename(&name))
                    .unwrap()
                    .change
                    .is_some()
            );
        }
        assert_eq!(newest_snapshot(&dir), 1, "nothing could be compacted");
        assert_eq!(name_of(&core), "Workspace 24");

        // Once it is free again, a later command's compaction goes through.
        drop(other);
        for name in names(10) {
            core.execute(&author(1), rename(&format!("Later {name}")))
                .unwrap();
        }
        assert!(newest_snapshot(&dir) >= 2);
        let export = core.canonical_export().unwrap();
        drop(core);
        let core = Core::open(&dir, config(1, 3)).unwrap();
        assert_eq!(core.canonical_export().unwrap(), export);
    }

    // ---- the API ---------------------------------------------------------------------------

    #[test]
    fn the_api_exports_no_storage_type() {
        for (file, source) in [
            ("lib.rs", include_str!("../src/lib.rs")),
            ("core.rs", include_str!("../src/core.rs")),
            ("commands/mod.rs", include_str!("../src/commands/mod.rs")),
            (
                "commands/person.rs",
                include_str!("../src/commands/person.rs"),
            ),
            (
                "commands/project.rs",
                include_str!("../src/commands/project.rs"),
            ),
            (
                "commands/workspace.rs",
                include_str!("../src/commands/workspace.rs"),
            ),
            ("config.rs", include_str!("../src/config.rs")),
            ("error.rs", include_str!("../src/error.rs")),
            ("event.rs", include_str!("../src/event.rs")),
            ("query.rs", include_str!("../src/query.rs")),
        ] {
            for line in source.lines() {
                let exported = line.trim_start().starts_with("pub use")
                    || line.trim_start().starts_with("pub mod");
                assert!(
                    !(exported && (line.contains("keel_store") || line.contains("keel_index"))),
                    "{file} exports a storage type: {line}"
                );
            }
        }
    }
}
