//! `Query::ListDependencies`: a project's dependencies with the state their dates give them, and
//! the read-time rules that leave out a dependency whose end is deleted, shown nowhere or not
//! there, list a pair that two replicas added once, keep another project's dependencies apart,
//! and report a row that cannot be read beside the others.
//!
//! The read tests import their rows as the update of a writer that is not part of the
//! workspace, the way another build would leave them (including rows no command writes). The
//! command tests run `AddDependency` and `RemoveDependency`: what each refuses and writes, what
//! a batch makes of them, that an acknowledged add is read back after a reopen, and how two
//! replicas that add the same pair, or opposite pairs, or that delete an end meanwhile merge.
//! Every test works in temporary directories it creates and removes.

#![allow(clippy::too_many_lines)]

mod common;

mod dependencies {
    use std::path::PathBuf;

    use keel_core::{
        AuthorContext, ChangedEntity, Client, Command, Core, DependencyError, DependencyId,
        DependencyKind, DependencyList, DependencyState, Handling, IdSourceExt, KeelError,
        LocalDate, Marker, NodeId, NodeKind, Patch, Query, QueryResult, SeededIdSource, Timestamp,
        ValidationError, Version, Violation,
    };
    use keel_store::test_support::{ForeignEdit, foreign_update};
    use keel_store::{PeerPolicy, Store};

    use crate::common::{
        TempDir, ahead_of_this_build, author, config, copy_dir, create, create_item,
        create_project, created_item, person, project_id,
    };

    fn run(core: &mut Core, command: Command) -> keel_core::Executed {
        core.execute(&author(1), command).unwrap()
    }

    fn dependency_id(n: u64) -> DependencyId {
        SeededIdSource::new(5_000 + n).next_id()
    }

    fn date(day: u8) -> LocalDate {
        LocalDate::new(2026, 3, day).unwrap()
    }

    fn dated(
        core: &mut Core,
        parent: NodeId,
        title: &str,
        start: Option<u8>,
        due: Option<u8>,
    ) -> NodeId {
        let done = run(core, create_item(NodeKind::Task, parent, title));
        let id = created_item(&done);
        run(
            core,
            Command::UpdateItem {
                id,
                title: None,
                start_date: start.map_or(Patch::Keep, |day| Patch::Set(date(day))),
                due_date: due.map_or(Patch::Keep, |day| Patch::Set(date(day))),
                priority: Patch::Keep,
            },
        );
        id
    }

    /// Imports one edit as the update of a writer that is not part of the workspace. Each call
    /// is its own writer.
    fn import(core: &mut Core, writer: u64, edit: ForeignEdit) {
        let message = keel_domain::CommitMeta::new(
            SeededIdSource::new(77 + writer).next_id(),
            AuthorContext::new(person(1), Client::Mcp),
            "foreign_edit",
            Timestamp::from_millis(1_790_000_000_000),
        );
        let full = core.export_updates_since(&Version::empty()).unwrap();
        let blob = foreign_update(
            &full,
            0xF00D_0000 + writer,
            edit,
            Some(&message.to_message()),
        )
        .unwrap();
        assert!(core.import_updates(&blob).unwrap().changed);
    }

    /// Adds a whole row `n` from `from` to `to`, created at `created_at` milliseconds.
    fn add(core: &mut Core, n: u64, from: NodeId, to: NodeId, created_at: i64) -> DependencyId {
        let id = dependency_id(n);
        import(
            core,
            n,
            ForeignEdit::Dependency {
                id,
                from,
                to,
                created_by: person(1),
                created_at,
                deleted_at: None,
            },
        );
        id
    }

    fn list(core: &Core, project: NodeId, include_deleted: bool) -> DependencyList {
        match core
            .query(&Query::ListDependencies {
                project,
                include_deleted,
            })
            .unwrap()
        {
            QueryResult::Dependencies(found) => found,
            other => panic!("not dependencies: {other:?}"),
        }
    }

    fn ids(core: &Core, project: NodeId, include_deleted: bool) -> Vec<DependencyId> {
        list(core, project, include_deleted)
            .dependencies
            .into_iter()
            .map(|row| row.dependency.id)
            .collect()
    }

    /// The ends of the live dependencies of a project, as (from, to).
    fn live_pairs(core: &Core, project: NodeId) -> Vec<(NodeId, NodeId)> {
        list(core, project, false)
            .dependencies
            .into_iter()
            .map(|row| (row.dependency.from, row.dependency.to))
            .collect()
    }

    struct World {
        _tmp: TempDir,
        dir: PathBuf,
        core: Core,
        alpha: NodeId,
        beta: NodeId,
        /// Due on the 5th.
        first: NodeId,
        /// Starts on the 6th: after `first`.
        after: NodeId,
        /// Starts on the 5th: on the day `first` is due.
        same_day: NodeId,
        /// Starts on the 2nd: before `first` is due.
        before: NodeId,
        /// No dates.
        undated: NodeId,
        /// In another project.
        elsewhere: NodeId,
        elsewhere_too: NodeId,
    }

    fn world() -> World {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut core = create(&dir);
        run(&mut core, create_project("Alpha", "ALPHA"));
        run(&mut core, create_project("Beta", "BETA"));
        let alpha = project_id(&core, "ALPHA");
        let beta = project_id(&core, "BETA");
        let first = dated(&mut core, alpha, "First", Some(2), Some(5));
        let after = dated(&mut core, alpha, "After", Some(6), Some(9));
        let same_day = dated(&mut core, alpha, "Same day", Some(5), Some(8));
        let before = dated(&mut core, alpha, "Before", Some(2), Some(3));
        let undated = dated(&mut core, alpha, "Undated", None, None);
        let elsewhere = dated(&mut core, beta, "Elsewhere", Some(1), Some(2));
        let elsewhere_too = dated(&mut core, beta, "Elsewhere too", Some(3), Some(4));
        World {
            _tmp: tmp,
            dir,
            core,
            alpha,
            beta,
            first,
            after,
            same_day,
            before,
            undated,
            elsewhere,
            elsewhere_too,
        }
    }

