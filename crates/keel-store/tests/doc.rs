//! The workspace document: what it stores, how replicas merge, how blobs are checked.

mod common;

mod doc {
    use std::collections::{BTreeMap, BTreeSet};

    use keel_domain::{
        AttachmentRef, Client, CommitMeta, FieldDef, FieldOption, FieldType, FieldValue, LocalDate,
        Node, NodeId, NodeKind, PeerId, PeerInfo, Person, PersonId, PersonKind, Priority, Rank,
        SYSTEM_PERSON, SeededIdSource, Timestamp, Tombstone, Workflow, WorkflowId, Workspace,
        WorkspaceRead, default_workflow_template,
    };
    use keel_store::{
        CURRENT_SCHEMA_VERSION, ChangeId, Position, StoreError, Version, WorkspaceDoc,
    };

    use crate::common::{
        Rng, audit, commit, fork, id, meta, new_doc, node, node_id, project, sync, task,
    };

    struct Fixture {
        workspace: Workspace,
        people: Vec<Person>,
        peers: Vec<PeerInfo>,
        workflow: Workflow,
        fields: Vec<FieldDef>,
        /// Each node with its parent and its description.
        nodes: Vec<(Node, Option<NodeId>, String)>,
    }

    fn person(n: u32, kind: PersonKind, name: &str) -> Person {
        Person {
            id: id(n),
            kind,
            display_name: name.to_owned(),
            email: (kind == PersonKind::Human).then(|| "ada@example.com".to_owned()),
            audit: audit(),
            tombstone: None,
        }
    }

    fn option(n: u32, name: &str, rank: Rank, deleted: bool) -> FieldOption {
        FieldOption {
            id: id(n),
            name: name.to_owned(),
            rank,
            tombstone: deleted.then(|| Tombstone::new(Timestamp::from_millis(2_000), id(0x11))),
        }
    }

    type Catalog = (
        Workspace,
        Vec<Person>,
        Vec<PeerInfo>,
        Workflow,
        Vec<FieldDef>,
    );

    /// Writes the workspace row, people, peers, a workflow and field definitions.
    fn write_catalog(doc: &mut WorkspaceDoc) -> Catalog {
        let workspace = Workspace {
            id: id(1),
            name: "Home".to_owned(),
            schema_version: CURRENT_SCHEMA_VERSION,
            audit: audit(),
        };
        doc.put_workspace(&workspace).unwrap();

        let mut deleted = person(0x12, PersonKind::Human, "Grace");
        deleted.tombstone = Some(Tombstone::new(Timestamp::from_millis(9_000), id(0x10)));
        let people = vec![
            person(0x10, PersonKind::Human, "Ada"),
            person(0x11, PersonKind::Agent, "Claude via MCP"),
            deleted,
        ];
        for person in &people {
            doc.put_person(person).unwrap();
        }
        let peers = vec![
            PeerInfo {
                peer: PeerId::new(7),
                person: id(0x10),
                client: Client::App,
                device_label: "desktop".to_owned(),
                first_seen: Timestamp::from_millis(1_500),
            },
            PeerInfo {
                peer: PeerId::new(u64::MAX - 1),
                person: id(0x11),
                client: Client::Mcp,
                device_label: "laptop".to_owned(),
                first_seen: Timestamp::from_millis(1_600),
            },
        ];
        for peer in &peers {
            doc.put_peer(peer).unwrap();
        }
        let mut workflow =
            default_workflow_template(id::<WorkflowId>(0x20), &SeededIdSource::new(5), audit());
        let (todo, done) = (workflow.statuses[0].id, workflow.statuses[2].id);
        workflow.transitions = Some(vec![(todo, done), (done, todo)]);
        workflow.statuses[1].tombstone =
            Some(Tombstone::new(Timestamp::from_millis(3_000), id(0x10)));
        doc.put_workflow(&workflow).unwrap();

        let first = Rank::first();
        let second = Rank::after(&first);
        let select = FieldDef {
            id: id(0x30),
            name: "Area".to_owned(),
            field_type: FieldType::MultiSelect,
            options: vec![
                option(0x31, "Core", first.clone(), false),
                option(0x32, "UI", second.clone(), false),
                option(0x33, "Old", Rank::after(&second), true),
            ],
            required: false,
            audit: audit(),
            tombstone: None,
        };
        let number = FieldDef {
            id: id(0x34),
            name: "Estimate".to_owned(),
            field_type: FieldType::Number,
            options: Vec::new(),
            required: true,
            audit: audit(),
            tombstone: Some(Tombstone::new(Timestamp::from_millis(4_000), id(0x10))),
        };
        let fields = vec![select, number];
        for field in &fields {
            doc.put_field(field).unwrap();
        }
        commit(doc, 1);
        (workspace, people, peers, workflow, fields)
    }

