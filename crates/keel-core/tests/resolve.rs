//! The `resolve_*` functions: the names agents and people use (key prefixes, item keys, status,
//! person, field and option names) read into the entities and IDs commands take, through the
//! public API only. Every test works in a temporary directory it creates and removes.

#![allow(clippy::too_many_lines)]

mod common;

mod resolve {
    use std::path::PathBuf;

    use keel_core::{
        Candidate, ChangedEntity, Command, Core, Executed, FieldId, FieldType, IdSourceExt,
        KeelError, MAX_CANDIDATES, NewStatus, NodeId, NodeKind, OptionId, PersonId, PersonKind,
        ResolveKind, SeededIdSource, StatusCategory, Timestamp, ValidationError, ViewKind,
        ViewScope, Workflow, resolve_field, resolve_field_values, resolve_item, resolve_option,
        resolve_person, resolve_project, resolve_status, resolve_view, resolve_workflow,
    };
    use keel_domain::{FieldError, Filter};
    use keel_store::test_support::Migration;
    use keel_store::{PeerPolicy, Store};
    use serde_json::{Map, Value, json};

    use crate::common::{
        TempDir, ahead_of_this_build, author, config, copy_dir, create, create_person,
        create_project, list_workflows, make, person_id, project_id,
    };

    fn run(core: &mut Core, command: Command) -> Executed {
        core.execute(&author(1), command).unwrap()
    }

    fn refused(error: KeelError) -> ValidationError {
        match error {
            KeelError::Validation(error) => error,
            other => panic!("not a validation error: {other:?}"),
        }
    }

    fn no_match(error: KeelError) -> (ResolveKind, String, Vec<Candidate>, usize) {
        match refused(error) {
            ValidationError::NoMatch {
                kind,
                text,
                candidates,
            } => (kind, text, candidates.shown, candidates.total),
            other => panic!("not a NoMatch: {other:?}"),
        }
    }

    fn ambiguous(error: KeelError) -> (ResolveKind, String, Vec<Candidate>, usize) {
        match refused(error) {
            ValidationError::Ambiguous {
                kind,
                text,
                candidates,
            } => (kind, text, candidates.shown, candidates.total),
            other => panic!("not an Ambiguous: {other:?}"),
        }
    }

    fn ids(candidates: &[Candidate]) -> Vec<String> {
        let mut ids: Vec<String> = candidates.iter().map(|c| c.id.clone()).collect();
        ids.sort();
        ids
    }

    fn sorted(ids: impl IntoIterator<Item = String>) -> Vec<String> {
        let mut ids: Vec<String> = ids.into_iter().collect();
        ids.sort();
        ids
    }

    fn status(workflow: &Workflow, name: &str) -> keel_core::StatusId {
        workflow
            .live_statuses()
            .into_iter()
            .find(|status| status.name == name)
            .unwrap_or_else(|| panic!("no status {name}"))
            .id
    }

    fn field_of(done: &Executed) -> FieldId {
        done.created
            .iter()
            .find_map(|entity| match entity {
                ChangedEntity::Field(id) => Some(*id),
                _ => None,
            })
            .expect("a field was created")
    }

    fn status_of(done: &Executed) -> keel_core::StatusId {
        done.created
            .iter()
            .find_map(|entity| match entity {
                ChangedEntity::Status(id) => Some(*id),
                _ => None,
            })
            .expect("a status was created")
    }

    fn create_field(
        core: &mut Core,
        name: &str,
        field_type: FieldType,
        options: &[&str],
    ) -> FieldId {
        field_of(&run(
            core,
            Command::CreateField {
                name: name.to_owned(),
                field_type,
                options: options.iter().map(|name| (*name).to_owned()).collect(),
            },
        ))
    }

    fn enable(core: &mut Core, field: FieldId, project: NodeId) {
        run(core, Command::EnableFieldForProject { field, project });
    }

    fn definition(core: &Core, project: NodeId, field: FieldId) -> keel_core::FieldDef {
        resolve_field(core, project, &field.to_string(), false).unwrap()
    }

    /// A workspace with the project `KEEL` ("Keel").
    fn world() -> (TempDir, Core, NodeId) {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        drop(create(&dir));
        let mut core = Core::open(&dir, config(1, 300)).unwrap();
        run(&mut core, create_project("Keel", "KEEL"));
        let keel = project_id(&core, "KEEL");
        (tmp, core, keel)
    }

    /// Two replicas of one workspace, `a` writing as person 1 and `b` as person 2.
    struct Pair {
        _tmp: TempDir,
        a: Core,
        b: Core,
    }

