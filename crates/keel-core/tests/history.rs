//! History: derived from the change log and the commit metadata, read through
//! `Query::History` and `Query::Activity`, kept in the index by every command and rebuilt from
//! the document alone.
//!
//! Every test works in a temporary directory it creates and removes. The benchmark is ignored
//! by default: `cargo test --release -p keel-core --test history -- --ignored --nocapture
//! benchmark`.

#![allow(clippy::too_many_lines)]

mod common;

mod history {
    use std::fs;
    use std::path::Path;
    use std::time::{Duration, Instant};

    use keel_core::index_file_name;
    use keel_core::{
        Attribution, AuthorContext, AuthorKind, ChangedEntity, Client, Command, CompactionPolicy,
        Core, FieldChange, FieldType, HistoryEntity, HistoryEntry, HistoryPage, KeelError, NodeId,
        NodeKind, Page, PersonKind, Place, Query, QueryResult, SYSTEM_PERSON, Timestamp,
        ValidationError, Workflow,
    };
    use keel_domain::{FilterError, MAX_PAGE_LIMIT};
    use keel_store::test_support::Migration;
    use keel_store::{PeerPolicy, Store};
    use serde_json::{Value, json};

    use crate::common::{
        TempDir, author, config, config_for, copy_dir, create, create_item, create_person,
        create_project, make, person, person_id, project_id, retitle,
    };

    fn run(core: &mut Core, command: Command) -> keel_core::Executed {
        core.execute(&author(1), command).unwrap()
    }

    fn ask(core: &Core, query: &Query) -> HistoryPage {
        match core.query(query).unwrap() {
            QueryResult::History(page) => page,
            other => panic!("not a history page: {other:?}"),
        }
    }

    fn history(core: &Core, entity: HistoryEntity) -> HistoryPage {
        ask(
            core,
            &Query::History {
                entity,
                page: Page::default(),
            },
        )
    }

    fn activity(core: &Core, since: Option<Timestamp>) -> HistoryPage {
        ask(
            core,
            &Query::Activity {
                since,
                page: Page {
                    limit: MAX_PAGE_LIMIT,
                    offset: 0,
                },
            },
        )
    }

    fn node(id: NodeId) -> HistoryEntity {
        HistoryEntity::Node(id)
    }

    fn commands(page: &HistoryPage) -> Vec<&str> {
        page.entries
            .iter()
            .map(|entry| entry.command.as_str())
            .collect()
    }

