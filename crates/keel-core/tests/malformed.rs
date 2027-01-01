//! Updates whose values or containers do not have the shape Keel writes (ARCHITECTURE.md
//! section 4.1): an import refuses structure nested deeper than Keel writes before anything is
//! logged, and applies every other shape, which every reader skips and reports. The core keeps
//! opening, answering queries, running commands on the other entities and keeping its index equal
//! to a rebuild.
//!
//! Every test works in a temporary directory it creates and removes.

#![allow(clippy::too_many_lines)]

mod common;

mod malformed {
    use std::collections::{BTreeMap, BTreeSet};
    use std::path::PathBuf;

    use keel_core::{
        Client, ColumnKey, Command, Core, DEFAULT_PAGE_LIMIT, ExportScope, Filter, ItemQuery,
        KeelError, NodeId, NodeKind, Page, PersonKind, Query, QueryResult, SearchQuery,
        ValidationError, Version, ViewKind, ViewScope, WorkflowId,
    };
    use keel_store::test_support::{ForeignEdit, ForeignPlace, ForeignValue, foreign_update};
    use keel_store::{PeerPolicy, Store};

    use crate::common::{
        TempDir, author, config, copy_dir, create, create_item, create_person, create_project,
        get_item, make, person_id, project_id, projects, retitle,
    };

    /// A field key no field of the fixture has.
    const SPARE: &str = "01890000-0000-7000-8000-000000000001";

    struct Fixture {
        tmp: TempDir,
        dir: PathBuf,
        core: Core,
        keel: NodeId,
        side: NodeId,
        task: NodeId,
        sub: NodeId,
        second: NodeId,
        other: NodeId,
        grace: keel_core::PersonId,
        flow: WorkflowId,
        flowing: NodeId,
        flowing_task: NodeId,
        note: keel_core::FieldId,
        next_peer: u64,
        made: u8,
    }

    fn run(core: &mut Core, command: Command) -> keel_core::Executed {
        core.execute(&author(1), command).unwrap()
    }

    /// Two projects with items, a second workflow with a project that follows it, a custom field
    /// with a value, a second person, a saved view and a dependency.
    fn fixture() -> Fixture {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut core = create(&dir);
        run(&mut core, create_project("Keel", "KEEL"));
        run(&mut core, create_project("Side", "SIDE"));
        let keel = project_id(&core, "KEEL");
        let side = project_id(&core, "SIDE");
        run(
            &mut core,
            Command::CreateWorkflow {
                name: "Flow".to_owned(),
                statuses: [
                    ("Open", keel_core::StatusCategory::Todo),
                    ("Shut", keel_core::StatusCategory::Done),
                ]
                .map(|(name, category)| keel_core::NewStatus {
                    name: name.to_owned(),
                    category,
                    color: "#888888".to_owned(),
                })
                .to_vec(),
            },
        );
        let flow = match core
            .query(&Query::ListWorkflows {
                include_deleted: false,
            })
            .unwrap()
        {
            QueryResult::Workflows(found) => {
                found.iter().find(|flow| flow.name == "Flow").unwrap().id
            }
            other => panic!("not workflows: {other:?}"),
        };
        run(
            &mut core,
            Command::CreateProject {
                name: "Flowing".to_owned(),
                key_prefix: "FLOW".to_owned(),
                workflow: Some(flow),
            },
        );
        let flowing = project_id(&core, "FLOW");
        let flowing_task = make(&mut core, NodeKind::Task, flowing, "Flowing task");
        let task = make(&mut core, NodeKind::Task, keel, "Draft the zebra");
        let sub = make(&mut core, NodeKind::Subtask, task, "Below the draft");
        let second = make(&mut core, NodeKind::Task, keel, "Second");
        let other = make(&mut core, NodeKind::Task, side, "Elsewhere");
        run(
            &mut core,
            Command::CreateField {
                name: "Note".to_owned(),
                field_type: keel_core::FieldType::Text,
                options: Vec::new(),
            },
        );
        let note = match core
            .query(&Query::ListFields {
                project: None,
                include_deleted: false,
            })
            .unwrap()
        {
            QueryResult::Fields(found) => found[0].id,
            other => panic!("not fields: {other:?}"),
        };
        run(
            &mut core,
            Command::EnableFieldForProject {
                field: note,
                project: keel,
            },
        );
        for item in [task, second] {
            run(
                &mut core,
                Command::SetFieldValue {
                    item,
                    field: note,
                    value: Some(serde_json::json!("noted")),
                },
            );
        }
        run(&mut core, create_person(PersonKind::Human, "Grace"));
        let grace = person_id(&core, "Grace");
        for id in [task, flowing_task] {
            run(
                &mut core,
                Command::SetAssignees {
                    id,
                    persons: BTreeSet::from([grace]),
                },
            );
        }
        run(
            &mut core,
            Command::CreateView {
                name: "All".to_owned(),
                kind: ViewKind::List,
                scope: ViewScope::Workspace,
                filter: Filter::default(),
                sort: Vec::new(),
                group_by: None,
                columns: vec![ColumnKey::Status],
            },
        );
        run(
            &mut core,
            Command::AddDependency {
                from: task,
                to: second,
            },
        );
        Fixture {
            tmp,
            dir,
            core,
            keel,
            side,
            task,
            sub,
            second,
            other,
            grace,
            flow,
            flowing,
            flowing_task,
            note,
            next_peer: 0xF00D_0000,
            made: 0,
        }
    }

