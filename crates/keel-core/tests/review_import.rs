//! What an import that took in nothing does, and what a core announces after it opened the
//! workspace again.
//!
//! Every test works in temporary directories it creates and removes.

mod common;

mod review_import {
    use keel_core::normalize::MAX_PASSES;
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use keel_core::{
        ChangeEvent, Clock, Command, CompactionPolicy, Core, CoreConfig, NodeId, NodeKind,
        SteppingClock, Timestamp,
    };

    use crate::common::{
        TempDir, author, config, copy_dir, create, create_item, create_project, item, project_id,
        projects,
    };

    /// Two replicas of a workspace with the project `KEEL`, each of which created one task
    /// there, so that both tasks hold the key `KEEL-1`.
    struct Replicas {
        tmp: TempDir,
        a: Core,
        b: Core,
        from_a: NodeId,
        from_b: NodeId,
    }

    fn replicas() -> Replicas {
        replicas_with(|_| config(1, 11))
    }

    /// The replicas, with the configuration of A made from the folder of A.
    fn replicas_with(a_config: impl FnOnce(&Path) -> CoreConfig) -> Replicas {
        let tmp = TempDir::new();
        let a_dir = tmp.path("a");
        let mut base = create(&a_dir);
        base.execute(&author(1), create_project("Keel", "KEEL"))
            .unwrap();
        let keel = project_id(&base, "KEEL");
        drop(base);
        let b_dir = tmp.path("b");
        copy_dir(&a_dir, &b_dir);
        let mut a = Core::open(&a_dir, a_config(&a_dir)).unwrap();
        let mut b = Core::open(&b_dir, config(2, 22)).unwrap();
        let make = |core: &mut Core, person: u32, title: &str| {
            let done = core
                .execute(
                    &crate::common::author(person),
                    create_item(NodeKind::Task, keel, title),
                )
                .unwrap();
            crate::common::created_item(&done)
        };
        let from_a = make(&mut a, 1, "From A");
        let from_b = make(&mut b, 2, "From B");
        Replicas {
            tmp,
            a,
            b,
            from_a,
            from_b,
        }
    }

    fn keys(r: &Replicas) -> [String; 2] {
        [r.from_a, r.from_b].map(|id| item(&r.a, id).key.to_string())
    }

    #[test]
    fn an_import_that_took_in_nothing_settles_a_normalization_that_stopped_short() {
        let mut r = replicas();
        let blob = r.b.export_updates_since(&r.a.version().unwrap()).unwrap();

        // The repair that follows the import fails, so the document keeps the clash.
        r.a.fail_next_repair(0, 1, MAX_PASSES);
        let first = r.a.import_updates(&blob).unwrap();
        assert!(first.changed);
        assert!(!first.normalized.settled);
        assert!(!r.a.normalization().settled);
        assert_eq!(keys(&r)[0], keys(&r)[1]);

        // The same blob again brings nothing, and still repairs.
        let events = r.a.subscribe();
        let replay = r.a.import_updates(&blob).unwrap();
        assert!(!replay.changed);
        assert!(replay.normalized.settled, "{:?}", replay.normalized);
        assert!(r.a.normalization().settled);
        let [one, two] = keys(&r);
        assert_ne!(one, two);

        // Only what committed is announced: the repairs, and no event for the import.
        let mut announced = 0;
        while let Some(event) = events.try_recv() {
            assert!(event.command_id.is_some(), "{event:?}");
            announced += 1;
        }
        assert_eq!(announced, replay.normalized.commits);
        assert!(announced > 0);
    }

    #[test]
    fn an_import_that_took_in_nothing_leaves_a_settled_normalization_alone() {
        let mut r = replicas();
        let blob = r.b.export_updates_since(&r.a.version().unwrap()).unwrap();
        let first = r.a.import_updates(&blob).unwrap();
        assert!(first.normalized.settled);
        let version = r.a.version().unwrap();
        let events = r.a.subscribe();

        let replay = r.a.import_updates(&blob).unwrap();
        assert!(!replay.changed);
        assert_eq!(replay.normalized.passes, 0);
        assert_eq!(r.a.version().unwrap(), version);
        assert!(r.a.normalization().settled);
        assert!(events.try_recv().is_none());
    }

    // ---- the workspace opened again after a failed command --------------------------------------

    #[test]
    fn a_failed_command_that_reads_back_a_version_nobody_was_told_of_sends_one_event() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut core = create(&dir);