    /// Writes seven nodes in a tree, two of them with descriptions, and returns each with its
    /// parent and description.
    fn write_nodes(doc: &mut WorkspaceDoc) -> Vec<(Node, Option<NodeId>, String)> {
        let mut keel = project(1, "KEEL");
        keel.enabled_fields = vec![id(0x34), id(0x30)];
        keel.next_item_number = Some(8);
        let mut epic = node(NodeKind::Epic, 2, "KEEL-1", "Core model");
        epic.assignees = BTreeSet::from([id(0x10), id(0x11)]);
        epic.start_date = Some(LocalDate::new(2026, 3, 1).unwrap());
        epic.due_date = Some(LocalDate::new(2026, 3, 31).unwrap());
        epic.priority = Some(Priority::High);
        let mut first_task = task(3, 2);
        "Stra\u{df}e \u{1f980} and \"quotes\"".clone_into(&mut first_task.title);
        first_task.key_aliases = vec!["KEEL-3".parse().unwrap(), "KEEL-9".parse().unwrap()];
        first_task.rank = Rank::after(&Rank::first());
        first_task.field_values = BTreeMap::from([
            (
                id(0x30),
                FieldValue::MultiSelect(vec![id(0x31), id(0x32)]).to_json(),
            ),
            (id(0x34), FieldValue::Number(5.0).to_json()),
            (id(0x35), FieldValue::Number(2.5).to_json()),
            (id(0x36), FieldValue::Text("plain".to_owned()).to_json()),
            (id(0x37), FieldValue::Checkbox(false).to_json()),
        ]);
        first_task.attachments = vec![
            AttachmentRef::new(
                "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
                "spec.pdf",
                12,
                "application/pdf",
                id(0x10),
                Timestamp::from_millis(6_000),
            )
            .unwrap(),
            AttachmentRef::new(
                "2c26b46b68ffc68ff99b453c1d30413413422d706483bfa0f98a5e886266e7ae",
                "notes.txt",
                3,
                "text/plain",
                id(0x11),
                Timestamp::from_millis(6_001),
            )
            .unwrap(),
        ];
        let mut earlier_task = task(4, 3);
        earlier_task.status = None;
        let subtask = node(NodeKind::Subtask, 5, "KEEL-4", "A subtask");
        let mut gone = task(6, 5);
        gone.tombstone = Some(Tombstone::new(Timestamp::from_millis(7_000), id(0x10)));
        let other = project(7, "OTHER");

        let placed = [
            (keel, None, Position::Last),
            (epic, Some(1), Position::Last),
            (first_task, Some(2), Position::Last),
            (earlier_task, Some(2), Position::First),
            (subtask, Some(3), Position::Last),
            (gone, Some(1), Position::Last),
            (other, None, Position::Last),
        ];
        let mut nodes = Vec::new();
        for (node, parent, position) in placed {
            let parent = parent.map(node_id);
            doc.create_node(&node, parent, position).unwrap();
            nodes.push((node, parent, String::new()));
        }
        let descriptions = [
            (2, "# Core\n\nThe **core** model.\n\n- one\n- two\n"),
            (3, "Unicode: Stra\u{df}e \u{1f980} \u{3b1}\u{3b2}\u{3b3}"),
        ];
        for (n, text) in descriptions {
            doc.splice_description(node_id(n), 0, 0, text).unwrap();
            text.clone_into(&mut nodes[usize::try_from(n).unwrap() - 1].2);
        }
        commit(doc, 2);
        nodes
    }

    /// Writes one of every entity into `doc`, in two commits, and returns what was written in
    /// the form reading returns it.
    fn populate(doc: &mut WorkspaceDoc) -> Fixture {
        let (workspace, people, peers, workflow, fields) = write_catalog(doc);
        let nodes = write_nodes(doc);
        Fixture {
            workspace,
            people,
            peers,
            workflow,
            fields,
            nodes,
        }
    }

    /// The fixture's nodes in outline order: a node, then its subtree, siblings in tree order.
    /// Task 4 was put first under epic 2.
    fn in_outline_order(fixture: &Fixture) -> Vec<(Node, Option<NodeId>, String)> {
        [1, 2, 4, 3, 5, 6, 7]
            .iter()
            .map(|n| {
                fixture
                    .nodes
                    .iter()
                    .find(|(node, _, _)| node.id == node_id(*n))
                    .cloned()
                    .unwrap()
            })
            .collect()
    }

    fn assert_reads_as_written(doc: &WorkspaceDoc, fixture: &Fixture) {
        assert_eq!(doc.workspace().unwrap(), Some(fixture.workspace.clone()));
        let mut people = fixture.people.clone();
        people.sort_by_key(|person| person.id);
        assert_eq!(doc.people().unwrap(), people);
        assert_eq!(doc.peers().unwrap(), fixture.peers);
        assert_eq!(doc.workflows().unwrap(), vec![fixture.workflow.clone()]);
        assert_eq!(doc.fields().unwrap(), fixture.fields);
        let entries = doc.nodes().unwrap();
        let expected = in_outline_order(fixture);
        assert_eq!(entries.len(), expected.len());
        for (entry, (node, parent, description)) in entries.iter().zip(&expected) {
            assert_eq!(&entry.node, node);
            assert_eq!(&entry.parent, parent);
            assert_eq!(&doc.description(node.id).unwrap().unwrap(), description);
            assert_eq!(doc.get_node(node.id).unwrap().as_ref(), Some(node));
        }
        assert_eq!(doc.description(node_id(99)).unwrap(), None);
    }

    #[test]
    fn roundtrip() {
        let mut doc = new_doc(1);
        let fixture = populate(&mut doc);
        assert_reads_as_written(&doc, &fixture);

        let snapshot = doc.export_snapshot().unwrap();
        let mut loaded = WorkspaceDoc::from_snapshot(&snapshot).unwrap();
        assert_eq!(loaded.canonical_export(), doc.canonical_export());
        assert_reads_as_written(&loaded, &fixture);
        assert_eq!(loaded.workspace_id().unwrap(), id(1));

        // A loaded document exports to the same document again.
        let again = WorkspaceDoc::from_snapshot(&loaded.export_snapshot().unwrap()).unwrap();
        assert_eq!(again.canonical_export(), doc.canonical_export());

        // The same holds through updates: every change since the workspace's creation, imported
        // into a document that has only the creation.
        let mut base = new_doc(2);
        let mut writer = fork(&mut base, 3);
        let fixture = populate(&mut writer);
        let updates = writer
            .export_updates_since(&base.version().unwrap())
            .unwrap();
        base.import(&updates).unwrap();
        assert_eq!(base.canonical_export(), writer.canonical_export());
        assert_reads_as_written(&base, &fixture);
    }