    /// What a peer outside the workspace would send after reading all that `core` holds.
    fn update(core: &mut Core, peer: u64, edit: ForeignEdit) -> Vec<u8> {
        let full = core.export_updates_since(&Version::empty()).unwrap();
        foreign_update(&full, peer, edit, None).unwrap()
    }

    impl Fixture {
        fn blob(&mut self, edit: ForeignEdit) -> Vec<u8> {
            self.next_peer += 1;
            update(&mut self.core, self.next_peer, edit)
        }

        /// Imports `edit` as written by `peer`, whose ID places its tree nodes before or after
        /// the workspace's own in tree order.
        fn import_as(&mut self, peer: u64, edit: ForeignEdit) {
            let blob = update(&mut self.core, peer, edit);
            assert!(self.core.import_updates(&blob).unwrap().changed, "{edit:?}");
        }

        fn import(&mut self, edit: ForeignEdit) {
            let blob = self.blob(edit);
            let imported = self
                .core
                .import_updates(&blob)
                .unwrap_or_else(|error| panic!("{edit:?}: {error}"));
            assert!(imported.changed, "{edit:?}");
        }

        fn reopen(self) -> Self {
            let Self { core, dir, .. } = self;
            drop(core);
            let core = Core::open(&dir, config(1, 900)).unwrap();
            Self { dir, core, ..self }
        }
    }

    fn reported(core: &Core) -> BTreeSet<(String, String)> {
        core.unreadable_rows()
            .unwrap()
            .into_iter()
            .map(|row| {
                assert_ne!(row.reason, "");
                (row.entity.to_owned(), row.id)
            })
            .collect()
    }

    fn row(entity: &str, id: &dyn std::fmt::Display) -> (String, String) {
        (entity.to_owned(), id.to_string())
    }

    /// Every read a client makes answers, and the index is the one a rebuild gives.
    fn assert_reads(core: &Core, side: NodeId, what: &str) {
        let page = Page {
            limit: DEFAULT_PAGE_LIMIT,
            offset: 0,
        };
        let queries = [
            Query::Workspace,
            Query::Peers,
            Query::ListPeople {
                include_deleted: true,
            },
            Query::ListWorkflows {
                include_deleted: true,
            },
            Query::ListFields {
                project: None,
                include_deleted: true,
            },
            Query::ListProjects {
                include_deleted: false,
            },
            Query::ListProjects {
                include_deleted: true,
            },
            Query::ListChildren {
                parent: side,
                include_deleted: false,
            },
            Query::ListViews {
                scope: None,
                include_deleted: true,
            },
            Query::ListDependencies {
                project: side,
                include_deleted: true,
            },
            Query::Items(ItemQuery::default()),
            Query::Search(SearchQuery {
                text: "zebra".to_owned(),
                ..SearchQuery::default()
            }),
            Query::Activity { since: None, page },
            Query::Markers { nodes: None },
        ];
        for query in queries {
            core.query(&query)
                .unwrap_or_else(|error| panic!("{what}: {query:?}: {error}"));
        }
        for project in projects(core, true) {
            for query in [
                Query::ListChildren {
                    parent: project.id,
                    include_deleted: true,
                },
                Query::ListDependencies {
                    project: project.id,
                    include_deleted: false,
                },
            ] {
                core.query(&query)
                    .unwrap_or_else(|error| panic!("{what}: {query:?}: {error}"));
            }
        }
        for include_deleted in [false, true] {
            core.export_json(ExportScope {
                project: None,
                include_deleted,
            })
            .unwrap_or_else(|error| panic!("{what}: export: {error}"));
        }
        assert!(core.index_is_current(), "{what}: the index is stale");
        assert_eq!(
            core.index_dump().unwrap().unwrap(),
            core.rebuilt_index_dump().unwrap(),
            "{what}: the index differs from a rebuild"
        );
    }

    /// The reads above, and commands on entities the foreign edit did not touch.
    fn assert_works(fixture: &mut Fixture, what: &str) {
        assert_reads(&fixture.core, fixture.side, what);
        let (side, other) = (fixture.side, fixture.other);
        fixture.made += 1;
        let prefix: String = ['A', 'F', 'T', char::from(b'A' + fixture.made)]
            .iter()
            .collect();
        for command in [
            retitle(other, what),
            create_item(NodeKind::Task, side, "Made after"),
            create_project(&format!("After {}", fixture.made), &prefix),
        ] {
            fixture
                .core
                .execute(&author(1), command.clone())
                .unwrap_or_else(|error| panic!("{what}: {command:?}: {error}"));
        }
        assert_reads(&fixture.core, side, what);
    }

    fn shown(core: &Core, id: NodeId) -> bool {
        get_item(core, id, true).is_some()
    }

    #[derive(Debug, Clone, Copy)]
    enum Lost {
        Task,
        Keel,
        Flow,
        Note,
        Grace,
        Row(&'static str, &'static str),
        Meta,
    }