    #[test]
    fn a_project_lists_its_live_dependencies_with_their_states() {
        let mut w = world();
        let kept = add(&mut w.core, 1, w.first, w.after, 1_000);
        let on_the_day = add(&mut w.core, 2, w.first, w.same_day, 2_000);
        let early = add(&mut w.core, 3, w.first, w.before, 3_000);
        let no_date_on_successor = add(&mut w.core, 4, w.first, w.undated, 4_000);
        let no_date_on_predecessor = add(&mut w.core, 5, w.undated, w.after, 5_000);

        let found = list(&w.core, w.alpha, false);
        assert_eq!(found.unreadable.len(), 0);
        let rows: Vec<_> = found
            .dependencies
            .iter()
            .map(|row| (row.dependency.id, row.state))
            .collect();
        assert_eq!(
            rows,
            [
                (kept, DependencyState::Kept),
                (on_the_day, DependencyState::Violated),
                (early, DependencyState::Violated),
                (no_date_on_successor, DependencyState::Unscheduled),
                (no_date_on_predecessor, DependencyState::Unscheduled),
            ]
        );

        // Each row carries its two ends as stored.
        let row = &found.dependencies[0];
        assert_eq!(row.dependency.from, w.first);
        assert_eq!(row.dependency.to, w.after);
        assert_eq!(row.predecessor.as_ref().unwrap().id, w.first);
        assert_eq!(row.predecessor.as_ref().unwrap().due_date, Some(date(5)));
        assert_eq!(row.successor.as_ref().unwrap().id, w.after);
        assert_eq!(row.successor.as_ref().unwrap().start_date, Some(date(6)));
        assert_eq!(row.dependency.created_by, person(1));

        // `include_deleted` adds nothing when nothing is deleted.
        assert_eq!(ids(&w.core, w.alpha, true), ids(&w.core, w.alpha, false));
    }

    #[test]
    fn the_state_follows_the_dates_as_they_are_now() {
        let mut w = world();
        let id = add(&mut w.core, 1, w.first, w.after, 1_000);
        assert_eq!(
            list(&w.core, w.alpha, false).dependencies[0].state,
            DependencyState::Kept
        );
        // The successor now starts on the day the predecessor is due.
        run(
            &mut w.core,
            Command::UpdateItem {
                id: w.after,
                title: None,
                start_date: Patch::Set(date(5)),
                due_date: Patch::Keep,
                priority: Patch::Keep,
            },
        );
        let found = list(&w.core, w.alpha, false);
        assert_eq!(found.dependencies[0].dependency.id, id);
        assert_eq!(found.dependencies[0].state, DependencyState::Violated);
        // And now has no start date.
        run(
            &mut w.core,
            Command::UpdateItem {
                id: w.after,
                title: None,
                start_date: Patch::Clear,
                due_date: Patch::Keep,
                priority: Patch::Keep,
            },
        );
        assert_eq!(
            list(&w.core, w.alpha, false).dependencies[0].state,
            DependencyState::Unscheduled
        );
    }

    #[test]
    fn a_dependency_with_a_deleted_end_is_left_out_and_comes_back_with_the_item() {
        let mut w = world();
        let on_predecessor = add(&mut w.core, 1, w.first, w.after, 1_000);
        let on_successor = add(&mut w.core, 2, w.same_day, w.before, 2_000);
        let untouched = add(&mut w.core, 3, w.before, w.after, 3_000);

        run(&mut w.core, Command::DeleteItem { id: w.first });
        run(&mut w.core, Command::DeleteItem { id: w.before });
        assert_eq!(ids(&w.core, w.alpha, false), []);
        assert_eq!(
            ids(&w.core, w.alpha, true),
            [on_predecessor, on_successor, untouched],
            "`include_deleted` lists them, the deleted ends as stored"
        );
        let with_deleted = list(&w.core, w.alpha, true);
        let row = &with_deleted.dependencies[0];
        assert!(row.predecessor.as_ref().unwrap().tombstone.is_some());
        assert_eq!(row.state, DependencyState::Kept);

        // Restoring the item brings the dependency back; nothing was written in between.
        let export = w.core.canonical_export().unwrap();
        let version = w.core.version().unwrap();
        list(&w.core, w.alpha, false);
        assert_eq!(
            w.core.canonical_export().unwrap(),
            export,
            "a read writes nothing"
        );
        assert_eq!(w.core.version().unwrap(), version);
        run(&mut w.core, Command::RestoreItem { id: w.first });
        assert_eq!(ids(&w.core, w.alpha, false), [on_predecessor]);
        run(&mut w.core, Command::RestoreItem { id: w.before });
        assert_eq!(
            ids(&w.core, w.alpha, false),
            [on_predecessor, on_successor, untouched]
        );
    }

    #[test]
    fn a_dependency_of_a_deleted_project_is_shown_nowhere() {
        let mut w = world();
        let id = add(&mut w.core, 1, w.first, w.after, 1_000);
        run(&mut w.core, Command::DeleteProject { id: w.alpha });
        assert_eq!(ids(&w.core, w.alpha, false), []);
        assert_eq!(ids(&w.core, w.alpha, true), [id]);
        run(&mut w.core, Command::RestoreProject { id: w.alpha });
        assert_eq!(ids(&w.core, w.alpha, false), [id]);
    }