        // Another process writes to the folder while this one has it open.
        let mut other = Core::open(&dir, config(2, 22)).unwrap();
        other
            .execute(&author(2), create_project("Other", "OTHER"))
            .unwrap();
        drop(other);

        let events = core.subscribe();
        let known = core.version().unwrap();
        core.fail_next_command_after(1);
        let error = core
            .execute(&author(1), create_project("Never", "NEVER"))
            .unwrap_err();
        assert!(
            matches!(error, keel_core::KeelError::Storage(_)),
            "{error:?}"
        );

        // The failed command left nothing, and the records of the other process are in the
        // document: one event, without a command ID, names the version it is at now.
        let version = core.version().unwrap();
        assert_ne!(version, known);
        let event = events.try_recv().expect("an event");
        assert_eq!(event.command_id, None);
        assert_eq!(event.entities, []);
        assert_eq!(event.version, version);
        assert!(events.try_recv().is_none(), "more than one event");

        // A second failure that reads back the same version sends nothing.
        core.fail_next_command_after(1);
        core.execute(&author(1), create_project("Never", "NEVER"))
            .unwrap_err();
        assert_eq!(core.version().unwrap(), version);
        assert!(events.try_recv().is_none(), "an event for a known version");
    }

    #[test]
    fn a_failed_command_that_reads_back_the_known_version_sends_no_event() {
        let tmp = TempDir::new();
        let mut core = create(&tmp.path("ws"));
        core.execute(&author(1), create_project("Keel", "KEEL"))
            .unwrap();
        let events = core.subscribe();
        let version = core.version().unwrap();

        core.fail_next_command_after(1);
        core.execute(&author(1), create_project("Never", "NEVER"))
            .unwrap_err();
        assert_eq!(core.version().unwrap(), version);
        assert!(events.try_recv().is_none());
    }

    // ---- the workspace opened again after a failed repair ---------------------------------------

    /// Another process of the workspace folder writes a project and ends.
    fn another_process_writes(dir: &Path, name: &str, key: &str) {
        let mut other = Core::open(dir, config(3, 33)).unwrap();
        other
            .execute(&author(3), create_project(name, key))
            .unwrap();
    }

    fn drain(events: &keel_core::Subscription) -> Vec<ChangeEvent> {
        let mut all = Vec::new();
        while let Some(event) = events.try_recv() {
            all.push(event);
        }
        all
    }

    /// The last event names what the core reads now, carries no command and no entities, and no
    /// other event names that version.
    fn assert_last_event_names_the_version(core: &Core, events: &[ChangeEvent]) {
        let version = core.version().unwrap();
        let last = events.last().expect("an event");
        assert_eq!(last.version, version, "{events:?}");
        assert_eq!(last.command_id, None);
        assert_eq!(last.entities, []);
        let naming = events.iter().filter(|e| e.version == version).count();
        assert_eq!(naming, 1, "{events:?}");
    }

    #[test]
    fn an_import_whose_repair_fails_announces_the_version_it_reads_back() {
        let mut r = replicas();
        another_process_writes(&r.tmp.path("a"), "Other", "OTHER");
        let blob = r.b.export_updates_since(&r.a.version().unwrap()).unwrap();
        let before = r.a.version().unwrap();
        let events = r.a.subscribe();

        r.a.fail_next_repair(0, 1, MAX_PASSES);
        let imported = r.a.import_updates(&blob).unwrap();
        assert!(imported.changed);
        assert!(!imported.normalized.settled);
        assert!(!r.a.normalization().settled);

        let events = drain(&events);
        assert_ne!(r.a.version().unwrap(), before);
        assert_last_event_names_the_version(&r.a, &events);
        // The imported version comes first, from before the reopen, and the version the reopen
        // reads back follows it; no repair committed, so nothing else is announced.
        assert_eq!(events.len(), 2, "{events:?}");
        assert_eq!(events[0].command_id, None);
        assert_ne!(events[0].version, events[1].version);
    }

    #[test]
    fn an_import_that_took_in_nothing_and_whose_repair_fails_announces_the_version_it_reads_back() {
        let mut r = replicas();
        let blob = r.b.export_updates_since(&r.a.version().unwrap()).unwrap();
        r.a.fail_next_repair(0, 1, MAX_PASSES);
        assert!(!r.a.import_updates(&blob).unwrap().normalized.settled);
        another_process_writes(&r.tmp.path("a"), "Other", "OTHER");
        let events = r.a.subscribe();

        r.a.fail_next_repair(0, 1, MAX_PASSES);
        let replay = r.a.import_updates(&blob).unwrap();
        assert!(!replay.changed);
        assert!(!replay.normalized.settled);

        let events = drain(&events);
        assert_last_event_names_the_version(&r.a, &events);
        assert_eq!(events.len(), 1, "{events:?}");
    }

    /// What `WritesWhenArmed` holds while it waits for nothing.
    const DISARMED: usize = usize::MAX;

    /// A process that starts after the one that wrote `Other` ended and writes `Later`, with
    /// IDs of its own. It repairs nothing before it writes: it makes no normalization pass, so
    /// it leaves the fixture's clash as it is.
    fn a_late_process_writes(dir: &Path) {
        let mut late = Core::open_hooked(dir, config(4, 44), 0, None).unwrap();
        late.execute(&author(4), create_project("Later", "LATER"))
            .unwrap();
    }

    /// The clock of a core. Once armed with the number of reads to let pass, the read after
    /// them makes another process write to the folder: a core reads the clock for each commit it
    /// makes, so that is a write between one commit of the core and the next.
    struct WritesWhenArmed {
        inner: SteppingClock,
        armed: Arc<AtomicUsize>,
        dir: PathBuf,
    }

    impl Clock for WritesWhenArmed {
        fn now(&self) -> Timestamp {
            match self.armed.load(Ordering::SeqCst) {
                DISARMED => {}
                0 => {
                    self.armed.store(DISARMED, Ordering::SeqCst);
                    a_late_process_writes(&self.dir);
                }
                left => self.armed.store(left - 1, Ordering::SeqCst),
            }
            self.inner.now()
        }
    }

    #[test]
    fn a_compaction_whose_repair_fails_announces_the_version_it_reads_back() {
        let armed = Arc::new(AtomicUsize::new(DISARMED));
        let policy = CompactionPolicy {
            max_records: 1,
            max_bytes: u64::MAX,
        };
        let mut r = replicas_with(|dir| {
            config(1, 11)
                .with_compaction(policy)
                .with_clock(WritesWhenArmed {
                    inner: SteppingClock::new(Timestamp::from_millis(1_760_000_000_000), 1_000),
                    armed: Arc::clone(&armed),
                    dir: dir.to_path_buf(),
                })
        });
        let dir = r.tmp.path("a");
        let keel = project_id(&r.a, "KEEL");
        // Another process opens the workspace before the clash is on disk, and writes after.
        let mut other = Core::open(&dir, config(3, 33)).unwrap();
        let blob = r.b.export_updates_since(&r.a.version().unwrap()).unwrap();
        r.a.fail_next_repair(0, 1, MAX_PASSES);
        assert!(!r.a.import_updates(&blob).unwrap().normalized.settled);
        other
            .execute(&author(3), create_project("Other", "OTHER"))
            .unwrap();
        drop(other);
        let events = r.a.subscribe();

        // The command's own event comes first: the clock is armed for the repair that the
        // compaction after it makes.
        let flag = Arc::clone(&armed);
        r.a.set_event_probe(move |_, event| {
            if event.command_id.is_some() {
                flag.store(0, Ordering::SeqCst);
            }
        });
        r.a.fail_next_repair(0, 1, MAX_PASSES);
        r.a.execute(&author(1), create_item(NodeKind::Task, keel, "Third"))
            .unwrap();
        assert_eq!(
            armed.load(Ordering::SeqCst),
            DISARMED,
            "the other process wrote"
        );
        assert!(!r.a.normalization().settled);

        // The command, then what the compaction took in (no command, the version after it), then
        // the version the reopen reads back, which holds what was written meanwhile.
        let events = drain(&events);
        assert_eq!(events.len(), 3, "{events:?}");
        assert!(events[0].command_id.is_some());
        assert_eq!(events[1].command_id, None);
        assert_ne!(events[1].version, events[0].version);
        assert_ne!(events[1].version, events[2].version);
        assert_last_event_names_the_version(&r.a, &events);
        let names: Vec<String> = projects(&r.a, false)
            .into_iter()
            .map(|project| project.title)
            .collect();
        for expected in ["Other", "Later"] {
            assert!(names.iter().any(|name| name == expected), "{names:?}");
        }
    }

    #[test]
    fn a_repair_that_fails_and_reads_back_a_known_version_sends_no_extra_event() {
        let mut r = replicas();
        let blob = r.b.export_updates_since(&r.a.version().unwrap()).unwrap();
        let events = r.a.subscribe();

        r.a.fail_next_repair(0, 1, MAX_PASSES);
        let imported = r.a.import_updates(&blob).unwrap();
        assert!(!imported.normalized.settled);

        // Nobody else wrote: the version read back is the one the import announced, and no
        // second event names it.
        let events = drain(&events);
        assert_eq!(events.len(), 1, "{events:?}");
        assert_last_event_names_the_version(&r.a, &events);
    }

    // ---- a repair that fails after an earlier one committed -------------------------------------

    /// `replicas`, with 520 more tasks written by each, so that the repair of the key clashes
    /// is several commits.
    fn with_a_repair_of_several_commits(mut r: Replicas) -> Replicas {
        let keel = project_id(&r.a, "KEEL");
        for (core, person) in [(&mut r.a, 1), (&mut r.b, 2)] {
            let commands = (0..520)
                .map(|n| create_item(NodeKind::Task, keel, &format!("Item {n}")))
                .collect();
            core.execute(&author(person), Command::Batch { commands })
                .unwrap();
        }
        r
    }

    /// The repair after the import is several commits; the second fails after the first is
    /// durable.
    const SECOND_REPAIR_FAILS: (usize, usize, u32) = (1, 1, MAX_PASSES);

    #[test]
    fn a_repair_that_fails_after_an_earlier_one_committed_announces_each_version_once() {
        let mut r = with_a_repair_of_several_commits(replicas());
        let blob = r.b.export_updates_since(&r.a.version().unwrap()).unwrap();
        let events = r.a.subscribe();
        let (commit, steps, passes) = SECOND_REPAIR_FAILS;
        r.a.fail_next_repair(commit, steps, passes);
        let imported = r.a.import_updates(&blob).unwrap();
        assert!(imported.changed);
        assert_eq!(imported.normalized.commits, 1, "the first repair committed");
        assert!(imported.normalized.error.is_some());
        assert!(!r.a.normalization().settled);

        // The import, once, and then the first repair, once, with its command: nobody wrote
        // meanwhile, so the version the reopen reads back is the one the repair announced, and
        // no recovery event names it again.
        let events = drain(&events);
        assert_eq!(events.len(), 2, "{events:?}");
        assert_eq!(events[0].command_id, None);
        assert!(events[1].command_id.is_some(), "{events:?}");
        assert_ne!(events[0].version, events[1].version);
        assert_eq!(events[1].version, r.a.version().unwrap());
    }

    #[test]
    fn a_repair_that_fails_after_an_earlier_one_committed_and_an_append_announces_the_recovery_once()
     {
        let armed = Arc::new(AtomicUsize::new(DISARMED));
        let flag = Arc::clone(&armed);
        let mut r = with_a_repair_of_several_commits(replicas_with(|dir| {
            config(1, 11).with_clock(WritesWhenArmed {
                inner: SteppingClock::new(Timestamp::from_millis(1_760_000_000_000), 1_000),
                armed: flag,
                dir: dir.to_path_buf(),
            })
        }));
        let blob = r.b.export_updates_since(&r.a.version().unwrap()).unwrap();
        let events = r.a.subscribe();
        let (commit, steps, passes) = SECOND_REPAIR_FAILS;
        r.a.fail_next_repair(commit, steps, passes);
        // Another process writes when the core reads its clock for the second repair, after
        // the first repair committed.
        armed.store(1, Ordering::SeqCst);
        let imported = r.a.import_updates(&blob).unwrap();
        assert_eq!(
            armed.load(Ordering::SeqCst),
            DISARMED,
            "the other process wrote"
        );
        assert_eq!(imported.normalized.commits, 1, "the first repair committed");
        assert!(imported.normalized.error.is_some());

        // The import, the first repair and the recovery, each once: the version the reopen
        // reads back holds the other process's project, which no event named yet.
        let events = drain(&events);
        assert_eq!(events.len(), 3, "{events:?}");
        assert_eq!(events[0].command_id, None);
        assert!(events[1].command_id.is_some(), "{events:?}");
        assert_eq!(events[2].command_id, None);
        assert_eq!(events[2].entities, []);
        for (earlier, later) in [(0, 1), (0, 2), (1, 2)] {
            assert_ne!(events[earlier].version, events[later].version, "{events:?}");
        }
        assert_last_event_names_the_version(&r.a, &events);
        assert!(
            projects(&r.a, false)
                .iter()
                .any(|project| project.title == "Later")
        );
    }
}
