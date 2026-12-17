//! The schema version through `Core`: a register that two concurrent migrations left below the
//! version does not hide the version, and is rewritten when the workspace is opened and when an
//! import takes the migrations in; the index, caught up over the migration commits and the
//! rewrite, holds what a rebuild holds.
//!
//! The other replica is a store of a build that knows schema version 3 only, whose migration was
//! written last. Every test works in temporary directories it creates and removes.

mod common;

mod schema_version {
    use std::fs;
    use std::path::{Path, PathBuf};

    use keel_core::{
        Audit, Core, IdSourceExt, Person, PersonKind, SYSTEM_PERSON, SeededIdSource, Timestamp,
        Version,
    };
    use keel_domain::{CommitMeta, FixedClock, WorkspaceId};
    use keel_store::test_support::Registry;
    use keel_store::{CURRENT_SCHEMA_VERSION, PeerPolicy, Store, WorkspaceDoc};

    use crate::common::{TempDir, author, config, copy_dir, people};

    fn clock() -> FixedClock {
        FixedClock::new(Timestamp::from_millis(1_770_000_000_000))
    }

    /// A workspace folder whose document is the committed fixture of schema version 2.
    fn workspace_from_v2(dir: &Path) {
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("keel-store")
            .join("tests")
            .join("fixtures")
            .join("schema-v2.bin");
        let workspace: WorkspaceId = "01900000-0000-7000-8000-000000000001".parse().unwrap();
        Store::create(dir, workspace, &SeededIdSource::new(7), &clock()).unwrap();
        fs::write(
            dir.join("doc").join("snapshot-1.bin"),
            fs::read(fixture).unwrap(),
        )
        .unwrap();
    }

    /// The registry of a build that knows the shipped steps up to `version` and no more.
    fn shipped_until(version: u32) -> Registry {
        let steps = &Registry::shipped().migrations()[..usize::try_from(version - 1).unwrap()];
        Registry::new(steps, version)
    }

    /// The same document as a build that ends at schema version 3 migrates it, after five
    /// commands of its own, so that its migration is the last write to the register. Returns the
    /// store.
    fn other_replica(dir: &Path) -> Store {
        workspace_from_v2(dir);
        let ids = SeededIdSource::new(70);
        let policy = PeerPolicy::new(author(2));
        let (mut store, _) =
            Store::open_with_registry(dir, &policy, &shipped_until(2), &clock()).unwrap();
        for n in 0..5 {
            let person = Person {
                id: ids.next_id(),
                kind: PersonKind::Human,
                display_name: format!("Replica person {n}"),
                email: None,
                audit: Audit::created(Timestamp::from_millis(1_000), SYSTEM_PERSON),
                tombstone: None,
            };
            let meta = CommitMeta::new(
                ids.next_id(),
                author(2),
                "create_person",
                Timestamp::from_millis(1_770_000_000_000 + i64::from(n)),
            );
            store
                .command(&meta, |doc| doc.put_person(&person))
                .unwrap()
                .unwrap();
        }
        drop(store);
        let (store, report) =
            Store::open_with_registry(dir, &policy, &shipped_until(3), &clock()).unwrap();
        assert_eq!(report.migrated.len(), 1);
        store
    }

    /// Copies every peer's log of `from` into `to`.
    fn ship_logs(from: &Path, to: &Path) {
        let updates = from.join("doc").join("updates");
        for entry in fs::read_dir(&updates).unwrap() {
            let entry = entry.unwrap();
            copy_dir(
                &entry.path(),
                &to.join("doc").join("updates").join(entry.file_name()),
            );
        }
    }

    /// Asserts that the index of `core` is current and holds what a rebuild would hold.
    fn assert_equals_rebuild(core: &Core, context: &str) {
        assert!(
            core.index_is_current(),
            "{context}: the index is not current"
        );
        let held = core.index_dump().unwrap().expect("a current index");
        assert_eq!(held, core.rebuilt_index_dump().unwrap(), "{context}");
    }