    #[test]
    fn a_deleted_dependency_is_listed_only_with_include_deleted() {
        let mut w = world();
        let live = add(&mut w.core, 1, w.first, w.after, 1_000);
        let deleted = dependency_id(2);
        import(
            &mut w.core,
            2,
            ForeignEdit::Dependency {
                id: deleted,
                from: w.first,
                to: w.same_day,
                created_by: person(1),
                created_at: 2_000,
                deleted_at: Some(9_000),
            },
        );
        assert_eq!(ids(&w.core, w.alpha, false), [live]);
        let all = list(&w.core, w.alpha, true);
        assert_eq!(
            all.dependencies
                .iter()
                .map(|row| row.dependency.id)
                .collect::<Vec<_>>(),
            [live, deleted]
        );
        assert!(all.dependencies[1].dependency.tombstone.is_some());
    }

    #[test]
    fn a_dependency_with_an_end_that_is_not_an_item_is_left_out() {
        let mut w = world();
        let missing: NodeId = SeededIdSource::new(31).next_id();
        let to_missing = add(&mut w.core, 1, w.first, missing, 1_000);
        let from_project = add(&mut w.core, 2, w.alpha, w.after, 2_000);

        assert_eq!(ids(&w.core, w.alpha, false), []);
        let all = list(&w.core, w.alpha, true);
        assert_eq!(
            all.dependencies
                .iter()
                .map(|row| row.dependency.id)
                .collect::<Vec<_>>(),
            [to_missing, from_project]
        );
        // The end that is not an item has no node, and the dates cannot say anything.
        assert!(all.dependencies[0].successor.is_none());
        assert_eq!(
            all.dependencies[0].predecessor.as_ref().unwrap().id,
            w.first
        );
        assert_eq!(all.dependencies[0].state, DependencyState::Unscheduled);
        assert!(all.dependencies[1].predecessor.is_none());
        assert_eq!(all.dependencies[1].state, DependencyState::Unscheduled);
    }

    #[test]
    fn a_pair_that_two_replicas_added_is_listed_once_as_the_earlier_row() {
        let mut w = world();
        // The later row has the smaller ID, so the order is by creation time and not by ID.
        let later = add(&mut w.core, 2, w.first, w.after, 7_000);
        let earlier = add(&mut w.core, 1, w.first, w.after, 3_000);
        assert!(
            later < earlier,
            "the ID order is the reverse of the creation order"
        );
        assert_eq!(ids(&w.core, w.alpha, false), [earlier]);
        assert_eq!(
            ids(&w.core, w.alpha, true),
            [earlier],
            "the later row is a duplicate whatever `include_deleted` says"
        );

        // The reverse pair is another dependency.
        let reverse = add(&mut w.core, 3, w.after, w.first, 5_000);
        assert_eq!(ids(&w.core, w.alpha, false), [earlier, reverse]);
    }

    #[test]
    fn rows_created_at_one_time_are_ordered_by_id_and_the_lesser_one_is_kept() {
        let mut w = world();
        let one = add(&mut w.core, 1, w.first, w.after, 4_000);
        let other = add(&mut w.core, 2, w.first, w.after, 4_000);
        let lesser = one.min(other);
        assert_eq!(ids(&w.core, w.alpha, false), [lesser]);
    }

    #[test]
    fn a_deleted_earlier_row_does_not_hide_a_live_one() {
        let mut w = world();
        let deleted = dependency_id(1);
        import(
            &mut w.core,
            1,
            ForeignEdit::Dependency {
                id: deleted,
                from: w.first,
                to: w.after,
                created_by: person(1),
                created_at: 1_000,
                deleted_at: Some(2_000),
            },
        );
        let live = add(&mut w.core, 2, w.first, w.after, 3_000);
        assert_eq!(ids(&w.core, w.alpha, false), [live]);
        assert_eq!(ids(&w.core, w.alpha, true), [deleted, live]);
    }

    #[test]
    fn another_projects_dependencies_are_not_listed() {
        let mut w = world();
        let here = add(&mut w.core, 1, w.first, w.after, 1_000);
        let there = add(&mut w.core, 2, w.elsewhere, w.elsewhere_too, 2_000);
        // A row whose ends are in two projects (an end moved after it was written) is in
        // neither.
        add(&mut w.core, 3, w.first, w.elsewhere, 3_000);

        for include_deleted in [false, true] {
            assert_eq!(ids(&w.core, w.alpha, include_deleted), [here]);
            assert_eq!(ids(&w.core, w.beta, include_deleted), [there]);
        }
    }

    #[test]
    fn a_row_that_cannot_be_read_is_reported_beside_the_others() {
        let mut w = world();
        let good = add(&mut w.core, 1, w.first, w.after, 1_000);
        let beta_good = add(&mut w.core, 2, w.elsewhere, w.elsewhere_too, 2_000);
        let half = dependency_id(3);
        import(&mut w.core, 3, ForeignEdit::HalfDependency(half, w.first));

        for (project, include_deleted, listed) in [
            (w.alpha, false, good),
            (w.alpha, true, good),
            (w.beta, false, beta_good),
            (w.beta, true, beta_good),
        ] {
            let found = list(&w.core, project, include_deleted);
            assert_eq!(
                found
                    .dependencies
                    .iter()
                    .map(|row| row.dependency.id)
                    .collect::<Vec<_>>(),
                [listed]
            );
            assert_eq!(found.unreadable.len(), 1, "whatever the project");
            assert_eq!(found.unreadable[0].id, half);
            assert_ne!(found.unreadable[0].reason, "");
        }
    }

    #[test]
    fn a_project_without_dependencies_has_an_empty_answer() {
        let w = world();
        let found = list(&w.core, w.alpha, true);
        assert!(found.dependencies.is_empty() && found.unreadable.is_empty());
        let unknown: NodeId = SeededIdSource::new(99).next_id();
        assert_eq!(list(&w.core, unknown, true).dependencies.len(), 0);
    }