    #[test]
    fn schema_version() {
        let doc = new_doc(1);
        assert_eq!(doc.schema_version().unwrap(), CURRENT_SCHEMA_VERSION);
        assert_eq!(CURRENT_SCHEMA_VERSION, 5);
        assert_eq!(doc.schema_register().unwrap(), CURRENT_SCHEMA_VERSION);
        assert_eq!(doc.workspace_id().unwrap(), id(1));
        let export = doc.canonical_export();
        assert_eq!(export["meta"]["schema_version"], serde_json::json!(5));
        assert_eq!(
            export["meta"]["schema_versions"],
            serde_json::json!({ "5": true }),
            "a new document records the version it was created at"
        );
        assert_eq!(
            export["meta"]["workspace_id"],
            serde_json::json!(id::<keel_domain::WorkspaceId>(1).to_string())
        );
        assert_eq!(
            doc.workspace().unwrap(),
            None,
            "no name has been written yet"
        );
    }

    /// A snapshot of a document whose `meta` holds `register` and, if given, the set `members`
    /// (each entry a key and its value).
    fn snapshot_with_versions(
        register: i64,
        members: Option<&[(&str, loro::LoroValue)]>,
    ) -> Vec<u8> {
        let raw = loro::LoroDoc::new();
        let meta = raw.get_map("meta");
        meta.insert("schema_version", register).unwrap();
        meta.insert(
            "workspace_id",
            id::<keel_domain::WorkspaceId>(1).to_string(),
        )
        .unwrap();
        if let Some(members) = members {
            let set = meta
                .insert_container("schema_versions", loro::LoroMap::new())
                .unwrap();
            for (key, value) in members {
                set.insert(key, value.clone()).unwrap();
            }
        }
        raw.get_tree("tree").enable_fractional_index(0);
        raw.commit();
        raw.export(loro::ExportMode::Snapshot).unwrap()
    }

    #[test]
    fn the_version_is_the_highest_of_the_register_and_the_set() {
        let yes = loro::LoroValue::from(true);
        let version_of = |register, members: Option<&[(&str, loro::LoroValue)]>| {
            let doc =
                WorkspaceDoc::from_snapshot(&snapshot_with_versions(register, members)).unwrap();
            assert_eq!(
                doc.schema_register().unwrap(),
                u32::try_from(register).unwrap()
            );
            doc.schema_version().unwrap()
        };
        // A document written before the set existed: the register is the version.
        assert_eq!(version_of(3, None), 3);
        assert_eq!(version_of(3, Some(&[])), 3);
        // The set is ahead of the register: a merge left the register at the lower value.
        assert_eq!(
            version_of(2, Some(&[("2", yes.clone()), ("3", yes.clone())])),
            3
        );
        // The register is ahead of the set, or the set lacks the register's version: neither
        // lowers the version.
        assert_eq!(version_of(3, Some(&[("2", yes.clone())])), 3);
        assert_eq!(version_of(2, Some(&[("1", yes.clone())])), 2);
        // A set that lacks lower versions still reads as its highest member.
        assert_eq!(version_of(3, Some(&[("4", yes)])), 4);
    }

    #[test]
    fn a_set_entry_that_is_not_a_version_is_refused() {
        use loro::LoroValue;
        let yes = || LoroValue::from(true);
        let cases: [(&str, (&str, LoroValue)); 7] = [
            ("not a number", ("four", yes())),
            ("zero", ("0", yes())),
            ("not canonical", ("04", yes())),
            ("negative", ("-1", yes())),
            ("above the range", ("4294967296", yes())),
            ("false", ("4", LoroValue::from(false))),
            ("text", ("4", LoroValue::from("true"))),
        ];
        for (label, entry) in cases {
            // A load reads the version, so a document that cannot be read is no workspace.
            let refused = WorkspaceDoc::from_snapshot(&snapshot_with_versions(3, Some(&[entry])));
            assert!(
                matches!(refused, Err(StoreError::InvalidBlob(_))),
                "{label}: {:?}",
                refused.err()
            );
        }
    }

    #[test]
    fn schema_version_survives_a_snapshot_and_is_required_to_load_one() {
        let mut doc = new_doc(1);
        let loaded = WorkspaceDoc::from_snapshot(&doc.export_snapshot().unwrap()).unwrap();
        assert_eq!(loaded.schema_version().unwrap(), CURRENT_SCHEMA_VERSION);

        // A document of another application is not a workspace.
        let other = loro::LoroDoc::new();
        other.get_map("x").insert("y", 1).unwrap();
        other.commit();
        let blob = other.export(loro::ExportMode::Snapshot).unwrap();
        assert!(matches!(
            WorkspaceDoc::from_snapshot(&blob),
            Err(StoreError::InvalidBlob(_))
        ));
        assert!(WorkspaceDoc::from_snapshot(b"").is_err());
    }

    #[test]
    fn creating_a_workspace_is_one_commit_by_the_system_author() {
        let mut doc = new_doc(1);
        let snapshot = doc.export_snapshot().unwrap();
        // The creation was written under the peer the library picked, before `set_peer_id`.
        let raw = loro::LoroDoc::new();
        raw.import(&snapshot).unwrap();
        let version = raw.oplog_vv();
        assert_eq!(version.len(), 1, "one peer wrote the creation");
        let (peer, _) = version.iter().next().unwrap();
        let change = raw.get_change(loro::ID::new(*peer, 0)).unwrap();
        let recorded = CommitMeta::from_message(change.message.as_deref().unwrap()).unwrap();
        assert_eq!(recorded.author, SYSTEM_PERSON);
        assert_eq!(recorded.client, Client::System);
        assert_eq!(recorded.command, "create_workspace");
        assert_eq!(recorded.ts, Timestamp::from_millis(1_760_000_000_000));
    }

