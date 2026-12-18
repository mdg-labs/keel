//! `Query::ListDependencies`: a project's dependencies with the state their dates give them, and
//! the read-time rules that leave out a dependency whose end is deleted, shown nowhere or not
//! there, list a pair that two replicas added once, keep another project's dependencies apart,
//! and report a row that cannot be read beside the others.
//!
//! No command writes a dependency yet, so the rows are imported as the update of a writer that
//! is not part of the workspace, the way another build would leave them. Every test works in
//! temporary directories it creates and removes.

#![allow(clippy::too_many_lines)]

mod common;

mod dependencies {
    use std::path::PathBuf;

    use keel_core::{
        AuthorContext, Client, Command, Core, DependencyId, DependencyList, DependencyState,
        IdSourceExt, LocalDate, NodeId, NodeKind, Patch, Query, QueryResult, SeededIdSource,
        Timestamp, Version,
    };
    use keel_store::test_support::{ForeignEdit, foreign_update};

    use crate::common::{
        TempDir, author, create, create_item, create_project, created_item, person, project_id,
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

    struct World {
        _tmp: TempDir,
        _dir: PathBuf,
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
            _dir: dir,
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
}