    #[test]
    fn the_query_is_read_from_the_json_a_client_sends() {
        let w = world();
        let query: Query = serde_json::from_value(serde_json::json!({
            "type": "list_dependencies",
            "project": w.alpha.to_string(),
        }))
        .unwrap();
        assert_eq!(
            query,
            Query::ListDependencies {
                project: w.alpha,
                include_deleted: false
            }
        );
        let QueryResult::Dependencies(found) = w.core.query(&query).unwrap() else {
            panic!("not dependencies");
        };
        let json = serde_json::to_value(QueryResult::Dependencies(found)).unwrap();
        assert_eq!(json["type"], "dependencies");
        assert_eq!(json["value"]["dependencies"], serde_json::json!([]));
        assert_eq!(json["value"]["unreadable"], serde_json::json!([]));
    }

    // ---- the commands ---------------------------------------------------------------------------

    fn add_command(from: NodeId, to: NodeId) -> Command {
        Command::AddDependency { from, to }
    }

    fn remove_command(from: NodeId, to: NodeId) -> Command {
        Command::RemoveDependency { from, to }
    }

    fn created_dependency(done: &keel_core::Executed) -> DependencyId {
        match done.created.as_slice() {
            [ChangedEntity::Dependency(id)] => *id,
            other => panic!("not exactly one created dependency: {other:?}"),
        }
    }

    /// The validation error a command is refused with, after checking that nothing was written:
    /// the document, its version and the history are as they were.
    fn refused(core: &mut Core, command: Command) -> ValidationError {
        let export = core.canonical_export().unwrap();
        let version = core.version().unwrap();
        let events = core.subscribe();
        let error = core.execute(&author(1), command).unwrap_err();
        assert_eq!(core.canonical_export().unwrap(), export, "{error}");
        assert_eq!(core.version().unwrap(), version, "{error}");
        assert!(
            events.try_recv().is_none(),
            "a refused command sent an event"
        );
        match error {
            KeelError::Validation(error) => error,
            other => panic!("not a validation error: {other:?}"),
        }
    }

    #[test]
    fn add_dependency_writes_one_row_with_its_author() {
        let mut w = world();
        let events = w.core.subscribe();
        let version = w.core.version().unwrap();
        let done = run(&mut w.core, add_command(w.first, w.after));
        let id = created_dependency(&done);
        assert_eq!(done.changed, [ChangedEntity::Dependency(id)]);
        assert!(done.change.is_some());
        assert_ne!(w.core.version().unwrap(), version);
        assert_eq!(
            done.inverse,
            Some(remove_command(w.first, w.after)),
            "the inverse removes the pair"
        );
        let event = events.try_recv().expect("one change event");
        assert_eq!(event.entities, [ChangedEntity::Dependency(id)]);
        assert!(events.try_recv().is_none());

        let found = list(&w.core, w.alpha, false);
        assert_eq!(found.dependencies.len(), 1);
        let row = &found.dependencies[0];
        assert_eq!(row.dependency.id, id);
        assert_eq!(
            (row.dependency.from, row.dependency.to, row.dependency.kind),
            (w.first, w.after, DependencyKind::FinishToStart)
        );
        assert_eq!(row.dependency.created_by, person(1));
        assert!(row.dependency.tombstone.is_none());
        assert_eq!(row.state, DependencyState::Kept);
        assert_eq!(ids(&w.core, w.beta, false), []);
    }

    #[test]
    fn add_dependency_between_a_task_and_a_subtask_or_an_epic_is_accepted() {
        let mut w = world();
        let epic = created_item(&run(
            &mut w.core,
            create_item(NodeKind::Epic, w.alpha, "Epic"),
        ));
        let subtask = created_item(&run(
            &mut w.core,
            create_item(NodeKind::Subtask, w.first, "Subtask"),
        ));
        run(&mut w.core, add_command(epic, w.first));
        run(&mut w.core, add_command(subtask, w.after));
        assert_eq!(ids(&w.core, w.alpha, false).len(), 2);
    }

    #[test]
    fn add_dependency_refuses_an_end_that_does_not_exist() {
        let mut w = world();
        let missing: NodeId = SeededIdSource::new(404).next_id();
        for command in [add_command(missing, w.after), add_command(w.first, missing)] {
            let export = w.core.canonical_export().unwrap();
            let error = w.core.execute(&author(1), command).unwrap_err();
            assert!(
                matches!(&error, KeelError::NotFound { entity: "item", id } if *id == missing.to_string()),
                "{error:?}"
            );
            assert_eq!(w.core.canonical_export().unwrap(), export);
        }
    }

    #[test]
    fn add_dependency_refuses_an_end_that_is_deleted() {
        let mut w = world();
        run(&mut w.core, Command::DeleteItem { id: w.first });
        for command in [add_command(w.first, w.after), add_command(w.after, w.first)] {
            assert_eq!(
                refused(&mut w.core, command),
                ValidationError::EntityDeleted {
                    entity: "item",
                    id: w.first.to_string()
                }
            );
        }
    }

    #[test]
    fn add_dependency_refuses_an_end_that_is_shown_nowhere() {
        let mut w = world();
        // A deleted project marks nothing below it: its items are live and shown nowhere.
        run(&mut w.core, Command::DeleteProject { id: w.beta });
        for command in [
            add_command(w.elsewhere, w.elsewhere_too),
            add_command(w.elsewhere_too, w.elsewhere),
        ] {
            let error = refused(&mut w.core, command);
            assert!(
                matches!(&error, ValidationError::AncestorDeleted { ancestor, .. } if *ancestor == w.beta),
                "{error:?}"
            );
        }
    }