    fn pair(setup: impl FnOnce(&mut Core)) -> Pair {
        let tmp = TempDir::new();
        let a_dir: PathBuf = tmp.path("a");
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

    // ---- projects --------------------------------------------------------------------------

    #[test]
    fn a_project_by_id_prefix_or_name() {
        let (_tmp, mut core, keel) = world();
        run(&mut core, create_project("Side Quest", "SIDE"));
        let side = project_id(&core, "SIDE");

        for text in [
            keel.to_string().as_str(),
            "KEEL",
            "keel",
            "  Keel  ",
            "KEEL ",
        ] {
            assert_eq!(
                resolve_project(&core, text, false).unwrap().id,
                keel,
                "{text:?}"
            );
        }
        assert_eq!(
            resolve_project(&core, "side quest", false).unwrap().id,
            side
        );
        assert_eq!(resolve_project(&core, "SIDE", false).unwrap().id, side);
        assert_eq!(
            resolve_project(&core, &side.to_string().to_uppercase(), false)
                .unwrap()
                .id,
            side,
            "an ID is matched ignoring case too"
        );
    }

    #[test]
    fn no_project_names_the_projects_there_are() {
        let (_tmp, mut core, keel) = world();
        run(&mut core, create_project("Side Quest", "SIDE"));
        let side = project_id(&core, "SIDE");

        let (kind, text, candidates, total) =
            no_match(resolve_project(&core, "  nope ", false).unwrap_err());
        assert_eq!(
            (kind, text.as_str(), total),
            (ResolveKind::Project, "nope", 2)
        );
        assert_eq!(
            ids(&candidates),
            sorted([keel.to_string(), side.to_string()])
        );
        assert!(
            candidates
                .iter()
                .any(|c| c.id == side.to_string() && c.name.contains("Side Quest"))
        );
        let message = resolve_project(&core, "nope", false)
            .unwrap_err()
            .to_string();
        assert!(message.contains("project") && message.contains("\"nope\""));
        assert!(
            message.contains(&keel.to_string()) && message.contains("SIDE"),
            "{message}"
        );

        // A blank text names nothing, whatever the projects hold.
        for blank in ["", "   "] {
            let (kind, _, _, total) = no_match(resolve_project(&core, blank, false).unwrap_err());
            assert_eq!((kind, total), (ResolveKind::Project, 2));
        }
    }

    #[test]
    fn a_deleted_project_is_a_candidate_only_when_asked_for() {
        let (_tmp, mut core, keel) = world();
        run(&mut core, Command::DeleteProject { id: keel });

        let (_, _, candidates, total) =
            no_match(resolve_project(&core, "KEEL", false).unwrap_err());
        assert_eq!((candidates.len(), total), (0, 0));
        assert_eq!(resolve_project(&core, "KEEL", true).unwrap().id, keel);
        assert_eq!(
            resolve_project(&core, &keel.to_string(), true).unwrap().id,
            keel
        );
        assert!(resolve_project(&core, &keel.to_string(), false).is_err());
    }

    #[test]
    fn two_projects_with_one_prefix_are_never_picked_between() {
        let mut p = pair(|_| {});
        run(&mut p.a, create_project("Alpha", "DUP"));
        p.b.execute(&author(2), create_project("Beta", "DUP"))
            .unwrap();
        settle(&mut p.a, &mut p.b);

        for core in [&p.a, &p.b] {
            let both: Vec<NodeId> = [
                resolve_project(core, "alpha", false).unwrap().id,
                resolve_project(core, "beta", false).unwrap().id,
            ]
            .into();
            assert_ne!(both[0], both[1]);

            let (kind, text, candidates, total) =
                ambiguous(resolve_project(core, "dup", false).unwrap_err());
            assert_eq!(
                (kind, text.as_str(), total),
                (ResolveKind::Project, "dup", 2)
            );
            assert_eq!(
                ids(&candidates),
                sorted(both.iter().map(ToString::to_string))
            );
            let message = resolve_project(core, "DUP", false).unwrap_err().to_string();
            assert!(message.contains("ambiguous"), "{message}");
            for id in both {
                assert_eq!(
                    resolve_project(core, &id.to_string(), false).unwrap().id,
                    id
                );
            }
        }
    }

    #[test]
    fn a_name_that_is_another_projects_prefix_is_ambiguous() {
        let (_tmp, mut core, keel) = world();
        run(&mut core, create_project("Keel", "ZZZ"));
        let other = project_id(&core, "ZZZ");
        let (_, _, candidates, total) =
            ambiguous(resolve_project(&core, "keel", false).unwrap_err());
        assert_eq!(total, 2);
        assert_eq!(
            ids(&candidates),
            sorted([keel.to_string(), other.to_string()])
        );
        assert_eq!(resolve_project(&core, "zzz", false).unwrap().id, other);
    }

    // ---- items -----------------------------------------------------------------------------

    #[test]
    fn an_item_by_id_or_key_with_the_rule_of_item_by_key() {
        let (_tmp, mut core, keel) = world();
        let task = make(&mut core, NodeKind::Task, keel, "Task");
        let doomed = make(&mut core, NodeKind::Task, keel, "Doomed");
        assert_eq!(
            resolve_item(&core, &task.to_string(), false)
                .unwrap()
                .node
                .id,
            task
        );
        let key = core_key(&core, task);
        for text in [key.clone(), key.to_lowercase(), format!("  {key} ")] {
            assert_eq!(
                resolve_item(&core, &text, false).unwrap().node.id,
                task,
                "{text:?}"
            );
        }

        // An earlier key still resolves, after the prefix changed.
        run(
            &mut core,
            Command::SetProjectKeyPrefix {
                project: keel,
                key_prefix: "NEW".to_owned(),
            },
        );
        assert_eq!(resolve_item(&core, &key, false).unwrap().node.id, task);
        assert_eq!(resolve_item(&core, "new-1", false).unwrap().node.id, task);

        // A deleted item needs `include_deleted`, by ID and by key alike.
        let doomed_key = core_key(&core, doomed);
        run(&mut core, Command::DeleteItem { id: doomed });
        for text in [doomed.to_string(), doomed_key] {
            let (kind, _, candidates, total) =
                no_match(resolve_item(&core, &text, false).unwrap_err());
            assert_eq!((kind, candidates.len(), total), (ResolveKind::Item, 0, 0));
            assert_eq!(resolve_item(&core, &text, true).unwrap().node.id, doomed);
        }
    }

    fn core_key(core: &Core, id: NodeId) -> String {
        crate::common::item(core, id).key.to_string()
    }

    #[test]
    fn what_is_not_an_item_is_no_match() {
        let (_tmp, mut core, keel) = world();
        make(&mut core, NodeKind::Task, keel, "Task");
        for text in ["KEEL-99", "KEEL", "Task", "", &keel.to_string()] {
            let (kind, _, candidates, total) =
                no_match(resolve_item(&core, text, false).unwrap_err());
            assert_eq!(
                (kind, candidates.len(), total),
                (ResolveKind::Item, 0, 0),
                "{text:?}"
            );
        }
    }

    // ---- statuses --------------------------------------------------------------------------

    /// Two projects on two workflows. "Review" is a status of the second workflow only; "Done"
    /// is a status of both, with two IDs.
    fn two_workflows() -> (TempDir, Core, NodeId, NodeId, Workflow, Workflow) {
        let (tmp, mut core, keel) = world();
        let first = list_workflows(&core, false).remove(0);
        run(
            &mut core,
            Command::CreateWorkflow {
                name: "Review flow".to_owned(),
                statuses: ["Open", "Review", "Done"]
                    .into_iter()
                    .zip([
                        StatusCategory::Todo,
                        StatusCategory::InProgress,
                        StatusCategory::Done,
                    ])
                    .map(|(name, category)| NewStatus {
                        name: name.to_owned(),
                        category,
                        color: "gray".to_owned(),
                    })
                    .collect(),
            },
        );
        let second = list_workflows(&core, false)
            .into_iter()
            .find(|workflow| workflow.name == "Review flow")
            .unwrap();
        run(
            &mut core,
            Command::CreateProject {
                name: "Other".to_owned(),
                key_prefix: "OTH".to_owned(),
                workflow: Some(second.id),
            },
        );
        let other = project_id(&core, "OTH");
        (tmp, core, keel, other, first, second)
    }

    #[test]
    fn a_status_of_another_projects_workflow_is_refused_with_the_projects_own() {
        let (_tmp, core, keel, other, first, second) = two_workflows();
        let own: Vec<String> = first
            .live_statuses()
            .iter()
            .map(|status| status.id.to_string())
            .collect();

        // "Review" exists only in the workflow of OTH.
        let (kind, text, candidates, total) =
            no_match(resolve_status(&core, keel, "review", false).unwrap_err());
        assert_eq!((kind, text.as_str()), (ResolveKind::Status, "review"));
        assert_eq!(total, own.len());
        assert_eq!(
            candidates.iter().map(|c| c.id.clone()).collect::<Vec<_>>(),
            own,
            "the statuses of KEEL's own workflow, in display order"
        );
        assert_eq!(
            candidates
                .iter()
                .map(|c| c.name.as_str())
                .collect::<Vec<_>>(),
            first
                .live_statuses()
                .iter()
                .map(|status| status.name.as_str())
                .collect::<Vec<_>>()
        );
        assert!(!candidates.iter().any(|c| c.name == "Review"));

        // The other workflow's status, named by its ID, is refused as well.
        let review = status(&second, "Review");
        let (_, _, candidates, _) =
            no_match(resolve_status(&core, keel, &review.to_string(), false).unwrap_err());
        assert_eq!(
            candidates.iter().map(|c| c.id.clone()).collect::<Vec<_>>(),
            own
        );

        // For OTH it resolves, and a name both workflows have gives each project its own.
        assert_eq!(
            resolve_status(&core, other, "REVIEW", false).unwrap().id,
            review
        );
        let done_first = resolve_status(&core, keel, "done", false).unwrap().id;
        let done_second = resolve_status(&core, other, "done", false).unwrap().id;
        assert_eq!(done_first, status(&first, "Done"));
        assert_eq!(done_second, status(&second, "Done"));
        assert_ne!(done_first, done_second);
    }

    #[test]
    fn a_status_of_a_project_that_is_not_there() {
        let (_tmp, core, _keel, _other, _first, _second) = two_workflows();
        let stranger: NodeId = SeededIdSource::new(5).next_id();
        match resolve_status(&core, stranger, "Done", false).unwrap_err() {
            KeelError::NotFound { entity, id } => {
                assert_eq!((entity, id), ("project", stranger.to_string()));
            }
            other => panic!("not NotFound: {other:?}"),
        }
    }

    #[test]
    fn two_statuses_with_one_name_after_a_merge_are_never_picked_between() {
        let mut p = pair(|core| {
            run(core, create_project("Keel", "KEEL"));
        });
        let keel = project_id(&p.a, "KEEL");
        let workflow = list_workflows(&p.a, false).remove(0);
        let add = |workflow: &Workflow| Command::AddStatus {
            workflow: workflow.id,
            name: "Review".to_owned(),
            category: StatusCategory::InProgress,
            color: "blue".to_owned(),
            after: None,
        };
        let from_a = status_of(&run(&mut p.a, add(&workflow)));
        let from_b = status_of(&p.b.execute(&author(2), add(&workflow)).unwrap());
        settle(&mut p.a, &mut p.b);

        for core in [&p.a, &p.b] {
            let (kind, text, candidates, total) =
                ambiguous(resolve_status(core, keel, "review", false).unwrap_err());
            assert_eq!(
                (kind, text.as_str(), total),
                (ResolveKind::Status, "review", 2)
            );
            assert_eq!(
                ids(&candidates),
                sorted([from_a.to_string(), from_b.to_string()])
            );
            for id in [from_a, from_b] {
                assert_eq!(
                    resolve_status(core, keel, &id.to_string(), false)
                        .unwrap()
                        .id,
                    id
                );
            }
            assert_eq!(
                resolve_status(core, keel, "In progress", false)
                    .unwrap()
                    .name,
                "In progress"
            );
        }
    }

    #[test]
    fn a_deleted_status_is_a_candidate_only_when_asked_for() {
        let (_tmp, mut core, keel) = world();
        let workflow = list_workflows(&core, false).remove(0);
        let review = status_of(&run(
            &mut core,
            Command::AddStatus {
                workflow: workflow.id,
                name: "Review".to_owned(),
                category: StatusCategory::InProgress,
                color: "blue".to_owned(),
                after: None,
            },
        ));
        run(
            &mut core,
            Command::DeleteStatus {
                status: review,
                move_items_to: status(&workflow, "To do"),
            },
        );
        assert!(resolve_status(&core, keel, "Review", false).is_err());
        assert_eq!(
            resolve_status(&core, keel, "Review", true).unwrap().id,
            review
        );
    }

    // ---- workflows -------------------------------------------------------------------------

    #[test]
    fn a_workflow_by_id_or_name() {
        let (_tmp, core, _, _, first, second) = two_workflows();
        for (text, expected) in [
            (first.id.to_string(), first.id),
            (second.id.to_string(), second.id),
            (" review FLOW ".to_owned(), second.id),
            (first.name.to_lowercase(), first.id),
        ] {
            assert_eq!(resolve_workflow(&core, &text, false).unwrap().id, expected);
        }
        let (kind, _, candidates, total) =
            no_match(resolve_workflow(&core, "Kanban", false).unwrap_err());
        assert_eq!((kind, total), (ResolveKind::Workflow, 2));
        assert_eq!(
            ids(&candidates),
            sorted([first.id.to_string(), second.id.to_string()])
        );
    }

    // ---- people ----------------------------------------------------------------------------

    #[test]
    fn a_person_by_id_name_or_email() {
        let (_tmp, mut core, _) = world();
        run(
            &mut core,
            Command::CreatePerson {
                kind: PersonKind::Agent,
                display_name: "Grace Hopper".to_owned(),
                email: Some("Grace@Example.com".to_owned()),
            },
        );
        let ada = person_id(&core, "Ada");
        let grace = person_id(&core, "Grace Hopper");
        for (text, expected) in [
            (ada.to_string(), ada),
            ("ada".to_owned(), ada),
            ("ADA@example.com".to_owned(), ada),
            ("  grace hopper ".to_owned(), grace),
            ("grace@example.COM".to_owned(), grace),
        ] {
            assert_eq!(
                resolve_person(&core, &text, false).unwrap().id,
                expected,
                "{text:?}"
            );
        }
        let (kind, _, candidates, total) =
            no_match(resolve_person(&core, "Linus", false).unwrap_err());
        assert_eq!((kind, total), (ResolveKind::Person, 2));
        assert!(
            candidates
                .iter()
                .any(|c| c.id == grace.to_string() && c.name.contains("Grace@Example.com"))
        );
    }

    #[test]
    fn two_people_with_one_name_are_never_picked_between() {
        let (_tmp, mut core, _) = world();
        run(&mut core, create_person(PersonKind::Human, "Sam"));
        run(&mut core, create_person(PersonKind::Agent, "sam "));
        let both: Vec<PersonId> = keel_people(&core, "sam");
        assert_eq!(both.len(), 2);

        let (kind, text, candidates, total) =
            ambiguous(resolve_person(&core, "SAM", false).unwrap_err());
        assert_eq!(
            (kind, text.as_str(), total),
            (ResolveKind::Person, "SAM", 2)
        );
        assert_eq!(
            ids(&candidates),
            sorted(both.iter().map(ToString::to_string))
        );
        for id in both {
            assert_eq!(
                resolve_person(&core, &id.to_string(), false).unwrap().id,
                id
            );
        }
    }

    fn keel_people(core: &Core, name: &str) -> Vec<PersonId> {
        crate::common::people(core, false)
            .into_iter()
            .filter(|person| person.display_name.trim().eq_ignore_ascii_case(name))
            .map(|person| person.id)
            .collect()
    }

    #[test]
    fn a_name_one_person_has_and_another_has_as_email_is_ambiguous() {
        let (_tmp, mut core, _) = world();
        run(
            &mut core,
            Command::CreatePerson {
                kind: PersonKind::Human,
                display_name: "ada@example.com".to_owned(),
                email: None,
            },
        );
        let (_, _, _, total) =
            ambiguous(resolve_person(&core, "ada@example.com", false).unwrap_err());
        assert_eq!(total, 2);
    }

    #[test]
    fn a_deleted_person_is_a_candidate_only_when_asked_for() {
        let (_tmp, mut core, _) = world();
        run(&mut core, create_person(PersonKind::Human, "Gone"));
        let gone = person_id(&core, "Gone");
        run(&mut core, Command::DeletePerson { id: gone });
        assert!(resolve_person(&core, "gone", false).is_err());
        assert_eq!(resolve_person(&core, "gone", true).unwrap().id, gone);
    }

    // ---- candidate lists -------------------------------------------------------------------

    #[test]
    fn at_most_twenty_candidates_are_named_with_the_total() {
        let (_tmp, mut core, _) = world();
        for n in 0..25 {
            run(
                &mut core,
                create_person(PersonKind::Human, &format!("Twin {n}")),
            );
        }
        for _ in 0..24 {
            run(&mut core, create_person(PersonKind::Human, "Same"));
        }
        let (_, _, shown, total) = no_match(resolve_person(&core, "nobody", false).unwrap_err());
        assert_eq!((shown.len(), total), (MAX_CANDIDATES, 1 + 25 + 24));
        let message = resolve_person(&core, "nobody", false)
            .unwrap_err()
            .to_string();
        assert!(
            message.contains("50 in all") && message.contains("and 30 more"),
            "{message}"
        );

        let (_, _, shown, total) = ambiguous(resolve_person(&core, "same", false).unwrap_err());
        assert_eq!((shown.len(), total), (MAX_CANDIDATES, 24));
    }

    // ---- fields and options ----------------------------------------------------------------

    #[test]
    fn a_field_enabled_for_the_project() {
        let (_tmp, mut core, keel) = world();
        let estimate = create_field(&mut core, "Estimate", FieldType::Number, &[]);
        let spare = create_field(&mut core, "Spare", FieldType::Text, &[]);
        enable(&mut core, estimate, keel);

        for text in [
            estimate.to_string(),
            "estimate".to_owned(),
            " ESTIMATE ".to_owned(),
        ] {
            assert_eq!(
                resolve_field(&core, keel, &text, false).unwrap().id,
                estimate
            );
        }
        // A field the project does not have is not a candidate, by name or by ID.
        for text in ["Spare".to_owned(), spare.to_string()] {
            let (kind, _, candidates, total) =
                no_match(resolve_field(&core, keel, &text, false).unwrap_err());
            assert_eq!((kind, total), (ResolveKind::Field, 1));
            assert_eq!(ids(&candidates), [estimate.to_string()]);
        }

        run(&mut core, Command::DeleteField { field: estimate });
        assert!(resolve_field(&core, keel, "Estimate", false).is_err());
        assert_eq!(
            resolve_field(&core, keel, "Estimate", true).unwrap().id,
            estimate
        );
    }

    #[test]
    fn a_field_of_a_project_that_does_not_exist() {
        let (_tmp, core, _keel) = world();
        let stranger: NodeId = SeededIdSource::new(9).next_id();
        assert!(matches!(
            resolve_field(&core, stranger, "Estimate", false),
            Err(KeelError::NotFound {
                entity: "project",
                ..
            })
        ));
    }

    #[test]
    fn two_fields_with_one_name_after_a_merge_are_never_picked_between() {
        let mut p = pair(|core| {
            run(core, create_project("Keel", "KEEL"));
        });
        let keel = project_id(&p.a, "KEEL");
        let new_field = || Command::CreateField {
            name: "Area".to_owned(),
            field_type: FieldType::Text,
            options: Vec::new(),
        };
        let from_a = field_of(&run(&mut p.a, new_field()));
        let from_b = field_of(&p.b.execute(&author(2), new_field()).unwrap());
        settle(&mut p.a, &mut p.b);
        enable(&mut p.a, from_a, keel);
        enable(&mut p.a, from_b, keel);
        settle(&mut p.a, &mut p.b);

        let (kind, _, candidates, total) =
            ambiguous(resolve_field(&p.a, keel, "area", false).unwrap_err());
        assert_eq!((kind, total), (ResolveKind::Field, 2));
        assert_eq!(
            ids(&candidates),
            sorted([from_a.to_string(), from_b.to_string()])
        );

        let mut values = Map::new();
        values.insert("Area".to_owned(), json!("x"));
        assert!(matches!(
            refused(resolve_field_values(&p.a, keel, &values).unwrap_err()),
            ValidationError::Ambiguous {
                kind: ResolveKind::Field,
                ..
            }
        ));
    }

    #[test]
    fn an_option_of_a_select_field() {
        let (_tmp, mut core, keel) = world();
        let area = create_field(&mut core, "Area", FieldType::SingleSelect, &["Core", "UI"]);
        let note = create_field(&mut core, "Note", FieldType::Text, &[]);
        enable(&mut core, area, keel);
        enable(&mut core, note, keel);
        let def = definition(&core, keel, area);
        let ui = def.options[1].id;

        for text in [ui.to_string(), "ui".to_owned(), " Ui ".to_owned()] {
            assert_eq!(resolve_option(&def, &text, false).unwrap().id, ui);
        }
        let (kind, _, candidates, total) =
            no_match(resolve_option(&def, "Docs", false).unwrap_err());
        assert_eq!((kind, total), (ResolveKind::Option, 2));
        assert_eq!(
            candidates
                .iter()
                .map(|c| c.name.as_str())
                .collect::<Vec<_>>(),
            ["Core", "UI"]
        );
        assert_eq!(
            refused(resolve_option(&definition(&core, keel, note), "x", false).unwrap_err()),
            ValidationError::FieldHasNoOptions(FieldType::Text)
        );

        run(
            &mut core,
            Command::DeleteFieldOption {
                field: area,
                option: ui,
            },
        );
        let def = definition(&core, keel, area);
        assert!(resolve_option(&def, "UI", false).is_err());
        assert_eq!(resolve_option(&def, "UI", true).unwrap().id, ui);
    }

    #[test]
    fn two_options_with_one_name_are_never_picked_between() {
        let (_tmp, mut core, keel) = world();
        let area = create_field(&mut core, "Area", FieldType::SingleSelect, &["Core"]);
        enable(&mut core, area, keel);
        run(
            &mut core,
            Command::AddFieldOption {
                field: area,
                name: "Core".to_owned(),
                after: None,
            },
        );
        let def = definition(&core, keel, area);
        let (kind, _, candidates, total) =
            ambiguous(resolve_option(&def, "core", false).unwrap_err());
        assert_eq!((kind, total), (ResolveKind::Option, 2));
        assert_eq!(
            ids(&candidates),
            sorted(def.options.iter().map(|option| option.id.to_string()))
        );
    }

    // ---- custom values ---------------------------------------------------------------------

    struct Values {
        _tmp: TempDir,
        core: Core,
        keel: NodeId,
        area: FieldId,
        tags: FieldId,
        owner: FieldId,
        estimate: FieldId,
    }

    fn values_world() -> Values {
        let (tmp, mut core, keel) = world();
        run(&mut core, create_person(PersonKind::Human, "Grace"));
        let area = create_field(&mut core, "Area", FieldType::SingleSelect, &["Core", "UI"]);
        let tags = create_field(&mut core, "Tags", FieldType::MultiSelect, &["a", "b", "c"]);
        let owner = create_field(&mut core, "Owner", FieldType::Person, &[]);
        let estimate = create_field(&mut core, "Estimate", FieldType::Number, &[]);
        for field in [area, tags, owner, estimate] {
            enable(&mut core, field, keel);
        }
        Values {
            _tmp: tmp,
            core,
            keel,
            area,
            tags,
            owner,
            estimate,
        }
    }

    fn item_with(
        parent: NodeId,
        title: &str,
        fields: std::collections::BTreeMap<FieldId, Value>,
    ) -> Command {
        Command::CreateItem {
            kind: NodeKind::Task,
            parent,
            title: title.to_owned(),
            place: keel_core::Place::Last,
            status: None,
            assignees: std::collections::BTreeSet::new(),
            start_date: None,
            due_date: None,
            priority: None,
            fields,
        }
    }

    fn map(value: &Value) -> Map<String, Value> {
        value.as_object().unwrap().clone()
    }

    fn option_named(def: &keel_core::FieldDef, name: &str) -> OptionId {
        def.options.iter().find(|o| o.name == name).unwrap().id
    }

    #[test]
    fn names_become_ids_and_the_command_takes_the_result() {
        let mut w = values_world();
        let area = definition(&w.core, w.keel, w.area);
        let tags = definition(&w.core, w.keel, w.tags);
        let grace = person_id(&w.core, "Grace");

        let fields = resolve_field_values(
            &w.core,
            w.keel,
            &map(&json!({
                "area": "ui",
                "Tags": ["C", "a"],
                &w.estimate.to_string(): 3.5,
                " owner ": "grace",
            })),
        )
        .unwrap();
        assert_eq!(
            fields,
            [
                (w.area, json!(option_named(&area, "UI").to_string())),
                (
                    w.tags,
                    json!([
                        option_named(&tags, "c").to_string(),
                        option_named(&tags, "a").to_string()
                    ])
                ),
                (w.owner, json!(grace.to_string())),
                (w.estimate, json!(3.5)),
            ]
            .into_iter()
            .collect()
        );

        // The command takes the map as it is, in a create and in a set.
        let done = run(&mut w.core, item_with(w.keel, "With values", fields));
        let item = match done.created.as_slice() {
            [ChangedEntity::Item(id)] => *id,
            other => panic!("not one item: {other:?}"),
        };
        assert_eq!(
            crate::common::item(&w.core, item).field_values.len(),
            4,
            "the four values are stored"
        );

        let one = resolve_field_values(&w.core, w.keel, &map(&json!({"Area": "Core"}))).unwrap();
        let (field, value) = one.into_iter().next().unwrap();
        run(
            &mut w.core,
            Command::SetFieldValue {
                item,
                field,
                value: Some(value),
            },
        );
        assert_eq!(
            crate::common::item(&w.core, item).field_values[&w.area]["value"],
            json!(option_named(&area, "Core").to_string())
        );
    }

    #[test]
    fn a_value_that_is_not_a_name_is_left_to_the_command() {
        let mut w = values_world();
        let fields = resolve_field_values(
            &w.core,
            w.keel,
            &map(&json!({
                "Estimate": "plenty",
                "Area": 7,
                "Tags": "a",
                "Owner": null,
            })),
        )
        .unwrap();
        assert_eq!(
            fields,
            [
                (w.estimate, json!("plenty")),
                (w.area, json!(7)),
                (w.tags, json!("a")),
                (w.owner, Value::Null),
            ]
            .into_iter()
            .collect()
        );
        // The command's own validation refuses it.
        let error = w
            .core
            .execute(&author(1), item_with(w.keel, "Bad", fields))
            .unwrap_err();
        assert!(matches!(
            refused(error),
            ValidationError::Field(FieldError::WrongShape { .. })
        ));
    }

    #[test]
    fn an_unknown_key_option_or_person_is_no_match() {
        let w = values_world();
        let (kind, text, candidates, total) = no_match(
            resolve_field_values(&w.core, w.keel, &map(&json!({"Colour": "red"}))).unwrap_err(),
        );
        assert_eq!(
            (kind, text.as_str(), total, candidates.len()),
            (ResolveKind::Field, "Colour", 4, 4)
        );

        let (kind, text, candidates, _) = no_match(
            resolve_field_values(&w.core, w.keel, &map(&json!({"Area": "Docs"}))).unwrap_err(),
        );
        assert_eq!(
            (kind, text.as_str(), candidates.len()),
            (ResolveKind::Option, "Docs", 2)
        );
        let (kind, ..) = no_match(
            resolve_field_values(&w.core, w.keel, &map(&json!({"Tags": ["a", "zzz"]})))
                .unwrap_err(),
        );
        assert_eq!(kind, ResolveKind::Option);
        let (kind, _, _, total) = no_match(
            resolve_field_values(&w.core, w.keel, &map(&json!({"Owner": "Nobody"}))).unwrap_err(),
        );
        assert_eq!((kind, total), (ResolveKind::Person, 2));
    }

    /// The world with an item that holds a person, a single option and two multi options, after
    /// the person, the single option and one multi option were deleted.
    struct Written {
        w: Values,
        item: NodeId,
        grace: PersonId,
        core_option: OptionId,
        tag_a: OptionId,
        tag_b: OptionId,
    }

    fn written_then_deleted() -> Written {
        let mut w = values_world();
        let grace = person_id(&w.core, "Grace");
        let area = definition(&w.core, w.keel, w.area);
        let tags = definition(&w.core, w.keel, w.tags);
        let (core_option, tag_a, tag_b) = (
            option_named(&area, "Core"),
            option_named(&tags, "a"),
            option_named(&tags, "b"),
        );
        let fields = resolve_field_values(
            &w.core,
            w.keel,
            &map(&json!({"Area": "Core", "Tags": ["a", "b"], "Owner": "Grace"})),
        )
        .unwrap();
        let done = run(&mut w.core, item_with(w.keel, "Holds values", fields));
        let item = match done.created.as_slice() {
            [ChangedEntity::Item(id)] => *id,
            other => panic!("not one item: {other:?}"),
        };
        run(&mut w.core, Command::DeletePerson { id: grace });
        for (field, option) in [(w.area, core_option), (w.tags, tag_b)] {
            run(&mut w.core, Command::DeleteFieldOption { field, option });
        }
        Written {
            w,
            item,
            grace,
            core_option,
            tag_a,
            tag_b,
        }
    }

    #[test]
    fn an_unchanged_deleted_person_or_option_written_back_by_id_is_a_no_op() {
        let mut held = written_then_deleted();
        let w = &mut held.w;
        let version = w.core.version().unwrap();
        let read_back = resolve_field_values(
            &w.core,
            w.keel,
            &map(&json!({
                "Area": held.core_option.to_string(),
                "Tags": [held.tag_a.to_string(), held.tag_b.to_string()],
                "Owner": held.grace.to_string().to_uppercase(),
            })),
        )
        .unwrap();
        assert_eq!(
            read_back,
            [
                (w.area, json!(held.core_option.to_string())),
                (
                    w.tags,
                    json!([held.tag_a.to_string(), held.tag_b.to_string()])
                ),
                (w.owner, json!(held.grace.to_string())),
            ]
            .into_iter()
            .collect(),
            "an ID passes through whether the row is deleted or not"
        );
        for (field, value) in read_back {
            let done = run(
                &mut w.core,
                Command::SetFieldValue {
                    item: held.item,
                    field,
                    value: Some(value),
                },
            );
            assert!(done.changed.is_empty(), "{field}: {done:?}");
        }
        assert_eq!(w.core.version().unwrap(), version, "nothing was written");
    }

    #[test]
    fn a_deleted_person_or_option_is_still_not_found_by_name() {
        let held = written_then_deleted();
        let w = &held.w;
        for (key, value, kind, named) in [
            ("Area", json!("Core"), ResolveKind::Option, "Core"),
            ("Tags", json!(["a", "b"]), ResolveKind::Option, "b"),
            ("Owner", json!("Grace"), ResolveKind::Person, "Grace"),
        ] {
            let (found, text, ..) = no_match(
                resolve_field_values(&w.core, w.keel, &map(&json!({ key: value }))).unwrap_err(),
            );
            assert_eq!((found, text.as_str()), (kind, named), "{key}");
        }
    }

    #[test]
    fn a_deleted_person_or_option_given_as_a_new_value_is_refused_by_the_command() {
        let mut w = values_world();
        let grace = person_id(&w.core, "Grace");
        let area = definition(&w.core, w.keel, w.area);
        let tags = definition(&w.core, w.keel, w.tags);
        let (core_option, tag_c) = (option_named(&area, "Core"), option_named(&tags, "c"));
        let done = run(
            &mut w.core,
            item_with(w.keel, "Empty", std::collections::BTreeMap::new()),
        );
        let item = match done.created.as_slice() {
            [ChangedEntity::Item(id)] => *id,
            other => panic!("not one item: {other:?}"),
        };
        run(&mut w.core, Command::DeletePerson { id: grace });
        run(
            &mut w.core,
            Command::DeleteFieldOption {
                field: w.area,
                option: core_option,
            },
        );
        run(
            &mut w.core,
            Command::DeleteFieldOption {
                field: w.tags,
                option: tag_c,
            },
        );
        let version = w.core.version().unwrap();
        for (key, value) in [
            ("Area", json!(core_option.to_string())),
            ("Tags", json!([tag_c.to_string()])),
            ("Owner", json!(grace.to_string())),
        ] {
            let resolved = resolve_field_values(&w.core, w.keel, &map(&json!({ key: value })))
                .unwrap_or_else(|error| panic!("{key}: the ID reaches the command: {error:?}"));
            let (field, value) = resolved.into_iter().next().unwrap();
            let error = w
                .core
                .execute(
                    &author(1),
                    Command::SetFieldValue {
                        item,
                        field,
                        value: Some(value),
                    },
                )
                .unwrap_err();
            assert!(
                matches!(refused(error), ValidationError::Field(_)),
                "{key}: refused by the command's own validation"
            );
        }
        assert_eq!(w.core.version().unwrap(), version, "nothing was written");
    }

    #[test]
    fn an_ambiguous_person_in_a_person_field_is_refused() {
        let mut w = values_world();
        run(&mut w.core, create_person(PersonKind::Agent, "grace"));
        let (kind, _, _, total) = ambiguous(
            resolve_field_values(&w.core, w.keel, &map(&json!({"Owner": "GRACE"}))).unwrap_err(),
        );
        assert_eq!((kind, total), (ResolveKind::Person, 2));
    }

    #[test]
    fn two_keys_for_one_field_are_refused_and_never_drop_a_value() {
        let w = values_world();
        let id = w.estimate.to_string();
        for (first, second) in [
            ("Estimate", id.as_str()),
            ("Estimate", "estimate"),
            ("Estimate", "Estimate "),
            ("estimate", " ESTIMATE"),
        ] {
            let mut values = Map::new();
            values.insert(first.to_owned(), json!(1));
            values.insert(second.to_owned(), json!(2));
            match refused(resolve_field_values(&w.core, w.keel, &values).unwrap_err()) {
                ValidationError::RepeatedField {
                    field,
                    first: a,
                    second: b,
                } => {
                    assert_eq!(field, w.estimate);
                    assert_eq!(
                        sorted([a, b]),
                        sorted([first.to_owned(), second.to_owned()])
                    );
                }
                other => panic!("{first:?} and {second:?}: {other:?}"),
            }
        }
        // The same value under both keys is refused as well.
        let mut same = Map::new();
        same.insert("Estimate".to_owned(), json!(1));
        same.insert(id, json!(1));
        assert!(resolve_field_values(&w.core, w.keel, &same).is_err());
    }

    #[test]
    fn values_of_a_field_the_project_lacks_or_deleted_are_refused() {
        let mut w = values_world();
        let spare = create_field(&mut w.core, "Spare", FieldType::Text, &[]);
        let (kind, _, _, total) = no_match(
            resolve_field_values(&w.core, w.keel, &map(&json!({ "Spare": "x" }))).unwrap_err(),
        );
        assert_eq!((kind, total), (ResolveKind::Field, 4));
        enable(&mut w.core, spare, w.keel);
        assert!(resolve_field_values(&w.core, w.keel, &map(&json!({ "Spare": "x" }))).is_ok());
        run(&mut w.core, Command::DeleteField { field: spare });
        assert!(resolve_field_values(&w.core, w.keel, &map(&json!({ "Spare": "x" }))).is_err());
        assert_eq!(
            resolve_field_values(&w.core, w.keel, &Map::new()).unwrap(),
            std::collections::BTreeMap::new()
        );
    }

    // ---- views -----------------------------------------------------------------------------

    #[test]
    fn a_view_by_id_or_name_in_its_scope() {
        let (_tmp, mut core, keel) = world();
        let new_view = |name: &str, scope| Command::CreateView {
            name: name.to_owned(),
            kind: ViewKind::List,
            scope,
            filter: Filter::default(),
            sort: Vec::new(),
            group_by: None,
            columns: Vec::new(),
        };
        let view_of = |done: &Executed| match done.created.as_slice() {
            [ChangedEntity::View(id)] => *id,
            other => panic!("not one view: {other:?}"),
        };
        let everywhere = view_of(&run(
            &mut core,
            new_view("Everything", ViewScope::Workspace),
        ));
        let here = view_of(&run(
            &mut core,
            new_view("Mine", ViewScope::Project { project: keel }),
        ));
        let twin_a = view_of(&run(&mut core, new_view("Twin", ViewScope::Workspace)));
        let twin_b = view_of(&run(&mut core, new_view("TWIN", ViewScope::Workspace)));

        assert_eq!(
            resolve_view(&core, None, " everything ", false).unwrap().id,
            everywhere
        );
        assert_eq!(
            resolve_view(&core, None, &everywhere.to_string(), false)
                .unwrap()
                .id,
            everywhere
        );
        assert_eq!(
            resolve_view(&core, Some(keel), "mine", false).unwrap().id,
            here
        );
        // Another scope's view is not a candidate.
        let (kind, _, candidates, total) =
            no_match(resolve_view(&core, None, "Mine", false).unwrap_err());
        assert_eq!((kind, total), (ResolveKind::View, 3));
        assert!(!candidates.iter().any(|c| c.id == here.to_string()));
        assert!(resolve_view(&core, Some(keel), "Everything", false).is_err());

        let (kind, _, candidates, total) =
            ambiguous(resolve_view(&core, None, "twin", false).unwrap_err());
        assert_eq!((kind, total), (ResolveKind::View, 2));
        assert_eq!(
            ids(&candidates),
            sorted([twin_a.to_string(), twin_b.to_string()])
        );

        run(&mut core, Command::DeleteView { id: everywhere });
        assert!(resolve_view(&core, None, "Everything", false).is_err());
        assert_eq!(
            resolve_view(&core, None, "Everything", true).unwrap().id,
            everywhere
        );
    }

    // ---- reading only ----------------------------------------------------------------------

    fn resolve_everything(core: &Core, keel: NodeId) {
        resolve_project(core, "KEEL", false).unwrap();
        resolve_item(core, "KEEL-1", false).unwrap();
        resolve_status(core, keel, "Done", false).unwrap();
        resolve_workflow(core, "Default", false).unwrap();
        resolve_person(core, "Ada", false).unwrap();
        resolve_view(core, None, "nothing", false).unwrap_err();
        resolve_field_values(core, keel, &Map::new()).unwrap();
    }

    #[test]
    fn nothing_is_written() {
        let (_tmp, mut core, keel) = world();
        make(&mut core, NodeKind::Task, keel, "Task");
        let before = (core.version().unwrap(), core.canonical_export().unwrap());
        let subscription = core.subscribe();
        resolve_everything(&core, keel);
        resolve_project(&core, "nope", false).unwrap_err();
        assert_eq!(
            (core.version().unwrap(), core.canonical_export().unwrap()),
            before
        );
        assert!(subscription.try_recv().is_none());
    }

    const TO_V2: &[Migration] = &[Migration {
        from: keel_store::CURRENT_SCHEMA_VERSION,
        to: keel_store::CURRENT_SCHEMA_VERSION + 1,
        name: "test-nothing",
        apply: |_, _| Ok(()),
    }];

    #[test]
    fn the_functions_work_on_a_read_only_workspace() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut core = create(&dir);
        run(&mut core, create_project("Keel", "KEEL"));
        let keel = project_id(&core, "KEEL");
        make(&mut core, NodeKind::Task, keel, "Task");
        drop(core);
        let (newer, _) = Store::open_with_registry(
            &dir,
            &PeerPolicy::new(author(1)),
            &ahead_of_this_build(TO_V2),
            &keel_core::SteppingClock::new(Timestamp::from_millis(1_770_000_000_000), 1),
        )
        .unwrap();
        drop(newer);

        let core = Core::open(&dir, config(1, 700)).unwrap();
        assert!(core.is_read_only());
        resolve_everything(&core, keel);
        assert!(resolve_project(&core, "nope", false).is_err());
    }
}