    /// The version, the register and the number of times the register was rewritten, as a
    /// reader of the folder finds them.
    fn on_disk(dir: &Path) -> (u32, u32, usize) {
        let (store, report) = Store::open(dir, &PeerPolicy::new(author(1))).unwrap();
        assert!(!report.read_only && report.migrated.is_empty());
        let repairs = store
            .doc()
            .history_walk()
            .unwrap()
            .map(Result::unwrap)
            .filter(|record| record.command == "repair:schema-register")
            .count();
        (
            store.doc().schema_version().unwrap(),
            store.doc().schema_register().unwrap(),
            repairs,
        )
    }

    /// The version, the register and the number of rewrites of the register in the history of
    /// what `core` holds, read from its exported updates alone: nothing is opened, so nothing
    /// that an open would repair is repaired.
    fn held_by(core: &mut Core) -> (u32, u32, usize) {
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("keel-store")
            .join("tests")
            .join("fixtures")
            .join("schema-v2.bin");
        let mut doc = WorkspaceDoc::from_snapshot(&fs::read(fixture).unwrap()).unwrap();
        let blob = core.export_updates_since(&Version::empty()).unwrap();
        doc.import(&blob).unwrap();
        let repairs = doc
            .history_walk()
            .unwrap()
            .map(Result::unwrap)
            .filter(|record| record.command == "repair:schema-register")
            .count();
        (
            doc.schema_version().unwrap(),
            doc.schema_register().unwrap(),
            repairs,
        )
    }

    /// A folder of this build that migrated the version 2 fixture and indexed it, and a folder
    /// of the other replica, kept open for the caller to export from.
    fn replicas(tmp: &TempDir) -> (PathBuf, Store) {
        let dir = tmp.path("core");
        workspace_from_v2(&dir);
        let core = Core::open(&dir, config(1, 11)).unwrap();
        assert!(core.index_is_current());
        drop(core);
        assert_eq!(
            on_disk(&dir),
            (CURRENT_SCHEMA_VERSION, CURRENT_SCHEMA_VERSION, 0)
        );
        (dir, other_replica(&tmp.path("other")))
    }

    #[test]
    fn opening_a_workspace_whose_register_a_merge_lowered_rewrites_it_and_catches_the_index_up() {
        let tmp = TempDir::new();
        let (dir, other) = replicas(&tmp);
        drop(other);
        // Another process of the workspace took in the other replica's commits: this build's
        // migrations ended at version 4 with a register that the other replica's version 3
        // overwrote.
        ship_logs(&tmp.path("other"), &dir);

        let mut core = Core::open(&dir, config(1, 11)).unwrap();
        assert!(!core.is_read_only());
        assert_equals_rebuild(&core, "after the open");
        assert_eq!(
            held_by(&mut core),
            (CURRENT_SCHEMA_VERSION, CURRENT_SCHEMA_VERSION, 1),
            "the open rewrote the register"
        );
        let names: Vec<String> = people(&core, false)
            .into_iter()
            .map(|person| person.display_name)
            .collect();
        assert_eq!(
            names
                .iter()
                .filter(|name| name.starts_with("Replica"))
                .count(),
            5,
            "{names:?}"
        );
        drop(core);
        assert_eq!(
            on_disk(&dir),
            (CURRENT_SCHEMA_VERSION, CURRENT_SCHEMA_VERSION, 1)
        );
    }

    #[test]
    fn an_import_that_lowers_the_register_reports_and_announces_the_version_it_leaves() {
        let tmp = TempDir::new();
        let (dir, mut other) = replicas(&tmp);
        let mut core = Core::open(&dir, config(1, 11)).unwrap();
        let events = core.subscribe();
        let before = core.version().unwrap();
        let blob = other
            .export_updates_since(&keel_store::Version::empty())
            .unwrap();

        let imported = core.import_updates(&blob).unwrap();
        assert!(imported.changed && !imported.pending);
        assert_ne!(imported.version, before);
        assert_eq!(imported.version, core.version().unwrap());
        let mut last: Option<Version> = None;
        while let Some(event) = events.try_recv() {
            last = Some(event.version);
        }
        assert_eq!(
            last,
            Some(imported.version.clone()),
            "the last event names the version after the rewrite of the register"
        );
        assert_equals_rebuild(&core, "after the import");
        assert_eq!(
            held_by(&mut core),
            (CURRENT_SCHEMA_VERSION, CURRENT_SCHEMA_VERSION, 1),
            "the import rewrote the register"
        );
        drop(core);
        assert_eq!(
            on_disk(&dir),
            (CURRENT_SCHEMA_VERSION, CURRENT_SCHEMA_VERSION, 1)
        );

        // Taking the same blob in again changes nothing.
        let mut core = Core::open(&dir, config(1, 11)).unwrap();
        let version = core.version().unwrap();
        let again = core.import_updates(&blob).unwrap();
        assert!(!again.changed);
        assert_eq!(core.version().unwrap(), version);
        assert_equals_rebuild(&core, "after the second import");
    }

