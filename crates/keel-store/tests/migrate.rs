//! Document migrations: the registry, the committed schema fixtures, the migration runner and
//! the read-only mode for documents newer than this client.
//!
//! The shipped steps are proven on the committed fixtures. The framework itself is proven with
//! migrations that only exist here, such as version 1 to 2, which writes one person under an ID
//! derived from the workspace. They reach the store through `Store::open_with_registry`, the
//! entry point `keel-store` keeps for tests.
//!
//! Every test works in a temporary directory it creates and removes.

mod common;

mod migrate {
    use std::collections::BTreeMap;
    use std::fs;
    use std::path::{Path, PathBuf};

    use keel_domain::{
        Audit, AuthorContext, Client, Clock, CommandId, FieldId, FixedClock, PeerId, Person,
        PersonId, PersonKind, SYSTEM_PERSON, SeededIdSource, Timestamp, Workspace, WorkspaceId,
        WorkspaceRead, derived_id,
    };
    use keel_store::test_support::{Migration, MigrationContext, Registry};
    use keel_store::{
        AppliedMigration, BackupArchive, CURRENT_SCHEMA_VERSION, OpenReport, PeerPolicy, Position,
        Store, StoreError, Version, WorkspaceDoc,
    };

    use crate::common::{TempDir, audit, commit, id, meta, new_doc, node_id, project, task};

    const STEP_A: &str = "test-add-person";
    const STEP_B: &str = "test-add-second-person";

    // The test-only migrations.

    fn person_for(id: PersonId, purpose: &str) -> Person {
        Person {
            id,
            kind: PersonKind::Agent,
            display_name: purpose.to_owned(),
            email: None,
            audit: Audit::created(Timestamp::from_millis(1_000), SYSTEM_PERSON),
            tombstone: None,
        }
    }

    fn migrated_person(ctx: &MigrationContext, purpose: &str) -> Person {
        person_for(ctx.derived_id(purpose), purpose)
    }

    fn add_person(doc: &mut WorkspaceDoc, ctx: &MigrationContext) -> Result<(), StoreError> {
        doc.put_person(&migrated_person(ctx, STEP_A))
    }

    fn add_second_person(doc: &mut WorkspaceDoc, ctx: &MigrationContext) -> Result<(), StoreError> {
        doc.put_person(&migrated_person(ctx, STEP_B))
    }

    /// Writes first and fails after, the case the library cannot roll back.
    fn write_then_fail(doc: &mut WorkspaceDoc, ctx: &MigrationContext) -> Result<(), StoreError> {
        doc.put_person(&migrated_person(ctx, STEP_B))?;
        Err(StoreError::Crdt("the step gave up".to_owned()))
    }

    const fn step(
        from: u32,
        name: &'static str,
        apply: fn(&mut WorkspaceDoc, &MigrationContext) -> Result<(), StoreError>,
    ) -> Migration {
        Migration {
            from,
            to: from + 1,
            name,
            apply,
        }
    }

    const TO_V2: &[Migration] = &[step(1, STEP_A, add_person)];
    const TO_V3: &[Migration] = &[
        step(1, STEP_A, add_person),
        step(2, STEP_B, add_second_person),
    ];
    const TO_V3_FAILING: &[Migration] = &[
        step(1, STEP_A, add_person),
        step(2, STEP_B, write_then_fail),
    ];

    fn v2() -> Registry {
        Registry::new(TO_V2, 2)
    }

    /// The registry of a client one version ahead of this build: its shipped steps and one more
    /// version that writes one person.
    fn newer() -> Registry {
        let mut steps = Registry::shipped().migrations().to_vec();
        steps.push(step(CURRENT_SCHEMA_VERSION, STEP_A, add_person));
        // A test registry lives as long as the process.
        Registry::new(
            Box::leak(steps.into_boxed_slice()),
            CURRENT_SCHEMA_VERSION + 1,
        )
    }

    // The folder and the fixtures.

    fn clock() -> FixedClock {
        FixedClock::new(Timestamp::from_millis(1_770_000_000_000))
    }

    fn policy(person: u32) -> PeerPolicy {
        PeerPolicy::new(AuthorContext::new(
            id::<PersonId>(0x10 + person),
            Client::Cli,
        ))
    }

    fn open_with(dir: &Path, registry: &Registry, person: u32) -> (Store, OpenReport) {
        Store::open_with_registry(dir, &policy(person), registry, &clock()).unwrap()
    }

