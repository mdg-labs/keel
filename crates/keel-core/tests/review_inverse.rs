//! Commands whose inverse would be refused by the ordinary write rules, or cannot put back what
//! the command changed, have none: `Executed::inverse` is `None` for them although they changed
//! something.
//!
//! Every test works in temporary directories it creates and removes.

#![allow(clippy::too_many_lines)]

mod common;

mod review_inverse {
    use std::collections::BTreeSet;

    use keel_core::{
        ChangedEntity, Command, Core, Executed, FieldId, FieldType, NodeId, NodeKind, OptionId,
        PersonId, PersonKind, Query, QueryResult,
    };
    use serde_json::{Value, json};

    use crate::common::{
        TempDir, author, create, create_person, create_project, item, make, person_id, project_id,
    };

    fn run(core: &mut Core, command: Command) -> Executed {
        core.execute(&author(1), command).unwrap()
    }

    fn set(item: NodeId, field: FieldId, value: Option<Value>) -> Command {
        Command::SetFieldValue { item, field, value }
    }

    /// A workspace with the project `KEEL`, one task, and a single select field `Pick` with the
    /// options `A` and `B`, enabled for the project.
    struct Selects {
        _tmp: TempDir,
        core: Core,
        task: NodeId,
        pick: FieldId,
        a: OptionId,
        b: OptionId,
    }

    fn selects() -> Selects {
        let tmp = TempDir::new();
        let mut core = create(&tmp.path("ws"));
        run(&mut core, create_project("Keel", "KEEL"));
        let keel = project_id(&core, "KEEL");
        let task = make(&mut core, NodeKind::Task, keel, "Task");
        run(
            &mut core,
            Command::CreateField {
                name: "Pick".to_owned(),
                field_type: FieldType::SingleSelect,
                options: vec!["A".to_owned(), "B".to_owned()],
            },
        );
        let QueryResult::Fields(fields) = core
            .query(&Query::ListFields {
                project: None,
                include_deleted: false,
            })
            .unwrap()
        else {
            panic!("not fields")
        };
        let field = &fields[0];
        let option = |name: &str| field.options.iter().find(|o| o.name == name).unwrap().id;
        let (pick, a, b) = (field.id, option("A"), option("B"));
        run(
            &mut core,
            Command::EnableFieldForProject {
                field: pick,
                project: keel,
            },
        );
        Selects {
            _tmp: tmp,
            core,
            task,
            pick,
            a,
            b,
        }
    }

    #[test]
    fn a_value_write_over_an_option_deleted_since_has_no_inverse() {
        let mut w = selects();
        let (task, pick) = (w.task, w.pick);
        run(&mut w.core, set(task, pick, Some(json!(w.a.to_string()))));
        run(
            &mut w.core,
            Command::DeleteFieldOption {
                field: pick,
                option: w.a,
            },
        );

        // Setting the value back to the deleted option would be refused, so the write that
        // replaces it has no inverse.
        let done = run(&mut w.core, set(task, pick, Some(json!(w.b.to_string()))));
        assert!(done.change.is_some());
        assert_eq!(done.inverse, None);
    }

    #[test]
    fn a_value_write_over_a_live_value_or_none_keeps_its_inverse() {
        let mut w = selects();
        let (task, pick) = (w.task, w.pick);

        // Over nothing: the inverse clears.
        let first = run(&mut w.core, set(task, pick, Some(json!(w.a.to_string()))));
        assert_eq!(first.inverse, Some(set(task, pick, None)));

        // Over a live option: the inverse sets it again, and it works.
        let second = run(&mut w.core, set(task, pick, Some(json!(w.b.to_string()))));
        let undo = second.inverse.expect("an inverse");
        assert_eq!(undo, set(task, pick, Some(json!(w.a.to_string()))));
        run(&mut w.core, undo);
    }

    // ---- SetAssignees ---------------------------------------------------------------------------

    /// A workspace with the project `KEEL`, one task, and the person `Bob`, who is the task's
    /// only assignee.
    fn assigned() -> (TempDir, Core, NodeId, PersonId) {
        let tmp = TempDir::new();
        let mut core = create(&tmp.path("ws"));
        run(&mut core, create_project("Keel", "KEEL"));
        let keel = project_id(&core, "KEEL");
        let task = make(&mut core, NodeKind::Task, keel, "Task");
        run(&mut core, create_person(PersonKind::Human, "Bob"));
        let bob = person_id(&core, "Bob");
        run(
            &mut core,
            Command::SetAssignees {
                id: task,
                persons: BTreeSet::from([bob]),
            },
        );
        (tmp, core, task, bob)
    }