    #[test]
    fn taking_in_local_changes_that_lowered_the_register_rewrites_it() {
        let tmp = TempDir::new();
        let (dir, other) = replicas(&tmp);
        drop(other);
        let mut core = Core::open(&dir, config(1, 11)).unwrap();
        let events = core.subscribe();
        let before = core.version().unwrap();
        // Another process of the workspace took in the other replica's commits (its migration
        // lowered the register) and wrote them to its log, after this process opened it.
        ship_logs(&tmp.path("other"), &dir);

        let taken = core.take_in_local_changes().unwrap();
        assert!(taken.changed && taken.damage.is_empty(), "{taken:?}");
        assert_ne!(taken.version, before);
        assert_eq!(taken.version, core.version().unwrap());
        assert_last_event_names_the_version(&core, &drain(&events));
        assert_equals_rebuild(&core, "after taking the changes in");
        assert_eq!(
            held_by(&mut core),
            (CURRENT_SCHEMA_VERSION, CURRENT_SCHEMA_VERSION, 1),
            "the call rewrote the register"
        );
        let names: Vec<String> = people(&core, false)
            .into_iter()
            .map(|person| person.display_name)
            .collect();
        assert_eq!(
            names
                .iter()
                .filter(|name| name.starts_with("Replica"))
                .count(),
            5,
            "{names:?}"
        );
        // Another look finds nothing, and does not rewrite it again.
        let again = core.take_in_local_changes().unwrap();
        assert!(!again.changed);
        assert_eq!(held_by(&mut core).2, 1);
        drop(core);
        assert_eq!(
            on_disk(&dir),
            (CURRENT_SCHEMA_VERSION, CURRENT_SCHEMA_VERSION, 1)
        );
    }

    #[test]
    fn taking_in_local_changes_whose_rewrite_of_the_register_fails_reads_the_workspace_again_first()
    {
        let tmp = TempDir::new();
        let (dir, other) = replicas(&tmp);
        drop(other);
        let mut core = Core::open(&dir, config(1, 11)).unwrap();
        let events = core.subscribe();
        ship_logs(&tmp.path("other"), &dir);

        core.fail_next_register_rewrite();
        let taken = core.take_in_local_changes().unwrap();
        assert!(taken.changed);
        assert_eq!(taken.version, core.version().unwrap());
        assert_last_event_names_the_version(&core, &drain(&events));
        assert_equals_rebuild(&core, "after taking the changes in");

        // The core is usable, and the next open finds the register as the rewrite left it or
        // repairs it.
        let later = core.subscribe();
        let again = core.take_in_local_changes().unwrap();
        assert!(!again.changed);
        assert!(later.try_recv().is_none(), "nothing more to announce");
        core.execute(
            &author(1),
            crate::common::create_person(PersonKind::Human, "Ada D"),
        )
        .unwrap();
        assert_equals_rebuild(&core, "after the next command");
        drop(core);
        let reopened = Core::open(&dir, config(1, 12)).unwrap();
        assert_equals_rebuild(&reopened, "after a fresh open");
    }

    // ---- a rewrite of the register that fails after its commit ---------------------------------

    fn drain(events: &keel_core::Subscription) -> Vec<keel_core::ChangeEvent> {
        let mut all = Vec::new();
        while let Some(event) = events.try_recv() {
            all.push(event);
        }
        all
    }