    fn fixture_path(version: u32) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests")
            .join("fixtures")
            .join(format!("schema-v{version}.bin"))
    }

    /// The document `schema-v1.bin` is a snapshot of: what a version 1 document holds, written
    /// with fixed IDs, peer and timestamps. The committed file is never rewritten (a released
    /// version's fixture stays as it is); this builds the same content at the current version, and
    /// `the_v1_fixture_holds_what_the_generator_writes` compares the two but for the version.
    fn v1_document() -> WorkspaceDoc {
        let mut doc = new_doc(1);
        doc.put_workspace(&Workspace {
            id: id(1),
            name: "Home".to_owned(),
            schema_version: 1,
            audit: audit(),
        })
        .unwrap();
        doc.put_person(&Person {
            id: id(0x10),
            kind: PersonKind::Human,
            display_name: "Ada".to_owned(),
            email: Some("ada@example.com".to_owned()),
            audit: audit(),
            tombstone: None,
        })
        .unwrap();
        commit(&mut doc, 1);
        doc.create_node(&project(1, "KEEL"), None, Position::Last)
            .unwrap();
        doc.create_node(&task(2, 1), Some(node_id(1)), Position::Last)
            .unwrap();
        doc.splice_description(node_id(2), 0, 0, "The first task")
            .unwrap();
        commit(&mut doc, 2);
        doc
    }

    /// The document `schema-v2.bin` is a snapshot of: content written by the code of schema
    /// version 2, with fixed IDs, peer and timestamps. Two people (one deleted), a workflow, a
    /// custom field, a project with a task and its description, an epic that was deleted with the
    /// live task and subtask below it (marked by the deletion), and a task deleted on its own.
    /// The committed file was written before the `views` map existed and is never rewritten; this
    /// builds the same content at the current version, and
    /// `the_v2_fixture_holds_what_the_generator_writes` compares the two but for the version.
    #[allow(clippy::too_many_lines)]
    fn v2_document() -> WorkspaceDoc {
        use crate::common::node;
        use keel_domain::{
            FieldDef, FieldOption, FieldType, NodeKind, Rank, Status, StatusCategory, Tombstone,
            Workflow,
        };

        let mut doc = new_doc(1);
        doc.put_workspace(&Workspace {
            id: id(1),
            name: "Home".to_owned(),
            schema_version: 2,
            audit: audit(),
        })
        .unwrap();
        doc.put_person(&Person {
            id: id(0x10),
            kind: PersonKind::Human,
            display_name: "Ada".to_owned(),
            email: Some("ada@example.com".to_owned()),
            audit: audit(),
            tombstone: None,
        })
        .unwrap();
        doc.put_person(&Person {
            id: id(0x11),
            kind: PersonKind::Agent,
            display_name: "Claude".to_owned(),
            email: None,
            audit: audit(),
            tombstone: Some(Tombstone::new(Timestamp::from_millis(5_000), id(0x10))),
        })
        .unwrap();
        doc.put_workflow(&Workflow {
            id: id(0x20),
            name: "Default".to_owned(),
            statuses: vec![
                Status {
                    id: id(0x40),
                    name: "To do".to_owned(),
                    category: StatusCategory::Todo,
                    color: "gray".to_owned(),
                    rank: Rank::first(),
                    tombstone: None,
                },
                Status {
                    id: id(0x41),
                    name: "Done".to_owned(),
                    category: StatusCategory::Done,
                    color: "green".to_owned(),
                    rank: Rank::after(&Rank::first()),
                    tombstone: None,
                },
            ],
            transitions: None,
            audit: audit(),
            tombstone: None,
        })
        .unwrap();
        doc.put_field(&FieldDef {
            id: id(0x30),
            name: "Size".to_owned(),
            field_type: FieldType::SingleSelect,
            options: vec![FieldOption {
                id: id(0x50),
                name: "Small".to_owned(),
                rank: Rank::first(),
                tombstone: None,
            }],
            required: false,
            audit: audit(),
            tombstone: None,
        })
        .unwrap();
        commit(&mut doc, 1);
        doc.create_node(&project(1, "KEEL"), None, Position::Last)
            .unwrap();
        doc.create_node(&task(2, 1), Some(node_id(1)), Position::Last)
            .unwrap();
        doc.splice_description(node_id(2), 0, 0, "The first task")
            .unwrap();
        doc.create_node(
            &node(NodeKind::Epic, 3, "KEEL-2", "An epic"),
            Some(node_id(1)),
            Position::Last,
        )
        .unwrap();
        doc.create_node(&task(4, 3), Some(node_id(3)), Position::Last)
            .unwrap();
        doc.create_node(
            &node(NodeKind::Subtask, 5, "KEEL-4", "A subtask"),
            Some(node_id(4)),
            Position::Last,
        )
        .unwrap();
        doc.create_node(&task(6, 5), Some(node_id(1)), Position::Last)
            .unwrap();
        commit(&mut doc, 2);
        doc.set_tombstone(
            node_id(6),
            &Tombstone::new(Timestamp::from_millis(10), id(0x10)),
        )
        .unwrap();
        doc.set_tombstone(
            node_id(3),
            &Tombstone::new(Timestamp::from_millis(20), id(0x10)),
        )
        .unwrap();
        doc.set_mark(node_id(4), node_id(3)).unwrap();
        doc.set_mark(node_id(5), node_id(3)).unwrap();
        commit(&mut doc, 3);
        doc
    }

    /// The document `schema-v3.bin` is a snapshot of: the content of `v2_document` and one saved
    /// view, written by the code of schema version 3 with fixed IDs, peer and timestamps. The
    /// committed file holds no `meta.schema_versions` (that set arrived with version 4) and is
    /// never rewritten; this builds the same content at the current version, and
    /// `the_v3_fixture_holds_what_the_generator_writes` compares the two but for the version
    /// and the set.
    fn v3_document() -> WorkspaceDoc {
        use keel_domain::{ColumnKey, Filter, Rank, SavedView, ViewKind, ViewScope};

        let mut doc = v2_document();
        doc.put_view(&SavedView {
            id: id(0x6001),
            name: "Open".to_owned(),
            kind: ViewKind::Board,
            scope: ViewScope::Workspace,
            filter: Filter::default(),
            sort: Vec::new(),
            group_by: None,
            columns: vec![ColumnKey::Title],
            rank: Rank::first(),
            audit: audit(),
            tombstone: None,
        })
        .unwrap();
        commit(&mut doc, 4);
        doc
    }

    /// The document `schema-v4.bin` is a snapshot of: the content of `v3_document` and two dated
    /// tasks, written by the code of schema version 4 with fixed IDs, peer and timestamps. It
    /// holds people (one deleted), a workflow, a field, a view, items with dates, tombstones and
    /// deletion marks. The committed file is never rewritten; this builds the same content at the
    /// current version, and `the_v4_fixture_holds_what_the_generator_writes` compares the two
    /// but for the version and the set.
    fn v4_document() -> WorkspaceDoc {
        use crate::common::node;
        use keel_domain::{LocalDate, NodeKind};

        let mut doc = v3_document();
        let mut first = node(NodeKind::Task, 7, "KEEL-7", "Dated first");
        first.start_date = Some(LocalDate::new(2026, 3, 2).unwrap());
        first.due_date = Some(LocalDate::new(2026, 3, 6).unwrap());
        let mut second = node(NodeKind::Task, 8, "KEEL-8", "Dated second");
        second.start_date = Some(LocalDate::new(2026, 3, 6).unwrap());
        second.due_date = Some(LocalDate::new(2026, 3, 13).unwrap());
        doc.create_node(&first, Some(node_id(1)), Position::Last)
            .unwrap();
        doc.create_node(&second, Some(node_id(1)), Position::Last)
            .unwrap();
        commit(&mut doc, 5);
        doc
    }

    /// The document `schema-v5.bin` is a snapshot of: the content of `v4_document`, a dependency
    /// between its two dated tasks, two more fields and two enabled fields of the project, written
    /// by the code of schema version 5 with fixed IDs, peer and timestamps. Schema version 5 keeps
    /// the enabled fields as one list, `field_ids`, not in ID order here; the field `Colour` is
    /// defined and not listed, which is what two replicas that each enabled a field left of one
    /// of them. The committed file is never rewritten.
    fn v5_document() -> WorkspaceDoc {
        use keel_domain::{Dependency, DependencyKind, FieldDef, FieldType};

        let mut doc = v4_document();
        for (n, name) in [(0x31, "Colour"), (0x32, "Note")] {
            doc.put_field(&FieldDef {
                id: id(n),
                name: name.to_owned(),
                field_type: FieldType::Text,
                options: Vec::new(),
                required: false,
                audit: audit(),
                tombstone: None,
            })
            .unwrap();
        }
        doc.put_dependency(&Dependency {
            id: id(0x7001),
            from: node_id(7),
            to: node_id(8),
            kind: DependencyKind::FinishToStart,
            created_at: Timestamp::from_millis(2_000),
            created_by: id(0x10),
            tombstone: None,
        })
        .unwrap();
        let mut keel = doc.get_node(node_id(1)).unwrap().unwrap();
        keel.enabled_fields = vec![id(0x32), id(0x30)];
        doc.put_node_fields(&keel).unwrap();
        commit(&mut doc, 6);
        doc
    }

    /// An export without the `meta.schema_versions` set, which the documents of versions 1 to 3
    /// do not have and the generators, which build a document at the current version, do.
    fn remove_set(export: &mut serde_json::Value) {
        export["meta"]
            .as_object_mut()
            .unwrap()
            .remove("schema_versions")
            .expect("a document of the current version holds the set");
    }

    /// The registry of a build that knows the shipped steps up to `version` and no more.
    fn shipped_until(version: u32) -> Registry {
        let steps = &Registry::shipped().migrations()[..usize::try_from(version - 1).unwrap()];
        Registry::new(steps, version)
    }

    fn v2_folder(tmp: &TempDir, name: &str) -> PathBuf {
        let dir = tmp.path(name);
        folder_from(&dir, &fixture(2));
        dir
    }

    fn fixture(version: u32) -> Vec<u8> {
        fs::read(fixture_path(version))
            .unwrap_or_else(|err| panic!("no fixture for schema version {version}: {err}"))
    }

    /// A workspace folder whose document is the snapshot `bytes`, which must belong to workspace
    /// 1.
    fn folder_from(dir: &Path, bytes: &[u8]) {
        Store::create(dir, id(1), &SeededIdSource::new(7), &clock()).unwrap();
        fs::write(dir.join("doc").join("snapshot-1.bin"), bytes).unwrap();
    }

    fn v1_folder(tmp: &TempDir, name: &str) -> PathBuf {
        let dir = tmp.path(name);
        folder_from(&dir, &fixture(1));
        dir
    }

    /// Every file of the folder, by path below it.
    fn folder_state(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
        fn walk(root: &Path, at: &Path, into: &mut BTreeMap<PathBuf, Vec<u8>>) {
            for entry in fs::read_dir(at).unwrap() {
                let entry = entry.unwrap();
                if entry.file_type().unwrap().is_dir() {
                    walk(root, &entry.path(), into);
                } else if entry.path().extension().is_none_or(|ext| ext != "lock") {
                    // The lock files hold nothing and cannot be read while a store holds them.
                    let relative = entry.path().strip_prefix(root).unwrap().to_path_buf();
                    into.insert(relative, fs::read(entry.path()).unwrap());
                }
            }
        }
        let mut found = BTreeMap::new();
        walk(dir, dir, &mut found);
        found
    }

    fn derived_person(purpose: &str) -> PersonId {
        derived_id(id(1), purpose)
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

    // The registry.

    #[test]
    fn registry_is_contiguous() {
        let shipped = Registry::shipped();
        shipped.check().unwrap();
        assert_eq!(shipped.current(), CURRENT_SCHEMA_VERSION);
        let steps = shipped.migrations();
        assert_eq!(
            steps.len(),
            usize::try_from(CURRENT_SCHEMA_VERSION - 1).unwrap(),
            "one step for every version below the current one"
        );
        for (index, step) in steps.iter().enumerate() {
            let from = u32::try_from(index).unwrap() + 1;
            assert_eq!((step.from, step.to), (from, from + 1), "{}", step.name);
        }
        // The registry the tests use is a valid one too, and the check is not vacuous.
        v2().check().unwrap();
        Registry::new(TO_V3, 3).check().unwrap();
    }

    #[test]
    fn a_registry_with_a_gap_a_duplicate_or_a_wrong_end_is_refused() {
        const GAP: &[Migration] = &[step(1, "a", add_person), step(3, "b", add_person)];
        const DUPLICATE_STEP: &[Migration] = &[step(1, "a", add_person), step(1, "b", add_person)];
        const DUPLICATE_NAME: &[Migration] = &[step(1, "a", add_person), step(2, "a", add_person)];
        const STARTS_AT_TWO: &[Migration] = &[step(2, "a", add_person)];
        const SKIPS_A_VERSION: &[Migration] = &[Migration {
            from: 1,
            to: 3,
            name: "a",
            apply: add_person,
        }];
        const ONE: &[Migration] = &[step(1, "a", add_person)];

        for (label, registry) in [
            ("a gap", Registry::new(GAP, 4)),
            ("a duplicate step", Registry::new(DUPLICATE_STEP, 2)),
            ("a duplicate name", Registry::new(DUPLICATE_NAME, 3)),
            ("a start above 1", Registry::new(STARTS_AT_TWO, 3)),
            (
                "a step over two versions",
                Registry::new(SKIPS_A_VERSION, 3),
            ),
            ("an end below the current version", Registry::new(ONE, 3)),
            ("an end above the current version", Registry::new(ONE, 1)),
            ("no step for version 2", Registry::new(&[], 2)),
            ("a current version of 0", Registry::new(&[], 0)),
        ] {
            assert!(
                matches!(registry.check(), Err(StoreError::BadRegistry(_))),
                "{label}"
            );
        }
        let tmp = TempDir::new();
        let dir = v1_folder(&tmp, "ws");
        let bad = Registry::new(ONE, 3);
        let refused = Store::open_with_registry(&dir, &policy(1), &bad, &clock());
        assert!(matches!(refused, Err(StoreError::BadRegistry(_))));
    }

    // The fixtures.

    #[test]
    fn the_v1_fixture_holds_what_the_generator_writes() {
        // The library does not encode a snapshot to the same bytes twice, so the committed bytes
        // are compared by what they hold, not byte for byte.
        let committed = WorkspaceDoc::from_snapshot(&fixture(1)).unwrap();
        assert_eq!(committed.schema_version().unwrap(), 1);
        // The generator builds a document at the current version; everything else is version 1.
        let mut generated = v1_document().canonical_export();
        generated["meta"]["schema_version"] = serde_json::json!(1);
        remove_set(&mut generated);
        assert_eq!(
            committed.canonical_export(),
            generated,
            "schema-v1.bin differs from what `v1_document` builds"
        );
        assert_eq!(committed.nodes().unwrap().len(), 2);
        assert_eq!(committed.people().unwrap().len(), 1);
    }

    #[test]
    fn the_v2_fixture_holds_what_the_generator_writes() {
        let committed = WorkspaceDoc::from_snapshot(&fixture(2)).unwrap();
        assert_eq!(committed.schema_version().unwrap(), 2);
        let mut generated = v2_document().canonical_export();
        generated["meta"]["schema_version"] = serde_json::json!(2);
        remove_set(&mut generated);
        assert_eq!(
            committed.canonical_export(),
            generated,
            "schema-v2.bin differs from what `v2_document` builds"
        );
        // It is a document with content: nodes, tombstones and deletion marks.
        assert_eq!(committed.nodes().unwrap().len(), 6);
        assert_eq!(committed.people().unwrap().len(), 2);
        assert_eq!(committed.mark_of(node_id(4)).unwrap(), Some(node_id(3)));
        assert_eq!(committed.mark_of(node_id(5)).unwrap(), Some(node_id(3)));
        assert!(
            committed
                .get_node(node_id(3))
                .unwrap()
                .unwrap()
                .tombstone
                .is_some()
        );
        assert!(
            committed
                .get_node(node_id(6))
                .unwrap()
                .unwrap()
                .tombstone
                .is_some()
        );
        // A document of version 2 holds no view.
        assert_eq!(committed.views().unwrap().views.len(), 0);
    }

    #[test]
    fn v2_to_v3_adds_views() {
        let tmp = TempDir::new();
        let dir = v2_folder(&tmp, "ws");
        let v2_export = WorkspaceDoc::from_snapshot(&fixture(2))
            .unwrap()
            .canonical_export();
        assert_eq!(v2_export["meta"]["schema_version"], serde_json::json!(2));
        assert_eq!(v2_export["views"], serde_json::json!({}));

        // A build whose registry ends at version 3: the step under test is its last.
        let (store, report) = open_with(&dir, &shipped_until(3), 1);
        assert!(!report.read_only);
        assert_eq!(report.migrated.len(), 1, "only the step from version 2 ran");
        let applied: AppliedMigration = report.migrated[0];
        assert_eq!(
            (applied.name, applied.from, applied.to),
            ("add-views", 2, 3)
        );
        let commit_meta = store
            .doc()
            .read_commit_meta(applied.change)
            .unwrap()
            .expect("the commit is in the document");
        assert_eq!(commit_meta.author, SYSTEM_PERSON);
        assert_eq!(commit_meta.client, Client::System);
        assert_eq!(commit_meta.command, "migrate:add-views");

        // The document is the version 2 document at version 3 and nothing else: the people, the
        // nodes with their tombstones and marks, and an empty `views` map.
        assert_eq!(store.doc().schema_version().unwrap(), 3);
        let mut expected = v2_export;
        expected["meta"]["schema_version"] = serde_json::json!(3);
        expected["meta"]["schema_versions"] = serde_json::json!({ "3": true });
        assert_eq!(store.doc().canonical_export(), expected);
        let stored = store.doc().views().unwrap();
        assert!(stored.views.is_empty() && stored.unreadable.is_empty());
        assert_eq!(store.doc().mark_of(node_id(4)).unwrap(), Some(node_id(3)));
        drop(store);

        // It is on disk: a later open finds version 3 and writes nothing.
        let before = folder_state(&dir);
        let (store, again) = open_with(&dir, &shipped_until(3), 1);
        assert_eq!(again.migrated.len(), 0);
        assert_eq!(store.doc().schema_version().unwrap(), 3);
        drop(store);
        assert_eq!(folder_state(&dir), before);
    }

    #[test]
    fn the_v3_fixture_holds_what_the_generator_writes() {
        let committed = WorkspaceDoc::from_snapshot(&fixture(3)).unwrap();
        assert_eq!(committed.schema_version().unwrap(), 3);
        assert_eq!(committed.schema_register().unwrap(), 3);
        let committed_export = committed.canonical_export();
        assert!(
            committed_export["meta"].get("schema_versions").is_none(),
            "a document of version 3 has no set"
        );
        let mut generated = v3_document().canonical_export();
        generated["meta"]["schema_version"] = serde_json::json!(3);
        remove_set(&mut generated);
        assert_eq!(
            committed_export, generated,
            "schema-v3.bin differs from what `v3_document` builds"
        );
        assert_eq!(committed.views().unwrap().views.len(), 1);
        assert_eq!(committed.nodes().unwrap().len(), 6);
    }

    #[test]
    fn v3_to_v4_records_the_versions_the_document_reached() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        folder_from(&dir, &fixture(3));
        let v3_export = WorkspaceDoc::from_snapshot(&fixture(3))
            .unwrap()
            .canonical_export();

        // A build whose registry ends at version 4: the step under test is its last.
        let (store, report) = open_with(&dir, &shipped_until(4), 1);
        assert!(!report.read_only);
        assert_eq!(report.migrated.len(), 1, "only the step from version 3 ran");
        let applied: AppliedMigration = report.migrated[0];
        assert_eq!(
            (applied.name, applied.from, applied.to),
            ("record-schema-versions", 3, 4)
        );
        let commit_meta = store
            .doc()
            .read_commit_meta(applied.change)
            .unwrap()
            .expect("the commit is in the document");
        assert_eq!(commit_meta.author, SYSTEM_PERSON);
        assert_eq!(commit_meta.client, Client::System);
        assert_eq!(commit_meta.command, "migrate:record-schema-versions");

        // The document is the version 3 document at version 4 with the set of the versions it
        // reached (3, which the step records, and 4, which the runner records) and nothing else:
        // the register and the set are written in one commit.
        assert_eq!(store.doc().schema_version().unwrap(), 4);
        assert_eq!(store.doc().schema_register().unwrap(), 4);
        let mut expected = v3_export;
        expected["meta"]["schema_version"] = serde_json::json!(4);
        expected["meta"]["schema_versions"] = serde_json::json!({ "3": true, "4": true });
        assert_eq!(store.doc().canonical_export(), expected);
        assert_eq!(store.doc().views().unwrap().views.len(), 1);
        assert_eq!(store.doc().nodes().unwrap().len(), 6);
        let history: Vec<_> = store
            .doc()
            .history_walk()
            .unwrap()
            .map(Result::unwrap)
            .filter(|record| record.command == "migrate:record-schema-versions")
            .collect();
        assert_eq!(history.len(), 1, "one record, for the workspace row");
        assert_eq!(repairs(&store), 0, "the register needed no rewrite");
        drop(store);

        // It is on disk: a later open finds version 4 and writes nothing.
        let before = folder_state(&dir);
        let (store, again) = open_with(&dir, &shipped_until(4), 1);
        assert_eq!(again.migrated.len(), 0);
        assert_eq!(store.doc().schema_version().unwrap(), 4);
        drop(store);
        assert_eq!(folder_state(&dir), before);
    }

    #[test]
    fn the_v4_fixture_holds_what_the_generator_writes() {
        let committed = WorkspaceDoc::from_snapshot(&fixture(4)).unwrap();
        assert_eq!(committed.schema_version().unwrap(), 4);
        assert_eq!(committed.schema_register().unwrap(), 4);
        let mut generated = v4_document().canonical_export();
        generated["meta"]["schema_version"] = serde_json::json!(4);
        generated["meta"]["schema_versions"] = serde_json::json!({ "4": true });
        assert_eq!(
            committed.canonical_export(),
            generated,
            "schema-v4.bin differs from what `v4_document` builds"
        );
        // It is a document with content: people, a workflow, a field, a view, items with dates,
        // tombstones and deletion marks, and no dependency.
        assert_eq!(committed.people().unwrap().len(), 2);
        assert_eq!(committed.workflows().unwrap().len(), 1);
        assert_eq!(committed.fields().unwrap().len(), 1);
        assert_eq!(committed.views().unwrap().views.len(), 1);
        assert_eq!(committed.nodes().unwrap().len(), 8);
        assert_eq!(committed.mark_of(node_id(4)).unwrap(), Some(node_id(3)));
        let dated = committed.get_node(node_id(7)).unwrap().unwrap();
        assert!(dated.start_date.is_some() && dated.due_date.is_some());
        assert!(
            committed
                .get_node(node_id(3))
                .unwrap()
                .unwrap()
                .tombstone
                .is_some()
        );
        assert_eq!(
            committed.canonical_export()["dependencies"],
            serde_json::json!({})
        );
    }

    #[test]
    fn v4_to_v5_adds_dependencies() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        folder_from(&dir, &fixture(4));
        let v4_export = WorkspaceDoc::from_snapshot(&fixture(4))
            .unwrap()
            .canonical_export();
        assert_eq!(v4_export["meta"]["schema_version"], serde_json::json!(4));

        let v5_client = shipped_until(5);
        let (store, report) = open_with(&dir, &v5_client, 1);
        assert!(!report.read_only);
        assert_eq!(report.migrated.len(), 1, "only the step from version 4 ran");
        let applied: AppliedMigration = report.migrated[0];
        assert_eq!(
            (applied.name, applied.from, applied.to),
            ("add-dependencies", 4, 5)
        );
        let commit_meta = store
            .doc()
            .read_commit_meta(applied.change)
            .unwrap()
            .expect("the commit is in the document");
        assert_eq!(commit_meta.author, SYSTEM_PERSON);
        assert_eq!(commit_meta.client, Client::System);
        assert_eq!(commit_meta.command, "migrate:add-dependencies");

        // The document is the version 4 document at version 5 and nothing else: every person,
        // the workflow, the field, the view, the dated items with their tombstones and marks, and
        // an empty `dependencies` map.
        assert_eq!(store.doc().schema_version().unwrap(), 5);
        assert_eq!(store.doc().schema_register().unwrap(), 5);
        let mut expected = v4_export;
        expected["meta"]["schema_version"] = serde_json::json!(5);
        expected["meta"]["schema_versions"] = serde_json::json!({ "4": true, "5": true });
        assert_eq!(store.doc().canonical_export(), expected);
        let stored = store.doc().dependencies().unwrap();
        assert!(stored.dependencies.is_empty() && stored.unreadable.is_empty());
        assert_eq!(store.doc().views().unwrap().views.len(), 1);
        assert_eq!(store.doc().nodes().unwrap().len(), 8);
        assert_eq!(store.doc().mark_of(node_id(4)).unwrap(), Some(node_id(3)));
        assert_eq!(repairs(&store), 0, "the register needed no rewrite");
        drop(store);

        // It is on disk: a later open finds version 5 and writes nothing.
        let before = folder_state(&dir);
        let (store, again) = open_with(&dir, &v5_client, 1);
        assert_eq!(again.migrated.len(), 0);
        assert_eq!(store.doc().schema_version().unwrap(), 5);
        drop(store);
        assert_eq!(folder_state(&dir), before);
    }

    #[test]
    fn v5_document_is_read_only_for_v4() {
        use keel_domain::{Dependency, DependencyKind};

        // A client that knows schema version 4: this build's registry without its last step.
        let v4_client = shipped_until(4);
        v4_client.check().unwrap();

        // A version 5 workspace that already holds a dependency.
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        folder_from(&dir, &fixture(4));
        let (mut store, report) = open_with(&dir, &shipped_until(5), 1);
        assert_eq!(report.migrated.len(), 1);
        let written = Dependency {
            id: id(0x7001),
            from: node_id(7),
            to: node_id(8),
            kind: DependencyKind::FinishToStart,
            created_at: Timestamp::from_millis(2_000),
            created_by: id(0x10),
            tombstone: None,
        };
        store
            .command(&meta(1), |doc| doc.put_dependency(&written))
            .unwrap()
            .unwrap();
        drop(store);
        let before = folder_state(&dir);

        // Another person than the one that wrote it: a read-only open takes no slot either.
        let (mut store, report) =
            Store::open_with_registry(&dir, &policy(2), &v4_client, &clock()).unwrap();
        assert!(report.read_only);
        assert_eq!(report.migrated.len(), 0);
        assert!(store.is_read_only());
        assert_eq!(store.doc().schema_version().unwrap(), 5);
        // Reads work, the dependency included.
        assert_eq!(store.doc().dependencies().unwrap().dependencies, [written]);
        assert_eq!(store.doc().nodes().unwrap().len(), 8);

        // Every write API refuses, and the write closure never runs.
        let expected = StoreError::ReadOnly {
            doc_version: 5,
            supported: 4,
        };
        let mut ran = false;
        let refused = store.command(&meta(2), |_| {
            ran = true;
            Ok(())
        });
        assert_eq!(refused, Err(expected.clone()));
        assert!(!ran);
        assert_eq!(store.compact().unwrap_err(), expected);
        drop(store);

        assert_eq!(folder_state(&dir), before, "no file of the folder changed");
    }

    /// The enabled fields of the project of the fixtures.
    fn enabled_fields(doc: &WorkspaceDoc) -> Vec<FieldId> {
        doc.get_node(node_id(1)).unwrap().unwrap().enabled_fields
    }

    /// Writes the project of the fixtures with `change` made to its enabled fields, as one
    /// command.
    fn set_enabled(store: &mut Store, n: u32, change: impl FnOnce(&mut Vec<FieldId>)) {
        store
            .command(&meta(n), |doc| {
                let mut keel = doc.get_node(node_id(1))?.unwrap();
                change(&mut keel.enabled_fields);
                doc.put_node_fields(&keel)
            })
            .unwrap()
            .expect("the command wrote something");
    }

    #[test]
    fn the_v5_fixture_holds_what_the_generator_writes() {
        let committed = WorkspaceDoc::from_snapshot(&fixture(5)).unwrap();
        assert_eq!(committed.schema_version().unwrap(), 5);
        assert_eq!(committed.schema_register().unwrap(), 5);
        let mut generated = v5_document().canonical_export();
        generated["meta"]["schema_version"] = serde_json::json!(5);
        generated["meta"]["schema_versions"] = serde_json::json!({ "5": true });
        // The generator builds the document at the current version, which holds the project's
        // two enabled fields as entries of `field_states`; version 5 held them as one list.
        let keel = generated["tree"][0]["meta"].as_object_mut().unwrap();
        let states = keel.remove("field_states").expect("the current shape");
        assert_eq!(states.as_object().unwrap().len(), 2);
        keel.insert(
            "field_ids".to_owned(),
            serde_json::json!([id::<FieldId>(0x32), id::<FieldId>(0x30)]),
        );
        assert_eq!(
            committed.canonical_export(),
            generated,
            "schema-v5.bin differs from what `v5_document` builds"
        );
        assert_eq!(committed.fields().unwrap().len(), 3);
        assert_eq!(committed.dependencies().unwrap().dependencies.len(), 1);
        assert_eq!(enabled_fields(&committed), [id(0x32), id(0x30)]);
    }

    #[test]
    fn v5_to_v6_keeps_the_enabled_fields_and_a_lost_one_can_be_enabled_again() {
        let tmp = TempDir::new();
        let (data, dir) = app_folder(&tmp, &fixture(5));
        let v5_export = WorkspaceDoc::from_snapshot(&fixture(5))
            .unwrap()
            .canonical_export();

        let (store, report) = open_with(&dir, &Registry::shipped(), 1);
        assert!(!report.read_only);
        assert_eq!(report.migrated.len(), 1, "only the step from version 5 ran");
        let applied: AppliedMigration = report.migrated[0];
        assert_eq!(
            (applied.name, applied.from, applied.to),
            ("add-field-states", 5, 6)
        );
        let commit_meta = store
            .doc()
            .read_commit_meta(applied.change)
            .unwrap()
            .expect("the commit is in the document");
        assert_eq!(commit_meta.author, SYSTEM_PERSON);
        assert_eq!(commit_meta.command, "migrate:add-field-states");
        assert_eq!(
            names(&backups(&data)),
            ["pre-schema-v5-1770000000000.keelbackup"]
        );

        // Nothing but the version is written: the list is as it was, and reads as before.
        let mut expected = v5_export;
        expected["meta"]["schema_version"] = serde_json::json!(6);
        expected["meta"]["schema_versions"] = serde_json::json!({ "5": true, "6": true });
        assert_eq!(store.doc().canonical_export(), expected);
        assert_eq!(enabled_fields(store.doc()), [id(0x32), id(0x30)]);
        drop(store);
        let before = folder_state(&dir);
        let (mut store, again) = open_with(&dir, &Registry::shipped(), 1);
        assert_eq!(again.migrated.len(), 0);
        drop(store);
        assert_eq!(folder_state(&dir), before);

        // The field the list no longer names is enabled by an entry of its own, after the
        // others, and the list is left as it is.
        (store, _) = open_with(&dir, &Registry::shipped(), 1);
        set_enabled(&mut store, 1, |fields| fields.push(id(0x31)));
        assert_eq!(enabled_fields(store.doc()), [id(0x32), id(0x30), id(0x31)]);
        let keel = &store.doc().canonical_export()["tree"][0]["meta"];
        assert_eq!(
            keel["field_ids"],
            serde_json::json!([id::<FieldId>(0x32), id::<FieldId>(0x30)])
        );
        assert_eq!(
            keel["field_states"]
                .as_object()
                .unwrap()
                .keys()
                .collect::<Vec<_>>(),
            [&id::<FieldId>(0x31).to_string()]
        );
    }

    #[test]
    fn two_replicas_that_migrate_one_v5_document_keep_what_each_decides_afterwards() {
        let tmp = TempDir::new();
        let (a, b) = (tmp.path("a"), tmp.path("b"));
        folder_from(&a, &fixture(5));
        folder_from(&b, &fixture(5));
        // Each migrates on its own and then changes other fields than the other does.
        let (mut store_a, report_a) = Store::open(&a, &policy(1)).unwrap();
        let (mut store_b, report_b) = Store::open(&b, &policy(2)).unwrap();
        set_enabled(&mut store_a, 1, |fields| {
            fields.retain(|held| *held != id(0x32));
        });
        set_enabled(&mut store_b, 2, |fields| {
            fields.retain(|held| *held != id(0x30));
            fields.push(id(0x31));
        });
        drop((store_a, store_b));

        copy_dir(&peer_dir(&a, report_a.peer), &peer_dir(&b, report_a.peer));
        copy_dir(&peer_dir(&b, report_b.peer), &peer_dir(&a, report_b.peer));
        let (store_a, merged_a) = Store::open(&a, &policy(1)).unwrap();
        let (store_b, merged_b) = Store::open(&b, &policy(2)).unwrap();
        assert!(merged_a.migrated.is_empty() && merged_b.migrated.is_empty());
        assert_eq!(
            store_a.doc().canonical_export(),
            store_b.doc().canonical_export()
        );
        // Both removals and the addition hold.
        assert_eq!(enabled_fields(store_a.doc()), [id(0x31)]);
    }

    #[test]
    fn v6_document_is_read_only_for_v5() {
        let v5_client = shipped_until(5);
        v5_client.check().unwrap();
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        folder_from(&dir, &fixture(5));
        let (mut store, _) = Store::open(&dir, &policy(1)).unwrap();
        set_enabled(&mut store, 1, |fields| fields.push(id(0x31)));
        drop(store);
        let before = folder_state(&dir);

        let (mut store, report) = open_with(&dir, &v5_client, 2);
        assert!(report.read_only && store.is_read_only());
        assert_eq!(store.doc().schema_version().unwrap(), 6);
        assert_eq!(store.doc().nodes().unwrap().len(), 8);
        assert_eq!(
            store.command(&meta(2), |_| Ok(())),
            Err(StoreError::ReadOnly {
                doc_version: 6,
                supported: 5,
            })
        );
        drop(store);
        assert_eq!(folder_state(&dir), before, "no file of the folder changed");
    }

    #[test]
    fn a_document_without_the_set_has_the_version_of_its_register() {
        for version in 1..=3 {
            let bytes = fixture(version);
            let doc = WorkspaceDoc::from_snapshot(&bytes).unwrap();
            assert_eq!(doc.schema_version().unwrap(), version);
            assert_eq!(doc.schema_register().unwrap(), version);

            // A client that knows exactly that version opens it writable, runs no step and has
            // nothing to rewrite.
            let tmp = TempDir::new();
            let dir = tmp.path("ws");
            folder_from(&dir, &bytes);
            let (store, report) = open_with(&dir, &shipped_until(version), 1);
            assert!(
                !report.read_only && report.migrated.is_empty(),
                "v{version}"
            );
            assert_eq!(store.doc().schema_version().unwrap(), version);
            assert_eq!(repairs(&store), 0, "v{version}");
            drop(store);

            // A client that knows less opens it read-only, and writes nothing.
            if version > 1 {
                let before = folder_state(&dir);
                let (store, report) = open_with(&dir, &shipped_until(version - 1), 2);
                assert!(report.read_only && store.is_read_only(), "v{version}");
                assert_eq!(store.doc().schema_version().unwrap(), version);
                drop(store);
                assert_eq!(folder_state(&dir), before, "v{version}");
            }
        }
    }

    #[test]
    fn two_replicas_that_migrate_one_v2_document_share_one_views_map() {
        use keel_domain::{ColumnKey, Filter, Rank, SavedView, ViewKind, ViewScope};

        fn view(n: u32, name: &str) -> SavedView {
            SavedView {
                id: id(0x6000 + n),
                name: name.to_owned(),
                kind: ViewKind::List,
                scope: ViewScope::Workspace,
                filter: Filter::default(),
                sort: Vec::new(),
                group_by: None,
                columns: vec![ColumnKey::Title],
                rank: Rank::first(),
                audit: audit(),
                tombstone: None,
            }
        }

        let tmp = TempDir::new();
        let (a, b) = (v2_folder(&tmp, "a"), v2_folder(&tmp, "b"));
        // Each replica migrates on its own, then writes a view of its own.
        let (mut store_a, report_a) = open_with(&a, &shipped_until(3), 1);
        let (mut store_b, report_b) = open_with(&b, &shipped_until(3), 2);
        assert_eq!(report_a.migrated.len(), 1);
        assert_eq!(report_b.migrated.len(), 1);
        store_a
            .command(&meta(1), |doc| doc.put_view(&view(1, "From A")))
            .unwrap()
            .unwrap();
        store_b
            .command(&meta(2), |doc| doc.put_view(&view(2, "From B")))
            .unwrap()
            .unwrap();
        drop((store_a, store_b));

        copy_dir(&peer_dir(&a, report_a.peer), &peer_dir(&b, report_a.peer));
        copy_dir(&peer_dir(&b, report_b.peer), &peer_dir(&a, report_b.peer));
        let (store_a, merged_a) = open_with(&a, &shipped_until(3), 1);
        let (store_b, merged_b) = open_with(&b, &shipped_until(3), 2);
        assert!(merged_a.migrated.is_empty() && merged_b.migrated.is_empty());
        assert_eq!(store_a.doc().schema_version().unwrap(), 3);

        let export = store_a.doc().canonical_export();
        assert_eq!(export, store_b.doc().canonical_export());
        let names: Vec<String> = store_a
            .doc()
            .views()
            .unwrap()
            .views
            .into_iter()
            .map(|view| view.name)
            .collect();
        assert_eq!(names, ["From A", "From B"], "both views are in the one map");
        assert_eq!(export["views"].as_object().unwrap().len(), 2);
    }

    #[test]
    fn v3_document_is_read_only_for_v2() {
        use keel_domain::{Filter, Rank, SavedView, ViewKind, ViewScope};

        // A client that knows schema version 2: this build's registry without its last steps.
        let v2_client = shipped_until(2);
        v2_client.check().unwrap();

        // A version 3 workspace that already holds a view, written by a build that ends at 3.
        let tmp = TempDir::new();
        let dir = v2_folder(&tmp, "ws");
        let (mut store, report) = open_with(&dir, &shipped_until(3), 1);
        assert_eq!(report.migrated.len(), 1);
        store
            .command(&meta(1), |doc| {
                doc.put_view(&SavedView {
                    id: id(0x6001),
                    name: "Open".to_owned(),
                    kind: ViewKind::Board,
                    scope: ViewScope::Workspace,
                    filter: Filter::default(),
                    sort: Vec::new(),
                    group_by: None,
                    columns: Vec::new(),
                    rank: Rank::first(),
                    audit: audit(),
                    tombstone: None,
                })
            })
            .unwrap()
            .unwrap();
        drop(store);
        let before = folder_state(&dir);

        // Another person than the one that wrote it: a read-only open takes no slot either.
        let (mut store, report) =
            Store::open_with_registry(&dir, &policy(2), &v2_client, &clock()).unwrap();
        assert!(report.read_only);
        assert_eq!(report.migrated.len(), 0);
        assert!(store.is_read_only());
        assert_eq!(store.doc().schema_version().unwrap(), 3);
        // Reads work, the view included.
        assert_eq!(store.doc().views().unwrap().views.len(), 1);
        assert_eq!(store.doc().nodes().unwrap().len(), 6);

        // Every write API refuses, and the write closure never runs.
        let expected = StoreError::ReadOnly {
            doc_version: 3,
            supported: 2,
        };
        let mut ran = false;
        let refused = store.command(&meta(2), |_| {
            ran = true;
            Ok(())
        });
        assert_eq!(refused, Err(expected.clone()));
        assert!(!ran);
        assert_eq!(store.compact().unwrap_err(), expected);
        drop(store);

        assert_eq!(folder_state(&dir), before, "no file of the folder changed");
    }

    #[test]
    fn fixtures_cover_every_version_below_current() {
        // A schema change raises the constant and needs the previous version's fixture, which
        // is the document the new migration is proven on. Version 1 always has one.
        let last_old = CURRENT_SCHEMA_VERSION.saturating_sub(1).max(1);
        for version in 1..=last_old {
            let bytes = fixture(version);
            let doc = WorkspaceDoc::from_snapshot(&bytes).unwrap();
            assert_eq!(doc.schema_version().unwrap(), version, "schema-v{version}");

            // Every old document reaches the current version through the shipped registry.
            let tmp = TempDir::new();
            let dir = tmp.path("ws");
            folder_from(&dir, &bytes);
            let (store, _) =
                Store::open(&dir, &policy(1)).unwrap_or_else(|err| panic!("v{version}: {err}"));
            assert_eq!(
                store.doc().schema_version().unwrap(),
                CURRENT_SCHEMA_VERSION
            );
            assert!(!store.is_read_only());
        }
    }

    // The shipped migration.

    #[test]
    fn the_shipped_migration_marks_what_hangs_below_a_deleted_node() {
        use keel_domain::Tombstone;

        // The version 1 fixture, with an epic that was deleted: its live task and the live
        // subtask below it were hidden by it, a task deleted on its own before stays as it was,
        // and a task elsewhere is untouched.
        let mut doc = WorkspaceDoc::from_snapshot(&fixture(1)).unwrap();
        let project_node = node_id(1);
        let epic = crate::common::node(keel_domain::NodeKind::Epic, 3, "KEEL-2", "Epic");
        let below = task(4, 3);
        let own = task(5, 4);
        let sub = crate::common::node(keel_domain::NodeKind::Subtask, 6, "KEEL-5", "Sub");
        doc.create_node(&epic, Some(project_node), Position::Last)
            .unwrap();
        doc.create_node(&below, Some(node_id(3)), Position::Last)
            .unwrap();
        doc.create_node(&own, Some(node_id(3)), Position::Last)
            .unwrap();
        doc.create_node(&sub, Some(node_id(4)), Position::Last)
            .unwrap();
        doc.set_tombstone(
            node_id(5),
            &Tombstone::new(Timestamp::from_millis(10), id(0x10)),
        )
        .unwrap();
        doc.set_tombstone(
            node_id(3),
            &Tombstone::new(Timestamp::from_millis(20), id(0x10)),
        )
        .unwrap();
        commit(&mut doc, 3);
        assert_eq!(doc.schema_version().unwrap(), 1);
        let bytes = doc.export_snapshot().unwrap();

        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        folder_from(&dir, &bytes);
        let (store, report) = Store::open(&dir, &policy(1)).unwrap();
        assert_eq!(report.migrated.len(), 5);
        assert_eq!(report.migrated[0].name, "mark-descendants-of-deleted-nodes");
        assert_eq!(report.migrated[1].name, "add-views");
        assert_eq!(report.migrated[2].name, "record-schema-versions");
        assert_eq!(report.migrated[3].name, "add-dependencies");
        assert_eq!(report.migrated[4].name, "add-field-states");
        let doc = store.doc();
        assert_eq!(doc.schema_version().unwrap(), CURRENT_SCHEMA_VERSION);
        // The nearest deleted ancestor marks every live node below it, however deep.
        assert_eq!(doc.mark_of(node_id(4)).unwrap(), Some(node_id(3)));
        assert_eq!(doc.mark_of(node_id(6)).unwrap(), Some(node_id(3)));
        let marked = doc.get_node(node_id(4)).unwrap().unwrap();
        assert_eq!(
            marked.tombstone,
            Some(Tombstone::cascaded(
                Timestamp::from_millis(20),
                id(0x10),
                node_id(3)
            ))
        );
        // What was deleted on its own, the deleted node and the live nodes elsewhere are not marked.
        for unmarked in [2, 3, 5] {
            assert_eq!(
                doc.mark_of(node_id(unmarked)).unwrap(),
                None,
                "node {unmarked}"
            );
        }
        assert!(doc.get_node(node_id(2)).unwrap().unwrap().is_live());
        assert_eq!(
            doc.get_node(node_id(5)).unwrap().unwrap().tombstone,
            Some(Tombstone::new(Timestamp::from_millis(10), id(0x10)))
        );
        drop(store);

        // A second open finds a current document and writes nothing.
        let before = folder_state(&dir);
        drop(Store::open(&dir, &policy(1)).unwrap());
        assert_eq!(folder_state(&dir), before);
    }

    #[test]
    fn the_shipped_migration_marks_nothing_with_a_deleted_project() {
        use keel_domain::Tombstone;

        // A project deleted in version 1 hid its task, and still does: the project hides what
        // is below it and the task carries no mark, so restoring the project restores it. An
        // epic that was deleted as well marks the task that hangs below it.
        let mut doc = WorkspaceDoc::from_snapshot(&fixture(1)).unwrap();
        let epic = crate::common::node(keel_domain::NodeKind::Epic, 3, "KEEL-2", "Epic");
        doc.create_node(&epic, Some(node_id(1)), Position::Last)
            .unwrap();
        doc.create_node(&task(4, 3), Some(node_id(3)), Position::Last)
            .unwrap();
        let gone = Tombstone::new(Timestamp::from_millis(10), id(0x10));
        doc.set_tombstone(node_id(1), &gone).unwrap();
        commit(&mut doc, 3);
        let bytes = doc.export_snapshot().unwrap();
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        folder_from(&dir, &bytes);
        let (store, _) = Store::open(&dir, &policy(1)).unwrap();
        for node in [2, 3, 4] {
            assert_eq!(
                store.doc().mark_of(node_id(node)).unwrap(),
                None,
                "node {node}"
            );
            assert!(
                store
                    .doc()
                    .get_node(node_id(node))
                    .unwrap()
                    .unwrap()
                    .is_live()
            );
        }
        drop(store);

        // With the epic deleted too, the task is marked by the epic and not by the project.
        let mut doc = WorkspaceDoc::from_snapshot(&bytes).unwrap();
        doc.set_tombstone(node_id(3), &gone).unwrap();
        commit(&mut doc, 4);
        let dir = tmp.path("ws-epic");
        folder_from(&dir, &doc.export_snapshot().unwrap());
        let (store, _) = Store::open(&dir, &policy(1)).unwrap();
        assert_eq!(store.doc().mark_of(node_id(4)).unwrap(), Some(node_id(3)));
        assert_eq!(store.doc().mark_of(node_id(2)).unwrap(), None);
        assert_eq!(store.doc().mark_of(node_id(3)).unwrap(), None);
    }

    #[test]
    fn replicas_that_migrate_one_document_write_the_same_marks() {
        use keel_domain::Tombstone;

        let mut doc = WorkspaceDoc::from_snapshot(&fixture(1)).unwrap();
        doc.create_node(&task(3, 2), Some(node_id(2)), Position::Last)
            .unwrap();
        doc.set_tombstone(
            node_id(2),
            &Tombstone::new(Timestamp::from_millis(10), id(0x10)),
        )
        .unwrap();
        commit(&mut doc, 3);
        let bytes = doc.export_snapshot().unwrap();
        let tmp = TempDir::new();
        let (a, b) = (tmp.path("a"), tmp.path("b"));
        folder_from(&a, &bytes);
        folder_from(&b, &bytes);
        let (store_a, report_a) = Store::open(&a, &policy(1)).unwrap();
        let (store_b, report_b) = Store::open(&b, &policy(2)).unwrap();
        let alone = store_a.doc().canonical_export();
        assert_eq!(alone, store_b.doc().canonical_export());
        drop((store_a, store_b));
        copy_dir(&peer_dir(&a, report_a.peer), &peer_dir(&b, report_a.peer));
        copy_dir(&peer_dir(&b, report_b.peer), &peer_dir(&a, report_b.peer));
        let (store_a, merged) = Store::open(&a, &policy(1)).unwrap();
        assert_eq!(merged.migrated.len(), 0);
        assert_eq!(
            store_a.doc().canonical_export(),
            alone,
            "two migrations are one"
        );
        assert_eq!(store_a.doc().mark_of(node_id(3)).unwrap(), Some(node_id(2)));
    }

    // The runner.

    #[test]
    fn fixture_upgrades() {
        let tmp = TempDir::new();
        let dir = v1_folder(&tmp, "ws");
        let v1_export = WorkspaceDoc::from_snapshot(&fixture(1))
            .unwrap()
            .canonical_export();
        assert_eq!(v1_export["meta"]["schema_version"], serde_json::json!(1));

        let (store, report) = open_with(&dir, &v2(), 1);
        assert!(!report.read_only);
        assert_eq!(
            report.migrated.len(),
            1,
            "exactly the one pending migration ran"
        );
        let applied: AppliedMigration = report.migrated[0];
        assert_eq!((applied.name, applied.from, applied.to), (STEP_A, 1, 2));
        assert_eq!(applied.change.peer, report.peer);
        assert_eq!(store.doc().schema_version().unwrap(), 2);

        // The commit names the system identity and the migration.
        let commit_meta = store
            .doc()
            .read_commit_meta(applied.change)
            .unwrap()
            .expect("the commit is in the document");
        assert_eq!(commit_meta.author, SYSTEM_PERSON);
        assert_eq!(commit_meta.client, Client::System);
        assert_eq!(commit_meta.command, format!("migrate:{STEP_A}"));
        assert_eq!(
            commit_meta.command_id,
            derived_id::<CommandId>(id(1), &format!("command:migrate:{STEP_A}"))
        );

        // The export is the version 1 export with the new version and the one derived person.
        let new_person = derived_person(STEP_A);
        let mut actual = store.doc().canonical_export();
        let row = actual["people"]
            .as_object_mut()
            .unwrap()
            .remove(&new_person.to_string())
            .expect("the migration's person is in the document");
        assert_eq!(row["kind"], serde_json::json!("agent"));
        let mut expected = v1_export;
        expected["meta"]["schema_version"] = serde_json::json!(2);
        expected["meta"]["schema_versions"] = serde_json::json!({ "2": true });
        assert_eq!(actual, expected);
        assert_eq!(
            store.doc().get_person(new_person).unwrap().unwrap(),
            person_for(new_person, STEP_A)
        );
        drop(store);

        // It is on disk: a later open finds the document at version 2.
        let (store, again) = open_with(&dir, &v2(), 1);
        assert!(
            again.migrated.is_empty(),
            "the document was already at version 2"
        );
        assert_eq!(store.doc().schema_version().unwrap(), 2);
        assert!(store.doc().get_person(new_person).unwrap().is_some());
    }

    #[test]
    fn each_pending_migration_is_its_own_commit() {
        let tmp = TempDir::new();
        let dir = v1_folder(&tmp, "ws");
        let registry = Registry::new(TO_V3, 3);
        let (store, report) = open_with(&dir, &registry, 1);
        let steps: Vec<_> = report
            .migrated
            .iter()
            .map(|step| (step.name, step.from, step.to))
            .collect();
        assert_eq!(steps, [(STEP_A, 1, 2), (STEP_B, 2, 3)]);
        assert_ne!(report.migrated[0].change, report.migrated[1].change);
        for (applied, name) in report.migrated.iter().zip([STEP_A, STEP_B]) {
            let commit_meta = store
                .doc()
                .read_commit_meta(applied.change)
                .unwrap()
                .unwrap();
            assert_eq!(commit_meta.command, format!("migrate:{name}"));
            assert_eq!(commit_meta.author, SYSTEM_PERSON);
        }
        assert_eq!(store.doc().schema_version().unwrap(), 3);
    }

    #[test]
    fn idempotent() {
        let tmp = TempDir::new();
        let dir = v1_folder(&tmp, "ws");
        let (store, first) = open_with(&dir, &v2(), 1);
        assert_eq!(first.migrated.len(), 1);
        let export = store.doc().canonical_export();
        drop(store);
        let after_migration = folder_state(&dir);

        let (store, second) = open_with(&dir, &v2(), 1);
        assert!(second.migrated.is_empty(), "nothing is pending");
        assert_eq!(store.doc().canonical_export(), export);
        drop(store);
        assert_eq!(
            folder_state(&dir),
            after_migration,
            "an already migrated document is opened without a write"
        );
    }

    #[test]
    fn a_store_of_an_older_build_holds_the_migration_back_until_it_is_dropped() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        folder_from(&dir, &fixture(4));
        let (older, report) = open_with(&dir, &shipped_until(4), 1);
        assert!(!report.read_only, "{report:?}");
        let record = peer_dir(&dir, older.peer_id()).join("writes-v4.lock");
        let record = fs::File::open(record).unwrap();
        assert!(
            record.try_lock_shared().is_err(),
            "the open store holds the record of the version it writes"
        );
        let before = folder_state(&dir);

        let (mut newer, report) = Store::open(&dir, &policy(1)).unwrap();

        assert!(report.read_only && report.migrated.is_empty(), "{report:?}");
        assert_eq!(newer.older_writer(), Some(Client::Cli));
        assert_eq!(newer.doc().schema_version().unwrap(), 4);
        let refused = newer.command(&meta(1), |_| Ok(()));
        assert_eq!(
            refused.unwrap_err(),
            StoreError::OlderWriter {
                writer: Client::Cli,
                doc_version: 4,
                supported: CURRENT_SCHEMA_VERSION,
            }
        );
        assert_eq!(folder_state(&dir), before, "nothing was written");
        drop(newer);
        drop(older);
        record.try_lock_shared().unwrap();
        record.unlock().unwrap();

        let (migrated, report) = Store::open(&dir, &policy(1)).unwrap();
        assert!(!report.read_only, "{report:?}");
        assert_eq!(report.migrated.len(), 2);
        assert_eq!(migrated.older_writer(), None);
        // The same slot is taken again, and shows the version of the build that holds it now.
        let record = peer_dir(&dir, migrated.peer_id())
            .join(format!("writes-v{CURRENT_SCHEMA_VERSION}.lock"));
        assert!(fs::File::open(record).unwrap().try_lock_shared().is_err());
    }

    #[test]
    fn a_current_document_opens_through_store_open_without_a_migration() {
        let tmp = TempDir::new();
        let dir = v1_folder(&tmp, "ws");
        let (migrated, first) = Store::open(&dir, &policy(1)).unwrap();
        assert_eq!(
            first.migrated.len(),
            5,
            "the version 1 fixture is migrated by each step once"
        );
        drop(migrated);
        let (store, report) = Store::open(&dir, &policy(1)).unwrap();
        assert!(report.migrated.is_empty() && !report.read_only);
        assert_eq!(
            store.doc().schema_version().unwrap(),
            CURRENT_SCHEMA_VERSION
        );
        drop(store);
        let before = folder_state(&dir);
        drop(Store::open(&dir, &policy(1)).unwrap());
        assert_eq!(folder_state(&dir), before);
    }

    #[test]
    fn a_failing_migration_leaves_a_folder_that_opens_next_time() {
        let tmp = TempDir::new();
        let dir = v1_folder(&tmp, "ws");
        let failing = Registry::new(TO_V3_FAILING, 3);

        // Step A finishes, step B writes and then fails.
        let refused = Store::open_with_registry(&dir, &policy(1), &failing, &clock()).unwrap_err();
        assert!(
            matches!(&refused, StoreError::Migration { name, from: 2, to: 3, .. } if *name == STEP_B),
            "{refused:?}"
        );

        // Step B's write never reached the log; step A's did, whole.
        let (store, report) = open_with(&dir, &v2(), 1);
        assert!(report.migrated.is_empty(), "version 2 was already on disk");
        assert_eq!(store.doc().schema_version().unwrap(), 2);
        assert!(
            store
                .doc()
                .get_person(derived_person(STEP_A))
                .unwrap()
                .is_some()
        );
        assert!(
            store
                .doc()
                .get_person(derived_person(STEP_B))
                .unwrap()
                .is_none()
        );
        drop(store);

        // With the step fixed the same folder finishes the upgrade from where it stopped.
        let (store, report) = open_with(&dir, &Registry::new(TO_V3, 3), 1);
        let steps: Vec<_> = report.migrated.iter().map(|step| step.name).collect();
        assert_eq!(steps, [STEP_B]);
        assert_eq!(store.doc().schema_version().unwrap(), 3);
        assert!(
            store
                .doc()
                .get_person(derived_person(STEP_B))
                .unwrap()
                .is_some()
        );
    }

    #[test]
    fn a_document_below_the_first_version_has_no_migration() {
        let raw = loro::LoroDoc::new();
        let meta_map = raw.get_map("meta");
        meta_map.insert("schema_version", 0_i64).unwrap();
        meta_map
            .insert(
                "workspace_id",
                id::<keel_domain::WorkspaceId>(1).to_string(),
            )
            .unwrap();
        raw.commit();
        let bytes = raw.export(loro::ExportMode::Snapshot).unwrap();

        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        folder_from(&dir, &bytes);
        let refused = Store::open(&dir, &policy(1)).unwrap_err();
        assert_eq!(refused, StoreError::NoMigration { from: 0 });
    }

    // Documents newer than the client.

    /// A folder written by a client that knows the schema version after this build's, as this
    /// build sees it. With `compacted` the new version is in a snapshot, otherwise in a log.
    fn folder_newer_than_the_client(tmp: &TempDir, compacted: bool) -> PathBuf {
        let dir = v1_folder(tmp, "ws");
        let (mut store, report) = open_with(&dir, &newer(), 1);
        assert_eq!(
            report.migrated.len(),
            usize::try_from(CURRENT_SCHEMA_VERSION).unwrap(),
            "every step from version 1, the one past this build's included"
        );
        if compacted {
            store.compact().unwrap();
        }
        drop(store);
        dir
    }

    #[test]
    fn newer_document_is_read_only() {
        for compacted in [false, true] {
            let tmp = TempDir::new();
            let dir = folder_newer_than_the_client(&tmp, compacted);
            let before = folder_state(&dir);
            assert!(
                before
                    .keys()
                    .any(|path| path.extension().is_some_and(|e| e == "seg")),
                "the folder has update logs"
            );

            // Another person than the one that wrote it: a read-only open takes no slot either.
            let (mut store, report) = Store::open(&dir, &policy(2)).unwrap();
            assert!(report.read_only, "compacted: {compacted}");
            assert!(
                report.migrated.is_empty(),
                "a newer document is not migrated"
            );
            assert!(store.is_read_only());

            // Reads work.
            assert_eq!(
                store.doc().schema_version().unwrap(),
                CURRENT_SCHEMA_VERSION + 1
            );
            let migrated = store.doc().get_person(derived_person(STEP_A)).unwrap();
            assert!(migrated.is_some());
            assert_eq!(store.doc().nodes().unwrap().len(), 2);
            assert_eq!(store.doc().people().unwrap().len(), 2);

            // Every write API refuses, and the write closure never runs.
            let expected = StoreError::ReadOnly {
                doc_version: CURRENT_SCHEMA_VERSION + 1,
                supported: CURRENT_SCHEMA_VERSION,
            };
            let mut ran = false;
            let refused = store.command(&meta(1), |_| {
                ran = true;
                Ok(())
            });
            assert_eq!(refused, Err(expected.clone()));
            assert!(!ran);
            assert_eq!(store.compact().unwrap_err(), expected);
            // Refusing leaves the store as read-only as it was, not unusable.
            assert_eq!(
                store.command(&meta(2), |_| Ok(())),
                Err(expected),
                "still read-only"
            );
            drop(store);

            assert_eq!(
                folder_state(&dir),
                before,
                "no file of the folder changed (compacted: {compacted})"
            );
        }
    }

    #[test]
    fn a_read_only_open_removes_nothing_either() {
        let tmp = TempDir::new();
        let dir = folder_newer_than_the_client(&tmp, false);
        let stale = dir.join("doc").join("snapshot-7.bin.tmp");
        fs::write(&stale, b"an interrupted write").unwrap();
        let before = folder_state(&dir);
        let (store, report) = Store::open(&dir, &policy(1)).unwrap();
        assert!(report.read_only);
        assert_eq!(report.removed_temp_files, 0);
        drop(store);
        assert_eq!(folder_state(&dir), before);
        assert!(stale.exists());
    }

    #[test]
    fn compaction_that_takes_in_a_newer_schema_makes_the_store_read_only() {
        let tmp = TempDir::new();
        let dir = v1_folder(&tmp, "ws");
        // A client of this build has the workspace open (migrating it) ...
        let (mut old, report) = Store::open(&dir, &policy(1)).unwrap();
        assert!(!report.read_only);
        // ... while a client that knows the next version migrates it further and ends.
        let (ahead, migrated) = open_with(&dir, &newer(), 2);
        assert_eq!(migrated.migrated.len(), 1);
        drop(ahead);
        let before = folder_state(&dir);

        // Compaction imports the migration. It writes no snapshot (one written here would be
        // by a client that does not understand its schema) and the store stops writing.
        let expected = StoreError::ReadOnly {
            doc_version: CURRENT_SCHEMA_VERSION + 1,
            supported: CURRENT_SCHEMA_VERSION,
        };
        assert_eq!(old.compact().unwrap_err(), expected);
        assert!(old.is_read_only());
        assert_eq!(
            old.doc().schema_version().unwrap(),
            CURRENT_SCHEMA_VERSION + 1
        );
        let mut ran = false;
        let refused = old.command(&meta(1), |_| {
            ran = true;
            Ok(())
        });
        assert_eq!(refused, Err(expected.clone()));
        assert!(!ran);
        assert_eq!(old.compact().unwrap_err(), expected);
        drop(old);
        assert_eq!(folder_state(&dir), before, "the compaction wrote nothing");

        // The newer client's changes are all still there.
        let (store, report) = open_with(&dir, &newer(), 2);
        assert!(
            report.migrated.is_empty(),
            "the document was already at the newer version"
        );
        assert!(
            store
                .doc()
                .get_person(derived_person(STEP_A))
                .unwrap()
                .is_some()
        );
    }

    // Concurrent migrations.

    #[test]
    fn concurrent_migrations_converge() {
        let tmp = TempDir::new();
        let a = v1_folder(&tmp, "a");
        let b = v1_folder(&tmp, "b");

        // Two replicas of the same version 1 document migrate without seeing each other.
        let (store_a, report_a) = open_with(&a, &v2(), 1);
        let (store_b, report_b) = open_with(&b, &v2(), 2);
        assert_ne!(report_a.peer, report_b.peer);
        assert_eq!(report_a.migrated.len(), 1);
        assert_eq!(report_b.migrated.len(), 1);
        let alone = store_a.doc().canonical_export();
        assert_eq!(alone, store_b.doc().canonical_export());
        drop((store_a, store_b));

        // They exchange their logs.
        copy_dir(&peer_dir(&a, report_a.peer), &peer_dir(&b, report_a.peer));
        copy_dir(&peer_dir(&b, report_b.peer), &peer_dir(&a, report_b.peer));
        let (store_a, merged_a) = open_with(&a, &v2(), 1);
        let (store_b, merged_b) = open_with(&b, &v2(), 2);
        assert!(merged_a.is_clean() && merged_b.is_clean());
        assert_eq!(merged_a.records_loaded, 2, "both migration commits arrived");
        assert_eq!(merged_b.records_loaded, 2);
        assert!(merged_a.migrated.is_empty() && merged_b.migrated.is_empty());

        let export = store_a.doc().canonical_export();
        assert_eq!(export, store_b.doc().canonical_export());
        assert_eq!(
            export, alone,
            "the same entities, not a second copy of each"
        );
        assert_eq!(store_a.doc().people().unwrap().len(), 2);
        assert_eq!(store_a.doc().nodes().unwrap().len(), 2);
        assert_eq!(store_a.doc().schema_version().unwrap(), 2);
    }
    // The version never goes down when migrations merge.

    /// The registry of a build that ends at schema version 3 with the test steps.
    fn v3() -> Registry {
        Registry::new(TO_V3, 3)
    }

    /// Every peer folder of each of two workspace folders is copied into the other: the
    /// replicas have seen each other's commits.
    fn exchange(a: &Path, b: &Path) {
        let peers = |dir: &Path| -> Vec<PathBuf> {
            fs::read_dir(dir.join("doc").join("updates"))
                .unwrap()
                .map(|entry| entry.unwrap().path())
                .collect()
        };
        let (from_a, from_b) = (peers(a), peers(b));
        for (found, to) in [(from_a, b), (from_b, a)] {
            for path in found {
                let target = to
                    .join("doc")
                    .join("updates")
                    .join(path.file_name().unwrap());
                copy_dir(&path, &target);
            }
        }
    }

    /// Two copies of one version 1 document. `a` migrates to version 3 and `b` to version 2, and
    /// the replica named by `busy` has made five commands at version 1 first, so that its
    /// migration has the later Lamport time. The replicas have not seen each other's commits.
    /// Returns the folders.
    fn diverge(tmp: &TempDir, busy: &str) -> (PathBuf, PathBuf) {
        let (a, b) = (v1_folder(tmp, "a"), v1_folder(tmp, "b"));
        let at_version_1 = Registry::new(&[], 1);
        let work = |dir: &Path, person: u32| {
            let (mut store, report) = open_with(dir, &at_version_1, person);
            assert_eq!(report.migrated.len(), 0);
            for n in 1..=5 {
                store
                    .command(&meta(n), |doc| {
                        doc.put_person(&person_for(id(0x100 + n), "busy"))
                    })
                    .unwrap()
                    .unwrap();
            }
        };
        match busy {
            "a" => work(&a, 1),
            "b" => work(&b, 2),
            other => panic!("no replica {other}"),
        }
        let (store_a, report_a) = open_with(&a, &v3(), 1);
        let (store_b, report_b) = open_with(&b, &v2(), 2);
        assert_eq!(report_a.migrated.len(), 2);
        assert_eq!(report_b.migrated.len(), 1);
        drop((store_a, store_b));
        (a, b)
    }

    /// [`diverge`], then the replicas exchange their commits.
    fn diverged(tmp: &TempDir, busy: &str) -> (PathBuf, PathBuf) {
        let (a, b) = diverge(tmp, busy);
        exchange(&a, &b);
        (a, b)
    }

    fn repairs(store: &Store) -> usize {
        store
            .doc()
            .history_walk()
            .unwrap()
            .map(Result::unwrap)
            .filter(|record| record.command == "repair:schema-register")
            .count()
    }

    #[test]
    fn the_version_after_concurrent_migrations_is_the_higher_whichever_wrote_last() {
        for busy in ["a", "b"] {
            let tmp = TempDir::new();
            let (a, b) = diverged(&tmp, busy);

            // The store whose registry ends at 3 finds version 3 and runs no step again.
            let (store_a, report_a) = open_with(&a, &v3(), 1);
            assert!(!report_a.read_only, "busy: {busy}");
            assert!(
                report_a.migrated.is_empty(),
                "busy: {busy}: the steps ran again"
            );
            assert_eq!(store_a.doc().schema_version().unwrap(), 3, "busy: {busy}");
            // A client that reads only the register sees 3 too: the open rewrote it if the
            // merge had left it at 2.
            assert_eq!(store_a.doc().schema_register().unwrap(), 3, "busy: {busy}");
            assert_eq!(
                repairs(&store_a),
                usize::from(busy == "b"),
                "the register is rewritten when the merge lowered it, and only then"
            );
            drop(store_a);
            let settled = folder_state(&a);
            let (store_a, again) = open_with(&a, &v3(), 1);
            assert_eq!(again.migrated.len(), 0);
            drop(store_a);
            assert_eq!(folder_state(&a), settled, "a second open writes nothing");

            // The store whose registry ends at 2 finds that the document is newer: it is
            // read-only and writes nothing.
            let before = folder_state(&b);
            let (mut store_b, report_b) = open_with(&b, &v2(), 2);
            assert!(report_b.read_only, "busy: {busy}");
            assert!(store_b.is_read_only());
            assert_eq!(store_b.doc().schema_version().unwrap(), 3, "busy: {busy}");
            let expected = StoreError::ReadOnly {
                doc_version: 3,
                supported: 2,
            };
            assert_eq!(store_b.command(&meta(9), |_| Ok(())), Err(expected));
            drop(store_b);
            assert_eq!(folder_state(&b), before, "busy: {busy}");
        }
    }
    #[test]
    fn an_import_that_lowers_the_register_does_not_move_the_version() {
        let tmp = TempDir::new();
        let (a, b) = diverge(&tmp, "b");
        let (mut store_a, _) = open_with(&a, &v3(), 1);
        let (mut store_b, _) = open_with(&b, &v2(), 2);
        assert_eq!(store_a.doc().schema_version().unwrap(), 3);
        assert_eq!(store_b.doc().schema_version().unwrap(), 2);
        let from_b = store_b.export_updates_since(&Version::empty()).unwrap();
        let from_a = store_a.export_updates_since(&Version::empty()).unwrap();

        // On a bare document the merge leaves the register at b's later write, and the version
        // is the higher one all the same.
        let mut bare = WorkspaceDoc::from_snapshot(&fixture(1)).unwrap();
        bare.import(&from_a).unwrap();
        assert_eq!(bare.schema_version().unwrap(), 3);
        bare.import(&from_b).unwrap();
        assert_eq!(bare.schema_register().unwrap(), 2, "the register went down");
        assert_eq!(bare.schema_version().unwrap(), 3, "the version did not");

        // The same import through the store: it is accepted, the version stays and the register
        // is brought up in a commit of its own, which the report counts as a change.
        let report = store_a.import_updates(&from_b).unwrap();
        assert!(report.changed && !report.pending);
        assert_eq!(store_a.doc().schema_version().unwrap(), 3);
        assert_eq!(store_a.doc().schema_register().unwrap(), 3);
        assert_eq!(repairs(&store_a), 1);
        // Taking in the same blob again changes nothing and writes nothing.
        let version = store_a.doc().version().unwrap();
        let again = store_a.import_updates(&from_b).unwrap();
        assert!(!again.changed);
        assert_eq!(store_a.doc().version().unwrap(), version);
        assert_eq!(repairs(&store_a), 1);

        // What is on disk says the same after the store is opened again, and a store that was
        // told nothing of the repair (it only has the log) reads the right register.
        drop(store_a);
        let (store_a, reopened) = open_with(&a, &v3(), 1);
        assert_eq!(reopened.migrated.len(), 0);
        assert_eq!(store_a.doc().schema_version().unwrap(), 3);
        assert_eq!(store_a.doc().schema_register().unwrap(), 3);
        assert_eq!(repairs(&store_a), 1);
    }

    #[test]
    fn a_store_refuses_updates_whose_set_raises_the_version_when_the_register_wins() {
        let tmp = TempDir::new();
        let (a, b) = diverge(&tmp, "b");
        let (mut store_a, _) = open_with(&a, &v3(), 1);
        let (mut store_b, _) = open_with(&b, &v2(), 2);
        let from_a = store_a.export_updates_since(&Version::empty()).unwrap();
        let before = store_b.doc().version().unwrap();
        let log_before = store_b.log_stats();

        // On store b's document the register would read 2 after the import (b wrote it last),
        // which a check of the register alone lets through; the version it would have is 3.
        let refused = store_b.import_updates(&from_a).unwrap_err();
        assert_eq!(
            refused,
            StoreError::ReadOnly {
                doc_version: 3,
                supported: 2,
            }
        );
        assert_eq!(store_b.doc().version().unwrap(), before);
        assert_eq!(store_b.doc().schema_version().unwrap(), 2);
        assert_eq!(store_b.log_stats(), log_before, "nothing was logged");
        // The store is still usable.
        store_b.command(&meta(3), |_| Ok(())).unwrap();
    }

    #[test]
    fn two_replicas_that_both_rewrite_the_register_converge_and_stop_writing() {
        let tmp = TempDir::new();
        let (a, _b) = diverged(&tmp, "b");
        // Two processes that load the merged folder before either has rewritten the register
        // write independently, each as a peer of its own; the same for two replicas.
        let (first, second) = (tmp.path("first"), tmp.path("second"));
        copy_dir(&a, &first);
        copy_dir(&a, &second);

        let (store_first, report_first) = open_with(&first, &v3(), 3);
        let (store_second, report_second) = open_with(&second, &v3(), 4);
        assert_ne!(report_first.peer, report_second.peer);
        assert!(report_first.migrated.is_empty() && report_second.migrated.is_empty());
        assert_eq!(repairs(&store_first), 1);
        assert_eq!(repairs(&store_second), 1);
        drop((store_first, store_second));

        exchange(&first, &second);
        let (store_first, _) = open_with(&first, &v3(), 3);
        let (store_second, _) = open_with(&second, &v3(), 4);
        for store in [&store_first, &store_second] {
            assert_eq!(store.doc().schema_version().unwrap(), 3);
            assert_eq!(store.doc().schema_register().unwrap(), 3);
            assert_eq!(repairs(store), 2, "both rewrites are in the history");
        }
        assert_eq!(
            store_first.doc().canonical_export(),
            store_second.doc().canonical_export()
        );
        drop((store_first, store_second));

        // Neither writes again.
        let settled = (folder_state(&first), folder_state(&second));
        drop(open_with(&first, &v3(), 3));
        drop(open_with(&second, &v3(), 4));
        assert_eq!((folder_state(&first), folder_state(&second)), settled);
    }

    #[test]
    fn a_compaction_that_takes_in_a_lowered_register_rewrites_it() {
        let tmp = TempDir::new();
        let (a, b) = diverge(&tmp, "b");
        let (mut store_a, _) = open_with(&a, &v3(), 1);
        assert_eq!(store_a.doc().schema_register().unwrap(), 3);
        // Another process wrote to the folder after store a loaded it; only a compaction (or a
        // later open) takes its log in.
        let (_, report_b) = open_with(&b, &v2(), 2);
        copy_dir(&peer_dir(&b, report_b.peer), &peer_dir(&a, report_b.peer));

        store_a.compact().unwrap();
        assert_eq!(store_a.doc().schema_version().unwrap(), 3);
        assert_eq!(store_a.doc().schema_register().unwrap(), 3);
        assert_eq!(repairs(&store_a), 1);
        drop(store_a);

        let (store_a, reopened) = open_with(&a, &v3(), 1);
        assert_eq!(reopened.migrated.len(), 0);
        assert_eq!(store_a.doc().schema_register().unwrap(), 3);
        assert_eq!(repairs(&store_a), 1);
    }

    // The backup before a migration.

    /// A workspace folder where the app keeps one, `<data>/workspaces/<folder>`, holding the
    /// document `bytes`. Returns the data folder and the workspace folder.
    fn app_folder(tmp: &TempDir, bytes: &[u8]) -> (PathBuf, PathBuf) {
        let data = tmp.path("data");
        let dir = data.join("workspaces").join("Home");
        folder_from(&dir, bytes);
        (data, dir)
    }

    /// The backups of workspace 1 in the data folder, by name.
    fn backups(data: &Path) -> Vec<PathBuf> {
        let folder = data.join("backups").join(id::<WorkspaceId>(1).to_string());
        let mut found: Vec<PathBuf> = fs::read_dir(folder)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect();
        found.sort();
        found
    }

    fn names(paths: &[PathBuf]) -> Vec<String> {
        paths
            .iter()
            .map(|path| path.file_name().unwrap().to_string_lossy().into_owned())
            .collect()
    }

    fn entry(archive: &mut BackupArchive, name: &str) -> Vec<u8> {
        let mut bytes = Vec::new();
        archive.read_entry(name, &mut bytes).unwrap();
        bytes
    }

    /// The document an older build finds in the folder: its version and what it holds. The
    /// open runs no step of this build.
    fn seen_at_v4(dir: &Path) -> (u32, usize, serde_json::Value) {
        let (store, report) = open_with(dir, &shipped_until(4), 3);
        (
            store.doc().schema_version().unwrap(),
            report.records_loaded,
            store.doc().canonical_export(),
        )
    }

    #[test]
    fn the_backup_before_a_migration_brings_an_older_build_back_to_a_writable_workspace() {
        let tmp = TempDir::new();
        let (data, dir) = app_folder(&tmp, &fixture(4));
        fs::write(dir.join("attachments").join("loose.txt"), b"loose").unwrap();
        // A version 4 build writes to its own log, so the backup has to hold more than the
        // snapshot on disk.
        let (mut old, _) = open_with(&dir, &shipped_until(4), 2);
        old.command(&meta(1), |doc| {
            doc.put_person(&person_for(id(0x900), "Grace"))
        })
        .unwrap()
        .unwrap();
        let before = old.doc().canonical_export();
        drop(old);

        let (store, report) = open_with(&dir, &Registry::shipped(), 1);
        assert_eq!(report.migrated.len(), 2);
        drop(store);

        let written = backups(&data);
        assert_eq!(names(&written), ["pre-schema-v4-1770000000000.keelbackup"]);
        let mut archive = BackupArchive::open(&written[0]).unwrap();
        let manifest = archive.manifest().clone();
        assert_eq!(manifest.schema_version, 4);
        assert_eq!(manifest.workspace_id, id::<WorkspaceId>(1));
        assert_eq!(manifest.created_at, clock().now());
        assert!(!manifest.attachments, "migrations never touch attachments");
        let entries: Vec<&str> = manifest.entries.iter().map(|e| e.path.as_str()).collect();
        assert_eq!(entries, ["workspace.json", "doc/snapshot.bin"]);

        // Put back where a workspace lives, it is the document the older build left, and that
        // build can write it again; the migrated folder it can only read.
        let (_, read_only) = open_with(&dir, &shipped_until(4), 2);
        assert!(read_only.read_only);
        let restored = tmp.path("restored").join("workspaces").join("Home");
        fs::create_dir_all(restored.join("doc")).unwrap();
        fs::write(
            restored.join("workspace.json"),
            entry(&mut archive, "workspace.json"),
        )
        .unwrap();
        fs::write(
            restored.join("doc").join("snapshot-1.bin"),
            entry(&mut archive, "doc/snapshot.bin"),
        )
        .unwrap();
        let (mut store, report) = open_with(&restored, &shipped_until(4), 2);
        assert!(!report.read_only);
        assert_eq!(store.doc().schema_version().unwrap(), 4);
        assert_eq!(store.doc().canonical_export(), before);
        store
            .command(&meta(2), |doc| {
                doc.put_person(&person_for(id(0x901), "Alan"))
            })
            .unwrap()
            .unwrap();
    }

    std::thread_local! {
        static EXPECTED_BACKUP: std::cell::RefCell<PathBuf> = std::cell::RefCell::default();
    }

    /// Fails unless the whole backup is there when the step runs.
    fn find_the_backup(doc: &mut WorkspaceDoc, ctx: &MigrationContext) -> Result<(), StoreError> {
        EXPECTED_BACKUP.with_borrow(|path| BackupArchive::open(path).map(drop))?;
        doc.put_person(&migrated_person(ctx, STEP_A))
    }

    #[test]
    fn the_backup_is_whole_before_the_first_step_runs() {
        const CHECKING: &[Migration] = &[step(1, STEP_A, find_the_backup)];
        let tmp = TempDir::new();
        let (data, dir) = app_folder(&tmp, &fixture(1));
        EXPECTED_BACKUP.set(
            data.join("backups")
                .join(id::<WorkspaceId>(1).to_string())
                .join("pre-schema-v1-1770000000000.keelbackup"),
        );

        let (_, report) = open_with(&dir, &Registry::new(CHECKING, 2), 1);

        assert_eq!(report.migrated.len(), 1);
    }

    #[test]
    fn a_backup_that_cannot_be_written_migrates_nothing() {
        let tmp = TempDir::new();
        let (data, dir) = app_folder(&tmp, &fixture(4));
        let unmigrated = seen_at_v4(&dir);
        // A file where the backups folder has to be.
        fs::write(data.join("backups"), b"in the way").unwrap();

        let refused = Store::open(&dir, &policy(1)).map(drop).unwrap_err();

        let StoreError::MigrationBackup { from: 4, reason } = &refused else {
            panic!("{refused:?}");
        };
        assert!(reason.contains("backups"), "{reason}");
        assert!(refused.to_string().contains(reason), "{refused}");
        assert_eq!(seen_at_v4(&dir), unmigrated);
        assert_eq!(unmigrated.0, 4);
        assert_eq!(unmigrated.1, 0, "no record was logged");
        assert_eq!(
            fs::read(dir.join("doc").join("snapshot-1.bin")).unwrap(),
            fixture(4)
        );

        // Once it can be written, the next open migrates.
        fs::remove_file(data.join("backups")).unwrap();
        let (_, report) = Store::open(&dir, &policy(1)).unwrap();
        assert_eq!(report.migrated.len(), 2);
        assert_eq!(backups(&data).len(), 1);
    }

    #[test]
    fn a_damaged_newer_snapshot_opens_read_only_and_migrates_nothing() {
        let tmp = TempDir::new();
        let (data, dir) = app_folder(&tmp, &fixture(4));
        let damaged = dir.join("doc").join("snapshot-2.bin");
        fs::write(&damaged, b"damaged").unwrap();

        // A second open in the same state is no way to a migration on the older snapshot.
        for _ in 0..2 {
            let (store, report) = Store::open(&dir, &policy(1)).unwrap();

            assert!(report.read_only && store.is_read_only());
            assert_eq!(report.migrated, []);
            let notice = store.damaged_snapshot_notice().expect("a notice");
            assert!(notice.contains("doc/snapshot-2.bin"), "{notice}");
            drop(store);
            let (version, records, _) = seen_at_v4(&dir);
            assert_eq!((version, records), (4, 0));
            assert!(!data.join("backups").exists(), "no backup was written");
            assert_eq!(fs::read(&damaged).unwrap(), b"damaged");
        }
    }

    #[test]
    fn a_migration_that_is_tried_again_keeps_the_earlier_backups() {
        let mut steps = shipped_until(4).migrations().to_vec();
        steps.push(step(4, STEP_B, write_then_fail));
        let failing = Registry::new(Box::leak(steps.into_boxed_slice()), 5);
        let tmp = TempDir::new();
        let (data, dir) = app_folder(&tmp, &fixture(4));
        let refused = || {
            Store::open_with_registry(&dir, &policy(1), &failing, &clock())
                .map(drop)
                .unwrap_err()
        };

        assert!(matches!(refused(), StoreError::Migration { .. }));
        let first = fs::read(&backups(&data)[0]).unwrap();
        // The clock has not moved, so the name the first backup has is the one that is tried.
        assert!(matches!(refused(), StoreError::Migration { .. }));
        let (_, report) = open_with(&dir, &Registry::shipped(), 1);
        assert_eq!(report.migrated.len(), 2);

        let written = backups(&data);
        assert_eq!(
            names(&written),
            [
                "pre-schema-v4-1770000000000-2.keelbackup",
                "pre-schema-v4-1770000000000-3.keelbackup",
                "pre-schema-v4-1770000000000.keelbackup",
            ]
        );
        assert_eq!(fs::read(&written[2]).unwrap(), first);
        for path in &written {
            assert_eq!(
                BackupArchive::open(path).unwrap().manifest().schema_version,
                4
            );
        }
    }

    #[test]
    fn an_open_with_no_pending_migration_writes_no_backup() {
        // A document that is current for the build that opens it, one that is newer than that
        // build, which opens read-only, and a workspace this build created.
        let tmp = TempDir::new();
        let (data, dir) = app_folder(&tmp, &fixture(4));
        let (_, at_v4) = open_with(&dir, &shipped_until(4), 1);
        assert!(!at_v4.read_only && at_v4.migrated.is_empty());
        let (_, newer) = open_with(&dir, &shipped_until(3), 2);
        assert!(newer.read_only);
        assert!(!data.join("backups").exists());

        let fresh = data.join("workspaces").join("Fresh");
        Store::create(&fresh, id(2), &SeededIdSource::new(8), &clock()).unwrap();
        let (_, current) = Store::open(&fresh, &policy(1)).unwrap();
        assert!(!current.read_only && current.migrated.is_empty());
        assert!(!data.join("backups").exists());
    }
}
