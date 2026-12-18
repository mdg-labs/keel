//! The `view_*` functions: items, projects and history entries with the names of their status,
//! people, fields and parents next to the IDs, built through the public API only. Every test
//! works in a temporary directory it creates and removes.

#![allow(clippy::too_many_lines)]

mod common;

mod readable {
    use std::collections::{BTreeMap, BTreeSet};

    use keel_core::{
        ChangedEntity, Command, Core, DeletionView, FieldId, FieldType, Filter, HistoryEntity,
        HistoryPage, ItemDetail, ItemPage, ItemQuery, MAX_PAGE_LIMIT, NodeId, NodeKind, OptionId,
        Page, PersonId, PersonKind, Predicate, Priority, Query, QueryResult, SearchQuery,
        StatusCategory, StatusId, Workflow, view_history, view_item, view_item_page, view_project,
        view_projects,
    };
    use serde_json::{Value, json};

    use crate::common::{
        TempDir, author, config, copy_dir, create, create_person, create_project, make, person_id,
        project, project_id,
    };

    fn run(core: &mut Core, command: Command) -> keel_core::Executed {
        core.execute(&author(1), command).unwrap()
    }

    fn workspace() -> (TempDir, Core, NodeId) {
        let tmp = TempDir::new();
        let mut core = create(&tmp.path("ws"));
        run(&mut core, create_project("Keel", "KEEL"));
        let keel = project_id(&core, "KEEL");
        (tmp, core, keel)
    }