    /// The last event names what the core reads now, and no other event names that version.
    fn assert_last_event_names_the_version(core: &Core, events: &[keel_core::ChangeEvent]) {
        let version = core.version().unwrap();
        let last = events.last().expect("an event");
        assert_eq!(last.version, version, "{events:?}");
        let naming = events.iter().filter(|e| e.version == version).count();
        assert_eq!(naming, 1, "{events:?}");
    }

    /// A task of the other replica under the project `KEEL` of the fixture, with `key`.
    fn put_task(other: &mut Store, key: &str) {
        let id = |n: u32| format!("01900000-0000-7000-8000-{n:012x}");
        let node = keel_domain::Node {
            id: id(0x77).parse().unwrap(),
            kind: keel_domain::NodeKind::Task,
            title: "From the other replica".to_owned(),
            key: key.parse().unwrap(),
            key_aliases: Vec::new(),
            status: Some(id(0x40).parse().unwrap()),
            workflow: None,
            enabled_fields: Vec::new(),
            next_item_number: None,
            assignees: std::collections::BTreeSet::new(),
            start_date: None,
            due_date: None,
            priority: None,
            rank: keel_domain::Rank::first(),
            field_values: std::collections::BTreeMap::new(),
            attachments: Vec::new(),
            audit: Audit::created(Timestamp::from_millis(1_000), SYSTEM_PERSON),
            tombstone: None,
        };
        let meta = CommitMeta::new(
            SeededIdSource::new(90).next_id(),
            author(2),
            "create_item",
            Timestamp::from_millis(1_770_000_000_100),
        );
        other
            .command(&meta, |doc| {
                doc.create_node(
                    &node,
                    Some(id(1).parse().unwrap()),
                    keel_store::Position::Last,
                )
            })
            .unwrap()
            .unwrap();
    }

    /// An import that lowers the register and then fails to rewrite it: the import succeeds, the
    /// workspace is read again, and what the core reports, indexes and announces is what the
    /// reopened document holds. Returns the core, the blob and the events.
    fn import_with_failed_rewrite(
        tmp: &TempDir,
        with_clash: bool,
    ) -> (
        Core,
        Vec<u8>,
        keel_core::Imported,
        Vec<keel_core::ChangeEvent>,
    ) {
        let (dir, mut other) = replicas(tmp);
        let mut core = Core::open(&dir, config(1, 11)).unwrap();
        if with_clash {
            let keel = crate::common::project_id(&core, "KEEL");
            let made = core
                .execute(
                    &author(1),
                    crate::common::create_item(keel_core::NodeKind::Task, keel, "From A"),
                )
                .unwrap();
            let key = crate::common::item(&core, crate::common::created_item(&made))
                .key
                .to_string();
            put_task(&mut other, &key);
        }
        let blob = other
            .export_updates_since(&keel_store::Version::empty())
            .unwrap();
        let events = core.subscribe();

        core.fail_next_register_rewrite();
        let imported = core.import_updates(&blob).unwrap();
        let events = drain(&events);
        (core, blob, imported, events)
    }

    #[test]
    fn an_import_whose_rewrite_of_the_register_fails_reads_the_workspace_again_first() {
        let tmp = TempDir::new();
        let (mut core, blob, imported, events) = import_with_failed_rewrite(&tmp, false);
        assert!(imported.changed && !imported.pending);
        assert!(imported.normalized.settled);
        assert_eq!(imported.version, core.version().unwrap());
        assert_last_event_names_the_version(&core, &events);
        assert_equals_rebuild(&core, "after the import");

        // The core is usable and holds what it announced: the next call does not meet an
        // unusable store, and the index still equals a rebuild.
        let version = core.version().unwrap();
        let later = core.subscribe();
        let again = core.import_updates(&blob).unwrap();
        assert!(!again.changed);
        assert_eq!(core.version().unwrap(), version);
        assert_equals_rebuild(&core, "after the second import");
        assert!(later.try_recv().is_none(), "nothing more to announce");
        drop(core);
        assert_eq!(
            on_disk(&tmp.path("core")).0,
            CURRENT_SCHEMA_VERSION,
            "the folder holds the version"
        );
        let reopened = Core::open(&tmp.path("core"), config(1, 12)).unwrap();
        assert_equals_rebuild(&reopened, "after a fresh open");
    }