    #[test]
    fn the_workspace_row_is_refused_for_another_workspace() {
        let mut doc = new_doc(1);
        let foreign = Workspace {
            id: id(2),
            name: "Other".to_owned(),
            schema_version: 1,
            audit: audit(),
        };
        assert!(matches!(
            doc.put_workspace(&foreign),
            Err(StoreError::WrongWorkspace { .. })
        ));
        assert_eq!(doc.commit(&meta(1)).unwrap(), None);
    }

    #[test]
    fn rewriting_what_the_document_holds_adds_no_change() {
        let mut doc = new_doc(1);
        let fixture = populate(&mut doc);
        let before = doc.version().unwrap();

        doc.put_workspace(&fixture.workspace).unwrap();
        for person in &fixture.people {
            doc.put_person(person).unwrap();
        }
        for peer in &fixture.peers {
            doc.put_peer(peer).unwrap();
        }
        doc.put_workflow(&fixture.workflow).unwrap();
        for field in &fixture.fields {
            doc.put_field(field).unwrap();
        }
        for (node, _, _) in &fixture.nodes {
            doc.put_node_fields(node).unwrap();
        }
        assert_eq!(doc.commit(&meta(3)).unwrap(), None);
        assert_eq!(doc.version().unwrap(), before);
    }

    #[test]
    fn concurrent_field_edits() {
        let mut base = new_doc(1);
        let mut seed = task(3, 1);
        seed.field_values =
            BTreeMap::from([(id(0x30), FieldValue::Text("seed".to_owned()).to_json())]);
        base.create_node(&project(1, "KEEL"), None, Position::Last)
            .unwrap();
        base.create_node(&seed, Some(node_id(1)), Position::Last)
            .unwrap();
        commit(&mut base, 1);
        let mut a = fork(&mut base, 11);
        let mut b = fork(&mut base, 12);

        // Different fields: A renames and sets a custom value, B sets the priority and another
        // custom value.
        let mut edited = a.get_node(node_id(3)).unwrap().unwrap();
        edited.title = "Title from A".to_owned();
        edited
            .field_values
            .insert(id(0x31), FieldValue::Number(1.0).to_json());
        a.put_node_fields(&edited).unwrap();
        commit(&mut a, 2);
        let mut edited = b.get_node(node_id(3)).unwrap().unwrap();
        edited.priority = Some(Priority::Low);
        edited
            .field_values
            .insert(id(0x32), FieldValue::Number(2.0).to_json());
        b.put_node_fields(&edited).unwrap();
        commit(&mut b, 3);
        sync(&mut a, &mut b);

        assert_eq!(a.canonical_export(), b.canonical_export());
        for doc in [&a, &b] {
            let merged = doc.get_node(node_id(3)).unwrap().unwrap();
            assert_eq!(merged.title, "Title from A");
            assert_eq!(merged.priority, Some(Priority::Low));
            assert_eq!(merged.field_values.len(), 3, "{:?}", merged.field_values);
            assert_eq!(
                merged.field_values[&id(0x31)],
                FieldValue::Number(1.0).to_json()
            );
            assert_eq!(
                merged.field_values[&id(0x32)],
                FieldValue::Number(2.0).to_json()
            );
        }

        // The same field: both replicas settle on one of the two values.
        for (doc, n, title, value) in [
            (&mut a, 4, "Same A", "text A"),
            (&mut b, 5, "Same B", "text B"),
        ] {
            let mut edited = doc.get_node(node_id(3)).unwrap().unwrap();
            edited.title = title.to_owned();
            edited
                .field_values
                .insert(id(0x30), FieldValue::Text(value.to_owned()).to_json());
            doc.put_node_fields(&edited).unwrap();
            commit(doc, n);
        }
        sync(&mut a, &mut b);
        assert_eq!(a.canonical_export(), b.canonical_export());
        let on_a = a.get_node(node_id(3)).unwrap().unwrap();
        let on_b = b.get_node(node_id(3)).unwrap().unwrap();
        assert_eq!(on_a, on_b);
        assert!(["Same A", "Same B"].contains(&on_a.title.as_str()));
        assert!(
            [
                FieldValue::Text("text A".to_owned()).to_json(),
                FieldValue::Text("text B".to_owned()).to_json()
            ]
            .contains(&on_a.field_values[&id(0x30)])
        );
    }

    #[test]
    fn concurrent_edits_to_sets_and_lists_keep_both_sides() {
        let mut base = new_doc(1);
        base.create_node(&project(1, "KEEL"), None, Position::Last)
            .unwrap();
        base.create_node(&task(3, 1), Some(node_id(1)), Position::Last)
            .unwrap();
        commit(&mut base, 1);
        let mut a = fork(&mut base, 11);
        let mut b = fork(&mut base, 12);
        // Two different contents: one content added on both sides reads as one (tree.rs).
        for (doc, n, assignee, alias, file, digit) in [
            (&mut a, 2, 0x10, "KEEL-8", "a.txt", "a"),
            (&mut b, 3, 0x11, "KEEL-9", "b.txt", "b"),
        ] {
            let mut edited = doc.get_node(node_id(3)).unwrap().unwrap();
            edited.assignees.insert(id::<PersonId>(assignee));
            edited.key_aliases.push(alias.parse().unwrap());
            edited.attachments.push(
                AttachmentRef::new(
                    &digit.repeat(64),
                    file,
                    1,
                    "text/plain",
                    id(0x10),
                    Timestamp::from_millis(1),
                )
                .unwrap(),
            );
            doc.put_node_fields(&edited).unwrap();
            commit(doc, n);
        }
        sync(&mut a, &mut b);
        assert_eq!(a.canonical_export(), b.canonical_export());
        let merged = a.get_node(node_id(3)).unwrap().unwrap();
        assert_eq!(merged.assignees, BTreeSet::from([id(0x10), id(0x11)]));
        assert_eq!(merged.key_aliases.len(), 2);
        let mut names: Vec<&str> = merged
            .attachments
            .iter()
            .map(|a| a.file_name.as_str())
            .collect();
        names.sort_unstable();
        assert_eq!(names, ["a.txt", "b.txt"]);
    }