    #[test]
    fn add_dependency_refuses_a_project_as_an_end() {
        let mut w = world();
        for (command, project) in [
            (add_command(w.alpha, w.first), w.alpha),
            (add_command(w.first, w.alpha), w.alpha),
        ] {
            assert_eq!(
                refused(&mut w.core, command),
                ValidationError::Dependency(DependencyError::EndIsProject(project))
            );
        }
        // A deleted project is still a project.
        run(&mut w.core, Command::DeleteProject { id: w.beta });
        assert_eq!(
            refused(&mut w.core, add_command(w.first, w.beta)),
            ValidationError::Dependency(DependencyError::EndIsProject(w.beta))
        );
    }

    #[test]
    fn add_dependency_refuses_ends_in_two_projects() {
        let mut w = world();
        assert_eq!(
            refused(&mut w.core, add_command(w.first, w.elsewhere)),
            ValidationError::Dependency(DependencyError::DifferentProjects {
                from: w.alpha,
                to: w.beta
            })
        );
        assert_eq!(
            refused(&mut w.core, add_command(w.elsewhere, w.first)),
            ValidationError::Dependency(DependencyError::DifferentProjects {
                from: w.beta,
                to: w.alpha
            })
        );
    }

    #[test]
    fn add_dependency_refuses_an_item_that_would_depend_on_itself() {
        let mut w = world();
        assert_eq!(
            refused(&mut w.core, add_command(w.first, w.first)),
            ValidationError::Dependency(DependencyError::SameItem)
        );
    }

    #[test]
    fn add_dependency_refuses_a_pair_that_has_a_live_dependency() {
        let mut w = world();
        run(&mut w.core, add_command(w.first, w.after));
        assert_eq!(
            refused(&mut w.core, add_command(w.first, w.after)),
            ValidationError::DependencyExists {
                from: w.first,
                to: w.after
            }
        );
        // The other direction is another pair, refused for the cycle it closes.
        assert_eq!(
            refused(&mut w.core, add_command(w.after, w.first)),
            ValidationError::DependencyCycle {
                from: w.after,
                to: w.first
            }
        );
    }

    #[test]
    fn add_dependency_refuses_a_cycle_through_any_number_of_items() {
        let mut w = world();
        run(&mut w.core, add_command(w.first, w.after));
        run(&mut w.core, add_command(w.after, w.same_day));
        run(&mut w.core, add_command(w.same_day, w.before));
        for from in [w.before] {
            for to in [w.first, w.after, w.same_day] {
                assert_eq!(
                    refused(&mut w.core, add_command(from, to)),
                    ValidationError::DependencyCycle { from, to }
                );
            }
        }
        // Items that lead nowhere near the chain, and a shortcut that closes no cycle, are fine.
        run(&mut w.core, add_command(w.undated, w.first));
        run(&mut w.core, add_command(w.first, w.before));
        assert_eq!(ids(&w.core, w.alpha, false).len(), 5);
    }

    #[test]
    fn add_dependency_in_a_batch_is_checked_against_the_commands_before_it() {
        let mut w = world();
        let export = w.core.canonical_export().unwrap();
        let error = w
            .core
            .execute(
                &author(1),
                Command::Batch {
                    commands: vec![
                        add_command(w.first, w.after),
                        add_command(w.after, w.same_day),
                        add_command(w.same_day, w.first),
                    ],
                },
            )
            .unwrap_err();
        assert!(
            matches!(
                error,
                KeelError::Validation(ValidationError::DependencyCycle { .. })
            ),
            "{error:?}"
        );
        assert_eq!(
            w.core.canonical_export().unwrap(),
            export,
            "the batch is all or nothing"
        );

        // A pair the batch added is a live dependency to the commands after it.
        let error = w
            .core
            .execute(
                &author(1),
                Command::Batch {
                    commands: vec![add_command(w.first, w.after), add_command(w.first, w.after)],
                },
            )
            .unwrap_err();
        assert_eq!(
            error,
            KeelError::Validation(ValidationError::DependencyExists {
                from: w.first,
                to: w.after
            })
        );
        assert_eq!(w.core.canonical_export().unwrap(), export);
    }

    #[test]
    fn a_removed_dependency_stays_as_a_tombstone_and_the_pair_can_be_added_again() {
        let mut w = world();
        let first_row = created_dependency(&run(&mut w.core, add_command(w.first, w.after)));
        let done = run(&mut w.core, remove_command(w.first, w.after));
        assert!(done.change.is_some());
        assert_eq!(done.changed, [ChangedEntity::Dependency(first_row)]);
        assert_eq!(done.created, []);
        assert_eq!(
            done.inverse,
            Some(add_command(w.first, w.after)),
            "the inverse adds the pair"
        );
        assert_eq!(ids(&w.core, w.alpha, false), []);
        let stored = list(&w.core, w.alpha, true);
        assert_eq!(stored.dependencies.len(), 1);
        let tombstone = stored.dependencies[0].dependency.tombstone.unwrap();
        assert_eq!(tombstone.deleted_by, person(1));

        let second_row = created_dependency(&run(&mut w.core, add_command(w.first, w.after)));
        assert_ne!(second_row, first_row, "a new row, never the removed one");
        assert_eq!(ids(&w.core, w.alpha, false), [second_row]);
        assert_eq!(ids(&w.core, w.alpha, true), [first_row, second_row]);
    }