    #[test]
    fn an_import_whose_rewrite_fails_settles_the_normalization_it_had_to_make() {
        let tmp = TempDir::new();
        let (mut core, blob, imported, events) = import_with_failed_rewrite(&tmp, true);
        assert!(imported.changed);
        assert!(imported.normalized.settled, "{:?}", imported.normalized);
        assert!(imported.normalized.commits > 0, "{:?}", imported.normalized);
        assert!(core.normalization().settled);
        assert_eq!(imported.version, core.version().unwrap());
        assert_last_event_names_the_version(&core, &events);
        assert!(
            events.iter().any(|event| event.command_id.is_some()),
            "the repair was announced: {events:?}"
        );
        assert_equals_rebuild(&core, "after the import");

        let again = core.import_updates(&blob).unwrap();
        assert!(!again.changed && core.normalization().settled, "{again:?}");
        assert_equals_rebuild(&core, "after the second import");
    }

    #[test]
    fn an_import_whose_rewrite_and_repair_fail_reports_the_normalization_unsettled() {
        let tmp = TempDir::new();
        let (dir, mut other) = replicas(&tmp);
        let mut core = Core::open(&dir, config(1, 11)).unwrap();
        let keel = crate::common::project_id(&core, "KEEL");
        let made = core
            .execute(
                &author(1),
                crate::common::create_item(keel_core::NodeKind::Task, keel, "From A"),
            )
            .unwrap();
        let key = crate::common::item(&core, crate::common::created_item(&made))
            .key
            .to_string();
        put_task(&mut other, &key);
        let blob = other
            .export_updates_since(&keel_store::Version::empty())
            .unwrap();
        let events = core.subscribe();

        core.fail_next_register_rewrite();
        core.fail_next_repair(0, 1, keel_core::normalize::MAX_PASSES);
        let imported = core.import_updates(&blob).unwrap();
        assert!(!imported.normalized.settled);
        assert!(!core.normalization().settled);
        assert_eq!(imported.version, core.version().unwrap());
        assert_last_event_names_the_version(&core, &drain(&events));
        assert_equals_rebuild(&core, "after the import");

        // The next import settles it.
        let again = core.import_updates(&blob).unwrap();
        assert!(!again.changed && again.normalized.settled);
        assert_equals_rebuild(&core, "after the second import");
    }

    #[test]
    fn a_compaction_whose_rewrite_of_the_register_fails_reads_the_workspace_again_first() {
        let tmp = TempDir::new();
        let (dir, other) = replicas(&tmp);
        drop(other);
        let policy = keel_core::CompactionPolicy {
            max_records: 1,
            max_bytes: u64::MAX,
        };
        let mut core = Core::open(&dir, config(1, 11).with_compaction(policy)).unwrap();
        // Another process of the workspace took in the other replica's commits, whose migration
        // lowered the register, after this one opened it.
        ship_logs(&tmp.path("other"), &dir);
        let events = core.subscribe();
        let before = core.version().unwrap();

        // The compaction after this command takes them in.
        core.fail_next_register_rewrite();
        let made = core
            .execute(
                &author(1),
                crate::common::create_person(PersonKind::Human, "Ada B"),
            )
            .unwrap();
        assert!(made.change.is_some());
        assert_ne!(core.version().unwrap(), before);
        let events = drain(&events);
        assert_last_event_names_the_version(&core, &events);
        assert_equals_rebuild(&core, "after the compaction");

        // The core is usable: a command goes through, and the folder is whole.
        core.execute(
            &author(1),
            crate::common::create_person(PersonKind::Human, "Ada C"),
        )
        .unwrap();
        assert_equals_rebuild(&core, "after the next command");
        drop(core);
        let reopened = Core::open(&dir, config(1, 12)).unwrap();
        assert_equals_rebuild(&reopened, "after a fresh open");
    }
}