    #[test]
    fn description_merge() {
        let mut base = new_doc(1);
        base.create_node(&project(1, "KEEL"), None, Position::Last)
            .unwrap();
        base.create_node(&task(3, 1), Some(node_id(1)), Position::Last)
            .unwrap();
        base.create_node(&task(4, 2), Some(node_id(1)), Position::Last)
            .unwrap();
        base.splice_description(node_id(3), 0, 0, "the middle of a text")
            .unwrap();
        commit(&mut base, 1);
        let mut a = fork(&mut base, 11);
        let mut b = fork(&mut base, 12);

        // Inserts at different positions of one description.
        a.splice_description(node_id(3), 0, 0, "A at the start. ")
            .unwrap();
        commit(&mut a, 2);
        b.splice_description(node_id(3), 20, 0, " B at the end.")
            .unwrap();
        commit(&mut b, 3);
        // Both replicas write the first text of a description that has none yet.
        a.splice_description(node_id(4), 0, 0, "first from A")
            .unwrap();
        commit(&mut a, 4);
        b.splice_description(node_id(4), 0, 0, "first from B")
            .unwrap();
        commit(&mut b, 5);
        sync(&mut a, &mut b);

        assert_eq!(a.canonical_export(), b.canonical_export());
        for doc in [&a, &b] {
            assert_eq!(
                doc.description_text(node_id(3)).unwrap(),
                "A at the start. the middle of a text B at the end."
            );
            let first = doc.description_text(node_id(4)).unwrap();
            assert!(first.contains("first from A"), "{first}");
            assert!(first.contains("first from B"), "{first}");
        }
    }

    #[test]
    fn set_description_writes_only_the_difference() {
        let mut doc = new_doc(1);
        doc.create_node(&project(1, "KEEL"), None, Position::Last)
            .unwrap();
        commit(&mut doc, 1);

        // An empty text on a node without a description writes nothing.
        assert!(!doc.set_description(node_id(1), "").unwrap());
        assert_eq!(doc.commit(&meta(2)).unwrap(), None);

        assert!(
            doc.set_description(node_id(1), "one\n\ntwo\n\nthree")
                .unwrap()
        );
        commit(&mut doc, 3);
        // The same text again is not a write.
        assert!(
            !doc.set_description(node_id(1), "one\n\ntwo\n\nthree")
                .unwrap()
        );
        assert_eq!(doc.commit(&meta(4)).unwrap(), None);

        assert!(
            doc.set_description(node_id(1), "one\n\n2\n\nthree \u{1f980}")
                .unwrap()
        );
        assert_eq!(
            doc.description_text(node_id(1)).unwrap(),
            "one\n\n2\n\nthree \u{1f980}"
        );
        assert!(doc.set_description(node_id(1), "").unwrap());
        assert_eq!(doc.description_text(node_id(1)).unwrap(), "");
        assert_eq!(
            doc.set_description(node_id(2), "x").unwrap_err(),
            StoreError::UnknownNode(node_id(2))
        );
    }

    #[test]
    fn set_description_edits_of_different_paragraphs_merge() {
        let mut base = new_doc(1);
        base.create_node(&project(1, "KEEL"), None, Position::Last)
            .unwrap();
        base.set_description(node_id(1), "first\n\nsecond\n\nthird")
            .unwrap();
        commit(&mut base, 1);
        let mut a = fork(&mut base, 11);
        let mut b = fork(&mut base, 12);
        a.set_description(node_id(1), "FIRST\n\nsecond\n\nthird")
            .unwrap();
        commit(&mut a, 2);
        b.set_description(node_id(1), "first\n\nsecond\n\nTHIRD")
            .unwrap();
        commit(&mut b, 3);
        sync(&mut a, &mut b);
        assert_eq!(a.canonical_export(), b.canonical_export());
        assert_eq!(
            a.description_text(node_id(1)).unwrap(),
            "FIRST\n\nsecond\n\nTHIRD"
        );
    }

    #[test]
    fn description_edits_check_their_range() {
        let mut doc = new_doc(1);
        doc.create_node(&project(1, "KEEL"), None, Position::Last)
            .unwrap();
        commit(&mut doc, 1);
        assert_eq!(doc.description_text(node_id(1)).unwrap(), "");
        doc.splice_description(node_id(1), 0, 0, "h\u{e9}llo w\u{f6}rld")
            .unwrap();
        doc.splice_description(node_id(1), 6, 5, "there").unwrap();
        assert_eq!(
            doc.description_text(node_id(1)).unwrap(),
            "h\u{e9}llo there"
        );
        assert_eq!(
            doc.splice_description(node_id(1), 10, 2, "x").unwrap_err(),
            StoreError::OutOfRange { len: 11 }
        );
        assert_eq!(
            doc.splice_description(node_id(2), 0, 0, "x").unwrap_err(),
            StoreError::UnknownNode(node_id(2))
        );
        assert_eq!(
            doc.description_text(node_id(1)).unwrap(),
            "h\u{e9}llo there"
        );
    }