    #[test]
    fn remove_dependency_of_a_pair_with_no_live_row_makes_no_commit() {
        let mut w = world();
        let unknown: NodeId = SeededIdSource::new(404).next_id();
        run(&mut w.core, add_command(w.first, w.after));
        run(&mut w.core, remove_command(w.first, w.after));
        let export = w.core.canonical_export().unwrap();
        let version = w.core.version().unwrap();
        let events = w.core.subscribe();
        for command in [
            // Never added.
            remove_command(w.after, w.same_day),
            // Added in the other direction only.
            remove_command(w.after, w.first),
            // Removed already.
            remove_command(w.first, w.after),
            // Not items of the workspace at all, or one item twice.
            remove_command(unknown, w.first),
            remove_command(w.alpha, w.first),
            remove_command(w.first, w.first),
        ] {
            let done = run(&mut w.core, command.clone());
            assert_eq!(done.change, None, "{command:?}");
            assert_eq!((done.created.len(), done.changed.len()), (0, 0));
            assert_eq!(done.inverse, None, "{command:?}");
        }
        assert_eq!(w.core.canonical_export().unwrap(), export);
        assert_eq!(w.core.version().unwrap(), version);
        assert!(events.try_recv().is_none(), "no event for a no-op");
    }

    #[test]
    fn remove_dependency_removes_a_row_whose_end_is_deleted() {
        let mut w = world();
        let id = created_dependency(&run(&mut w.core, add_command(w.first, w.after)));
        run(&mut w.core, Command::DeleteItem { id: w.after });
        let done = run(&mut w.core, remove_command(w.first, w.after));
        assert_eq!(done.changed, [ChangedEntity::Dependency(id)]);
        assert_eq!(
            done.inverse, None,
            "adding the pair back would be refused while the end is deleted"
        );
        run(&mut w.core, Command::RestoreItem { id: w.after });
        assert_eq!(ids(&w.core, w.alpha, false), []);
    }

    #[test]
    fn a_batch_that_adds_and_removes_a_pair_is_undone_by_the_inverses_in_the_opposite_order() {
        let mut w = world();
        let first = w.first;
        let after = w.after;
        run(&mut w.core, add_command(first, after));
        let done = run(&mut w.core, remove_command(first, after));
        assert_eq!(done.inverse, Some(add_command(first, after)));
        run(&mut w.core, done.inverse.unwrap());

        // A batch that removes one direction and adds the other is undone by the inverse of the
        // second and then the inverse of the first: the batch itself would add the pair back
        // while the opposite one is live, and remove one that is not there.
        let done = run(
            &mut w.core,
            Command::Batch {
                commands: vec![remove_command(first, after), add_command(after, first)],
            },
        );
        assert_eq!(live_pairs(&w.core, w.alpha), [(after, first)]);
        let inverse = done.inverse.expect("the batch has an inverse");
        assert_eq!(
            inverse,
            Command::Batch {
                commands: vec![remove_command(after, first), add_command(first, after)]
            }
        );
        run(&mut w.core, inverse);
        assert_eq!(live_pairs(&w.core, w.alpha), [(first, after)]);
    }

    #[test]
    fn acknowledged_add_survives_reopen() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut core = create(&dir);
        run(&mut core, create_project("Alpha", "ALPHA"));
        let alpha = project_id(&core, "ALPHA");
        let first = dated(&mut core, alpha, "First", None, Some(5));
        let after = dated(&mut core, alpha, "After", Some(6), None);
        let kept = created_dependency(&run(&mut core, add_command(first, after)));
        let gone = dated(&mut core, alpha, "Gone", None, None);
        let removed = created_dependency(&run(&mut core, add_command(first, gone)));
        run(&mut core, remove_command(first, gone));
        let before = list(&core, alpha, true);
        let export = core.canonical_export().unwrap();
        drop(core);