    fn workflow(core: &Core) -> Workflow {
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

    fn status(core: &Core, name: &str) -> StatusId {
        workflow(core)
            .live_statuses()
            .into_iter()
            .find(|status| status.name == name)
            .unwrap_or_else(|| panic!("no status {name}"))
            .id
    }

    fn create_field(
        core: &mut Core,
        name: &str,
        field_type: FieldType,
        options: &[&str],
    ) -> FieldId {
        run(
            core,
            Command::CreateField {
                name: name.to_owned(),
                field_type,
                options: options.iter().map(|name| (*name).to_owned()).collect(),
            },
        )
        .created
        .iter()
        .find_map(|entity| match entity {
            ChangedEntity::Field(id) => Some(*id),
            _ => None,
        })
        .expect("a field was created")
    }

    fn option(core: &Core, field: FieldId, name: &str) -> OptionId {
        match core
            .query(&Query::ListFields {
                project: None,
                include_deleted: true,
            })
            .unwrap()
        {
            QueryResult::Fields(fields) => {
                fields
                    .into_iter()
                    .find(|def| def.id == field)
                    .unwrap()
                    .options
                    .into_iter()
                    .find(|option| option.name == name)
                    .unwrap_or_else(|| panic!("no option {name}"))
                    .id
            }
            other => panic!("not fields: {other:?}"),
        }
    }

    fn detail(core: &Core, id: NodeId) -> ItemDetail {
        match core
            .query(&Query::GetItem {
                id,
                include_deleted: false,
            })
            .unwrap()
        {
            QueryResult::Item(Some(detail)) => *detail,
            other => panic!("not an item: {other:?}"),
        }
    }

    fn page_of(core: &Core, query: &Query) -> ItemPage {
        match core.query(query).unwrap() {
            QueryResult::Items(page) => page,
            other => panic!("not items: {other:?}"),
        }
    }

    fn history_of(core: &Core, entity: HistoryEntity) -> HistoryPage {
        match core
            .query(&Query::History {
                entity,
                page: Page::default(),
            })
            .unwrap()
        {
            QueryResult::History(page) => page,
            other => panic!("not history: {other:?}"),
        }
    }

    /// A project with an epic and, under it, a task assigned to Bob (a human) with every kind of
    /// reference: a status, a priority, dates, a single select value and a person value.
    struct Scene {
        _tmp: TempDir,
        core: Core,
        keel: NodeId,
        epic: NodeId,
        task: NodeId,
        bob: PersonId,
        size: FieldId,
        owner: FieldId,
        medium: OptionId,
    }

    fn scene() -> Scene {
        let (tmp, mut core, keel) = workspace();
        run(&mut core, create_person(PersonKind::Human, "Bob"));
        let bob = person_id(&core, "Bob");
        let size = create_field(
            &mut core,
            "Size",
            FieldType::SingleSelect,
            &["Small", "Medium"],
        );
        let owner = create_field(&mut core, "Owner", FieldType::Person, &[]);
        for field in [size, owner] {
            run(
                &mut core,
                Command::EnableFieldForProject {
                    field,
                    project: keel,
                },
            );
        }
        let medium = option(&core, size, "Medium");
        let epic = make(&mut core, NodeKind::Epic, keel, "Launch");
        let created = run(
            &mut core,
            Command::CreateItem {
                kind: NodeKind::Task,
                parent: epic,
                title: "Ship it".to_owned(),
                place: keel_core::Place::Last,
                status: None,
                assignees: BTreeSet::from([bob]),
                start_date: Some("2026-03-01".parse().unwrap()),
                due_date: Some("2026-03-15".parse().unwrap()),
                priority: Some(Priority::High),
                fields: BTreeMap::from([
                    (size, json!(medium.to_string())),
                    (owner, json!(bob.to_string())),
                ]),
            },
        );
        let task = crate::common::created_item(&created);
        let doing = status(&core, "In progress");
        run(
            &mut core,
            Command::SetStatus {
                id: task,
                status: doing,
            },
        );
        Scene {
            _tmp: tmp,
            core,
            keel,
            epic,
            task,
            bob,
            size,
            owner,
            medium,
        }
    }

    fn all_items(core: &Core, keel: NodeId) -> ItemPage {
        page_of(
            core,
            &Query::Items(ItemQuery {
                filter: Filter::Predicate(Predicate::Project {
                    projects: vec![keel],
                }),
                page: Page {
                    limit: MAX_PAGE_LIMIT,
                    offset: 0,
                },
                ..ItemQuery::default()
            }),
        )
    }

    // ---- what an item shows ----------------------------------------------------------------

    #[test]
    fn an_item_shows_the_names_beside_the_ids() {
        let s = scene();
        let page = all_items(&s.core, s.keel);
        let view = view_item_page(&s.core, &page).unwrap();
        assert_eq!(view.total, page.total);
        assert_eq!(view.total, 3);

        let task = view.rows.iter().find(|row| row.id == s.task).unwrap();
        assert_eq!(task.key, "KEEL-2");
        assert_eq!(task.kind, NodeKind::Task);
        assert_eq!(task.title, "Ship it");
        assert_eq!(task.project.id, s.keel);
        assert_eq!(task.project.key.as_deref(), Some("KEEL"));
        assert_eq!(task.project.name.as_deref(), Some("Keel"));
        let parent = task.parent.as_ref().unwrap();
        assert_eq!(parent.id, s.epic);
        assert_eq!(parent.key.as_deref(), Some("KEEL-1"));
        assert_eq!(parent.title.as_deref(), Some("Launch"));
        let status = task.status.as_ref().unwrap();
        assert_eq!(status.name.as_deref(), Some("In progress"));
        assert_eq!(status.category, Some(StatusCategory::InProgress));
        assert_eq!(task.priority, Some(Priority::High));
        assert_eq!(task.start_date.unwrap().to_string(), "2026-03-01");
        assert_eq!(task.due_date.unwrap().to_string(), "2026-03-15");
        assert_eq!(task.assignees.len(), 1);
        assert_eq!(task.assignees[0].id, s.bob);
        assert_eq!(task.assignees[0].name.as_deref(), Some("Bob"));
        assert_eq!(task.assignees[0].kind, Some(PersonKind::Human));
        assert!(!task.assignees[0].deleted);
        assert_eq!(task.fields.len(), 2);
        let size = task.fields.iter().find(|f| f.field.id == s.size).unwrap();
        assert_eq!(size.field.name.as_deref(), Some("Size"));
        assert_eq!(size.field.field_type, Some(FieldType::SingleSelect));
        assert_eq!(
            size.value,
            json!({"type": "single_select", "value": s.medium.to_string()})
        );
        assert!(size.readable);
        assert_eq!(size.options.len(), 1);
        assert_eq!(size.options[0].name.as_deref(), Some("Medium"));
        let owner = task.fields.iter().find(|f| f.field.id == s.owner).unwrap();
        assert_eq!(owner.person.as_ref().unwrap().name.as_deref(), Some("Bob"));

        // The epic is a row of the page: its parent is the project, and its status the first
        // one of the workflow.
        let epic = view.rows.iter().find(|row| row.id == s.epic).unwrap();
        assert_eq!(epic.parent.as_ref().unwrap().id, s.keel);
        assert_eq!(epic.parent.as_ref().unwrap().key.as_deref(), Some("KEEL"));
        assert_eq!(epic.status.as_ref().unwrap().name.as_deref(), Some("To do"));

        // A project is a node too: it has no parent, no status, and is its own project.
        let project = view.rows.iter().find(|row| row.id == s.keel).unwrap();
        assert_eq!(project.kind, NodeKind::Project);
        assert_eq!(project.key, "KEEL");
        assert!(project.parent.is_none() && project.status.is_none());
        assert_eq!(project.project.id, s.keel);
    }

    #[test]
    fn the_detail_adds_the_description_the_audit_and_the_unreadable_fields() {
        let mut s = scene();
        run(
            &mut s.core,
            Command::SetDescription {
                id: s.task,
                text: "Tag the release".to_owned(),
            },
        );
        let view = view_item(&s.core, &detail(&s.core, s.task)).unwrap();
        assert_eq!(view.description, "Tag the release");
        assert_eq!(view.audit.created_by.id, author(1).person);
        assert_eq!(view.audit.created_by.name.as_deref(), Some("Ada"));
        assert_eq!(view.audit.updated_by.name.as_deref(), Some("Ada"));
        assert!(view.audit.updated_at >= view.audit.created_at);
        assert_eq!(view.audit.deleted, None::<DeletionView>);
        assert_eq!(view.unreadable_fields.len(), 0);
        assert_eq!(
            view.item.parent.as_ref().unwrap().title.as_deref(),
            Some("Launch")
        );

        // The same detail by key, after the person field became a text field.
        run(
            &mut s.core,
            Command::ChangeFieldType {
                field: s.owner,
                new_type: FieldType::Text,
            },
        );
        let QueryResult::Item(Some(by_key)) = s
            .core
            .query(&Query::ItemByKey {
                key: "keel-2".to_owned(),
                include_deleted: false,
            })
            .unwrap()
        else {
            panic!("no item by key");
        };
        let again = view_item(&s.core, &by_key).unwrap();
        assert_eq!(again.item.id, s.task);
        // A person value does not convert to text: the type change clears it, and an empty value
        // is readable.
        assert_eq!(again.unreadable_fields.len(), 0);
        let owner = again
            .item
            .fields
            .iter()
            .find(|f| f.field.id == s.owner)
            .unwrap();
        assert_eq!(owner.field.field_type, Some(FieldType::Text));
        assert_eq!(owner.value, Value::Null, "the person value was cleared");
        assert!(owner.readable);
    }

    #[test]
    fn a_value_of_another_type_is_listed_by_name_as_unreadable() {
        let (tmp, mut core, keel) = workspace();
        let dir = tmp.path("ws");
        let estimate = create_field(&mut core, "Estimate", FieldType::Number, &[]);
        run(
            &mut core,
            Command::EnableFieldForProject {
                field: estimate,
                project: keel,
            },
        );
        drop(core);
        // A task created as a number meets a concurrent type change to text: the value stays,
        // as a number, in a text field.
        let other = tmp.path("other");
        copy_dir(&dir, &other);
        let mut a = Core::open(&dir, config(1, 11)).unwrap();
        let mut b = Core::open(&other, config(2, 22)).unwrap();
        run(
            &mut a,
            Command::ChangeFieldType {
                field: estimate,
                new_type: FieldType::Text,
            },
        );
        let created = b
            .execute(
                &author(2),
                Command::CreateItem {
                    kind: NodeKind::Task,
                    parent: keel,
                    title: "Sized".to_owned(),
                    place: keel_core::Place::Last,
                    status: None,
                    assignees: BTreeSet::new(),
                    start_date: None,
                    due_date: None,
                    priority: None,
                    fields: BTreeMap::from([(estimate, json!(4))]),
                },
            )
            .unwrap();
        let task = crate::common::created_item(&created);
        let for_a = b.export_updates_since(&a.version().unwrap()).unwrap();
        a.import_updates(&for_a).unwrap();

        let item = detail(&a, task);
        assert_eq!(item.unreadable_fields, [estimate]);
        let view = view_item(&a, &item).unwrap();
        assert_eq!(view.unreadable_fields.len(), 1);
        assert_eq!(view.unreadable_fields[0].id, estimate);
        assert_eq!(view.unreadable_fields[0].name.as_deref(), Some("Estimate"));
        let value = &view.item.fields[0];
        assert!(!value.readable);
        assert_eq!(value.value, json!({"type": "number", "value": 4.0}));
        assert!(value.options.is_empty() && value.person.is_none());
    }

    #[test]
    fn a_search_hit_keeps_its_matches_and_the_page_its_total() {
        let mut s = scene();
        run(
            &mut s.core,
            Command::SetDescription {
                id: s.task,
                text: "Tag the release and publish".to_owned(),
            },
        );
        let page = page_of(
            &s.core,
            &Query::Search(SearchQuery {
                text: "ship".to_owned(),
                page: Page {
                    limit: 1,
                    offset: 0,
                },
                ..SearchQuery::default()
            }),
        );
        let view = view_item_page(&s.core, &page).unwrap();
        assert_eq!(view.total, page.total);
        assert_eq!(view.rows.len(), 1);
        assert_eq!(view.rows[0].id, s.task);
        let found = view.rows[0].search.as_ref().unwrap();
        assert_eq!(found.title.len(), 1);
        assert_eq!(Some(found), page.rows[0].search.as_ref());

        let by_description = page_of(
            &s.core,
            &Query::Search(SearchQuery {
                text: "publish".to_owned(),
                ..SearchQuery::default()
            }),
        );
        let view = view_item_page(&s.core, &by_description).unwrap();
        let excerpt = view.rows[0]
            .search
            .as_ref()
            .unwrap()
            .excerpt
            .as_ref()
            .unwrap();
        assert!(excerpt.text.contains("publish"));
        assert_eq!(
            serde_json::to_value(&view.rows[0]).unwrap()["search"]["excerpt"]["text"],
            json!("Tag the release and publish")
        );

        // A row of any other query has no `search` key at all.
        let listed = view_item_page(&s.core, &all_items(&s.core, s.keel)).unwrap();
        assert!(
            serde_json::to_value(&listed.rows[0])
                .unwrap()
                .get("search")
                .is_none()
        );
    }

    #[test]
    fn the_children_of_an_epic_are_shown_under_it() {
        let s = scene();
        let children = page_of(
            &s.core,
            &Query::ListChildren {
                parent: s.epic,
                include_deleted: false,
            },
        );
        let view = view_item_page(&s.core, &children).unwrap();
        assert_eq!(view.total, 1);
        assert_eq!(view.rows[0].id, s.task);
        assert_eq!(
            view.rows[0].parent.as_ref().unwrap().title.as_deref(),
            Some("Launch")
        );
    }

    #[test]
    fn projects_show_their_workflow_and_fields_by_name() {
        let s = scene();
        let node = project(&s.core, s.keel).unwrap();
        let view = view_project(&s.core, &node).unwrap();
        assert_eq!(view.key, "KEEL");
        assert_eq!(view.name, "Keel");
        assert_eq!(
            view.workflow.as_ref().unwrap().name.as_deref(),
            Some("Default")
        );
        assert_eq!(
            view.enabled_fields
                .iter()
                .map(|field| field.name.as_deref().unwrap())
                .collect::<Vec<_>>(),
            ["Size", "Owner"]
        );
        assert_eq!(view.next_item_number, Some(3));
        assert_eq!(view.audit.created_by.name.as_deref(), Some("Ada"));
        assert!(!view.deleted);

        let QueryResult::Projects(all) = s
            .core
            .query(&Query::ListProjects {
                include_deleted: false,
            })
            .unwrap()
        else {
            panic!("not projects");
        };
        assert_eq!(view_projects(&s.core, &all).unwrap(), [view]);
    }

    // ---- the failure scenario --------------------------------------------------------------

    struct Pair {
        _tmp: TempDir,
        a: Core,
        b: Core,
    }

    fn pair(setup: impl FnOnce(&mut Core)) -> Pair {
        let tmp = TempDir::new();
        let a_dir = tmp.path("a");
        let mut base = create(&a_dir);
        setup(&mut base);
        drop(base);
        let b_dir = tmp.path("b");
        copy_dir(&a_dir, &b_dir);
        let a = Core::open(&a_dir, config(1, 11)).unwrap();
        let b = Core::open(&b_dir, config(2, 22)).unwrap();
        Pair { _tmp: tmp, a, b }
    }

    fn settle(a: &mut Core, b: &mut Core) {
        for _ in 0..4 {
            let for_b = a.export_updates_since(&b.version().unwrap()).unwrap();
            let for_a = b.export_updates_since(&a.version().unwrap()).unwrap();
            b.import_updates(&for_b).unwrap();
            a.import_updates(&for_a).unwrap();
            if a.version().unwrap() == b.version().unwrap() {
                return;
            }
        }
        panic!("the replicas did not converge");
    }

    #[test]
    fn an_item_with_a_deleted_status_assignee_and_option_still_shows_everything() {
        let mut ids = None;
        let mut p = pair(|core| {
            let keel = {
                run(core, create_project("Keel", "KEEL"));
                project_id(core, "KEEL")
            };
            run(core, create_person(PersonKind::Human, "Bob"));
            let bob = person_id(core, "Bob");
            let size = create_field(core, "Size", FieldType::SingleSelect, &["Small", "Medium"]);
            run(
                core,
                Command::EnableFieldForProject {
                    field: size,
                    project: keel,
                },
            );
            let medium = option(core, size, "Medium");
            let created = run(
                core,
                Command::CreateItem {
                    kind: NodeKind::Task,
                    parent: keel,
                    title: "Doomed".to_owned(),
                    place: keel_core::Place::Last,
                    status: None,
                    assignees: BTreeSet::from([bob]),
                    start_date: None,
                    due_date: None,
                    priority: None,
                    fields: BTreeMap::from([(size, json!(medium.to_string()))]),
                },
            );
            ids = Some((
                keel,
                bob,
                size,
                medium,
                crate::common::created_item(&created),
            ));
        });
        let (keel, bob, size, medium, task) = ids.unwrap();
        let doing = status(&p.a, "In progress");
        let todo = status(&p.a, "To do");

        // One replica deletes the status while the other moves the task onto it.
        run(
            &mut p.a,
            Command::DeleteStatus {
                status: doing,
                move_items_to: todo,
            },
        );
        p.b.execute(
            &author(2),
            Command::SetStatus {
                id: task,
                status: doing,
            },
        )
        .unwrap();
        settle(&mut p.a, &mut p.b);
        // The person and the option are deleted afterwards; the task keeps both.
        run(&mut p.a, Command::DeletePerson { id: bob });
        run(
            &mut p.a,
            Command::DeleteFieldOption {
                field: size,
                option: medium,
            },
        );

        let item = detail(&p.a, task);
        assert_eq!(
            item.node.status,
            Some(doing),
            "the stored status is the deleted one"
        );
        for view in [
            view_item(&p.a, &item).unwrap().item,
            view_item_page(&p.a, &all_items(&p.a, keel))
                .unwrap()
                .rows
                .into_iter()
                .find(|row| row.id == task)
                .unwrap(),
        ] {
            let shown = view.status.as_ref().expect("a fallback status is shown");
            assert_eq!(shown.id, todo);
            assert_eq!(shown.name.as_deref(), Some("To do"));
            assert_eq!(shown.category, Some(StatusCategory::Todo));
            assert!(!shown.deleted);

            assert_eq!(view.assignees.len(), 1);
            assert_eq!(view.assignees[0].id, bob);
            assert_eq!(view.assignees[0].name.as_deref(), Some("Bob"));
            assert!(view.assignees[0].deleted);

            assert_eq!(view.fields.len(), 1);
            let value = &view.fields[0];
            assert!(value.readable);
            assert_eq!(value.options.len(), 1);
            assert_eq!(value.options[0].id, medium);
            assert_eq!(value.options[0].name.as_deref(), Some("Medium"));
            assert!(value.options[0].deleted);
        }
    }

    #[test]
    fn a_reference_that_resolves_to_nothing_shows_its_id_and_no_name() {
        let s = scene();
        let mut page = all_items(&s.core, s.keel);
        let stranger_status: StatusId = "01900000-0000-7000-8000-0000000000a1".parse().unwrap();
        let stranger_person: PersonId = "01900000-0000-7000-8000-0000000000a2".parse().unwrap();
        let stranger_field: FieldId = "01900000-0000-7000-8000-0000000000a3".parse().unwrap();
        let stranger_node: NodeId = "01900000-0000-7000-8000-0000000000a4".parse().unwrap();
        let stranger_project: NodeId = "01900000-0000-7000-8000-0000000000a5".parse().unwrap();
        let row = page
            .rows
            .iter_mut()
            .find(|row| row.node.id == s.task)
            .unwrap();
        row.shown_status = Some(stranger_status);
        row.shown_parent = Some(stranger_node);
        row.project = stranger_project;
        row.node.assignees.insert(stranger_person);
        row.node
            .field_values
            .insert(stranger_field, json!({"type": "text", "value": "x"}));

        let view = view_item_page(&s.core, &page).unwrap();
        let task = view.rows.iter().find(|row| row.id == s.task).unwrap();
        let status = task.status.as_ref().unwrap();
        assert_eq!(
            (
                status.id,
                status.name.as_deref(),
                status.category,
                status.deleted
            ),
            (stranger_status, None, None, false)
        );
        let parent = task.parent.as_ref().unwrap();
        assert_eq!(
            (
                parent.id,
                parent.kind,
                parent.key.as_deref(),
                parent.title.as_deref()
            ),
            (stranger_node, None, None, None)
        );
        assert_eq!(task.project.id, stranger_project);
        assert_eq!(
            (task.project.key.as_deref(), task.project.name.as_deref()),
            (None, None)
        );
        let person = task
            .assignees
            .iter()
            .find(|p| p.id == stranger_person)
            .unwrap();
        assert_eq!(
            (person.name.as_deref(), person.kind, person.deleted),
            (None, None, false)
        );
        let field = task
            .fields
            .iter()
            .find(|f| f.field.id == stranger_field)
            .unwrap();
        assert_eq!(field.field.name, None);
        assert_eq!(field.field.field_type, None);
        assert!(!field.readable);
        assert_eq!(field.value, json!({"type": "text", "value": "x"}));
        // Nothing else was dropped.
        assert_eq!(task.assignees.len(), 2);
        assert_eq!(task.fields.len(), 3);
    }

    // ---- history ---------------------------------------------------------------------------

    #[test]
    fn a_history_entry_names_who_did_what_to_which_entity() {
        let mut s = scene();
        let page = history_of(&s.core, HistoryEntity::Node(s.task));
        let view = view_history(&s.core, &page).unwrap();
        assert_eq!(view.total, page.total);
        assert_eq!(view.entries.len(), page.entries.len());

        let moved = &view.entries[0];
        assert_eq!(moved.command, "set_status");
        assert_eq!(moved.author.id, author(1).person);
        assert_eq!(moved.author.name.as_deref(), Some("Ada"));
        assert_eq!(moved.author.kind, keel_core::AuthorKind::Human);
        assert_eq!(moved.client, keel_core::Client::Cli);
        assert_eq!(moved.time, page.entries[0].ts);
        assert_eq!(moved.entity.kind, "node");
        assert_eq!(
            moved.entity.id.as_deref(),
            Some(s.task.to_string().as_str())
        );
        assert_eq!(moved.entity.key.as_deref(), Some("KEEL-2"));
        assert_eq!(moved.entity.title.as_deref(), Some("Ship it"));
        let change = moved
            .changes
            .iter()
            .find(|c| c.field == "status_id")
            .unwrap();
        let name = |refs: &[keel_core::NamedRef]| match refs {
            [keel_core::NamedRef::Status(status)] => status.name.clone().unwrap(),
            other => panic!("not one status: {other:?}"),
        };
        assert_eq!(name(&change.old_refs), "To do");
        assert_eq!(name(&change.new_refs), "In progress");

        // The creation names the people and the custom field a change is about.
        let created = view.entries.last().unwrap();
        assert_eq!(created.command, "create_item");
        let assignee = created
            .changes
            .iter()
            .find(|c| c.field == format!("assignee_ids.{}", s.bob))
            .unwrap();
        match assignee.subject.as_ref().unwrap() {
            keel_core::NamedRef::Person(person) => {
                assert_eq!((person.id, person.name.as_deref()), (s.bob, Some("Bob")));
            }
            other => panic!("not a person: {other:?}"),
        }
        let size = created
            .changes
            .iter()
            .find(|c| c.field == format!("fields.{}", s.size))
            .unwrap();
        match (size.subject.as_ref().unwrap(), size.new_refs.as_slice()) {
            (keel_core::NamedRef::Field(field), [keel_core::NamedRef::Option(option)]) => {
                assert_eq!(field.name.as_deref(), Some("Size"));
                assert_eq!(option.name.as_deref(), Some("Medium"));
            }
            other => panic!("not a field with an option: {other:?}"),
        }
        let owner = created
            .changes
            .iter()
            .find(|c| c.field == format!("fields.{}", s.owner))
            .unwrap();
        match owner.new_refs.as_slice() {
            [keel_core::NamedRef::Person(person)] => {
                assert_eq!(person.name.as_deref(), Some("Bob"));
            }
            other => panic!("not a person: {other:?}"),
        }

        // A person and an option deleted later are still named, marked as deleted.
        run(&mut s.core, Command::DeletePerson { id: s.bob });
        run(
            &mut s.core,
            Command::DeleteFieldOption {
                field: s.size,
                option: s.medium,
            },
        );
        let after = view_history(&s.core, &page).unwrap();
        let created = after.entries.last().unwrap();
        let assignee = created
            .changes
            .iter()
            .find(|c| c.field == format!("assignee_ids.{}", s.bob))
            .unwrap();
        assert!(matches!(
            assignee.subject.as_ref().unwrap(),
            keel_core::NamedRef::Person(person) if person.deleted && person.name.as_deref() == Some("Bob")
        ));
        let size = created
            .changes
            .iter()
            .find(|c| c.field == format!("fields.{}", s.size))
            .unwrap();
        assert!(matches!(
            size.new_refs.as_slice(),
            [keel_core::NamedRef::Option(option)] if option.deleted
        ));
    }

    #[test]
    fn a_history_entry_names_what_a_value_chose_after_its_field_changed_type() {
        let mut s = scene();
        for field in [s.owner, s.size] {
            run(
                &mut s.core,
                Command::ChangeFieldType {
                    field,
                    new_type: FieldType::Text,
                },
            );
        }
        let page = history_of(&s.core, HistoryEntity::Node(s.task));
        let view = view_history(&s.core, &page).unwrap();
        let named = |refs: &[keel_core::NamedRef]| -> Vec<String> {
            refs.iter()
                .map(|named| match named {
                    keel_core::NamedRef::Person(person) => person.name.clone().unwrap(),
                    keel_core::NamedRef::Option(option) => option.name.clone().unwrap(),
                    other => panic!("not a person or an option: {other:?}"),
                })
                .collect()
        };
        let changes = |field: FieldId| {
            view.entries
                .iter()
                .flat_map(|entry| &entry.changes)
                .filter(|change| change.field == format!("fields.{field}"))
                .collect::<Vec<_>>()
        };

        // The creation wrote both values as the types the fields had then.
        let owner = changes(s.owner);
        let created = owner.last().unwrap();
        assert_eq!(named(&created.new_refs), ["Bob"]);
        // The conversion that cleared the person names the person it cleared.
        assert!(owner.len() >= 2, "{owner:?}");
        assert_eq!(named(&owner[0].old_refs), ["Bob"]);
        assert_eq!(named(&owner[0].new_refs), Vec::<String>::new());

        let size = changes(s.size);
        assert_eq!(named(&size.last().unwrap().new_refs), ["Medium"]);
        assert!(size.len() >= 2, "{size:?}");
        assert_eq!(named(&size[0].old_refs), ["Medium"]);
    }

    #[test]
    fn the_activity_names_workflow_statuses_and_unknown_authors() {
        let s = scene();
        let QueryResult::History(activity) = s
            .core
            .query(&Query::Activity {
                since: None,
                page: Page {
                    limit: MAX_PAGE_LIMIT,
                    offset: 0,
                },
            })
            .unwrap()
        else {
            panic!("not history");
        };
        let view = view_history(&s.core, &activity).unwrap();
        assert_eq!(view.entries.len(), activity.entries.len());
        assert!(view.entries.iter().all(|entry| {
            entry.author.name.is_some() || entry.author.kind == keel_core::AuthorKind::System
        }));
        // The workspace's first commit is authored by the system person, who has no row.
        let titles: BTreeSet<_> = view
            .entries
            .iter()
            .filter_map(|entry| entry.entity.title.as_deref())
            .collect();
        assert!(titles.contains("Ship it") && titles.contains("Bob") && titles.contains("Size"));

        let workflow = workflow(&s.core);
        let page = history_of(&s.core, HistoryEntity::Workflow(workflow.id));
        let view = view_history(&s.core, &page).unwrap();
        assert_ne!(view.entries.len(), 0);
        let named: Vec<&str> = view
            .entries
            .iter()
            .flat_map(|entry| &entry.changes)
            .filter_map(|change| match &change.subject {
                Some(keel_core::NamedRef::Status(status)) => status.name.as_deref(),
                _ => None,
            })
            .collect();
        assert!(named.contains(&"In progress"), "{named:?}");
        assert_eq!(view.entries[0].entity.title.as_deref(), Some("Default"));
    }

    // ---- the names of the JSON fields ------------------------------------------------------

    /// The row of the task as `view_item_page` and `view_item` show it in `scene`.
    fn task_json(s: &Scene) -> Value {
        let bob =
            json!({"id": s.bob.to_string(), "name": "Bob", "kind": "human", "deleted": false});
        json!({
            "id": s.task.to_string(),
            "key": "KEEL-2",
            "kind": "task",
            "title": "Ship it",
            "project": {"id": s.keel.to_string(), "key": "KEEL", "name": "Keel", "deleted": false},
            "parent": {
                "id": s.epic.to_string(), "kind": "epic", "key": "KEEL-1", "title": "Launch",
                "deleted": false
            },
            "status": {
                "id": status(&s.core, "In progress").to_string(), "name": "In progress",
                "category": "in_progress", "deleted": false
            },
            "priority": "high",
            "start_date": "2026-03-01",
            "due_date": "2026-03-15",
            "assignees": [bob.clone()],
            "fields": [
                {
                    "field": {
                        "id": s.size.to_string(), "name": "Size", "field_type": "single_select",
                        "deleted": false
                    },
                    "value": {"type": "single_select", "value": s.medium.to_string()},
                    "readable": true,
                    "options": [{"id": s.medium.to_string(), "name": "Medium", "deleted": false}],
                    "person": null
                },
                {
                    "field": {
                        "id": s.owner.to_string(), "name": "Owner", "field_type": "person",
                        "deleted": false
                    },
                    "value": {"type": "person", "value": s.bob.to_string()},
                    "readable": true,
                    "options": [],
                    "person": bob
                }
            ],
            "deleted": false
        })
    }

    #[test]
    fn the_json_field_names_of_a_page_with_a_search_hit_are_fixed() {
        let mut s = scene();
        run(
            &mut s.core,
            Command::SetDescription {
                id: s.task,
                text: "Ship the release".to_owned(),
            },
        );
        let page = page_of(
            &s.core,
            &Query::Search(SearchQuery {
                text: "ship".to_owned(),
                ..SearchQuery::default()
            }),
        );
        let mut row = task_json(&s);
        row["search"] = json!({
            "title": [{"start": 0, "end": 4}],
            "excerpt": {
                "text": "Ship the release",
                "ranges": [{"start": 0, "end": 4}],
                "cut_before": false,
                "cut_after": false
            }
        });
        assert_eq!(
            serde_json::to_value(view_item_page(&s.core, &page).unwrap()).unwrap(),
            json!({"rows": [row], "total": 1})
        );
    }

    #[test]
    fn the_json_field_names_of_a_deleted_detail_are_fixed() {
        let mut s = scene();
        run(
            &mut s.core,
            Command::SetDescription {
                id: s.task,
                text: "Tag the release".to_owned(),
            },
        );
        run(&mut s.core, Command::DeleteItem { id: s.epic });
        let QueryResult::Item(Some(item)) = s
            .core
            .query(&Query::GetItem {
                id: s.task,
                include_deleted: true,
            })
            .unwrap()
        else {
            panic!("no item");
        };
        let ada = json!({"id": author(1).person.to_string(), "name": "Ada", "kind": "human", "deleted": false});
        let mut expected = task_json(&s);
        expected["parent"]["deleted"] = json!(true);
        expected["deleted"] = json!(true);
        expected["description"] = json!("Tag the release");
        expected["audit"] = json!({
            "created_at": item.node.audit.created_at,
            "created_by": ada.clone(),
            "updated_at": item.node.audit.updated_at,
            "updated_by": ada.clone(),
            "deleted": {
                "at": item.node.tombstone.as_ref().unwrap().deleted_at,
                "by": ada,
                "cascaded_from": s.epic.to_string()
            }
        });
        expected["unreadable_fields"] = json!([]);
        assert_eq!(
            serde_json::to_value(view_item(&s.core, &item).unwrap()).unwrap(),
            expected
        );
    }

    #[test]
    fn the_json_field_names_of_a_history_page_are_fixed() {
        let mut s = scene();
        run(
            &mut s.core,
            Command::SetDescription {
                id: s.task,
                text: "Tag the release".to_owned(),
            },
        );
        run(&mut s.core, Command::DeleteItem { id: s.epic });

        // One entry per command, kept to the changes that name something, so that the whole
        // page can be written out.
        let entry = |entity: HistoryEntity, command: &str, fields: &[String]| {
            let mut entry = history_of(&s.core, entity)
                .entries
                .into_iter()
                .find(|entry| {
                    entry.command == command
                        && entry
                            .changes
                            .iter()
                            .any(|change| fields.contains(&change.field))
                })
                .unwrap_or_else(|| panic!("no {command} entry"));
            entry
                .changes
                .retain(|change| fields.contains(&change.field));
            entry
        };
        let own = |names: &[&str]| {
            names
                .iter()
                .map(|name| (*name).to_owned())
                .collect::<Vec<_>>()
        };
        let workflow = workflow(&s.core);
        let page = HistoryPage {
            entries: vec![
                entry(
                    HistoryEntity::Node(s.task),
                    "delete_item",
                    &own(&["deleted_with"]),
                ),
                entry(
                    HistoryEntity::Node(s.task),
                    "set_description",
                    &own(&["description"]),
                ),
                entry(
                    HistoryEntity::Node(s.task),
                    "set_status",
                    &own(&["status_id"]),
                ),
                entry(
                    HistoryEntity::Node(s.task),
                    "create_item",
                    &[
                        format!("assignee_ids.{}", s.bob),
                        format!("fields.{}", s.size),
                        format!("fields.{}", s.owner),
                    ],
                ),
                entry(
                    HistoryEntity::Node(s.keel),
                    "create_project",
                    &own(&["workflow_id"]),
                ),
                entry(
                    HistoryEntity::Field(s.size),
                    "create_field",
                    &[format!("options.{}.name", s.medium)],
                ),
            ],
            total: 6,
        };
        let times: Vec<_> = page.entries.iter().map(|entry| json!(entry.ts)).collect();
        let ada = json!({"id": author(1).person.to_string(), "name": "Ada", "kind": "human", "deleted": false});
        let bob = json!({
            "type": "person", "id": s.bob.to_string(), "name": "Bob", "kind": "human",
            "deleted": false
        });
        let task =
            json!({"kind": "node", "id": s.task.to_string(), "key": "KEEL-2", "title": "Ship it"});
        let status = |name: &str, category: &str| {
            let id = status(&s.core, name);
            json!({"type": "status", "id": id.to_string(), "name": name, "category": category, "deleted": false})
        };
        let size = json!({"type": "field", "id": s.size.to_string(), "name": "Size", "field_type": "single_select", "deleted": false});
        let owner = json!({"type": "field", "id": s.owner.to_string(), "name": "Owner", "field_type": "person", "deleted": false});
        let medium = json!({"type": "option", "id": s.medium.to_string(), "name": "Medium", "deleted": false});
        let in_progress = status("In progress", "in_progress");
        let todo = status("To do", "todo");
        let entry_json = |n: usize, command: &str, entity: Value, changes: Value| {
            json!({
                "time": times[n], "author": ada, "client": "cli", "command": command,
                "entity": entity, "changes": changes
            })
        };
        assert_eq!(
            serde_json::to_value(view_history(&s.core, &page).unwrap()).unwrap(),
            json!({
                "entries": [
                    entry_json(0, "delete_item", task.clone(), json!([{
                        "field": "deleted_with", "old": null, "new": s.epic.to_string(),
                        "subject": null, "old_refs": [], "new_refs": []
                    }])),
                    entry_json(1, "set_description", task.clone(), json!([{
                        "field": "description", "old": null, "new": null,
                        "delta": {"added": 15, "removed": 0},
                        "subject": null, "old_refs": [], "new_refs": []
                    }])),
                    entry_json(2, "set_status", task.clone(), json!([{
                        "field": "status_id", "old": todo["id"], "new": in_progress["id"],
                        "subject": null, "old_refs": [todo], "new_refs": [in_progress]
                    }])),
                    entry_json(3, "create_item", task, json!([
                        {
                            "field": format!("assignee_ids.{}", s.bob), "old": null, "new": true,
                            "subject": bob, "old_refs": [], "new_refs": []
                        },
                        {
                            "field": format!("fields.{}", s.size), "old": null,
                            "new": {"type": "single_select", "value": s.medium.to_string()},
                            "subject": size, "old_refs": [], "new_refs": [medium]
                        },
                        {
                            "field": format!("fields.{}", s.owner), "old": null,
                            "new": {"type": "person", "value": s.bob.to_string()},
                            "subject": owner, "old_refs": [], "new_refs": [bob]
                        }
                    ])),
                    entry_json(
                        4, "create_project",
                        json!({"kind": "node", "id": s.keel.to_string(), "key": "KEEL", "title": "Keel"}),
                        json!([{
                            "field": "workflow_id", "old": null, "new": workflow.id.to_string(),
                            "subject": null, "old_refs": [],
                            "new_refs": [{
                                "type": "workflow", "id": workflow.id.to_string(),
                                "name": "Default", "deleted": false
                            }]
                        }])
                    ),
                    entry_json(
                        5, "create_field",
                        json!({"kind": "field", "id": s.size.to_string(), "key": null, "title": "Size"}),
                        json!([{
                            "field": format!("options.{}.name", s.medium), "old": null,
                            "new": "Medium", "subject": medium, "old_refs": [], "new_refs": []
                        }])
                    )
                ],
                "total": 6
            })
        );
    }

    #[test]
    fn the_json_field_names_are_fixed() {
        let s = scene();
        let item = detail(&s.core, s.task);
        let view = view_item(&s.core, &item).unwrap();
        let ada = json!({"id": author(1).person.to_string(), "name": "Ada", "kind": "human", "deleted": false});
        let bob =
            json!({"id": s.bob.to_string(), "name": "Bob", "kind": "human", "deleted": false});
        let in_progress = workflow(&s.core)
            .live_statuses()
            .into_iter()
            .find(|status| status.name == "In progress")
            .unwrap()
            .id;
        assert_eq!(
            serde_json::to_value(&view).unwrap(),
            json!({
                "id": s.task.to_string(),
                "key": "KEEL-2",
                "kind": "task",
                "title": "Ship it",
                "project": {"id": s.keel.to_string(), "key": "KEEL", "name": "Keel", "deleted": false},
                "parent": {
                    "id": s.epic.to_string(), "kind": "epic", "key": "KEEL-1", "title": "Launch",
                    "deleted": false
                },
                "status": {
                    "id": in_progress.to_string(), "name": "In progress",
                    "category": "in_progress", "deleted": false
                },
                "priority": "high",
                "start_date": "2026-03-01",
                "due_date": "2026-03-15",
                "assignees": [bob.clone()],
                "fields": [
                    {
                        "field": {
                            "id": s.size.to_string(), "name": "Size", "field_type": "single_select",
                            "deleted": false
                        },
                        "value": {"type": "single_select", "value": s.medium.to_string()},
                        "readable": true,
                        "options": [{"id": s.medium.to_string(), "name": "Medium", "deleted": false}],
                        "person": null
                    },
                    {
                        "field": {
                            "id": s.owner.to_string(), "name": "Owner", "field_type": "person",
                            "deleted": false
                        },
                        "value": {"type": "person", "value": s.bob.to_string()},
                        "readable": true,
                        "options": [],
                        "person": bob
                    }
                ],
                "deleted": false,
                "description": "",
                "audit": {
                    "created_at": item.node.audit.created_at,
                    "created_by": ada.clone(),
                    "updated_at": item.node.audit.updated_at,
                    "updated_by": ada.clone(),
                    "deleted": null
                },
                "unreadable_fields": []
            })
        );

        let node = project(&s.core, s.keel).unwrap();
        let project_json = serde_json::to_value(view_project(&s.core, &node).unwrap()).unwrap();
        assert_eq!(
            project_json,
            json!({
                "id": s.keel.to_string(),
                "key": "KEEL",
                "name": "Keel",
                "workflow": {
                    "id": node.workflow.unwrap().to_string(), "name": "Default", "deleted": false
                },
                "enabled_fields": [
                    {"id": s.size.to_string(), "name": "Size", "field_type": "single_select", "deleted": false},
                    {"id": s.owner.to_string(), "name": "Owner", "field_type": "person", "deleted": false}
                ],
                "next_item_number": 3,
                "audit": {
                    "created_at": node.audit.created_at,
                    "created_by": ada.clone(),
                    "updated_at": node.audit.updated_at,
                    "updated_by": ada,
                    "deleted": null
                },
                "deleted": false
            })
        );

        let page = history_of(&s.core, HistoryEntity::Node(s.task));
        let history = serde_json::to_value(view_history(&s.core, &page).unwrap()).unwrap();
        let entry = &history["entries"][0];
        assert_eq!(
            entry["author"],
            json!({"id": author(1).person.to_string(), "name": "Ada", "kind": "human", "deleted": false})
        );
        assert_eq!(entry["client"], json!("cli"));
        assert_eq!(entry["command"], json!("set_status"));
        assert_eq!(entry["time"], json!(page.entries[0].ts));
        assert_eq!(
            entry["entity"],
            json!({"kind": "node", "id": s.task.to_string(), "key": "KEEL-2", "title": "Ship it"})
        );
        let change = &entry["changes"][0];
        assert_eq!(change["field"], json!("status_id"));
        assert_eq!(change["subject"], Value::Null);
        assert_eq!(change["old_refs"][0]["type"], json!("status"));
        assert_eq!(change["new_refs"][0]["name"], json!("In progress"));
        assert_eq!(change["new_refs"][0]["category"], json!("in_progress"));
        assert!(change.get("delta").is_none());
        assert_eq!(history["total"], json!(page.total));
    }
}