    #[test]
    fn removing_an_assignee_who_was_deleted_since_has_no_inverse() {
        let (_tmp, mut core, task, bob) = assigned();
        run(&mut core, Command::DeletePerson { id: bob });

        let done = run(
            &mut core,
            Command::SetAssignees {
                id: task,
                persons: BTreeSet::new(),
            },
        );
        assert!(done.change.is_some());
        assert_eq!(done.inverse, None);
    }

    #[test]
    fn removing_a_live_assignee_keeps_its_inverse() {
        let (_tmp, mut core, task, bob) = assigned();

        let done = run(
            &mut core,
            Command::SetAssignees {
                id: task,
                persons: BTreeSet::new(),
            },
        );
        let undo = done.inverse.expect("an inverse");
        assert_eq!(
            undo,
            Command::SetAssignees {
                id: task,
                persons: BTreeSet::from([bob]),
            }
        );
        run(&mut core, undo);
    }

    #[test]
    fn keeping_a_deleted_assignee_while_adding_another_keeps_its_inverse() {
        let (_tmp, mut core, task, bob) = assigned();
        run(&mut core, create_person(PersonKind::Human, "Cy"));
        let cy = person_id(&core, "Cy");
        run(&mut core, Command::DeletePerson { id: bob });

        // Bob stays assigned, so the inverse does not add him back.
        let done = run(
            &mut core,
            Command::SetAssignees {
                id: task,
                persons: BTreeSet::from([bob, cy]),
            },
        );
        let undo = done.inverse.expect("an inverse");
        run(&mut core, undo);
    }

    // ---- ReorderItem ------------------------------------------------------------------------------

    fn reorder(id: NodeId, between: (Option<NodeId>, Option<NodeId>)) -> Command {
        Command::ReorderItem { id, between }
    }

    /// A project with the tasks `Low` and `High` and `n` tasks that all took the gap between
    /// them one after the other, which gave them one rank. The tied tasks are in ID order.
    fn tied(n: usize) -> (TempDir, Core, NodeId, NodeId, Vec<NodeId>) {
        let tmp = TempDir::new();
        let mut core = create(&tmp.path("ws"));
        run(&mut core, create_project("Keel", "KEEL"));
        let keel = project_id(&core, "KEEL");
        let low = make(&mut core, NodeKind::Task, keel, "Low");
        let high = make(&mut core, NodeKind::Task, keel, "High");
        let mut group: Vec<NodeId> = (0..n)
            .map(|i| make(&mut core, NodeKind::Task, keel, &format!("Tied {i}")))
            .collect();
        for id in &group {
            run(&mut core, reorder(*id, (Some(low), Some(high))));
        }
        group.sort();
        let ranks: Vec<_> = group.iter().map(|id| item(&core, *id).rank).collect();
        assert!(ranks.windows(2).all(|pair| pair[0] == pair[1]), "{ranks:?}");
        (tmp, core, keel, low, group)
    }

    #[test]
    fn a_reorder_of_an_item_already_between_tied_neighbours_writes_nothing() {
        let (_tmp, mut core, _keel, _low, group) = tied(3);
        let before = core.canonical_export().unwrap();
        let version = core.version().unwrap();

        // The middle one of the group is between the other two by ID, whichever way they are
        // named.
        for between in [
            (Some(group[0]), Some(group[2])),
            (Some(group[2]), Some(group[0])),
        ] {
            let done = run(&mut core, reorder(group[1], between));
            assert_eq!(done.change, None);
            assert_eq!(done.inverse, None);
            assert_eq!(done.changed, []);
        }
        assert_eq!(core.canonical_export().unwrap(), before);
        assert_eq!(core.version().unwrap(), version);
    }

    #[test]
    fn a_reorder_that_gives_tied_neighbours_new_ranks_has_no_inverse() {
        let (_tmp, mut core, keel, _low, group) = tied(2);
        let mover = make(&mut core, NodeKind::Task, keel, "Mover");

        let done = run(&mut core, reorder(mover, (Some(group[0]), Some(group[1]))));
        assert!(done.change.is_some());
        assert!(done.changed.contains(&ChangedEntity::Item(group[0])));
        assert_eq!(done.inverse, None);
    }

    #[test]
    fn a_reorder_that_ties_nothing_keeps_its_inverse() {
        let tmp = TempDir::new();
        let mut core = create(&tmp.path("ws"));
        run(&mut core, create_project("Keel", "KEEL"));
        let keel = project_id(&core, "KEEL");
        let [a, b, c] = ["A", "B", "C"].map(|title| make(&mut core, NodeKind::Task, keel, title));

        let done = run(&mut core, reorder(c, (Some(a), Some(b))));
        assert_eq!(done.inverse, Some(reorder(c, (Some(b), None))));
    }
}