    /// Two writers make six commits each, every commit exported as its own blob. Returns the
    /// workspace's creation as a snapshot, the blobs (writer A and writer B alternating) and
    /// the merged document's export.
    fn blobs_from_two_writers() -> (Vec<u8>, Vec<Vec<u8>>, serde_json::Value) {
        let mut base = new_doc(1);
        base.create_node(&project(1, "KEEL"), None, Position::Last)
            .unwrap();
        commit(&mut base, 1);
        let snapshot = base.export_snapshot().unwrap();
        let mut a = fork(&mut base, 11);
        let mut b = fork(&mut base, 12);

        let mut blobs = Vec::new();
        let mut last: [Version; 2] = [a.version().unwrap(), b.version().unwrap()];
        for round in 0..6_u32 {
            for (index, doc) in [&mut a, &mut b].into_iter().enumerate() {
                let number = 10 + round * 2 + u32::try_from(index).unwrap();
                let node = task(number, number);
                doc.create_node(&node, Some(node_id(1)), Position::Last)
                    .unwrap();
                doc.splice_description(node.id, 0, 0, &format!("text {number}"))
                    .unwrap();
                commit(doc, number);
                blobs.push(doc.export_updates_since(&last[index]).unwrap());
                last[index] = doc.version().unwrap();
            }
        }
        sync(&mut a, &mut b);
        (snapshot, blobs, a.canonical_export())
    }

    #[test]
    fn import_order_and_duplicates() {
        let (snapshot, blobs, expected) = blobs_from_two_writers();
        for seed in 1..=30 {
            let mut rng = Rng::new(seed);
            let mut delivery: Vec<&Vec<u8>> = blobs.iter().collect();
            // Some blobs arrive more than once.
            for _ in 0..=rng.below(8) {
                delivery.push(&blobs[rng.below(blobs.len())]);
            }
            rng.shuffle(&mut delivery);

            let mut replica = WorkspaceDoc::from_snapshot(&snapshot).unwrap();
            for blob in delivery {
                replica.import(blob).unwrap();
            }
            assert_eq!(replica.canonical_export(), expected, "seed {seed}");
            // Delivering everything again changes nothing.
            for blob in &blobs {
                let report = replica.import(blob).unwrap();
                assert!(!report.changed && !report.pending, "seed {seed}");
            }
            assert_eq!(replica.canonical_export(), expected, "seed {seed}");
        }
    }

    #[test]
    fn an_update_that_arrives_before_its_dependencies_waits_for_them() {
        let (snapshot, blobs, expected) = blobs_from_two_writers();
        let mut replica = WorkspaceDoc::from_snapshot(&snapshot).unwrap();
        // The last blob of writer A builds on A's earlier ones.
        let report = replica.import(&blobs[10]).unwrap();
        assert!(report.pending && !report.changed, "{report:?}");
        for blob in &blobs {
            replica.import(blob).unwrap();
        }
        assert_eq!(replica.canonical_export(), expected);
    }