    fn field<'a>(entry: &'a HistoryEntry, name: &str) -> &'a FieldChange {
        entry
            .changes
            .iter()
            .find(|change| change.field == name)
            .unwrap_or_else(|| panic!("no change of {name} in {:?}", entry.changes))
    }

    fn workspace_entity(core: &Core) -> HistoryEntity {
        match core.query(&Query::Workspace).unwrap() {
            QueryResult::Workspace(Some(workspace)) => HistoryEntity::Workspace(workspace.id),
            other => panic!("no workspace: {other:?}"),
        }
    }

    /// `config` with a clock that starts after the one of `common::config_for`: a core opened on
    /// a workspace another core wrote to must not write earlier than what is there.
    fn later(config: keel_core::CoreConfig) -> keel_core::CoreConfig {
        config.with_clock(keel_core::SteppingClock::new(
            Timestamp::from_millis(1_780_000_000_000),
            1_000,
        ))
    }

    fn default_workflow(core: &Core) -> Workflow {
        match core
            .query(&Query::ListWorkflows {
                include_deleted: false,
            })
            .unwrap()
        {
            QueryResult::Workflows(mut workflows) => workflows.remove(0),
            other => panic!("not workflows: {other:?}"),
        }
    }

    fn history_rows(core: &Core) -> Vec<String> {
        core.index_dump().unwrap().expect("a current index")["history"].clone()
    }

    // ---- what an entry says ----------------------------------------------------------------

    #[test]
    fn field_changes() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut core = create(&dir);
        run(&mut core, create_project("Keel", "KEEL"));
        let keel = project_id(&core, "KEEL");
        let task = make(&mut core, NodeKind::Task, keel, "Draft");
        let before = core.version().unwrap();

        run(&mut core, retitle(task, "Final"));
        let doing = default_workflow(&core).statuses[1].id;
        run(
            &mut core,
            Command::SetStatus {
                id: task,
                status: doing,
            },
        );
        let created = run(
            &mut core,
            Command::CreateField {
                name: "Estimate".to_owned(),
                field_type: FieldType::Number,
                options: Vec::new(),
            },
        );
        let Some(ChangedEntity::Field(estimate)) = created.created.first().copied() else {
            panic!("no field created");
        };
        run(
            &mut core,
            Command::EnableFieldForProject {
                field: estimate,
                project: keel,
            },
        );
        run(
            &mut core,
            Command::SetFieldValue {
                item: task,
                field: estimate,
                value: Some(json!(3.5)),
            },
        );
        assert_ne!(core.version().unwrap(), before);

        let page = history(&core, node(task));
        assert_eq!(
            commands(&page),
            [
                "set_field_value",
                "set_status",
                "update_item",
                "create_item"
            ]
        );
        assert_eq!(page.total, 4);
        for entry in &page.entries {
            assert_eq!(entry.author, person(1));
            assert_eq!(entry.author_kind, AuthorKind::Human);
            assert_eq!(entry.client, Client::Cli);
            assert_eq!(entry.attribution, Attribution::Commit);
            assert_eq!(entry.entity, node(task));
        }

        let renamed = &page.entries[2];
        assert_eq!(field(renamed, "title").old, json!("Draft"));
        assert_eq!(field(renamed, "title").new, json!("Final"));
        assert_eq!(renamed.changes.len(), 1, "{:?}", renamed.changes);

        let moved = &page.entries[1];
        let status = field(moved, "status_id");
        assert_eq!(status.old, json!(default_workflow(&core).statuses[0].id));
        assert_eq!(status.new, json!(doing));

        let set = &page.entries[0];
        let value = field(set, &format!("fields.{estimate}"));
        assert_eq!(value.old, Value::Null);
        assert_eq!(value.new["type"], json!("number"));
        assert_eq!(value.new["value"].as_f64(), Some(3.5));

        // Each entry names its command by an ID the commit carries.
        let mut ids: Vec<_> = page.entries.iter().map(|entry| entry.command_id).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), 4);
    }

    #[test]
    fn a_command_that_changes_two_entities_is_listed_under_each() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut core = create(&dir);
        run(&mut core, create_project("Keel", "KEEL"));
        let keel = project_id(&core, "KEEL");
        let task = make(&mut core, NodeKind::Task, keel, "Draft");

        // Creating an item advances the project's item counter.
        let of_project = history(&core, node(keel));
        let of_task = history(&core, node(task));
        assert_eq!(of_project.entries[0].command, "create_item");
        assert_eq!(of_task.entries[0].command, "create_item");
        assert_eq!(
            of_project.entries[0].command_id,
            of_task.entries[0].command_id
        );
        assert!(
            of_project.entries[0]
                .changes
                .iter()
                .any(|change| change.field == "next_item_number")
        );
    }

    #[test]
    fn a_description_is_summarised_and_never_stored() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut core = create(&dir);
        run(&mut core, create_project("Keel", "KEEL"));
        let keel = project_id(&core, "KEEL");
        let task = make(&mut core, NodeKind::Task, keel, "Draft");
        run(
            &mut core,
            Command::SetDescription {
                id: task,
                text: "a secret plan".to_owned(),
            },
        );
        run(
            &mut core,
            Command::SetDescription {
                id: task,
                text: "a plan".to_owned(),
            },
        );
        let page = history(&core, node(task));
        let delta = field(&page.entries[0], "description").delta.unwrap();
        assert_eq!((delta.added, delta.removed), (0, 7));
        let first = field(&page.entries[1], "description").delta.unwrap();
        assert_eq!((first.added, first.removed), (13, 0));
        let rows = history_rows(&core).join("\n");
        assert!(!rows.contains("secret"), "the text reached the index");
    }

    #[test]
    fn a_deleted_and_a_renamed_person_keep_their_entries() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut core = create(&dir);
        run(&mut core, create_project("Keel", "KEEL"));
        let keel = project_id(&core, "KEEL");
        let task = make(&mut core, NodeKind::Task, keel, "Draft");
        let before = history(&core, node(task));
        run(
            &mut core,
            Command::UpdatePerson {
                id: person(1),
                display_name: "Ada Lovelace".to_owned(),
                email: None,
            },
        );
        run(&mut core, Command::DeletePerson { id: person(1) });
        let after = history(&core, node(task));
        assert_eq!(after, before, "an entry names its author by ID only");
        assert_eq!(after.entries[0].author_kind, AuthorKind::Human);
        let of_person = history(&core, HistoryEntity::Person(person(1)));
        assert_eq!(
            commands(&of_person),
            ["delete_person", "update_person", "create_workspace"]
        );
    }

    // ---- who made the change ----------------------------------------------------------------

    /// Two commands of different authors, a human on the app and an agent on the MCP server, in
    /// one second. Each writes under its own peer (a core refuses a command of another author
    /// than its peer's); the same-peer case, one peer and two authors, is
    /// `keel-store/tests/history.rs` `two_commits_of_one_peer_in_one_second_by_different_authors_stay_apart`.
    #[test]
    fn consecutive_commits_keep_authors() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let human = AuthorContext::new(person(1), Client::App);
        let mut core = Core::create(
            &dir,
            "Home",
            &crate::common::first_person(),
            config_for(human, 100),
        )
        .unwrap();
        core.execute(&human, create_project("Keel", "KEEL"))
            .unwrap();
        let keel = project_id(&core, "KEEL");
        core.execute(&human, create_person(PersonKind::Agent, "Claude via MCP"))
            .unwrap();
        let agent_person = person_id(&core, "Claude via MCP");
        let task = {
            let done = core
                .execute(&human, create_item(NodeKind::Task, keel, "Draft"))
                .unwrap();
            crate::common::created_item(&done)
        };
        drop(core);
        let replica_dir = tmp.path("agent");
        copy_dir(&dir, &replica_dir);

        // A clock that moves a millisecond per reading: everything below is within one second.
        let quick = |who, seed| {
            let mut config = config_for(who, seed);
            config = config.with_clock(keel_core::SteppingClock::new(
                Timestamp::from_millis(1_770_000_000_000),
                1,
            ));
            config
        };
        let agent = AuthorContext::new(agent_person, Client::Mcp);
        let mut a = Core::open(&dir, quick(human, 300)).unwrap();
        let mut b = Core::open(&replica_dir, quick(agent, 301)).unwrap();
        let since = a.version().unwrap();
        a.execute(&human, retitle(task, "By the human")).unwrap();
        a.execute(&human, retitle(task, "By the human again"))
            .unwrap();
        b.execute(&agent, retitle(task, "By the agent")).unwrap();
        let blob = b.export_updates_since(&since).unwrap();
        a.import_updates(&blob).unwrap();
        a.execute(&human, retitle(task, "Human last")).unwrap();

        let page = history(&a, node(task));
        let renames: Vec<&HistoryEntry> = page
            .entries
            .iter()
            .filter(|entry| entry.command == "update_item")
            .collect();
        assert_eq!(renames.len(), 4, "{:?}", commands(&page));
        let by: Vec<(_, _, _)> = renames
            .iter()
            .map(|entry| (entry.author, entry.client, entry.author_kind))
            .collect();
        let human_row = (person(1), Client::App, AuthorKind::Human);
        let agent_row = (agent_person, Client::Mcp, AuthorKind::Agent);
        assert_eq!(by.iter().filter(|row| **row == human_row).count(), 3);
        assert_eq!(by.iter().filter(|row| **row == agent_row).count(), 1);
        // The two edits of one author with one command name, a millisecond apart, are two
        // entries with two commands.
        let same: Vec<_> = renames
            .iter()
            .filter(|entry| entry.author == person(1))
            .map(|entry| entry.command_id)
            .collect();
        assert_eq!(same.len(), 3);
        assert!(
            same.iter()
                .enumerate()
                .all(|(at, id)| !same[..at].contains(id))
        );
        // The agent's edit is the one with the agent's title as its new value.
        let agent_entry = renames
            .iter()
            .find(|entry| entry.author == agent_person)
            .unwrap();
        assert_eq!(field(agent_entry, "title").new, json!("By the agent"));
        assert_eq!(field(agent_entry, "title").old, json!("Draft"));
    }

    #[test]
    fn remote_changes_attributed() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut core = create(&dir);
        run(&mut core, create_project("Keel", "KEEL"));
        let keel = project_id(&core, "KEEL");
        run(
            &mut core,
            create_person(PersonKind::Agent, "Claude via MCP"),
        );
        let agent_person = person_id(&core, "Claude via MCP");
        let task = make(&mut core, NodeKind::Task, keel, "Draft");
        drop(core);
        let replica_dir = tmp.path("remote");
        copy_dir(&dir, &replica_dir);

        let agent = AuthorContext::new(agent_person, Client::Mcp);
        let mut local = Core::open(&dir, config(1, 400)).unwrap();
        let mut remote = Core::open(&replica_dir, later(config_for(agent, 401))).unwrap();
        let since = local.version().unwrap();
        remote
            .execute(&agent, retitle(task, "Remote title"))
            .unwrap();
        remote
            .execute(
                &agent,
                Command::SetDescription {
                    id: task,
                    text: "from afar".to_owned(),
                },
            )
            .unwrap();
        let blob = remote.export_updates_since(&since).unwrap();
        assert!(local.import_updates(&blob).unwrap().changed);

        let page = history(&local, node(task));
        assert_eq!(
            commands(&page),
            ["set_description", "update_item", "create_item"]
        );
        for entry in &page.entries[..2] {
            assert_eq!(entry.author, agent_person);
            assert_eq!(entry.author_kind, AuthorKind::Agent);
            assert_eq!(entry.client, Client::Mcp);
        }
        assert_eq!(page.entries[2].author, person(1));
        assert_eq!(page.entries[2].client, Client::Cli);
        // The imported rows are the rows the remote replica itself derives.
        assert_eq!(page.entries[..2], history(&remote, node(task)).entries[..2]);
        assert_eq!(
            history_rows(&local),
            local_rebuilt_rows(&local),
            "the imported history equals a rebuild"
        );
    }

    fn local_rebuilt_rows(core: &Core) -> Vec<String> {
        core.rebuilt_index_dump().unwrap()["history"].clone()
    }

    #[test]
    fn view_changes_have_authors() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut core = create(&dir);
        run(
            &mut core,
            create_person(PersonKind::Agent, "Claude via MCP"),
        );
        let agent_person = person_id(&core, "Claude via MCP");
        let new_view = |name: &str| Command::CreateView {
            name: name.to_owned(),
            kind: keel_core::ViewKind::List,
            scope: keel_core::ViewScope::Workspace,
            filter: keel_core::Filter::default(),
            sort: Vec::new(),
            group_by: None,
            columns: Vec::new(),
        };
        let view_of = |done: &keel_core::Executed| match done.created.as_slice() {
            [ChangedEntity::View(id)] => *id,
            other => panic!("not one created view: {other:?}"),
        };
        let open = view_of(&run(&mut core, new_view("Open work")));
        let other = view_of(&run(&mut core, new_view("Other")));
        run(
            &mut core,
            Command::RenameView {
                id: open,
                name: "Open work now".to_owned(),
            },
        );
        drop(core);
        let replica_dir = tmp.path("agent");
        copy_dir(&dir, &replica_dir);

        // An agent edits the view on another replica; the human replica takes the changes in.
        let agent = AuthorContext::new(agent_person, Client::Mcp);
        let mut local = Core::open(&dir, config(1, 400)).unwrap();
        let mut remote = Core::open(&replica_dir, later(config_for(agent, 401))).unwrap();
        let since = local.version().unwrap();
        let by_agent = |remote: &mut Core, command: Command| {
            remote.execute(&agent, command).unwrap();
        };
        by_agent(
            &mut remote,
            Command::UpdateView {
                id: open,
                filter: keel_core::Patch::Set(keel_core::Filter::Predicate(
                    keel_core::Predicate::NoPriority,
                )),
                sort: keel_core::Patch::Keep,
                group_by: keel_core::Patch::Set(keel_core::GroupKey::Status),
                columns: keel_core::Patch::Keep,
            },
        );
        by_agent(
            &mut remote,
            Command::ReorderView {
                id: open,
                between: (Some(other), None),
            },
        );
        by_agent(&mut remote, Command::DeleteView { id: open });
        by_agent(&mut remote, Command::RestoreView { id: open });
        let blob = remote.export_updates_since(&since).unwrap();
        assert!(local.import_updates(&blob).unwrap().changed);

        let page = history(&local, HistoryEntity::View(open));
        assert_eq!(
            commands(&page),
            [
                "restore_view",
                "delete_view",
                "reorder_view",
                "update_view",
                "rename_view",
                "create_view"
            ]
        );
        assert_eq!(page.total, 6);
        for entry in &page.entries {
            assert_eq!(entry.entity, HistoryEntity::View(open));
            assert_eq!(entry.attribution, Attribution::Commit);
        }
        for entry in &page.entries[..4] {
            assert_eq!(entry.author, agent_person);
            assert_eq!(entry.author_kind, AuthorKind::Agent);
            assert_eq!(entry.client, Client::Mcp);
        }
        for entry in &page.entries[4..] {
            assert_eq!(entry.author, person(1));
            assert_eq!(entry.author_kind, AuthorKind::Human);
            assert_eq!(entry.client, Client::Cli);
        }

        // Each entry lists the keys its command wrote.
        let created = &page.entries[5];
        assert_eq!(field(created, "name").old, Value::Null);
        assert_eq!(field(created, "name").new, json!("Open work"));
        assert_eq!(field(created, "rank").old, Value::Null);
        let renamed = &page.entries[4];
        assert_eq!(field(renamed, "name").old, json!("Open work"));
        assert_eq!(field(renamed, "name").new, json!("Open work now"));
        let updated = &page.entries[3];
        assert_eq!(field(updated, "group_by").old, Value::Null);
        assert_eq!(
            field(updated, "group_by").new,
            json!(r#"{"type":"status"}"#)
        );
        assert_ne!(field(updated, "filter").old, field(updated, "filter").new);
        assert!(updated.changes.iter().all(|change| change.field != "name"));
        let moved = &page.entries[2];
        assert_eq!(
            moved
                .changes
                .iter()
                .map(|c| c.field.as_str())
                .collect::<Vec<_>>(),
            ["rank"]
        );
        let deleted = &page.entries[1];
        assert_eq!(field(deleted, "deleted").old, json!(false));
        assert_eq!(field(deleted, "deleted").new, json!(true));
        let restored = &page.entries[0];
        assert_eq!(field(restored, "deleted").old, json!(true));
        assert_eq!(field(restored, "deleted").new, json!(false));

        // The other view has the history of its own, the agent's commands are not in it, and no
        // view command was recorded as a change history cannot place.
        let page = history(&local, HistoryEntity::View(other));
        assert_eq!(commands(&page), ["create_view"]);
        assert_eq!(history(&local, HistoryEntity::Unplaced).total, 0);
        assert_eq!(
            activity(&local, None)
                .entries
                .iter()
                .filter(|entry| entry.entity == HistoryEntity::Unplaced)
                .count(),
            0
        );

        // What the replica derived itself is what the human replica holds, and what a rebuild
        // gives.
        assert_eq!(
            history(&remote, HistoryEntity::View(open)).entries[..4],
            history(&local, HistoryEntity::View(open)).entries[..4]
        );
        assert_history_equals_rebuild(&local, "after the import");
        let held = history(&local, HistoryEntity::View(open));
        drop(local);
        let reopened = Core::open(&dir, config(1, 402)).unwrap();
        assert_eq!(history(&reopened, HistoryEntity::View(open)), held);
        assert_history_equals_rebuild(&reopened, "after a reopen");
    }

    #[test]
    fn dependency_changes_have_authors() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut core = create(&dir);
        run(
            &mut core,
            create_person(PersonKind::Agent, "Claude via MCP"),
        );
        let agent_person = person_id(&core, "Claude via MCP");
        run(&mut core, create_project("Alpha", "ALPHA"));
        let alpha = project_id(&core, "ALPHA");
        let x = make(&mut core, NodeKind::Task, alpha, "X");
        let y = make(&mut core, NodeKind::Task, alpha, "Y");
        let dependency_of = |done: &keel_core::Executed| match done.created.as_slice() {
            [ChangedEntity::Dependency(id)] => *id,
            other => panic!("not one created dependency: {other:?}"),
        };
        let first = dependency_of(&run(&mut core, Command::AddDependency { from: x, to: y }));
        drop(core);
        let replica_dir = tmp.path("agent");
        copy_dir(&dir, &replica_dir);

        // An agent removes the dependency and adds the pair again on another replica; the human
        // replica takes the changes in.
        let agent = AuthorContext::new(agent_person, Client::Mcp);
        let mut local = Core::open(&dir, config(1, 410)).unwrap();
        let mut remote = Core::open(&replica_dir, later(config_for(agent, 411))).unwrap();
        let since = local.version().unwrap();
        remote
            .execute(&agent, Command::RemoveDependency { from: x, to: y })
            .unwrap();
        let second = dependency_of(
            &remote
                .execute(&agent, Command::AddDependency { from: x, to: y })
                .unwrap(),
        );
        assert_ne!(first, second);
        let blob = remote.export_updates_since(&since).unwrap();
        assert!(local.import_updates(&blob).unwrap().changed);

        let page = history(&local, HistoryEntity::Dependency(first));
        assert_eq!(commands(&page), ["remove_dependency", "add_dependency"]);
        assert_eq!(page.total, 2);
        for entry in &page.entries {
            assert_eq!(entry.entity, HistoryEntity::Dependency(first));
            assert_eq!(entry.attribution, Attribution::Commit);
        }
        let removed = &page.entries[0];
        assert_eq!(removed.author, agent_person);
        assert_eq!(removed.author_kind, AuthorKind::Agent);
        assert_eq!(removed.client, Client::Mcp);
        assert_eq!(field(removed, "deleted").old, json!(false));
        assert_eq!(field(removed, "deleted").new, json!(true));
        assert_eq!(
            removed.changes.len(),
            1,
            "a removal writes the tombstone only"
        );
        let added = &page.entries[1];
        assert_eq!(added.author, person(1));
        assert_eq!(added.author_kind, AuthorKind::Human);
        assert_eq!(added.client, Client::Cli);
        assert_eq!(field(added, "from").new, json!(x.to_string()));
        assert_eq!(field(added, "to").new, json!(y.to_string()));
        assert_eq!(field(added, "kind").new, json!("finish_to_start"));
        assert_eq!(field(added, "from").old, Value::Null);

        // The pair added again is a row, and a history, of its own.
        let page = history(&local, HistoryEntity::Dependency(second));
        assert_eq!(commands(&page), ["add_dependency"]);
        assert_eq!(page.entries[0].author, agent_person);
        assert_eq!(page.entries[0].client, Client::Mcp);

        // No dependency command was recorded as a change history cannot place, and each entry
        // is in the activity feed.
        assert_eq!(history(&local, HistoryEntity::Unplaced).total, 0);
        let feed = activity(&local, None);
        assert_eq!(
            feed.entries
                .iter()
                .filter(|entry| entry.entity == HistoryEntity::Unplaced)
                .count(),
            0
        );
        assert_eq!(
            feed.entries
                .iter()
                .filter(|entry| matches!(entry.entity, HistoryEntity::Dependency(_)))
                .count(),
            3
        );

        // What the replica derived itself is what the human replica holds, and what a rebuild
        // gives.
        assert_eq!(
            history(&remote, HistoryEntity::Dependency(first)).entries[..1],
            history(&local, HistoryEntity::Dependency(first)).entries[..1]
        );
        assert_history_equals_rebuild(&local, "after the import");
        let held = history(&local, HistoryEntity::Dependency(first));
        drop(local);
        let reopened = Core::open(&dir, config(1, 412)).unwrap();
        assert_eq!(history(&reopened, HistoryEntity::Dependency(first)), held);
        assert_history_equals_rebuild(&reopened, "after a reopen");
    }

    #[test]
    fn system_author() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        drop(create(&dir));
        let system = AuthorContext::system();
        let mut core = Core::open(&dir, later(config_for(system, 500))).unwrap();
        let workspace = workspace_entity(&core);
        core.execute(
            &system,
            Command::RenameWorkspace {
                name: "Renamed by the system".to_owned(),
            },
        )
        .unwrap();
        let page = history(&core, workspace);
        let entry = &page.entries[0];
        assert_eq!(entry.command, "rename_workspace");
        assert_eq!(entry.author, SYSTEM_PERSON);
        assert_eq!(entry.client, Client::System);
        assert_eq!(entry.author_kind, AuthorKind::System);
        assert_eq!(field(entry, "name").old, json!("Home"));
        assert_eq!(field(entry, "name").new, json!("Renamed by the system"));
    }

    const TO_V2: &[Migration] = &[Migration {
        from: keel_store::CURRENT_SCHEMA_VERSION,
        to: keel_store::CURRENT_SCHEMA_VERSION + 1,
        name: "test-rename",
        apply: |doc, context| {
            doc.put_person(&keel_core::Person {
                id: context.derived_id("test-rename"),
                kind: PersonKind::Agent,
                display_name: "Migrated".to_owned(),
                email: None,
                audit: keel_core::Audit::created(Timestamp::from_millis(1), SYSTEM_PERSON),
                tombstone: None,
            })
        },
    }];

    /// A migration is authored by the system person but appended under the peer slot of the
    /// process that opened the workspace, which the `peers` row credits to a human.
    #[test]
    fn a_migration_commit_is_the_systems_not_the_peers() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut core = create(&dir);
        run(&mut core, create_project("Keel", "KEEL"));
        drop(core);
        let (newer, _) = Store::open_with_registry(
            &dir,
            &PeerPolicy::new(author(1)),
            &crate::common::ahead_of_this_build(TO_V2),
            &keel_core::SteppingClock::new(Timestamp::from_millis(1_770_000_000_000), 1),
        )
        .unwrap();
        drop(newer);

        // This client does not know the next schema version: read-only, no index, answered from the
        // document.
        let core = Core::open(&dir, config(1, 600)).unwrap();
        assert!(core.is_read_only());
        let all = activity(&core, None);
        let migration = all
            .entries
            .iter()
            .find(|entry| entry.command == "migrate:test-rename")
            .expect("the migration is in the history");
        assert_eq!(migration.author, SYSTEM_PERSON);
        assert_eq!(migration.client, Client::System);
        assert_eq!(migration.author_kind, AuthorKind::System);
        assert_eq!(migration.attribution, Attribution::Commit);
        let peers = match core.query(&Query::Peers).unwrap() {
            QueryResult::Peers(peers) => peers,
            other => panic!("not peers: {other:?}"),
        };
        assert!(
            peers.iter().all(|peer| peer.person != SYSTEM_PERSON),
            "the peer that wrote it belongs to a human: {peers:?}"
        );
        let writer = peers.iter().find(|p| p.person == person(1)).unwrap().peer;
        assert_eq!(migration.change.peer, writer);
        // The same answer from the same document, whatever answers it.
        let fresh = activity(&core, None);
        assert_eq!(fresh, all);
    }

    // ---- derived from the document alone ----------------------------------------------------

    fn busy_workspace(core: &mut Core) -> NodeId {
        run(core, create_project("Keel", "KEEL"));
        let keel = project_id(core, "KEEL");
        let one = make(core, NodeKind::Epic, keel, "One");
        let two = make(core, NodeKind::Task, keel, "Two");
        run(core, retitle(one, "One, renamed"));
        run(
            core,
            Command::SetDescription {
                id: two,
                text: "Words".to_owned(),
            },
        );
        run(core, Command::DeleteItem { id: one });
        run(core, Command::RestoreItem { id: one });
        run(
            core,
            Command::MoveItem {
                id: two,
                new_parent: one,
                place: Place::Last,
            },
        );
        run(
            core,
            Command::RenameWorkspace {
                name: "Renamed".to_owned(),
            },
        );
        keel
    }

    #[test]
    fn rebuild_equals_incremental() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut core = create(&dir);
        busy_workspace(&mut core);
        let incremental = history_rows(&core);
        assert!(incremental.len() > 10, "{incremental:?}");
        assert_eq!(local_rebuilt_rows(&core), incremental);
        let page = activity(&core, None);
        drop(core);

        // A deleted index is rebuilt from the document alone, and says the same.
        for entry in fs::read_dir(&dir).unwrap() {
            let entry = entry.unwrap();
            if entry
                .file_name()
                .to_string_lossy()
                .starts_with(&index_file_name())
            {
                fs::remove_file(entry.path()).unwrap();
            }
        }
        let core = Core::open(&dir, config(1, 700)).unwrap();
        assert!(core.index_is_current());
        assert_eq!(history_rows(&core), incremental);
        assert_eq!(activity(&core, None), page);
    }

    #[test]
    fn history_survives_a_compaction_and_a_reopen() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        drop(create(&dir));
        // The default policy leaves the log of this workspace alone, so a known item has its
        // history before any command can compact it.
        let mut core = Core::open(&dir, config(1, 800)).unwrap();
        let keel = busy_workspace(&mut core);
        let known = make(&mut core, NodeKind::Task, keel, "Known");
        run(&mut core, retitle(known, "Known, renamed"));
        let known_history = history(&core, node(known));
        assert_eq!(known_history.total, 2, "{known_history:?}");
        drop(core);

        let policy = CompactionPolicy {
            max_records: 4,
            max_bytes: u64::MAX,
        };
        let mut core = Core::open(&dir, config(1, 802).with_compaction(policy)).unwrap();
        let snapshot = newest_snapshot(&dir);
        for n in 0..10 {
            make(&mut core, NodeKind::Task, keel, &format!("Task {n}"));
        }
        assert!(
            newest_snapshot(&dir) > snapshot,
            "the log passed its threshold and was compacted"
        );
        assert_eq!(history(&core, node(known)), known_history);
        let before = activity(&core, None);
        let rows = history_rows(&core);
        assert_eq!(local_rebuilt_rows(&core), rows);
        drop(core);

        let core = Core::open(&dir, config(1, 801)).unwrap();
        assert_eq!(history(&core, node(known)), known_history);
        assert_eq!(activity(&core, None), before);
        assert_eq!(history_rows(&core), rows);
    }

    // ---- reading it --------------------------------------------------------------------------

    #[test]
    fn entries_with_one_timestamp_have_a_fixed_order() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let fixed = |seed| {
            config(1, seed).with_clock(keel_core::FixedClock::new(Timestamp::from_millis(
                1_770_000_000_000,
            )))
        };
        let mut core =
            Core::create(&dir, "Home", &crate::common::first_person(), fixed(900)).unwrap();
        run(&mut core, create_project("Keel", "KEEL"));
        let keel = project_id(&core, "KEEL");
        let task = make(&mut core, NodeKind::Task, keel, "0");
        for n in 1..=5 {
            run(&mut core, retitle(task, &n.to_string()));
        }
        let page = history(&core, node(task));
        let titles: Vec<&str> = page
            .entries
            .iter()
            .filter_map(|entry| entry.changes.iter().find(|c| c.field == "title"))
            .map(|change| change.new.as_str().unwrap())
            .collect();
        assert_eq!(titles, ["5", "4", "3", "2", "1", "0"]);
        assert!(page.entries.iter().all(|e| e.ts == page.entries[0].ts));
        // The whole workspace's activity is in the same order, and a rebuild keeps it.
        let all = activity(&core, None);
        drop(core);
        assert!(
            dir.join(index_file_name()).is_file(),
            "there is an index to remove"
        );
        remove_index(&dir);
        assert!(!dir.join(index_file_name()).exists());
        let core = Core::open(&dir, fixed(901)).unwrap();
        assert_eq!(activity(&core, None), all);
    }

    #[test]
    fn pages_follow_each_other_and_since_is_inclusive() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut core = create(&dir);
        run(&mut core, create_project("Keel", "KEEL"));
        let keel = project_id(&core, "KEEL");
        let task = make(&mut core, NodeKind::Task, keel, "0");
        for n in 1..=6 {
            run(&mut core, retitle(task, &n.to_string()));
        }
        let all = history(&core, node(task));
        assert_eq!(all.total, 7);
        let page = |offset, limit| {
            ask(
                &core,
                &Query::History {
                    entity: node(task),
                    page: Page { limit, offset },
                },
            )
        };
        let first = page(0, 3);
        let second = page(3, 3);
        let last = page(6, 3);
        assert_eq!((first.total, second.total, last.total), (7, 7, 7));
        let stitched: Vec<_> = first
            .entries
            .iter()
            .chain(&second.entries)
            .chain(&last.entries)
            .cloned()
            .collect();
        assert_eq!(stitched, all.entries);
        assert_eq!(page(7, 3).entries, []);

        // `since` is the commit time of an entry the answer then still holds.
        let pivot = all.entries[2].ts;
        let from = activity(&core, Some(pivot));
        assert!(from.entries.iter().all(|entry| entry.ts >= pivot));
        assert!(from.entries.iter().any(|entry| entry.ts == pivot));
        let after = activity(&core, Some(Timestamp::from_millis(pivot.as_millis() + 1)));
        assert!(after.entries.iter().all(|entry| entry.ts > pivot));
        assert_eq!(
            from.total,
            after.total
                + u64::try_from(
                    activity(&core, None)
                        .entries
                        .iter()
                        .filter(|entry| entry.ts == pivot)
                        .count()
                )
                .unwrap()
        );
    }

    #[test]
    fn an_unknown_entity_has_an_empty_page_and_a_page_beyond_the_limits_is_refused() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let core = create(&dir);
        let nobody: NodeId = "01900000-0000-7000-8000-00000000ffff".parse().unwrap();
        let page = history(&core, node(nobody));
        assert_eq!((page.entries.len(), page.total), (0, 0));
        for limit in [0, MAX_PAGE_LIMIT + 1] {
            let query = Query::Activity {
                since: None,
                page: Page { limit, offset: 0 },
            };
            let KeelError::Validation(error) = core.query(&query).unwrap_err() else {
                panic!("not a validation error");
            };
            assert_eq!(error, ValidationError::Filter(FilterError::PageLimit));
        }
    }

    /// With the index unavailable, or recording another document's version, the document
    /// answers, and the answer is the same.
    #[test]
    fn the_document_answers_when_the_index_cannot() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut core = create(&dir);
        let keel = busy_workspace(&mut core);
        let expected = activity(&core, None);

        core.fail_next_index_update();
        make(&mut core, NodeKind::Task, keel, "Late");
        assert!(!core.index_is_current());
        let unavailable = activity(&core, None);
        // The item and the project whose counter it advanced.
        assert_eq!(unavailable.total, expected.total + 2);
        assert_eq!(unavailable.entries[2..], expected.entries[..]);

        // The index comes back with the next command.
        let first = keel_item(&core, keel);
        run(&mut core, retitle(first, "Again"));
        assert!(core.index_is_current());

        // Another process rewrote the shared file from its own document: this core's answer is
        // still its own document's.
        let mut other = Core::open(&dir, later(config(2, 1_000))).unwrap();
        let mine = activity(&core, None);
        other
            .execute(&author(2), create_item(NodeKind::Task, keel, "Theirs"))
            .unwrap();
        assert_eq!(activity(&core, None), mine);
        assert_eq!(activity(&other, None).total, mine.total + 2);
    }

    fn keel_item(core: &Core, project: NodeId) -> NodeId {
        crate::common::child_ids(core, project)[0]
    }

    // ---- commits the library stores as several changes -----------------------------------------

    /// What the index holds of history equals what a rebuild from the document derives.
    fn assert_history_equals_rebuild(core: &Core, context: &str) {
        assert!(
            core.index_is_current(),
            "{context}: the index is not current"
        );
        assert_eq!(
            history_rows(core),
            local_rebuilt_rows(core),
            "{context}: the history rows differ from a rebuild"
        );
    }

    fn of_command<'a>(page: &'a HistoryPage, command: &str) -> Vec<&'a HistoryEntry> {
        page.entries
            .iter()
            .filter(|entry| entry.command == command)
            .collect()
    }

    #[test]
    fn a_large_batch_is_one_entry_per_entity() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut core = create(&dir);
        run(&mut core, create_project("Keel", "KEEL"));
        let keel = project_id(&core, "KEEL");
        let commands = (0..500)
            .map(|n| create_item(NodeKind::Task, keel, &format!("Task {n}")))
            .collect();
        run(&mut core, Command::Batch { commands });
        assert_history_equals_rebuild(&core, "after a batch of 500 creations");

        let all = activity(&core, None);
        let batch = of_command(&all, "batch");
        assert_eq!(batch.len(), 501, "the project and every item, once");
        let mut entities: Vec<_> = batch.iter().map(|entry| entry.entity).collect();
        entities.sort();
        entities.dedup();
        assert_eq!(entities.len(), 501, "no entity twice for one command");
        assert!(batch.iter().all(|entry| !entry.changes.is_empty()));
        assert!(batch.iter().all(|entry| entry.change == batch[0].change));
        let of_project = history(&core, node(keel));
        let counter = field(&of_project.entries[0], "next_item_number");
        assert_eq!((&counter.old, &counter.new), (&json!(1), &json!(501)));
        // One of the items: created once, with its title.
        let item = batch
            .iter()
            .find_map(|entry| match entry.entity {
                HistoryEntity::Node(id) if id != keel => Some(*entry),
                _ => None,
            })
            .unwrap();
        assert_eq!(field(item, "parent").new, json!(keel.to_string()));
        assert_eq!(field(item, "title").old, Value::Null);
    }

    #[test]
    fn a_long_description_is_one_entry() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut core = create(&dir);
        run(&mut core, create_project("Keel", "KEEL"));
        let keel = project_id(&core, "KEEL");
        let task = make(&mut core, NodeKind::Task, keel, "Draft");
        let long = "word ".repeat(2_000);
        run(
            &mut core,
            Command::SetDescription {
                id: task,
                text: long.clone(),
            },
        );
        assert_history_equals_rebuild(&core, "after a long description");
        let page = history(&core, node(task));
        assert_eq!(commands(&page), ["set_description", "create_item"]);
        let delta = field(&page.entries[0], "description").delta.unwrap();
        assert_eq!((delta.added, delta.removed), (10_000, 0));
        run(
            &mut core,
            Command::SetDescription {
                id: task,
                text: String::new(),
            },
        );
        assert_history_equals_rebuild(&core, "after clearing it");
        let delta = field(&history(&core, node(task)).entries[0], "description")
            .delta
            .unwrap();
        assert_eq!((delta.added, delta.removed), (0, 10_000));
    }

    // ---- changes history cannot place ------------------------------------------------------------

    #[test]
    fn a_change_history_cannot_place_leaves_the_index_current_and_shows_up_as_unplaced() {
        for edit in [
            ForeignEdit::UnknownRootMap,
            ForeignEdit::MapInListUnderMeta,
            ForeignEdit::NonFiniteValue,
            ForeignEdit::DeepValue,
            ForeignEdit::DeepContainers,
            ForeignEdit::UnknownKey,
        ] {
            let tmp = TempDir::new();
            let dir = tmp.path("ws");
            let mut core = create(&dir);
            run(&mut core, create_project("Keel", "KEEL"));
            let keel = project_id(&core, "KEEL");
            let task = make(&mut core, NodeKind::Task, keel, "Draft");
            let ids = keel_core::SeededIdSource::new(77);
            let meta = keel_domain::CommitMeta::new(
                keel_core::IdSourceExt::next_id(&ids),
                AuthorContext::new(person(1), Client::Mcp),
                "foreign_edit",
                Timestamp::from_millis(1_790_000_000_000),
            );
            let full = core
                .export_updates_since(&keel_core::Version::empty())
                .unwrap();
            let blob = keel_store::test_support::foreign_update(
                &full,
                0xF00D,
                match edit {
                    ForeignEdit::UnknownRootMap => {
                        keel_store::test_support::ForeignEdit::UnknownRootMap
                    }
                    ForeignEdit::MapInListUnderMeta => {
                        keel_store::test_support::ForeignEdit::MapInListUnderMeta
                    }
                    ForeignEdit::NonFiniteValue => {
                        keel_store::test_support::ForeignEdit::NonFiniteValue(task)
                    }
                    ForeignEdit::DeepValue => {
                        keel_store::test_support::ForeignEdit::DeepValue(100_000)
                    }
                    ForeignEdit::DeepContainers => {
                        keel_store::test_support::ForeignEdit::DeepContainers(100_000)
                    }
                    ForeignEdit::UnknownKey => {
                        keel_store::test_support::ForeignEdit::UnknownKey(task)
                    }
                },
                Some(&meta.to_message()),
            )
            .unwrap();
            let items = |core: &Core| match core
                .query(&Query::Items(keel_core::ItemQuery::default()))
                .unwrap()
            {
                QueryResult::Items(found) => found.rows.len(),
                other => panic!("not items: {other:?}"),
            };

            assert!(core.import_updates(&blob).unwrap().changed, "{edit:?}");
            assert_history_equals_rebuild(&core, &format!("{edit:?}: after the import"));
            assert_eq!(items(&core), 2);

            let all = activity(&core, None);
            let foreign = of_command(&all, "foreign_edit");
            assert!(!foreign.is_empty(), "{edit:?}");
            for entry in &foreign {
                assert_eq!(entry.author, person(1));
                assert_eq!(entry.client, Client::Mcp);
                assert_eq!(entry.change.peer, keel_core::PeerId::new(0xF00D));
            }
            let unplaced: Vec<_> = foreign
                .iter()
                .filter(|entry| entry.entity == HistoryEntity::Unplaced)
                .collect();
            if matches!(edit, ForeignEdit::UnknownKey) {
                assert_eq!(foreign.len(), 1);
                assert_eq!(foreign[0].entity, node(task));
                assert_eq!(field(foreign[0], "mystery").new, json!(5));
                assert_eq!(unplaced.len(), 0);
            } else {
                assert_eq!(unplaced.len(), 1, "{edit:?}");
                assert_ne!(unplaced[0].changes.len(), 0);
            }

            // The next command updates the index incrementally and a reopen rebuilds nothing
            // different.
            run(&mut core, retitle(task, "After the foreign change"));
            assert_history_equals_rebuild(&core, &format!("{edit:?}: after a command"));
            assert!(core.index_is_current());
            assert_eq!(
                core.index_dump().unwrap().unwrap(),
                core.rebuilt_index_dump().unwrap()
            );
            assert_eq!(items(&core), 2);
            let rows = history_rows(&core);
            let page = activity(&core, None);
            drop(core);
            let core = Core::open(&dir, later(config(1, 1_100))).unwrap();
            assert!(core.index_is_current(), "{edit:?}: after a reopen");
            assert_eq!(history_rows(&core), rows);
            assert_eq!(activity(&core, None), page);
            assert_eq!(items(&core), 2);
        }
    }

    #[test]
    fn a_record_never_holds_more_than_the_cap_and_says_what_it_left_out() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut core = create(&dir);
        let statuses = (0..300)
            .map(|n| keel_core::NewStatus {
                name: format!("Status {n}"),
                category: match n {
                    0 => keel_core::StatusCategory::Todo,
                    1 => keel_core::StatusCategory::Done,
                    _ => keel_core::StatusCategory::InProgress,
                },
                color: "#888888".to_owned(),
            })
            .collect();
        run(
            &mut core,
            Command::CreateWorkflow {
                name: "Wide".to_owned(),
                statuses,
            },
        );
        assert_history_equals_rebuild(&core, "after a workflow of 300 statuses");
        let all = activity(&core, None);
        let created = of_command(&all, "create_workflow");
        assert_eq!(created.len(), 1);
        let changes = &created[0].changes;
        assert_eq!(changes.len(), keel_core::MAX_FIELD_CHANGES_PER_RECORD + 1);
        let last = changes.last().unwrap();
        assert_eq!(last.field, "\u{2026}");
        // The workflow's name and 300 statuses of 4 fields each: 1,201 changes.
        assert_eq!(last.new, json!("and 201 more changes"));
    }

    #[derive(Debug, Clone, Copy)]
    enum ForeignEdit {
        UnknownRootMap,
        MapInListUnderMeta,
        NonFiniteValue,
        DeepValue,
        DeepContainers,
        UnknownKey,
    }

    #[test]
    fn a_commit_with_unreadable_metadata_is_listed_and_attributed_to_nobody() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut core = create(&dir);
        run(&mut core, create_project("Keel", "KEEL"));
        let keel = project_id(&core, "KEEL");
        let task = make(&mut core, NodeKind::Task, keel, "Draft");
        let full = core
            .export_updates_since(&keel_core::Version::empty())
            .unwrap();
        let blob = keel_store::test_support::foreign_update(
            &full,
            0xF00D,
            keel_store::test_support::ForeignEdit::UnknownKey(task),
            Some("not metadata"),
        )
        .unwrap();
        core.import_updates(&blob).unwrap();
        assert_history_equals_rebuild(&core, "after the import");
        let all = activity(&core, None);
        let foreign: Vec<_> = all
            .entries
            .iter()
            .filter(|entry| entry.change.peer == keel_core::PeerId::new(0xF00D))
            .collect();
        assert_eq!(foreign.len(), 1);
        assert_eq!(foreign[0].attribution, Attribution::Unknown);
        assert_eq!(foreign[0].author_kind, AuthorKind::Unknown);
        assert_eq!(foreign[0].author, SYSTEM_PERSON);
    }

    // ---- the benchmark -------------------------------------------------------------------------

    /// Builds a workspace of 10,000 items with 100,000 commits (one item per command, then
    /// retitles, a few of them on one item), prints the setup time, the time to rebuild the index
    /// from the document, and the first page of `Query::History` for several entities, and
    /// asserts the page takes at most 50 ms. Run with
    /// `cargo test --release -p keel-core --test history -- --ignored --nocapture benchmark`.
    #[test]
    #[ignore = "benchmark: run with --release -- --ignored"]
    fn benchmark_first_page_of_history_with_100k_commits() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let policy = CompactionPolicy {
            max_records: 1_000_000,
            max_bytes: u64::MAX,
        };
        let mut core = Core::create(
            &dir,
            "Home",
            &crate::common::first_person(),
            config(1, 100).with_compaction(policy),
        )
        .unwrap();
        let setup = Instant::now();
        let mut tasks: Vec<NodeId> = Vec::new();
        for project in 0..10 {
            run(
                &mut core,
                create_project(&format!("Project {project}"), &format!("P{}", key(project))),
            );
            let id = crate::common::projects(&core, false).last().unwrap().id;
            for n in 0..1_000 {
                let done = run(&mut core, create_item(NodeKind::Task, id, &format!("T{n}")));
                tasks.push(crate::common::created_item(&done));
            }
        }
        assert_eq!(tasks.len(), 10_000);
        let hot = tasks[4_321];
        let mut commits = 10_000 + 10 + 1;
        let mut round = 0_u64;
        while commits < 100_000 {
            let task = if round.is_multiple_of(10) {
                hot
            } else {
                tasks[usize::try_from(round.wrapping_mul(2_654_435_761) % 10_000).unwrap()]
            };
            run(&mut core, retitle(task, &format!("Round {round}")));
            commits += 1;
            round += 1;
        }
        println!("setup of {commits} commits: {:?}", setup.elapsed());
        assert!(core.index_is_current());
        drop(core);

        let reopen = Instant::now();
        remove_index(&dir);
        let core = Core::open(&dir, config(1, 200)).unwrap();
        println!("rebuild on open: {:?}", reopen.elapsed());
        assert!(core.index_is_current());

        let mut times = Vec::new();
        for (label, entity) in [
            ("hot item", node(hot)),
            ("ordinary item", node(tasks[17])),
            ("project", node(crate::common::projects(&core, false)[3].id)),
        ] {
            let start = Instant::now();
            let page = history(&core, entity);
            let took = start.elapsed();
            println!(
                "first page, {label}: {} of {} entries in {took:?}",
                page.entries.len(),
                page.total
            );
            times.push(took);
        }
        let start = Instant::now();
        let page = activity(&core, None);
        println!(
            "first page of activity: {} of {} entries in {:?}",
            page.entries.len(),
            page.total,
            start.elapsed()
        );
        let worst = times.into_iter().max().unwrap();
        assert!(
            worst <= Duration::from_millis(50),
            "the first page took {worst:?}"
        );
    }

    fn key(n: u32) -> String {
        let letter = |at: u32| char::from(b'A' + u8::try_from((n / at) % 26).unwrap());
        format!("{}{}", letter(26), letter(1))
    }

    /// The newest snapshot number in the workspace folder.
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

    fn remove_index(dir: &Path) {
        for entry in fs::read_dir(dir).unwrap() {
            let entry = entry.unwrap();
            if entry
                .file_name()
                .to_string_lossy()
                .starts_with(&index_file_name())
            {
                fs::remove_file(entry.path()).unwrap();
            }
        }
    }
}