        let core = Core::open(&dir, config(1, 300)).unwrap();
        assert_eq!(core.canonical_export().unwrap(), export);
        let after_reopen = list(&core, alpha, true);
        assert_eq!(after_reopen, before);
        assert_eq!(ids(&core, alpha, false), [kept]);
        assert_eq!(ids(&core, alpha, true), [kept, removed]);
        assert_eq!(core.check_invariants().unwrap(), []);
    }

    /// The step of a client one schema version ahead of this build.
    const NEXT: &[keel_store::test_support::Migration] = &[keel_store::test_support::Migration {
        from: keel_store::CURRENT_SCHEMA_VERSION,
        to: keel_store::CURRENT_SCHEMA_VERSION + 1,
        name: "test-next-version",
        apply: |_doc, _context| Ok(()),
    }];

    #[test]
    fn a_read_only_workspace_refuses_both_dependency_commands() {
        let mut w = world();
        run(&mut w.core, add_command(w.first, w.after));
        let (dir, first, after, same_day) = (w.dir.clone(), w.first, w.after, w.same_day);
        drop(w.core);
        // A client that knows the next schema version migrates the workspace.
        let (newer, _) = Store::open_with_registry(
            &dir,
            &PeerPolicy::new(author(1)),
            &ahead_of_this_build(NEXT),
            &keel_core::SteppingClock::new(Timestamp::from_millis(1_770_000_000_000), 1),
        )
        .unwrap();
        drop(newer);

        let mut core = Core::open(&dir, config(2, 5)).unwrap();
        assert!(core.is_read_only());
        let export = core.canonical_export().unwrap();
        let expected = KeelError::ReadOnly {
            doc_version: keel_store::CURRENT_SCHEMA_VERSION + 1,
            supported: keel_store::CURRENT_SCHEMA_VERSION,
        };
        for command in [
            add_command(after, same_day),
            remove_command(first, after),
            Command::Batch {
                commands: vec![add_command(after, same_day)],
            },
        ] {
            assert_eq!(
                core.execute(&author(2), command.clone()),
                Err(expected.clone()),
                "{command:?}"
            );
        }
        assert_eq!(core.canonical_export().unwrap(), export);
    }

    // ---- two replicas ---------------------------------------------------------------------------

    /// Two replicas of one workspace that holds a project with the tasks `items`, which have no
    /// dependency yet. `a` writes as person 1 and `b` as person 2.
    struct Pair {
        _tmp: TempDir,
        a: Core,
        b: Core,
        project: NodeId,
        items: [NodeId; 3],
    }

    fn pair() -> Pair {
        let tmp = TempDir::new();
        let a_dir = tmp.path("a");
        let mut base = create(&a_dir);
        run(&mut base, create_project("Alpha", "ALPHA"));
        let project = project_id(&base, "ALPHA");
        let items = [
            dated(&mut base, project, "X", Some(1), Some(2)),
            dated(&mut base, project, "Y", Some(3), Some(4)),
            dated(&mut base, project, "Z", Some(5), Some(6)),
        ];
        drop(base);
        let b_dir = tmp.path("b");
        copy_dir(&a_dir, &b_dir);
        let a = Core::open(&a_dir, config(1, 201)).unwrap();
        let b = Core::open(&b_dir, config(2, 202)).unwrap();
        Pair {
            _tmp: tmp,
            a,
            b,
            project,
            items,
        }
    }

    /// Each replica takes in what the other has. Returns how many repair commits each made.
    fn exchange(a: &mut Core, b: &mut Core) -> (u32, u32) {
        let for_b = a.export_updates_since(&b.version().unwrap()).unwrap();
        let for_a = b.export_updates_since(&a.version().unwrap()).unwrap();
        let into_b = b.import_updates(&for_b).unwrap();
        let into_a = a.import_updates(&for_a).unwrap();
        assert_eq!(a.canonical_export().unwrap(), b.canonical_export().unwrap());
        assert_eq!(a.version().unwrap(), b.version().unwrap());
        (into_a.normalized.commits, into_b.normalized.commits)
    }

    fn sorted(mut found: Vec<DependencyId>) -> Vec<DependencyId> {
        found.sort();
        found
    }

    /// The dependencies a marker is on, in ID order.
    fn cycle_marks(core: &Core) -> Vec<DependencyId> {
        let QueryResult::Markers(found) = core.query(&Query::Markers { nodes: None }).unwrap()
        else {
            panic!("not markers");
        };
        sorted(
            found
                .into_iter()
                .filter_map(|marker| match marker {
                    Marker::DependencyCycle { dependency } => Some(dependency),
                    _ => None,
                })
                .collect(),
        )
    }

    fn cycle_violations(core: &Core) -> Vec<DependencyId> {
        sorted(
            core.check_invariants()
                .unwrap()
                .into_iter()
                .filter_map(|violation| match violation {
                    Violation::DependencyCycle { dependency } => {
                        assert_eq!(violation.handling(), Handling::Tolerated);
                        Some(dependency)
                    }
                    _ => None,
                })
                .collect(),
        )
    }

    #[test]
    fn concurrent_opposite_adds_form_a_marked_cycle() {
        let Pair {
            _tmp,
            mut a,
            mut b,
            project,
            items: [x, y, z],
        } = pair();
        // Each replica is allowed its own direction: neither sees a cycle.
        let forward = created_dependency(&a.execute(&author(1), add_command(x, y)).unwrap());
        let backward = created_dependency(&b.execute(&author(2), add_command(y, x)).unwrap());
        assert_eq!(cycle_marks(&a), []);
        assert_eq!(cycle_marks(&b), []);

        let (repairs_a, repairs_b) = exchange(&mut a, &mut b);
        assert_eq!(
            (repairs_a, repairs_b),
            (0, 0),
            "nothing is written for a cycle"
        );
        let both = sorted(vec![forward, backward]);
        for core in [&a, &b] {
            assert_eq!(sorted(ids(core, project, false)), both, "both are listed");
            assert_eq!(cycle_marks(core), both, "both carry the marker");
            assert_eq!(cycle_violations(core), both);
            assert_eq!(
                core.check_invariants()
                    .unwrap()
                    .iter()
                    .filter(|v| v.handling() != Handling::Tolerated)
                    .count(),
                0
            );
        }

        // A dependency that would extend the cycle is refused: y leads to z, and x leads to y.
        a.execute(&author(1), add_command(y, z)).unwrap();
        let error = a.execute(&author(1), add_command(z, x)).unwrap_err();
        assert_eq!(
            error,
            KeelError::Validation(ValidationError::DependencyCycle { from: z, to: x })
        );
        // So does adding either direction again.
        for command in [add_command(x, y), add_command(y, x)] {
            assert!(matches!(
                a.execute(&author(1), command),
                Err(KeelError::Validation(
                    ValidationError::DependencyExists { .. }
                ))
            ));
        }

        // Removing one dependency of the cycle is the fix: both markers go.
        let done = a.execute(&author(1), remove_command(y, x)).unwrap();
        assert_eq!(done.changed, [ChangedEntity::Dependency(backward)]);
        assert_eq!(
            done.inverse, None,
            "adding it back would close the cycle again, so it cannot be undone"
        );
        assert_eq!(cycle_marks(&a), []);
        assert_eq!(cycle_violations(&a), []);
        exchange(&mut a, &mut b);
        assert_eq!(cycle_marks(&b), []);
        // Putting it back is refused again.
        assert!(matches!(
            b.execute(&author(2), add_command(y, x)),
            Err(KeelError::Validation(
                ValidationError::DependencyCycle { .. }
            ))
        ));
    }

    #[test]
    fn concurrent_same_pair_adds_read_as_one() {
        let Pair {
            _tmp,
            mut a,
            mut b,
            project,
            items: [x, y, _],
        } = pair();
        let from_a = created_dependency(&a.execute(&author(1), add_command(x, y)).unwrap());
        let from_b = created_dependency(&b.execute(&author(2), add_command(x, y)).unwrap());
        assert_ne!(from_a, from_b);

        let (repairs_a, repairs_b) = exchange(&mut a, &mut b);
        assert_eq!(
            (repairs_a, repairs_b),
            (0, 0),
            "nothing is written for a duplicate"
        );
        // The earlier of the two rows by (created_at, id) is the one that is listed.
        let export = a.canonical_export().unwrap();
        let created_at =
            |id: DependencyId| export["dependencies"][id.to_string()]["created_at"].clone();
        let earlier = [from_a, from_b]
            .into_iter()
            .min_by_key(|id| (created_at(*id).as_i64().unwrap(), *id))
            .unwrap();
        for core in [&a, &b] {
            assert_eq!(ids(core, project, false), [earlier]);
            assert_eq!(ids(core, project, true), [earlier]);
            assert_eq!(cycle_marks(core), [], "a duplicate is no cycle");
            assert_eq!(cycle_violations(core), []);
        }
        // Adding the pair again is refused, whichever replica asks.
        assert!(matches!(
            a.execute(&author(1), add_command(x, y)),
            Err(KeelError::Validation(
                ValidationError::DependencyExists { .. }
            ))
        ));

        // One removal removes both rows, in one commit, and leaves none live.
        let done = a.execute(&author(1), remove_command(x, y)).unwrap();
        assert_eq!(
            sorted(
                done.changed
                    .iter()
                    .map(|entity| match entity {
                        ChangedEntity::Dependency(id) => *id,
                        other => panic!("{other:?}"),
                    })
                    .collect()
            ),
            sorted(vec![from_a, from_b])
        );
        assert_eq!(done.inverse, Some(add_command(x, y)));
        assert_eq!(ids(&a, project, false), []);
        exchange(&mut a, &mut b);
        assert_eq!(ids(&b, project, false), []);
        let stored = list(&b, project, true);
        assert_eq!(stored.dependencies.len(), 2, "both rows stay as tombstones");
        for row in &stored.dependencies {
            assert_eq!(row.dependency.tombstone.unwrap().deleted_by, person(1));
        }
        // Removing again changes nothing.
        assert_eq!(
            b.execute(&author(2), remove_command(x, y)).unwrap().change,
            None
        );
    }

    #[test]
    fn a_pair_removed_on_two_replicas_while_one_adds_it_again_keeps_the_new_row() {
        let Pair {
            _tmp,
            mut a,
            mut b,
            project,
            items: [x, y, _],
        } = pair();
        let old = created_dependency(&a.execute(&author(1), add_command(x, y)).unwrap());
        exchange(&mut a, &mut b);
        // B removes the row while A removes it and adds the pair again.
        b.execute(&author(2), remove_command(x, y)).unwrap();
        a.execute(&author(1), remove_command(x, y)).unwrap();
        let new = created_dependency(&a.execute(&author(1), add_command(x, y)).unwrap());
        exchange(&mut a, &mut b);
        for core in [&a, &b] {
            assert_eq!(ids(core, project, false), [new]);
            assert_eq!(ids(core, project, true), [old, new]);
        }
    }

    #[test]
    fn a_dependency_whose_end_was_deleted_concurrently_is_hidden_and_comes_back_with_the_end() {
        let Pair {
            _tmp,
            mut a,
            mut b,
            project,
            items: [x, y, _],
        } = pair();
        let id = created_dependency(&a.execute(&author(1), add_command(x, y)).unwrap());
        b.execute(&author(2), Command::DeleteItem { id: y })
            .unwrap();

        let (repairs_a, repairs_b) = exchange(&mut a, &mut b);
        assert_eq!((repairs_a, repairs_b), (0, 0), "nothing is written for it");
        for core in [&a, &b] {
            assert_eq!(ids(core, project, false), []);
            assert_eq!(ids(core, project, true), [id]);
            assert!(
                core.check_invariants()
                    .unwrap()
                    .iter()
                    .all(|violation| !matches!(violation, Violation::DependencyCycle { .. }))
            );
        }
        // The row is live in the document: removing the pair removes it even while hidden.
        let export = b.canonical_export().unwrap();
        assert!(
            export["dependencies"][id.to_string()]
                .get("deleted_at")
                .is_none()
        );
        b.execute(&author(2), Command::RestoreItem { id: y })
            .unwrap();
        exchange(&mut a, &mut b);
        for core in [&a, &b] {
            assert_eq!(ids(core, project, false), [id]);
        }
    }

    #[test]
    fn restoring_an_item_whose_dependencies_close_a_cycle_marks_the_cycle() {
        let mut w = world();
        let (x, y, z) = (w.first, w.after, w.same_day);
        let xy = created_dependency(&run(&mut w.core, add_command(x, y)));
        let yz = created_dependency(&run(&mut w.core, add_command(y, z)));
        // With y deleted, the dependencies through it are hidden and do not count: z may depend
        // on x.
        run(&mut w.core, Command::DeleteItem { id: y });
        let zx = created_dependency(&run(&mut w.core, add_command(z, x)));
        assert_eq!(cycle_marks(&w.core), []);
        assert_eq!(ids(&w.core, w.alpha, false), [zx]);

        // Restoring y shows the dependencies again, and the three form a cycle.
        run(&mut w.core, Command::RestoreItem { id: y });
        let all = sorted(vec![xy, yz, zx]);
        assert_eq!(sorted(ids(&w.core, w.alpha, false)), all);
        assert_eq!(cycle_marks(&w.core), all);
        assert_eq!(cycle_violations(&w.core), all);
        // Deleting any item of the cycle again takes the marks away.
        run(&mut w.core, Command::DeleteItem { id: z });
        assert_eq!(cycle_marks(&w.core), []);
        // And removing one dependency of the cycle is the fix.
        run(&mut w.core, Command::RestoreItem { id: z });
        assert_eq!(cycle_marks(&w.core), all);
        run(&mut w.core, remove_command(z, x));
        assert_eq!(cycle_marks(&w.core), []);
    }
}