    #[test]
    fn import_rejects_corrupt_update() {
        let (snapshot, _, _) = blobs_from_two_writers();
        // One update that carries eight commits.
        let mut writer = WorkspaceDoc::from_snapshot(&snapshot).unwrap();
        writer.set_peer_id(PeerId::new(21)).unwrap();
        let mut receiver = WorkspaceDoc::from_snapshot(&snapshot).unwrap();
        receiver.set_peer_id(PeerId::new(22)).unwrap();
        let before_updates = writer.version().unwrap();
        for n in 0..8_u32 {
            let node = task(100 + n, 100 + n);
            writer
                .create_node(&node, Some(node_id(1)), Position::Last)
                .unwrap();
            writer
                .splice_description(node.id, 0, 0, &format!("a description of node {n}"))
                .unwrap();
            commit(&mut writer, 100 + n);
        }
        let update = writer.export_updates_since(&before_updates).unwrap();
        assert!(update.len() > 300, "{} bytes", update.len());

        let untouched = receiver.canonical_export();
        let untouched_version = receiver.version().unwrap();
        let mut rng = Rng::new(0x5eed);
        let mut variants: Vec<Vec<u8>> = Vec::new();
        // 1,000 random damages: a truncation, a single bit flip, or up to five flips.
        for _ in 0..1_000 {
            let mut blob = update.clone();
            match rng.below(3) {
                0 => blob.truncate(rng.below(update.len())),
                1 => {
                    let at = rng.below(blob.len());
                    blob[at] ^= 1 << rng.below(8);
                }
                _ => {
                    for _ in 0..=rng.below(4) {
                        let at = rng.below(blob.len());
                        blob[at] ^= 1 << rng.below(8);
                    }
                }
            }
            variants.push(blob);
        }
        // Every bit of the 12 header bytes the library's own checksum does not cover.
        for byte in 4..16 {
            for bit in 0..8 {
                let mut blob = update.clone();
                blob[byte] ^= 1 << bit;
                variants.push(blob);
            }
        }
        // Every truncation.
        for len in 0..update.len() {
            variants.push(update[..len].to_vec());
        }

        for (index, blob) in variants.iter().enumerate() {
            let outcome =
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| receiver.import(blob)))
                    .unwrap_or_else(|_| panic!("variant {index} made import panic"));
            if blob == &update {
                // Several random flips of one bit cancel out now and then.
                assert!(outcome.is_ok(), "variant {index} is the intact blob");
                receiver = WorkspaceDoc::from_snapshot(&snapshot).unwrap();
                receiver.set_peer_id(PeerId::new(22)).unwrap();
                continue;
            }
            assert!(
                matches!(outcome, Err(StoreError::InvalidBlob(_))),
                "variant {index} was accepted: {outcome:?}"
            );
            assert_eq!(
                receiver.version().unwrap(),
                untouched_version,
                "variant {index}"
            );
            assert_eq!(receiver.canonical_export(), untouched, "variant {index}");
        }

        // Snapshots are checked the same way.
        let mut damaged = snapshot.clone();
        damaged[10] ^= 1;
        assert!(WorkspaceDoc::from_snapshot(&damaged).is_err());

        // The intact update still imports.
        let report = receiver.import(&update).unwrap();
        assert!(report.changed && !report.pending);
        assert_eq!(receiver.canonical_export(), writer.canonical_export());
    }

    #[test]
    fn commit_meta() {
        let mut doc = new_doc(1);
        doc.create_node(&project(1, "KEEL"), None, Position::Last)
            .unwrap();
        let (first, second) = (meta(1), meta(2));
        let one = doc.commit(&first).unwrap().unwrap();

        doc.create_node(&task(3, 1), Some(node_id(1)), Position::Last)
            .unwrap();
        let two = doc.commit(&second).unwrap().unwrap();

        assert_ne!(one, two);
        assert_eq!(doc.read_commit_meta(one).unwrap(), Some(first.clone()));
        assert_eq!(doc.read_commit_meta(two).unwrap(), Some(second.clone()));
        assert_eq!(one.peer, PeerId::new(1));

        // The metadata of a change a peer sent is read the same way.
        let mut other = fork(&mut doc, 2);
        let third = meta(3);
        other
            .create_node(&task(4, 2), Some(node_id(1)), Position::Last)
            .unwrap();
        let three = other.commit(&third).unwrap().unwrap();
        sync(&mut doc, &mut other);
        assert_eq!(three.peer, PeerId::new(2));
        assert_eq!(doc.read_commit_meta(three).unwrap(), Some(third));
        assert_eq!(doc.read_commit_meta(one).unwrap(), Some(first));

        // A change the document does not hold.
        let unknown = ChangeId {
            peer: PeerId::new(99),
            counter: 3,
        };
        assert_eq!(doc.read_commit_meta(unknown).unwrap(), None);
    }

    #[test]
    fn a_commit_with_nothing_written_leaves_no_change() {
        let mut doc = new_doc(1);
        let before = doc.version().unwrap();
        assert_eq!(doc.commit(&meta(1)).unwrap(), None);
        assert_eq!(doc.version().unwrap(), before);
    }

    #[test]
    fn uncommitted_writes_block_export_and_import() {
        let mut doc = new_doc(1);
        let mut other = fork(&mut doc, 2);
        other
            .create_node(&project(1, "KEEL"), None, Position::Last)
            .unwrap();
        commit(&mut other, 1);
        let update = other.export_updates_since(&doc.version().unwrap()).unwrap();

        doc.put_person(&person(0x10, PersonKind::Human, "Ada"))
            .unwrap();
        assert!(matches!(
            doc.export_snapshot(),
            Err(StoreError::UncommittedWrites(_))
        ));
        assert!(matches!(
            doc.export_updates_since(&Version::empty()),
            Err(StoreError::UncommittedWrites(_))
        ));
        assert!(matches!(
            doc.import(&update),
            Err(StoreError::UncommittedWrites(_))
        ));
        assert!(matches!(
            doc.set_peer_id(PeerId::new(5)),
            Err(StoreError::UncommittedWrites(_))
        ));

        commit(&mut doc, 2);
        doc.import(&update).unwrap();
        assert!(doc.get_person(id(0x10)).unwrap().is_some());
        assert!(doc.get_node(node_id(1)).unwrap().is_some());
    }

    #[test]
    fn version_is_refused_with_writes_pending() {
        let mut doc = new_doc(1);
        let mut replica = fork(&mut doc, 2);

        // A version read while a command's writes are pending would already count them, so the
        // updates exported after the commit would be empty.
        replica
            .create_node(&project(1, "KEEL"), None, Position::Last)
            .unwrap();
        assert!(matches!(
            replica.version(),
            Err(StoreError::UncommittedWrites(_))
        ));

        let before = doc.version().unwrap();
        commit(&mut replica, 1);
        let update = replica.export_updates_since(&before).unwrap();
        assert!(doc.import(&update).unwrap().changed);
        assert!(doc.get_node(node_id(1)).unwrap().is_some());
        assert_eq!(doc.version().unwrap(), replica.version().unwrap());
    }

    #[test]
    fn version_bytes_are_equal_for_equal_versions_and_differ_with_every_change() {
        let mut doc = new_doc(1);
        let empty = doc.version().unwrap().to_bytes();
        doc.create_node(&project(1, "KEEL"), None, Position::Last)
            .unwrap();
        commit(&mut doc, 1);
        let one = doc.version().unwrap().to_bytes();
        assert_ne!(empty, one);

        // The same version read twice, and the version of a replica that holds the same
        // changes, give the same bytes however the replica came by them.
        assert_eq!(one, doc.version().unwrap().to_bytes());
        let mut other = fork(&mut doc, 2);
        assert_eq!(one, other.version().unwrap().to_bytes());

        // A change by another peer, and a further change by the first, each give new bytes.
        other
            .create_node(&task(3, 1), Some(node_id(1)), Position::Last)
            .unwrap();
        commit(&mut other, 2);
        let two = other.version().unwrap().to_bytes();
        assert_ne!(one, two);
        sync(&mut doc, &mut other);
        assert_eq!(two, doc.version().unwrap().to_bytes());
        doc.create_node(&task(4, 2), Some(node_id(1)), Position::Last)
            .unwrap();
        commit(&mut doc, 3);
        let three = doc.version().unwrap().to_bytes();
        assert!(three != two && three != one);
    }

    #[test]
    fn workflow_members_merge_and_are_never_removed() {
        let mut base = new_doc(1);
        let mut workflow =
            default_workflow_template(id::<WorkflowId>(0x20), &SeededIdSource::new(5), audit());
        base.put_workflow(&workflow).unwrap();
        commit(&mut base, 1);
        let mut a = fork(&mut base, 11);
        let mut b = fork(&mut base, 12);

        // A renames a status, B adds one; neither write loses the other.
        workflow.statuses[0].name = "Backlog".to_owned();
        a.put_workflow(&workflow).unwrap();
        commit(&mut a, 2);
        let mut with_review = workflow.clone();
        with_review.statuses[0].name = "To do".to_owned();
        let mut review = with_review.statuses[1].clone();
        review.id = id(0x99);
        review.name = "Review".to_owned();
        review.rank = Rank::after(&with_review.statuses[1].rank);
        with_review.statuses.push(review);
        b.put_workflow(&with_review).unwrap();
        commit(&mut b, 3);
        sync(&mut a, &mut b);

        assert_eq!(a.canonical_export(), b.canonical_export());
        let merged = a.get_workflow(id(0x20)).unwrap().unwrap();
        assert_eq!(merged.statuses.len(), 4);
        assert!(merged.statuses.iter().any(|s| s.name == "Review"));
        let renamed = workflow.statuses[0].id;
        assert_eq!(
            merged
                .statuses
                .iter()
                .find(|s| s.id == renamed)
                .map(|s| s.name.as_str()),
            Some("Backlog"),
            "A's rename of the first status survives B's concurrent write"
        );

        // A workflow written without a member the document holds does not remove it.
        let mut fewer = merged.clone();
        fewer.statuses.pop();
        a.put_workflow(&fewer).unwrap();
        assert_eq!(a.get_workflow(id(0x20)).unwrap().unwrap().statuses.len(), 4);
    }

    #[test]
    fn a_merge_can_produce_states_validation_refuses_and_they_still_read() {
        // Two live statuses with one name and one rank, from concurrent adds (ARCHITECTURE.md
        // section 4.1).
        let mut base = new_doc(1);
        let workflow =
            default_workflow_template(id::<WorkflowId>(0x20), &SeededIdSource::new(5), audit());
        base.put_workflow(&workflow).unwrap();
        commit(&mut base, 1);
        let mut a = fork(&mut base, 11);
        let mut b = fork(&mut base, 12);
        for (doc, n, status_id) in [(&mut a, 2, 0x91), (&mut b, 3, 0x92)] {
            let mut with_extra = workflow.clone();
            let mut extra = with_extra.statuses[0].clone();
            extra.id = id(status_id);
            extra.name = "Review".to_owned();
            extra.rank = Rank::after(&with_extra.statuses[2].rank);
            with_extra.statuses.push(extra);
            doc.put_workflow(&with_extra).unwrap();
            commit(doc, n);
        }
        sync(&mut a, &mut b);
        let merged = a.get_workflow(id(0x20)).unwrap().unwrap();
        assert_eq!(merged, b.get_workflow(id(0x20)).unwrap().unwrap());
        assert!(
            merged.validate().is_err(),
            "the duplicate name is a state validation refuses"
        );
        let ids: Vec<_> = merged.statuses.iter().map(|s| s.id).collect();
        assert_eq!(
            &ids[3..],
            [id(0x91), id(0x92)],
            "equal ranks are ordered by status ID"
        );
    }

    #[test]
    fn a_malformed_row_is_left_out_of_listings_reported_and_an_error_when_asked_for() {
        let raw = loro::LoroDoc::new();
        let meta = raw.get_map("meta");
        meta.insert("schema_version", 1_i64).unwrap();
        meta.insert(
            "workspace_id",
            id::<keel_domain::WorkspaceId>(1).to_string(),
        )
        .unwrap();
        let people = raw.get_map("people");
        let row = people
            .insert_container(&id::<PersonId>(5).to_string(), loro::LoroMap::new())
            .unwrap();
        row.insert("kind", "robot").unwrap();
        let tree = raw.get_tree("tree");
        tree.enable_fractional_index(0);
        let untitled = tree.create(None).unwrap();
        tree.get_meta(untitled)
            .unwrap()
            .insert("title", "no id")
            .unwrap();
        raw.commit();
        let snapshot = raw.export(loro::ExportMode::Snapshot).unwrap();

        let doc = WorkspaceDoc::from_snapshot(&snapshot).unwrap();
        assert_eq!(doc.people().unwrap(), []);
        assert!(doc.get_person(id(5)).is_err());
        assert_eq!(doc.nodes().unwrap(), []);
        let reported: Vec<(&str, String)> = doc
            .unreadable()
            .into_iter()
            .map(|row| (row.entity, row.id))
            .collect();
        assert_eq!(
            reported,
            [
                ("person", id::<PersonId>(5).to_string()),
                ("node", format!("{}@{}", untitled.peer, untitled.counter)),
            ]
        );
        // Rows that are not there are not errors.
        assert_eq!(doc.get_person(id(6)).unwrap(), None);
        assert_eq!(doc.peers().unwrap(), []);
        assert_eq!(doc.workflows().unwrap(), []);
        assert_eq!(doc.fields().unwrap(), []);
    }
}
