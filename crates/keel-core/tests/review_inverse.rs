//! Commands whose inverse would be refused by the ordinary write rules, or cannot put back what
//! the command changed, have none: `Executed::inverse` is `None` for them although they changed
//! something.
//!
//! Every test works in temporary directories it creates and removes.

#![allow(clippy::too_many_lines)]

mod common;

mod review_inverse {
    use keel_core::{
        Command, Core, Executed, FieldId, FieldType, NodeId, NodeKind, OptionId, Query, QueryResult,
    };
    use serde_json::{Value, json};

    use crate::common::{TempDir, author, create, create_project, make, project_id};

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
}