    /// The name of the ID type of an entity kind.
    fn id_type(kind: &str) -> &'static str {
        match kind {
            "workflow" => "WorkflowId",
            "field" => "FieldId",
            _ => "PersonId",
        }
    }

    fn put(place: ForeignPlace, path: &'static [&'static str], value: ForeignValue) -> ForeignEdit {
        ForeignEdit::Put { place, path, value }
    }

    /// Applies the edit `edit` builds and checks what is skipped, what is reported and that
    /// everything else works, before and after a reopen.
    fn skips(edit: impl Fn(&Fixture) -> ForeignEdit, lost: Lost) {
        let mut fixture = fixture();
        let edit = edit(&fixture);
        let what = format!("{edit:?}");
        fixture.import(edit);
        let expected = match lost {
            Lost::Task => row("node", &fixture.task),
            Lost::Keel => row("node", &fixture.keel),
            Lost::Flow => row("workflow", &fixture.flow),
            Lost::Note => row("field", &fixture.note),
            Lost::Grace => row("person", &fixture.grace),
            Lost::Row(entity, id) => row(entity, &id),
            Lost::Meta => row("workspace", &"meta"),
        };
        let check = |fixture: &Fixture, what: &str| {
            let found = reported(&fixture.core);
            assert_eq!(found, BTreeSet::from([expected.clone()]), "{what}");
            assert_eq!(
                shown(&fixture.core, fixture.task),
                !matches!(lost, Lost::Task | Lost::Keel),
                "{what}: the task"
            );
            assert_eq!(
                shown(&fixture.core, fixture.sub),
                !matches!(lost, Lost::Task | Lost::Keel),
                "{what}: what hangs below the task"
            );
            assert!(shown(&fixture.core, fixture.other), "{what}");
            assert!(shown(&fixture.core, fixture.flowing_task), "{what}");
            let listed = |query| format!("{:?}", fixture.core.query(&query).unwrap());
            for (kind, query, id) in [
                (
                    "workflow",
                    Query::ListWorkflows {
                        include_deleted: true,
                    },
                    fixture.flow.to_string(),
                ),
                (
                    "field",
                    Query::ListFields {
                        project: None,
                        include_deleted: true,
                    },
                    fixture.note.to_string(),
                ),
                (
                    "person",
                    Query::ListPeople {
                        include_deleted: true,
                    },
                    fixture.grace.to_string(),
                ),
            ] {
                // The listing names the entity by the debug form of its ID.
                let named = listed(query)
                    .split(&format!("{kind_id}({id})", kind_id = id_type(kind)))
                    .count()
                    > 1;
                assert_eq!(
                    named,
                    expected != row(kind, &id),
                    "{what}: {kind} in its listing"
                );
            }
        };
        check(&fixture, &what);
        // Items that depend on what is skipped (its value, their assignee, their workflow) can
        // still be edited, and an item can be added where the skipped field was enabled.
        run(&mut fixture.core, retitle(fixture.flowing_task, "Edited"));
        if shown(&fixture.core, fixture.task) {
            run(&mut fixture.core, retitle(fixture.task, "Draft the zebra"));
            let keel = fixture.keel;
            make(&mut fixture.core, NodeKind::Task, keel, "New in Keel");
        }
        assert_works(&mut fixture, &what);
        let mut fixture = fixture.reopen();
        check(&fixture, &what);
        assert_reads(&fixture.core, fixture.side, &what);
        assert!(
            fixture
                .core
                .query(&Query::GetProject {
                    id: fixture.flowing
                })
                .is_ok()
        );
        run(
            &mut fixture.core,
            retitle(fixture.other, "after the reopen"),
        );
        assert_reads(&fixture.core, fixture.side, &what);
    }

    #[test]
    fn a_node_property_of_the_wrong_shape_hides_the_node_and_what_hangs_below_it() {
        for (path, value) in [
            (&["title"] as &[_], ForeignValue::Map),
            (&["title"], ForeignValue::Number(1)),
            (&["fields"], ForeignValue::List),
            (&["assignee_ids"], ForeignValue::List),
            (&["key_aliases"], ForeignValue::Text("x")),
            (&["attachments"], ForeignValue::Map),
            (&["description"], ForeignValue::Text("not a text container")),
            (&["deleted_with"], ForeignValue::Map),
            (&["workflow_id"], ForeignValue::List),
        ] {
            skips(|f| put(ForeignPlace::Node(f.task), path, value), Lost::Task);
        }
    }

    #[test]
    fn a_container_as_a_custom_value_hides_the_node() {
        skips(
            |f| {
                put(
                    ForeignPlace::Node(f.task),
                    &["fields", SPARE],
                    ForeignValue::Map,
                )
            },
            Lost::Task,
        );
    }

    #[test]
    fn a_node_without_a_key_it_cannot_do_without_is_hidden() {
        for key in ["rank", "kind", "title", "key", "created_at"] {
            skips(
                |f| ForeignEdit::Remove {
                    place: ForeignPlace::Node(f.task),
                    key,
                },
                Lost::Task,
            );
        }
    }

    /// Read as absent, this list would be "no field enabled".
    #[test]
    fn a_container_under_field_ids_is_never_no_field_enabled() {
        for value in [ForeignValue::Map, ForeignValue::List] {
            skips(
                |f| put(ForeignPlace::Node(f.keel), &["field_ids"], value),
                Lost::Keel,
            );
        }
    }

    /// A field's first entry is compared with the list `field_ids`, which the commit that writes
    /// the entry need not hold. A list longer than history reads of one value is not compared,
    /// however many commits ask, and the project reads as before.
    #[test]
    fn history_does_not_compare_first_entries_with_a_very_long_field_list() {
        const ENTRIES: [&[&str]; 4] = [
            &["field_states", "01890000-0000-7000-8000-000000000001"],
            &["field_states", "01890000-0000-7000-8000-000000000002"],
            &["field_states", "01890000-0000-7000-8000-000000000003"],
            &["field_states", "01890000-0000-7000-8000-000000000004"],
        ];
        let mut fixture = fixture();
        let project = ForeignPlace::Node(fixture.keel);
        fixture.import(put(project, &["field_ids"], ForeignValue::FieldIds(5_000)));
        for entry in ENTRIES {
            fixture.import(put(project, entry, ForeignValue::Text("80")));
        }
        let not_compared = |core: &Core| {
            let page = Page {
                limit: DEFAULT_PAGE_LIMIT,
                offset: 0,
            };
            let QueryResult::History(history) =
                core.query(&Query::Activity { since: None, page }).unwrap()
            else {
                panic!("not history");
            };
            history
                .entries
                .iter()
                .flat_map(|entry| &entry.changes)
                .filter(|change| change.new.to_string().contains("the list field_ids"))
                .count()
        };
        assert_eq!(not_compared(&fixture.core), ENTRIES.len());
        assert_works(&mut fixture, "a very long field list");
        let fixture = fixture.reopen();
        assert_eq!(not_compared(&fixture.core), ENTRIES.len());
        assert!(reported(&fixture.core).is_empty());
        assert_reads(&fixture.core, fixture.side, "after the reopen");
    }

    /// Read as absent, this list would be "every transition allowed".
    #[test]
    fn a_container_under_transitions_is_never_every_transition_allowed() {
        for value in [ForeignValue::Map, ForeignValue::List] {
            skips(
                |f| put(ForeignPlace::Workflow(f.flow), &["transitions"], value),
                Lost::Flow,
            );
        }
    }

    #[test]
    fn a_row_with_a_property_of_the_wrong_shape_is_skipped() {
        for (path, value) in [
            (&["statuses"] as &[_], ForeignValue::List),
            (&["name"], ForeignValue::Number(1)),
        ] {
            skips(
                |f| put(ForeignPlace::Workflow(f.flow), path, value),
                Lost::Flow,
            );
        }
        for (path, value) in [
            (&["options"] as &[_], ForeignValue::List),
            (&["required"], ForeignValue::Map),
            (&["type"], ForeignValue::Text("colour")),
        ] {
            skips(
                |f| put(ForeignPlace::Field(f.note), path, value),
                Lost::Note,
            );
        }
        skips(
            |f| {
                put(
                    ForeignPlace::Person(f.grace),
                    &["display_name"],
                    ForeignValue::Map,
                )
            },
            Lost::Grace,
        );
    }

    #[test]
    fn a_row_that_is_not_a_map_is_skipped() {
        skips(
            |f| put(ForeignPlace::Person(f.grace), &[], ForeignValue::List),
            Lost::Grace,
        );
        skips(
            |f| put(ForeignPlace::Workflow(f.flow), &[], ForeignValue::Text("x")),
            Lost::Flow,
        );
        skips(
            |f| put(ForeignPlace::Field(f.note), &[], ForeignValue::List),
            Lost::Note,
        );
        for (root, entity, key) in [
            ("views", "view", SPARE),
            ("dependencies", "dependency", SPARE),
            ("people", "person", "not-an-id"),
            ("workflows", "workflow", "not-an-id"),
        ] {
            skips(
                |_| put(ForeignPlace::Row(root, key), &[], ForeignValue::List),
                Lost::Row(entity, key),
            );
        }
    }

    #[test]
    fn a_name_of_the_wrong_shape_reads_as_empty_and_a_rename_writes_it_again() {
        for value in [ForeignValue::Map, ForeignValue::Number(7)] {
            skips(|_| put(ForeignPlace::Meta, &["name"], value), Lost::Meta);
        }
        let mut fixture = fixture();
        fixture.import(put(ForeignPlace::Meta, &["name"], ForeignValue::Map));
        let name = |core: &Core| match core.query(&Query::Workspace).unwrap() {
            QueryResult::Workspace(Some(workspace)) => workspace.name,
            other => panic!("no workspace: {other:?}"),
        };
        assert_eq!(name(&fixture.core), "");
        run(
            &mut fixture.core,
            Command::RenameWorkspace {
                name: "Home again".to_owned(),
            },
        );
        assert_eq!(name(&fixture.core), "Home again");
        assert_eq!(reported(&fixture.core), BTreeSet::new());
    }

    /// The command after the import writes this process's peer row when it has none.
    #[test]
    fn a_peer_row_of_this_process_that_is_not_a_map_does_not_block_commands() {
        let mut fixture = fixture();
        let own = match fixture.core.query(&Query::Peers).unwrap() {
            QueryResult::Peers(peers) => peers[0].peer,
            other => panic!("not peers: {other:?}"),
        };
        for (path, value) in [
            (&[] as &[_], ForeignValue::List),
            (&[], ForeignValue::Text("x")),
        ] {
            let text: &'static str = Box::leak(own.to_string().into_boxed_str());
            fixture.import(put(ForeignPlace::Row("peers", text), path, value));
            assert_eq!(reported(&fixture.core), BTreeSet::from([row("peer", &own)]));
            assert_works(&mut fixture, "a broken peer row");
            fixture = fixture.reopen();
            run(&mut fixture.core, retitle(fixture.other, "by this process"));
        }
    }

    #[test]
    fn a_tree_node_without_keys_is_skipped() {
        for under_project in [false, true] {
            let mut fixture = fixture();
            let parent = under_project.then_some(fixture.keel);
            fixture.import(ForeignEdit::BareNode(parent));
            let found = reported(&fixture.core);
            assert_eq!(found.len(), 1, "{found:?}");
            assert_eq!(found.iter().next().unwrap().0, "node");
            assert!(shown(&fixture.core, fixture.sub));
            assert_works(&mut fixture, "a bare node");
            // A sibling goes after the skipped node without trouble, and can be moved.
            let keel = fixture.keel;
            let made = make(&mut fixture.core, NodeKind::Task, keel, "Beside it");
            run(
                &mut fixture.core,
                Command::MoveItem {
                    id: made,
                    new_parent: keel,
                    place: keel_core::Place::First,
                },
            );
            assert_reads(
                &fixture.core,
                fixture.side,
                "after moving beside a bare node",
            );
            let fixture = fixture.reopen();
            assert_eq!(reported(&fixture.core).len(), 1);
            assert_reads(&fixture.core, fixture.side, "a bare node after a reopen");
        }
    }

    fn titles(core: &Core, parent: NodeId) -> Vec<String> {
        crate::common::children(core, parent, true)
            .into_iter()
            .map(|node| node.title)
            .collect()
    }

    /// The node with the lower tree ID is the one every read answers with.
    #[test]
    fn of_two_nodes_with_one_id_the_first_in_tree_order_is_read() {
        // A foreign commit gives a later task the ID of an earlier one.
        let mut first = fixture();
        let (task, second, keel) = (first.task, first.second, first.keel);
        first.import(ForeignEdit::SetNodeId {
            node: second,
            to: task,
        });
        assert_eq!(reported(&first.core), BTreeSet::from([row("node", &task)]));
        assert_eq!(
            get_item(&first.core, task, false).unwrap().node.title,
            "Draft the zebra"
        );
        assert_eq!(titles(&first.core, keel), ["Draft the zebra"]);
        assert!(!shown(&first.core, second));
        assert_works(&mut first, "a node given another's ID");
        assert_eq!(titles(&first.core, keel), ["Draft the zebra"]);
        let first = first.reopen();
        assert_eq!(titles(&first.core, keel), ["Draft the zebra"]);
        assert_reads(&first.core, first.side, "after a reopen");

        // A foreign commit creates a node with the ID of an item, or of a project. A peer with
        // a high ID puts it after the workspace's own node in tree order, one with a low ID
        // before it: the copy is read then, and what hung below the original is not.
        for (peer, original_first) in [(0xFFFF_FFFF_FFFF_F000, true), (0xF00D, false)] {
            for of_project in [false, true] {
                let mut fixture = fixture();
                let (keel, task, sub) = (fixture.keel, fixture.task, fixture.sub);
                let node = if of_project { keel } else { task };
                fixture.import_as(peer, ForeignEdit::CopyNode(node));
                let what = format!("a copy of {node} by peer {peer}");
                assert_eq!(
                    reported(&fixture.core),
                    BTreeSet::from([row("node", &node)])
                );
                assert_eq!(shown(&fixture.core, sub), original_first, "{what}");
                let mut below = titles(&fixture.core, keel);
                below.sort();
                if original_first || !of_project {
                    assert_eq!(below, ["Draft the zebra", "Second"], "{what}");
                } else {
                    assert_eq!(below, Vec::<String>::new(), "{what}");
                }
                assert_eq!(projects(&fixture.core, true).len(), 3, "{what}");
                assert_works(&mut fixture, "a copied node");
                let fixture = fixture.reopen();
                assert_eq!(shown(&fixture.core, sub), original_first, "{what}");
                assert_reads(&fixture.core, fixture.side, &what);
            }
        }
    }

    #[test]
    fn a_later_update_that_repairs_a_row_brings_it_back() {
        let mut fixture = fixture();
        let (task, sub, note, flow) = (fixture.task, fixture.sub, fixture.note, fixture.flow);
        let steps = [
            (ForeignPlace::Node(task), "title", ForeignValue::Number(1)),
            (ForeignPlace::Field(note), "name", ForeignValue::Number(1)),
            (
                ForeignPlace::Workflow(flow),
                "name",
                ForeignValue::Number(1),
            ),
        ];
        for (place, key, broken) in steps {
            let path: &'static [&'static str] = Box::leak(Box::new([key]));
            fixture.import(put(place, path, broken));
            assert_eq!(reported(&fixture.core).len(), 1);
            assert_reads(&fixture.core, fixture.side, "broken");
            fixture.import(put(place, path, ForeignValue::Text("Back")));
            assert_eq!(reported(&fixture.core), BTreeSet::new());
            assert!(shown(&fixture.core, task) && shown(&fixture.core, sub));
            assert_works(&mut fixture, "repaired");
        }
    }

    #[test]
    fn an_agent_whose_person_row_cannot_be_read_can_still_write() {
        let tmp = TempDir::new();
        let data = tmp.path("data");
        let dir = data.join("workspaces").join("home");
        let mut core = create(&dir);
        run(&mut core, create_project("Side", "SIDE"));
        let side = project_id(&core, "SIDE");
        drop(core);
        let summary = keel_core::list_workspaces(&data).unwrap().remove(0);
        let identity = keel_core::AgentIdentity::new("Claude", Client::Mcp).unwrap();
        let open =
            |seed| Core::open_as_agent_with(&summary, &identity, |_| config(1, seed)).unwrap();
        let mut agent = open(910);
        let author = agent.author();
        agent
            .execute(&author, create_item(NodeKind::Task, side, "First"))
            .unwrap();
        for (seed, value) in [(911, ForeignValue::Map), (912, ForeignValue::Number(1))] {
            let blob = update(
                &mut agent,
                0xF00D,
                put(
                    ForeignPlace::Person(author.person),
                    &["display_name"],
                    value,
                ),
            );
            agent.import_updates(&blob).unwrap();
            assert_eq!(
                reported(&agent),
                BTreeSet::from([row("person", &author.person)])
            );
            agent
                .execute(&author, create_item(NodeKind::Task, side, "Another"))
                .unwrap();
            drop(agent);
            agent = open(seed);
        }
        assert_reads(&agent, side, "an agent without a readable person");
    }

    /// The index catches up with a subtree, a field and a workflow that stop being read and are
    /// read again, without the history naming what depends on them.
    #[test]
    fn a_replica_that_catches_up_on_a_repair_equals_a_rebuild() {
        let mut fixture = fixture();
        let replica_dir = fixture.tmp.path("replica");
        copy_dir(&fixture.dir, &replica_dir);
        let (keel, note, side) = (fixture.keel, fixture.note, fixture.side);
        for (place, key, broken) in [
            (ForeignPlace::Node(keel), "title", ForeignValue::Number(1)),
            (ForeignPlace::Field(note), "name", ForeignValue::Number(1)),
        ] {
            let path: &'static [&'static str] = Box::leak(Box::new([key]));
            for value in [broken, ForeignValue::Text("Back")] {
                fixture.import(put(place, path, value));
                assert_reads(&fixture.core, side, "origin");
                // The replica takes the change in at its next open and brings its index up to
                // date from what the file recorded.
                let mut replica = Core::open(&replica_dir, config(2, 920)).unwrap();
                let since = replica.version().unwrap();
                let blob = fixture.core.export_updates_since(&since).unwrap();
                replica.import_updates(&blob).unwrap();
                assert_reads(&replica, side, "replica");
                assert_eq!(reported(&replica), reported(&fixture.core));
            }
        }
        assert_eq!(reported(&fixture.core), BTreeSet::new());
    }

    fn folder_version(core: &Core) -> Version {
        core.version().unwrap()
    }

    fn refused(edit: impl Fn(&Fixture) -> ForeignEdit) {
        assert_refused(fixture(), edit);
    }

    /// [`refused`] on a workspace that has taken in `first`.
    fn refused_after(first: ForeignEdit, edit: impl Fn(&Fixture) -> ForeignEdit) {
        let mut fixture = fixture();
        fixture.import(first);
        assert_refused(fixture, edit);
    }

    fn assert_refused(mut fixture: Fixture, edit: impl Fn(&Fixture) -> ForeignEdit) {
        let edit = edit(&fixture);
        let blob = fixture.blob(edit);
        let before = folder_version(&fixture.core);
        let error = fixture.core.import_updates(&blob).unwrap_err();
        assert!(
            matches!(
                &error,
                KeelError::Validation(ValidationError::InvalidUpdates(_))
            ),
            "{edit:?}: {error:?}"
        );
        assert!(folder_version(&fixture.core) == before, "{edit:?}");
        let mut fixture = fixture.reopen();
        assert!(
            folder_version(&fixture.core) == before,
            "{edit:?}: nothing was logged"
        );
        assert_eq!(reported(&fixture.core), BTreeSet::new());
        assert_works(&mut fixture, "after a refused import");
    }

    #[test]
    fn a_value_nested_deeper_than_keel_writes_is_refused_before_anything_is_logged() {
        for depth in [16, 100_000] {
            refused(|f| {
                put(
                    ForeignPlace::Node(f.task),
                    &["fields", SPARE],
                    ForeignValue::DeepList(depth),
                )
            });
            refused(|f| {
                put(
                    ForeignPlace::Node(f.task),
                    &["title"],
                    ForeignValue::DeepList(depth),
                )
            });
            refused(|_| ForeignEdit::DeepValue(depth));
        }
        let mut fixture = fixture();
        fixture.import(ForeignEdit::DeepValue(15));
        assert_works(&mut fixture, "a value at the limit");
    }

    #[test]
    fn containers_nested_deeper_than_keel_writes_are_refused_even_when_removed_again() {
        for depth in [16, 100_000] {
            refused(|_| ForeignEdit::DeepContainers(depth));
            refused(|_| ForeignEdit::RemovedDeepContainers(depth));
        }
        // A container created by an earlier update keeps its depth: one more level below the
        // deepest of those at the limit is refused.
        refused_after(ForeignEdit::DeepContainers(15), |_| {
            put(
                ForeignPlace::Meta,
                &[
                    "k", "k", "k", "k", "k", "k", "k", "k", "k", "k", "k", "k", "k", "k", "k",
                    "below",
                ],
                ForeignValue::Map,
            )
        });
        let mut fixture = fixture();
        fixture.import(ForeignEdit::DeepContainers(15));
        assert_works(&mut fixture, "containers at the limit");
        fixture.import(ForeignEdit::RemovedDeepContainers(15));
        assert_works(&mut fixture, "containers at the limit, removed");
    }

    #[test]
    fn an_update_that_leaves_the_workspace_or_its_version_unreadable_is_refused() {
        for (key, value) in [
            ("workspace_id", ForeignValue::Map),
            ("workspace_id", ForeignValue::Text("nobody")),
            ("schema_version", ForeignValue::List),
            ("schema_versions", ForeignValue::List),
        ] {
            let path: &'static [&'static str] = Box::leak(Box::new([key]));
            refused(|_| put(ForeignPlace::Meta, path, value));
        }
    }

    /// Logs hold what was taken in before, whatever its shape: no reader recurses on it.
    #[test]
    fn a_workspace_whose_log_holds_deep_structure_opens_and_skips_it() {
        for (edit, lost) in [("value", true), ("title", true), ("containers", false)] {
            let mut fixture = fixture();
            let task = fixture.task;
            let blob = fixture.blob(match edit {
                "value" => put(
                    ForeignPlace::Node(task),
                    &["fields", SPARE],
                    ForeignValue::DeepList(100_000),
                ),
                "title" => put(
                    ForeignPlace::Node(task),
                    &["title"],
                    ForeignValue::DeepList(100_000),
                ),
                _ => ForeignEdit::DeepContainers(100_000),
            });
            let Fixture {
                tmp: _tmp,
                dir,
                core,
                side,
                ..
            } = fixture;
            drop(core);
            let mut store = Store::open(&dir, &PeerPolicy::new(author(1))).unwrap().0;
            store.import_updates(&blob).unwrap();
            drop(store);
            let core = Core::open(&dir, config(1, 901)).unwrap();
            assert_eq!(shown(&core, task), !lost, "{edit}");
            assert_reads(&core, side, edit);
            core.canonical_export().unwrap();
        }
    }

    /// A node that reads, in a place no read can answer, is left out like a row of the wrong
    /// shape, and a copy in such a place does not stand for the node it copies.
    #[test]
    fn a_node_no_read_can_place_is_left_out_and_everything_else_reads() {
        type Edit = fn(&Fixture) -> ForeignEdit;
        // The edit, the node it names, and whether what hangs below the task and below the
        // project is still read.
        let cases: [(Edit, bool, bool); 6] = [
            (
                |f| ForeignEdit::CopyNodeUnder {
                    node: f.task,
                    parent: None,
                },
                false,
                true,
            ),
            (|f| ForeignEdit::MoveNodeToTop(f.task), false, false),
            (
                |f| {
                    put(
                        ForeignPlace::Node(f.task),
                        &["kind"],
                        ForeignValue::Text("project"),
                    )
                },
                false,
                false,
            ),
            (
                |f| {
                    put(
                        ForeignPlace::Node(f.keel),
                        &["kind"],
                        ForeignValue::Text("task"),
                    )
                },
                true,
                false,
            ),
            (
                |f| ForeignEdit::CopyNodeUnder {
                    node: f.keel,
                    parent: Some(f.other),
                },
                true,
                true,
            ),
            (
                |f| ForeignEdit::CopyNodeUnder {
                    node: f.keel,
                    parent: Some(f.task),
                },
                true,
                true,
            ),
        ];
        // A low peer ID puts the foreign node before the workspace's own in tree order.
        for peer in [0xF00D, 0xFFFF_FFFF_FFFF_F000] {
            for (edit, of_project, below_is_read) in cases {
                let mut fixture = fixture();
                let edit = edit(&fixture);
                let what = format!("{edit:?} by peer {peer}");
                let node = if of_project {
                    fixture.keel
                } else {
                    fixture.task
                };
                fixture.import_as(peer, edit);
                let check = |fixture: &Fixture| {
                    assert_eq!(
                        reported(&fixture.core),
                        BTreeSet::from([row("node", &node)]),
                        "{what}"
                    );
                    assert_eq!(shown(&fixture.core, fixture.sub), below_is_read, "{what}");
                    assert!(shown(&fixture.core, fixture.other), "{what}");
                };
                check(&fixture);
                assert_works(&mut fixture, &what);
                let fixture = fixture.reopen();
                check(&fixture);
                assert_reads(&fixture.core, fixture.side, &what);
            }
        }
    }

    /// The ID of the node `at` places down a foreign chain.
    fn link(at: usize) -> NodeId {
        format!("01890000-0000-7000-9000-{at:012x}")
            .parse()
            .unwrap()
    }

    /// A chain of nodes far deeper than the hierarchy rules allow, written by another client.
    #[test]
    fn a_very_deep_chain_of_nodes_is_read_down_to_a_bounded_level() {
        let mut fixture = fixture();
        let other = fixture.other;
        fixture.import(ForeignEdit::NodeChain {
            below: other,
            length: 5_000,
        });
        // `other` lies one level below its project, so the chain's node `at` lies `at + 2`.
        let check = |fixture: &Fixture| {
            assert_eq!(
                reported(&fixture.core),
                BTreeSet::from([row("node", &link(63))])
            );
            assert!(shown(&fixture.core, link(62)) && !shown(&fixture.core, link(63)));
            for include_deleted in [false, true] {
                let export = fixture
                    .core
                    .export_json(ExportScope {
                        project: Some(fixture.side),
                        include_deleted,
                    })
                    .unwrap();
                let text = serde_json::to_string(&export).unwrap();
                let (mut depth, mut deepest) = (0_usize, 0_usize);
                for byte in text.bytes() {
                    match byte {
                        b'{' | b'[' => {
                            depth += 1;
                            deepest = deepest.max(depth);
                        }
                        b'}' | b']' => depth -= 1,
                        _ => {}
                    }
                }
                assert!(deepest < 100, "{deepest}");
                for at in 0..63 {
                    assert!(text.contains(&link(at).to_string()), "{at}");
                }
                assert!(!text.contains(&format!("\"id\":\"{}\",\"key\"", link(63))));
            }
            assert!(fixture.core.canonical_export().is_ok());
        };
        check(&fixture);
        assert_works(&mut fixture, "a deep chain");
        let fixture = fixture.reopen();
        check(&fixture);
        assert_reads(&fixture.core, fixture.side, "a deep chain after a reopen");
    }

    /// An import that moves a chain moves the level at which it stops being read, also for
    /// nodes the import does not name.
    #[test]
    fn a_move_that_changes_the_level_of_a_chain_keeps_the_index_equal_to_a_rebuild() {
        let mut fixture = fixture();
        let (task, sub, keel, side) = (fixture.task, fixture.sub, fixture.keel, fixture.side);
        fixture.import(ForeignEdit::NodeChain {
            below: task,
            length: 70,
        });
        let replica_dir = fixture.tmp.path("replica");
        copy_dir(&fixture.dir, &replica_dir);
        // Below the project the chain's head lies on level 1, below the subtask on level 3.
        for (parent, read) in [(keel, 64), (sub, 62), (task, 63)] {
            fixture.import(ForeignEdit::MoveNodeUnder {
                node: link(0),
                parent,
            });
            let mut replica = Core::open(&replica_dir, config(2, 930)).unwrap();
            let since = replica.version().unwrap();
            let blob = fixture.core.export_updates_since(&since).unwrap();
            replica.import_updates(&blob).unwrap();
            for core in [&fixture.core, &replica] {
                assert!(shown(core, link(read - 1)), "below {parent}");
                assert!(!shown(core, link(read)), "below {parent}");
                assert_reads(core, side, "a moved chain");
            }
        }
    }

    /// Commands never change which nodes are read, and what they accept they can undo.
    #[test]
    fn a_command_that_reaches_the_last_level_that_is_read_is_refused() {
        // The task lies on level 1, so a chain of 61 below it reaches level 62 and one level
        // more under an epic; one of 62 would reach level 64 there, and one of 70 is cut.
        for length in [61, 62, 70] {
            let mut fixture = fixture();
            let (task, keel, side) = (fixture.task, fixture.keel, fixture.side);
            let epic = make(&mut fixture.core, NodeKind::Epic, keel, "Epic");
            fixture.import(ForeignEdit::NodeChain {
                below: task,
                length,
            });
            let before = reported(&fixture.core);
            let into_the_epic = Command::MoveItem {
                id: task,
                new_parent: epic,
                place: keel_core::Place::Last,
            };
            if length == 61 {
                let undo = run(&mut fixture.core, into_the_epic).inverse.unwrap();
                run(&mut fixture.core, undo);
            } else {
                let error = fixture.core.execute(&author(1), into_the_epic).unwrap_err();
                assert!(matches!(error, KeelError::Conflict(_)), "{error:?}");
            }
            // The chain's node `at` lies on level `at + 2`.
            let below = |at| create_item(NodeKind::Subtask, link(at), "Below");
            run(&mut fixture.core, below(60));
            if length > 61 {
                let error = fixture.core.execute(&author(1), below(61)).unwrap_err();
                assert!(matches!(error, KeelError::Conflict(_)), "{error:?}");
            }
            assert_eq!(reported(&fixture.core), before);
            assert_reads(&fixture.core, side, "commands on a chain");
            let fixture = fixture.reopen();
            assert_eq!(reported(&fixture.core), before);
            assert_reads(&fixture.core, side, "commands on a chain, reopened");
        }
    }

    /// The same updates give the same state on every replica, in whatever order they arrive.
    #[test]
    fn two_replicas_that_hold_the_same_updates_show_the_same_state() {
        type Edit = fn(&Fixture) -> ForeignEdit;
        let edits: [Edit; 4] = [
            |f| put(ForeignPlace::Node(f.task), &["title"], ForeignValue::Map),
            |f| ForeignEdit::CopyNode(f.second),
            |f| {
                put(
                    ForeignPlace::Workflow(f.flow),
                    &["transitions"],
                    ForeignValue::Map,
                )
            },
            |f| put(ForeignPlace::Person(f.grace), &[], ForeignValue::List),
        ];
        let mut fixture = fixture();
        let other_dir = fixture.tmp.path("replica");
        copy_dir(&fixture.dir, &other_dir);
        let mut replica = Core::open(&other_dir, config(2, 902)).unwrap();
        let blobs: Vec<Vec<u8>> = edits
            .iter()
            .map(|edit| {
                let edit = edit(&fixture);
                fixture.blob(edit)
            })
            .collect();
        for blob in &blobs {
            fixture.core.import_updates(blob).unwrap();
        }
        for blob in blobs.iter().rev() {
            replica.import_updates(blob).unwrap();
        }
        let exchange = |from: &mut Core, to: &mut Core| {
            let since = to.version().unwrap();
            let blob = from.export_updates_since(&since).unwrap();
            to.import_updates(&blob).unwrap();
        };
        exchange(&mut fixture.core, &mut replica);
        exchange(&mut replica, &mut fixture.core);
        assert_eq!(reported(&fixture.core).len(), 4);
        assert_eq!(reported(&fixture.core), reported(&replica));
        let seen = |core: &Core| {
            let pages: BTreeMap<String, String> = [
                Query::Items(ItemQuery::default()),
                Query::ListPeople {
                    include_deleted: true,
                },
                Query::ListWorkflows {
                    include_deleted: true,
                },
                Query::ListProjects {
                    include_deleted: true,
                },
            ]
            .into_iter()
            .map(|query| {
                (
                    format!("{query:?}"),
                    format!("{:?}", core.query(&query).unwrap()),
                )
            })
            .collect();
            pages
        };
        assert_eq!(seen(&fixture.core), seen(&replica));
        assert_reads(&replica, fixture.side, "the replica");
    }
}
