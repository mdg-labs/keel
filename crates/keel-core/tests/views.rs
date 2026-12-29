//! The view commands: creating, renaming, updating, reordering, deleting and restoring saved
//! views, what each refuses and writes, what a batch makes of a view it created itself, and how
//! two replicas that edit one view merge.
//!
//! Every test works in temporary directories it creates and removes.

#![allow(clippy::too_many_lines)]

mod common;

mod views {
    use keel_core::{
        AuthorContext, ChangedEntity, Client, ColumnKey, Command, Core, Direction, Filter,
        GroupKey, KeelError, NodeId, Patch, Predicate, Query, QueryResult, SavedView, SortKey,
        SortSpec, Timestamp, ValidationError, ViewId, ViewKind, ViewList, ViewScope,
    };
    use keel_domain::{IdSourceExt, Priority, SeededIdSource, ViewError};
    use keel_store::{PeerPolicy, Store};

    use crate::common::{
        TempDir, ahead_of_this_build, assert_commits, author, config, config_for, copy_dir, create,
        create_project, first_person, person, project_id,
    };

    fn run(core: &mut Core, command: Command) -> keel_core::Executed {
        core.execute(&author(1), command).unwrap()
    }

    fn refused(error: KeelError) -> ValidationError {
        match error {
            KeelError::Validation(error) => error,
            other => panic!("not a validation error: {other:?}"),
        }
    }

    fn new_view(name: &str, scope: ViewScope) -> Command {
        Command::CreateView {
            name: name.to_owned(),
            kind: ViewKind::List,
            scope,
            filter: Filter::default(),
            sort: Vec::new(),
            group_by: None,
            columns: Vec::new(),
        }
    }

    fn make(core: &mut Core, name: &str, scope: ViewScope) -> ViewId {
        created(&run(core, new_view(name, scope)))
    }

    fn created(done: &keel_core::Executed) -> ViewId {
        match done.created.as_slice() {
            [ChangedEntity::View(id)] => *id,
            other => panic!("not exactly one created view: {other:?}"),
        }
    }

    fn list(core: &Core, scope: Option<NodeId>, include_deleted: bool) -> ViewList {
        match core
            .query(&Query::ListViews {
                scope,
                include_deleted,
            })
            .unwrap()
        {
            QueryResult::Views(found) => found,
            other => panic!("not views: {other:?}"),
        }
    }

    fn names(core: &Core, scope: Option<NodeId>, include_deleted: bool) -> Vec<String> {
        list(core, scope, include_deleted)
            .views
            .into_iter()
            .map(|view| view.name)
            .collect()
    }

    fn get(core: &Core, id: ViewId) -> SavedView {
        match core.query(&Query::GetView { id }).unwrap() {
            QueryResult::View(Some(view)) => *view,
            other => panic!("no view: {other:?}"),
        }
    }

    fn rename(id: ViewId, name: &str) -> Command {
        Command::RenameView {
            id,
            name: name.to_owned(),
        }
    }

    fn keep() -> Command {
        Command::UpdateView {
            id: view_id(0),
            filter: Patch::Keep,
            sort: Patch::Keep,
            group_by: Patch::Keep,
            columns: Patch::Keep,
        }
    }

    fn view_id(n: u64) -> ViewId {
        SeededIdSource::new(900 + n).next_id()
    }

    fn update(id: ViewId, change: impl FnOnce(&mut Command)) -> Command {
        let mut command = keep();
        if let Command::UpdateView { id: target, .. } = &mut command {
            *target = id;
        }
        change(&mut command);
        command
    }

    fn priority_filter() -> Filter {
        Filter::Predicate(Predicate::Priority {
            priorities: vec![Priority::High],
        })
    }

    fn by_title() -> Vec<SortSpec> {
        vec![SortSpec {
            key: SortKey::Title,
            direction: Direction::Descending,
        }]
    }

    fn delete(id: ViewId) -> Command {
        Command::DeleteView { id }
    }

    fn restore(id: ViewId) -> Command {
        Command::RestoreView { id }
    }

    fn reorder(id: ViewId, between: (Option<ViewId>, Option<ViewId>)) -> Command {
        Command::ReorderView { id, between }
    }

    /// What a refused command leaves: the version, the document and the events it is as before.
    #[allow(clippy::needless_pass_by_value)]
    fn assert_refused(core: &mut Core, command: Command, expected: &ValidationError) {
        let version = core.version().unwrap();
        let export = core.canonical_export().unwrap();
        let subscription = core.subscribe();
        let error = core.execute(&author(1), command.clone()).unwrap_err();
        assert_eq!(&refused(error), expected, "{command:?}");
        assert_eq!(core.version().unwrap(), version, "{command:?}");
        assert_eq!(core.canonical_export().unwrap(), export, "{command:?}");
        assert!(subscription.try_recv().is_none(), "{command:?}");
    }

    #[allow(clippy::needless_pass_by_value)]
    fn assert_not_found(core: &mut Core, command: Command, entity: &str) {
        let export = core.canonical_export().unwrap();
        match core.execute(&author(1), command.clone()) {
            Err(KeelError::NotFound { entity: found, .. }) => assert_eq!(found, entity),
            other => panic!("{command:?}: not a NotFound: {other:?}"),
        }
        assert_eq!(core.canonical_export().unwrap(), export, "{command:?}");
    }

    /// A workspace with one project `ALPHA`.
    fn world() -> (TempDir, std::path::PathBuf, Core, NodeId) {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut core = create(&dir);
        run(&mut core, create_project("Alpha", "ALPHA"));
        let alpha = project_id(&core, "ALPHA");
        (tmp, dir, core, alpha)
    }

    // ---- one case per command -------------------------------------------------------------------

    #[test]
    fn create_view() {
        let (_tmp, _dir, mut core, alpha) = world();
        let subscription = core.subscribe();
        let done = run(
            &mut core,
            Command::CreateView {
                name: "Open work".to_owned(),
                kind: ViewKind::Board,
                scope: ViewScope::Project { project: alpha },
                filter: priority_filter(),
                sort: by_title(),
                group_by: Some(GroupKey::Status),
                columns: vec![ColumnKey::Title, ColumnKey::DueDate],
            },
        );
        let id = created(&done);
        assert_eq!(done.changed, [ChangedEntity::View(id)]);
        let event = subscription.try_recv().expect("an event");
        assert_eq!(event.entities, [ChangedEntity::View(id)]);
        assert!(event.command_id.is_some());

        let view = get(&core, id);
        assert_eq!(view.name, "Open work");
        assert_eq!(view.kind, ViewKind::Board);
        assert_eq!(view.scope, ViewScope::Project { project: alpha });
        assert_eq!(view.filter, priority_filter());
        assert_eq!(view.sort, by_title());
        assert_eq!(view.group_by, Some(GroupKey::Status));
        assert_eq!(view.columns, [ColumnKey::Title, ColumnKey::DueDate]);
        assert!(view.is_live());
        assert_eq!(view.audit.created_by, person(1));
        assert_eq!(view.audit.updated_by, person(1));
        assert_eq!(names(&core, Some(alpha), false), ["Open work"]);
        assert_eq!(names(&core, None, false), Vec::<String>::new());

        // Defaults: a command sent without the optional parts reads as the empty ones.
        let sparse: Command = serde_json::from_value(serde_json::json!({
            "type": "create_view",
            "name": "Bare",
            "kind": "calendar",
            "scope": {"type": "workspace"},
        }))
        .unwrap();
        let bare = created(&run(&mut core, sparse));
        let bare = get(&core, bare);
        assert_eq!(bare.filter, Filter::default());
        assert!(bare.sort.is_empty() && bare.columns.is_empty() && bare.group_by.is_none());
    }

    #[test]
    fn a_new_view_goes_after_the_last_view_of_its_scope() {
        let (_tmp, _dir, mut core, alpha) = world();
        let first = make(&mut core, "First", ViewScope::Workspace);
        let second = make(&mut core, "Second", ViewScope::Workspace);
        let there = make(&mut core, "There", ViewScope::Project { project: alpha });
        // A deleted view keeps its rank, so a view made later is after it, and restoring the
        // deleted one never shares a rank.
        run(&mut core, delete(second));
        let third = make(&mut core, "Third", ViewScope::Workspace);
        run(&mut core, restore(second));
        assert_eq!(names(&core, None, false), ["First", "Second", "Third"]);
        assert!(get(&core, first).rank < get(&core, second).rank);
        assert!(get(&core, second).rank < get(&core, third).rank);
        assert_eq!(get(&core, there).rank, get(&core, first).rank);
    }

    #[test]
    fn two_live_views_may_share_a_name_in_one_scope() {
        let (_tmp, _dir, mut core, _alpha) = world();
        let a = make(&mut core, "Same", ViewScope::Workspace);
        let b = make(&mut core, "Same", ViewScope::Workspace);
        assert_ne!(a, b);
        assert_eq!(names(&core, None, false), ["Same", "Same"]);
        run(&mut core, rename(b, "Other"));
        run(&mut core, rename(b, "Same"));
        assert_eq!(names(&core, None, false), ["Same", "Same"]);
    }

    #[test]
    fn rename_view() {
        let (_tmp, _dir, mut core, _alpha) = world();
        let id = make(&mut core, "Old", ViewScope::Workspace);
        let before = get(&core, id);
        let done = run(&mut core, rename(id, "New"));
        assert_eq!(done.created, []);
        assert_eq!(done.changed, [ChangedEntity::View(id)]);
        let after = get(&core, id);
        assert_eq!(after.name, "New");
        assert_eq!(after.audit.created_at, before.audit.created_at);
        assert!(after.audit.updated_at > before.audit.updated_at);
        assert_eq!(
            SavedView {
                name: "Old".to_owned(),
                audit: before.audit,
                ..after
            },
            before,
            "only the name and the audit fields changed"
        );

        // The name it has: no commit.
        let done = run(&mut core, rename(id, "New"));
        assert_eq!(done.change, None);
        assert_eq!(done.changed, []);
    }

    #[test]
    fn update_view() {
        let (_tmp, _dir, mut core, _alpha) = world();
        let id = make(&mut core, "View", ViewScope::Workspace);
        let before = get(&core, id);
        let done = run(
            &mut core,
            update(id, |command| {
                if let Command::UpdateView {
                    filter,
                    sort,
                    group_by,
                    columns,
                    ..
                } = command
                {
                    *filter = Patch::Set(priority_filter());
                    *sort = Patch::Set(by_title());
                    *group_by = Patch::Set(GroupKey::Kind);
                    *columns = Patch::Set(vec![ColumnKey::Key]);
                }
            }),
        );
        assert_eq!(done.changed, [ChangedEntity::View(id)]);
        let after = get(&core, id);
        assert_eq!(after.filter, priority_filter());
        assert_eq!(after.sort, by_title());
        assert_eq!(after.group_by, Some(GroupKey::Kind));
        assert_eq!(after.columns, [ColumnKey::Key]);
        assert_eq!(after.name, before.name);
        assert_eq!(after.rank, before.rank);
        assert!(after.audit.updated_at > before.audit.updated_at);

        // `Clear` is the empty value of each part.
        run(
            &mut core,
            update(id, |command| {
                if let Command::UpdateView {
                    filter,
                    sort,
                    group_by,
                    columns,
                    ..
                } = command
                {
                    *filter = Patch::Clear;
                    *sort = Patch::Clear;
                    *group_by = Patch::Clear;
                    *columns = Patch::Clear;
                }
            }),
        );
        let cleared = get(&core, id);
        assert_eq!(cleared.filter, Filter::default());
        assert!(cleared.sort.is_empty() && cleared.columns.is_empty());
        assert_eq!(cleared.group_by, None);
    }

    #[test]
    fn update_with_every_part_keep_makes_no_commit_and_a_set_leaves_the_other_parts() {
        let (_tmp, _dir, mut core, _alpha) = world();
        let id = make(&mut core, "View", ViewScope::Workspace);
        run(
            &mut core,
            update(id, |command| {
                if let Command::UpdateView {
                    filter,
                    sort,
                    group_by,
                    columns,
                    ..
                } = command
                {
                    *filter = Patch::Set(priority_filter());
                    *sort = Patch::Set(by_title());
                    *group_by = Patch::Set(GroupKey::Priority);
                    *columns = Patch::Set(vec![ColumnKey::Title]);
                }
            }),
        );
        let version = core.version().unwrap();
        let export = core.canonical_export().unwrap();
        let subscription = core.subscribe();

        let done = run(&mut core, update(id, |_| {}));
        assert_eq!(done.change, None);
        assert_eq!((done.created.len(), done.changed.len()), (0, 0));
        assert_eq!(core.version().unwrap(), version);
        assert_eq!(core.canonical_export().unwrap(), export);
        assert!(subscription.try_recv().is_none());

        // The values it already holds are no change either.
        let done = run(
            &mut core,
            update(id, |command| {
                if let Command::UpdateView { filter, sort, .. } = command {
                    *filter = Patch::Set(priority_filter());
                    *sort = Patch::Set(by_title());
                }
            }),
        );
        assert_eq!(done.change, None);
        assert_eq!(core.canonical_export().unwrap(), export);

        // A set of the columns alone leaves the filter, the sort and the grouping as stored.
        let before = get(&core, id);
        run(
            &mut core,
            update(id, |command| {
                if let Command::UpdateView { columns, .. } = command {
                    *columns = Patch::Set(vec![ColumnKey::Status, ColumnKey::Title]);
                }
            }),
        );
        let after = get(&core, id);
        assert_eq!(after.columns, [ColumnKey::Status, ColumnKey::Title]);
        assert_eq!(after.filter, before.filter);
        assert_eq!(after.sort, before.sort);
        assert_eq!(after.group_by, before.group_by);
        assert_eq!(after.name, before.name);
    }

    #[test]
    fn reorder_view() {
        let (_tmp, _dir, mut core, alpha) = world();
        let a = make(&mut core, "A", ViewScope::Workspace);
        let b = make(&mut core, "B", ViewScope::Workspace);
        let c = make(&mut core, "C", ViewScope::Workspace);
        let other = make(&mut core, "Other", ViewScope::Project { project: alpha });

        // To the start, between two, to the end.
        let done = run(&mut core, reorder(c, (None, Some(a))));
        assert_eq!(done.changed, [ChangedEntity::View(c)]);
        assert_eq!(names(&core, None, false), ["C", "A", "B"]);
        run(&mut core, reorder(c, (Some(a), Some(b))));
        assert_eq!(names(&core, None, false), ["A", "C", "B"]);
        run(&mut core, reorder(a, (Some(b), None)));
        assert_eq!(names(&core, None, false), ["C", "B", "A"]);
        let after = get(&core, a);
        assert!(after.audit.updated_at > after.audit.created_at);
        assert_eq!(names(&core, Some(alpha), false), ["Other"]);

        // A view whose rank is already between its neighbours is left alone.
        let done = run(&mut core, reorder(b, (Some(c), Some(a))));
        assert_eq!(done.change, None);
        let done = run(&mut core, reorder(b, (None, None)));
        assert_eq!(
            done.change, None,
            "no neighbours is no constraint: the view stays"
        );

        // The neighbours are other live views of the same scope.
        for between in [
            (Some(b), None),
            (None, Some(b)),
            (Some(other), None),
            (None, Some(other)),
        ] {
            assert_refused(
                &mut core,
                reorder(b, between),
                &ValidationError::ViewNotANeighbour(between.0.or(between.1).unwrap()),
            );
        }
    }

    #[test]
    fn delete_view_and_restore_view() {
        let (_tmp, _dir, mut core, _alpha) = world();
        let id = make(&mut core, "View", ViewScope::Workspace);
        let keeper = make(&mut core, "Keeper", ViewScope::Workspace);
        let before = get(&core, id);

        let done = run(&mut core, delete(id));
        assert_eq!(done.changed, [ChangedEntity::View(id)]);
        assert_eq!(names(&core, None, false), ["Keeper"]);
        assert_eq!(names(&core, None, true), ["View", "Keeper"]);
        let gone = get(&core, id);
        assert!(!gone.is_live());
        let tombstone = gone.tombstone.expect("a tombstone");
        assert_eq!(tombstone.deleted_by, person(1));
        assert_eq!(
            SavedView {
                tombstone: None,
                ..gone
            },
            before,
            "a delete writes the tombstone and nothing else"
        );

        let done = run(&mut core, restore(id));
        assert_eq!(done.changed, [ChangedEntity::View(id)]);
        assert_eq!(get(&core, id), before, "a restored view is the row it was");
        assert_eq!(names(&core, None, false), ["View", "Keeper"]);
        assert!(get(&core, keeper).is_live());
    }

    #[test]
    fn every_command_is_one_commit_with_its_author_and_client() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mcp = AuthorContext::new(person(2), Client::Mcp);
        let mut core = Core::create(&dir, "Home", &first_person(), config_for(mcp, 100)).unwrap();
        core.execute(&mcp, create_project("Alpha", "ALPHA"))
            .unwrap();
        let alpha = project_id(&core, "ALPHA");
        let scope = ViewScope::Project { project: alpha };
        let mut done = Vec::new();
        let mut step = |core: &mut Core, command: Command, name: &'static str| {
            let executed = core.execute(&mcp, command).unwrap();
            assert!(executed.change.is_some(), "{name}");
            done.push((executed.clone(), name));
            executed
        };
        let id = created(&step(&mut core, new_view("One", scope), "create_view"));
        let other = created(&step(&mut core, new_view("Two", scope), "create_view"));
        step(&mut core, rename(id, "Renamed"), "rename_view");
        step(
            &mut core,
            update(id, |c| {
                if let Command::UpdateView { filter, .. } = c {
                    *filter = Patch::Set(priority_filter());
                }
            }),
            "update_view",
        );
        step(&mut core, reorder(id, (Some(other), None)), "reorder_view");
        step(&mut core, delete(id), "delete_view");
        step(&mut core, restore(id), "restore_view");
        drop(core);
        let expected: Vec<(&keel_core::Executed, &str, AuthorContext)> = done
            .iter()
            .map(|(executed, name)| (executed, *name, mcp))
            .collect();
        assert_commits(&dir, author(1), &expected);
    }

    // ---- refusals -------------------------------------------------------------------------------

    #[test]
    fn refusals() {
        let (_tmp, _dir, mut core, alpha) = world();
        let id = make(&mut core, "View", ViewScope::Workspace);
        let other = make(&mut core, "Other", ViewScope::Workspace);
        let gone = make(&mut core, "Gone", ViewScope::Workspace);
        run(&mut core, delete(gone));
        let missing = view_id(7);

        // A blank name, on a new view and on a rename.
        for name in ["", "  ", "\t\n"] {
            assert_refused(
                &mut core,
                new_view(name, ViewScope::Workspace),
                &ValidationError::View(ViewError::EmptyName),
            );
            assert_refused(
                &mut core,
                rename(id, name),
                &ValidationError::View(ViewError::EmptyName),
            );
        }

        // A filter or a sort beyond the limits, on a new view and on an update.
        let too_many = vec![by_title()[0]; keel_core::MAX_SORT_KEYS + 1];
        let beyond =
            ValidationError::View(ViewError::Filter(keel_core::FilterError::TooManySortKeys));
        assert_refused(
            &mut core,
            Command::CreateView {
                name: "Long sort".to_owned(),
                kind: ViewKind::List,
                scope: ViewScope::Workspace,
                filter: Filter::default(),
                sort: too_many.clone(),
                group_by: None,
                columns: Vec::new(),
            },
            &beyond,
        );
        assert_refused(
            &mut core,
            update(id, |c| {
                if let Command::UpdateView { sort, .. } = c {
                    *sort = Patch::Set(too_many.clone());
                }
            }),
            &beyond,
        );

        // A view that does not exist.
        for command in [
            rename(missing, "Name"),
            update(missing, |_| {}),
            reorder(missing, (None, None)),
            delete(missing),
            restore(missing),
            reorder(id, (Some(missing), None)),
        ] {
            assert_not_found(&mut core, command, "view");
        }

        // A deleted view cannot be edited, renamed, reordered or deleted again, and a neighbour
        // that is deleted is refused as well.
        let deleted = |id: ViewId| ValidationError::EntityDeleted {
            entity: "view",
            id: id.to_string(),
        };
        assert_refused(&mut core, rename(gone, "Name"), &deleted(gone));
        assert_refused(
            &mut core,
            update(gone, |c| {
                if let Command::UpdateView { columns, .. } = c {
                    *columns = Patch::Set(vec![ColumnKey::Key]);
                }
            }),
            &deleted(gone),
        );
        assert_refused(&mut core, update(gone, |_| {}), &deleted(gone));
        assert_refused(&mut core, reorder(gone, (None, Some(id))), &deleted(gone));
        assert_refused(&mut core, reorder(id, (Some(gone), None)), &deleted(gone));
        assert_refused(
            &mut core,
            delete(gone),
            &ValidationError::AlreadyDeleted {
                entity: "view",
                id: gone.to_string(),
            },
        );

        // A view that is not deleted cannot be restored.
        assert_refused(
            &mut core,
            restore(other),
            &ValidationError::NotDeleted {
                entity: "view",
                id: other.to_string(),
            },
        );

        // The scope of a new view is a live project.
        let project_that_is_not = ViewScope::Project {
            project: missing_node(),
        };
        assert_not_found(
            &mut core,
            new_view("Nowhere", project_that_is_not),
            "project",
        );
        let item = crate::common::make(&mut core, keel_core::NodeKind::Task, alpha, "Task");
        assert_not_found(
            &mut core,
            new_view("On an item", ViewScope::Project { project: item }),
            "project",
        );
        run(&mut core, Command::DeleteProject { id: alpha });
        assert_refused(
            &mut core,
            new_view(
                "In a deleted project",
                ViewScope::Project { project: alpha },
            ),
            &ValidationError::EntityDeleted {
                entity: "project",
                id: alpha.to_string(),
            },
        );
        assert_eq!(names(&core, None, true), ["View", "Other", "Gone"]);
    }

    #[test]
    fn a_saved_view_cannot_sort_by_the_time_of_deletion() {
        let (_tmp, _dir, mut core, _alpha) = world();
        let id = make(&mut core, "View", ViewScope::Workspace);
        let by_deletion = vec![
            by_title()[0],
            SortSpec {
                key: SortKey::DeletedAt,
                direction: Direction::Descending,
            },
        ];
        let refusal = ValidationError::View(ViewError::SortByDeletion);

        // On a new view and on an update, with the document, the version and the events as
        // they were.
        assert_refused(
            &mut core,
            Command::CreateView {
                name: "Trash".to_owned(),
                kind: ViewKind::List,
                scope: ViewScope::Workspace,
                filter: Filter::default(),
                sort: by_deletion.clone(),
                group_by: None,
                columns: Vec::new(),
            },
            &refusal,
        );
        assert_refused(
            &mut core,
            update(id, |c| {
                if let Command::UpdateView { sort, .. } = c {
                    *sort = Patch::Set(by_deletion.clone());
                }
            }),
            &refusal,
        );
        assert_eq!(names(&core, None, true), ["View"]);
        assert_eq!(get(&core, id).sort, Vec::<SortSpec>::new());

        // The refusal says in plain words what the view cannot do.
        let error = core
            .execute(
                &author(1),
                update(id, |c| {
                    if let Command::UpdateView { sort, .. } = c {
                        *sort = Patch::Set(by_deletion.clone());
                    }
                }),
            )
            .unwrap_err();
        assert_eq!(
            error.to_string(),
            "invalid: a saved view cannot sort by the time of deletion, because it never lists deleted items"
        );

        // Any other key of the sort is stored.
        let by_change = vec![SortSpec {
            key: SortKey::UpdatedAt,
            direction: Direction::Descending,
        }];
        run(
            &mut core,
            update(id, |c| {
                if let Command::UpdateView { sort, .. } = c {
                    *sort = Patch::Set(by_change.clone());
                }
            }),
        );
        assert_eq!(get(&core, id).sort, by_change);
    }

    #[test]
    fn a_saved_view_cannot_sort_by_the_place_in_the_tree() {
        let (_tmp, _dir, mut core, _alpha) = world();
        let id = make(&mut core, "View", ViewScope::Workspace);
        let by_tree = vec![
            by_title()[0],
            SortSpec {
                key: SortKey::Tree,
                direction: Direction::Ascending,
            },
        ];
        let refusal = ValidationError::View(ViewError::SortByTree);

        // On a new view and on an update, with the document, the version and the events as
        // they were.
        assert_refused(
            &mut core,
            Command::CreateView {
                name: "Outline".to_owned(),
                kind: ViewKind::List,
                scope: ViewScope::Workspace,
                filter: Filter::default(),
                sort: by_tree.clone(),
                group_by: None,
                columns: Vec::new(),
            },
            &refusal,
        );
        assert_refused(
            &mut core,
            update(id, |c| {
                if let Command::UpdateView { sort, .. } = c {
                    *sort = Patch::Set(by_tree.clone());
                }
            }),
            &refusal,
        );
        assert_eq!(names(&core, None, true), ["View"]);
        assert_eq!(get(&core, id).sort, Vec::<SortSpec>::new());

        // The refusal says in plain words what the view cannot do.
        let error = core
            .execute(
                &author(1),
                update(id, |c| {
                    if let Command::UpdateView { sort, .. } = c {
                        *sort = Patch::Set(by_tree.clone());
                    }
                }),
            )
            .unwrap_err();
        assert_eq!(
            error.to_string(),
            "invalid: a saved view cannot sort by the place in the tree, because the list offers no such order"
        );
    }

    fn missing_node() -> NodeId {
        SeededIdSource::new(8_000).next_id()
    }

    #[test]
    fn a_view_of_a_deleted_project_is_kept_and_can_be_restored() {
        let (_tmp, _dir, mut core, alpha) = world();
        let id = make(&mut core, "In Alpha", ViewScope::Project { project: alpha });
        let before = get(&core, id);
        run(&mut core, delete(id));
        run(&mut core, Command::DeleteProject { id: alpha });
        assert_eq!(
            get(&core, id).scope,
            before.scope,
            "the project's deletion touches no view"
        );
        run(&mut core, restore(id));
        assert_eq!(get(&core, id), before);
        // A live view of a deleted project can still be edited.
        run(&mut core, rename(id, "Renamed"));
        assert_eq!(get(&core, id).name, "Renamed");
    }

    /// The step of a client one schema version ahead of this build.
    const NEXT: &[keel_store::test_support::Migration] = &[keel_store::test_support::Migration {
        from: keel_store::CURRENT_SCHEMA_VERSION,
        to: keel_store::CURRENT_SCHEMA_VERSION + 1,
        name: "test-next-version",
        apply: |_doc, _context| Ok(()),
    }];

    #[test]
    fn a_read_only_workspace_refuses_every_view_command() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut core = create(&dir);
        let id = make(&mut core, "View", ViewScope::Workspace);
        let gone = make(&mut core, "Gone", ViewScope::Workspace);
        run(&mut core, delete(gone));
        drop(core);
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
            new_view("New", ViewScope::Workspace),
            rename(id, "Renamed"),
            update(id, |c| {
                if let Command::UpdateView { columns, .. } = c {
                    *columns = Patch::Set(vec![ColumnKey::Key]);
                }
            }),
            reorder(id, (None, None)),
            delete(id),
            restore(gone),
            Command::Batch {
                commands: vec![rename(id, "In a batch")],
            },
        ] {
            assert_eq!(
                core.execute(&author(2), command.clone()),
                Err(expected.clone()),
                "{command:?}"
            );
        }
        assert_eq!(core.canonical_export().unwrap(), export);
        assert_eq!(names(&core, None, true), ["View", "Gone"]);
    }

    // ---- a view that cannot be read -------------------------------------------------------------

    /// Imports the update of a writer that left a row in `views` holding only a name.
    fn import_half_view(core: &mut Core, half: ViewId) {
        let ids = SeededIdSource::new(77);
        let meta = keel_domain::CommitMeta::new(
            ids.next_id(),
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
            keel_store::test_support::ForeignEdit::HalfView(half),
            Some(&meta.to_message()),
        )
        .unwrap();
        assert!(core.import_updates(&blob).unwrap().changed);
    }

    #[test]
    fn a_view_that_cannot_be_read_is_refused_by_every_command_that_names_it() {
        let (_tmp, _dir, mut core, _alpha) = world();
        let good = make(&mut core, "Good", ViewScope::Workspace);
        let half = view_id(3);
        import_half_view(&mut core, half);
        let listed = list(&core, None, true);
        assert_eq!(listed.unreadable.len(), 1);
        assert_eq!(listed.unreadable[0].id, half);
        assert!(matches!(
            core.query(&Query::GetView { id: half }),
            Err(KeelError::Storage(_))
        ));

        let export = core.canonical_export().unwrap();
        let version = core.version().unwrap();
        let subscription = core.subscribe();
        for command in [
            rename(half, "Name"),
            update(half, |c| {
                if let Command::UpdateView { columns, .. } = c {
                    *columns = Patch::Set(vec![ColumnKey::Key]);
                }
            }),
            update(half, |_| {}),
            reorder(half, (None, None)),
            reorder(good, (Some(half), None)),
            reorder(good, (None, Some(half))),
            delete(half),
            restore(half),
            Command::Batch {
                commands: vec![rename(good, "Renamed first"), delete(half)],
            },
        ] {
            assert!(
                matches!(
                    core.execute(&author(1), command.clone()),
                    Err(KeelError::Storage(_))
                ),
                "{command:?}"
            );
            assert_eq!(core.canonical_export().unwrap(), export, "{command:?}");
            assert_eq!(core.version().unwrap(), version, "{command:?}");
        }
        assert!(subscription.try_recv().is_none());

        // A command that names no unreadable view is not affected by it.
        let other = make(&mut core, "Other", ViewScope::Workspace);
        assert!(get(&core, other).rank > get(&core, good).rank);
        assert_eq!(list(&core, None, false).unreadable.len(), 1);
    }

    // ---- a batch reads the views it made --------------------------------------------------------

    #[test]
    fn a_batch_reads_the_views_it_made_like_the_commands_one_by_one() {
        fn steps(a: ViewId, b: ViewId) -> Vec<Command> {
            vec![
                rename(a, "A renamed"),
                update(a, |c| {
                    if let Command::UpdateView {
                        filter, columns, ..
                    } = c
                    {
                        *filter = Patch::Set(priority_filter());
                        *columns = Patch::Set(vec![ColumnKey::Key]);
                    }
                }),
                reorder(b, (None, Some(a))),
                delete(a),
                restore(a),
                delete(b),
            ]
        }
        let new = |name: &str| new_view(name, ViewScope::Workspace);

        // One by one.
        let (_t1, _d1, mut single, _) = world();
        let a = created(&run(&mut single, new("A")));
        let b = created(&run(&mut single, new("B")));
        for command in steps(a, b) {
            run(&mut single, command);
        }

        // A twin workspace, made by the same steps with the same seeds, learns the IDs that a
        // batch of the two creates draws; the batch of everything draws the same ones.
        let (_t2, _d2, mut probe, _) = world();
        let drawn = run(
            &mut probe,
            Command::Batch {
                commands: vec![new("A"), new("B")],
            },
        );
        let [
            ChangedEntity::View(batched_a),
            ChangedEntity::View(batched_b),
        ] = drawn.created.as_slice()
        else {
            panic!("not two created views: {:?}", drawn.created);
        };
        let (_t3, _d3, mut batched, _) = world();
        let mut commands = vec![new("A"), new("B")];
        commands.extend(steps(*batched_a, *batched_b));
        let done = run(&mut batched, Command::Batch { commands });
        assert_eq!(
            done.created,
            [
                ChangedEntity::View(*batched_a),
                ChangedEntity::View(*batched_b)
            ]
        );
        assert_eq!(
            done.changed,
            [
                ChangedEntity::View(*batched_a),
                ChangedEntity::View(*batched_b)
            ]
        );

        // The same views, up to the IDs and the times of the writes.
        let shape = |view: SavedView| {
            (
                view.name,
                view.kind,
                view.scope,
                view.filter,
                view.sort,
                view.group_by,
                view.columns,
                view.rank,
                view.tombstone.is_some(),
            )
        };
        assert_eq!(
            shape(get(&batched, *batched_a)),
            shape(get(&single, a)),
            "the view the batch renamed, updated, deleted and restored"
        );
        assert_eq!(
            shape(get(&batched, *batched_b)),
            shape(get(&single, b)),
            "the view the batch reordered and deleted"
        );
        assert_eq!(names(&batched, None, true), ["B", "A renamed"]);
        assert_eq!(names(&batched, None, false), ["A renamed"]);
        assert_eq!(get(&batched, *batched_a).filter, priority_filter());
        assert_eq!(
            get(&batched, *batched_a).audit.updated_by,
            person(1),
            "one commit, one author"
        );
    }

    #[test]
    fn a_batch_that_names_a_view_it_did_not_make_and_fails_writes_nothing() {
        let (_tmp, _dir, mut core, _alpha) = world();
        let id = make(&mut core, "View", ViewScope::Workspace);
        let export = core.canonical_export().unwrap();
        let error = core
            .execute(
                &author(1),
                Command::Batch {
                    commands: vec![
                        new_view("New", ViewScope::Workspace),
                        rename(id, "Renamed"),
                        delete(id),
                        rename(id, "Renamed again"),
                    ],
                },
            )
            .unwrap_err();
        assert!(matches!(
            refused(error),
            ValidationError::EntityDeleted { entity: "view", .. }
        ));
        assert_eq!(core.canonical_export().unwrap(), export);
        // A batch cannot create a view in a project it deletes first.
        let (_t, _d, mut core, alpha) = world();
        let export = core.canonical_export().unwrap();
        let error = core
            .execute(
                &author(1),
                Command::Batch {
                    commands: vec![
                        Command::DeleteProject { id: alpha },
                        new_view("In Alpha", ViewScope::Project { project: alpha }),
                    ],
                },
            )
            .unwrap_err();
        assert!(matches!(
            refused(error),
            ValidationError::EntityDeleted {
                entity: "project",
                ..
            }
        ));
        assert_eq!(core.canonical_export().unwrap(), export);
    }

    // ---- durability -----------------------------------------------------------------------------

    #[test]
    fn acknowledged_view_survives_reopen() {
        let (_tmp, dir, mut core, alpha) = world();
        let kept = make(&mut core, "Kept", ViewScope::Workspace);
        let edited = make(&mut core, "Edited", ViewScope::Project { project: alpha });
        let moved = make(&mut core, "Moved", ViewScope::Workspace);
        let removed = make(&mut core, "Removed", ViewScope::Workspace);
        run(&mut core, rename(edited, "Edited and renamed"));
        run(
            &mut core,
            update(edited, |c| {
                if let Command::UpdateView {
                    filter, group_by, ..
                } = c
                {
                    *filter = Patch::Set(priority_filter());
                    *group_by = Patch::Set(GroupKey::Assignee);
                }
            }),
        );
        run(&mut core, reorder(moved, (None, Some(kept))));
        run(&mut core, delete(removed));
        let before = [kept, edited, moved, removed].map(|id| get(&core, id));
        let workspace_list = list(&core, None, true);
        drop(core);

        // What was acknowledged is in the document on disk, below the command layer.
        {
            let (store, _) = Store::open(&dir, &PeerPolicy::new(author(1))).unwrap();
            for view in &before {
                assert_eq!(store.doc().get_view(view.id).unwrap().as_ref(), Some(view));
            }
        }
        let core = Core::open(&dir, config(1, 4_321)).unwrap();
        for view in &before {
            assert_eq!(&get(&core, view.id), view);
        }
        assert_eq!(list(&core, None, true), workspace_list);
        assert_eq!(names(&core, None, false), ["Moved", "Kept"]);
        assert_eq!(names(&core, Some(alpha), false), ["Edited and renamed"]);
        assert!(core.index_is_current());
    }

    #[test]
    fn view_commands_keep_the_index_equal_to_a_rebuild() {
        let (_tmp, _dir, mut core, alpha) = world();
        let a = make(&mut core, "A", ViewScope::Workspace);
        let b = make(&mut core, "B", ViewScope::Project { project: alpha });
        let c = make(&mut core, "C", ViewScope::Workspace);
        for command in [
            rename(a, "A2"),
            update(b, |c| {
                if let Command::UpdateView { sort, .. } = c {
                    *sort = Patch::Set(by_title());
                }
            }),
            reorder(c, (None, Some(a))),
            delete(a),
            restore(a),
        ] {
            run(&mut core, command);
            assert!(core.index_is_current());
            assert_eq!(
                core.index_dump().unwrap().unwrap(),
                core.rebuilt_index_dump().unwrap()
            );
        }
    }

    // ---- merging --------------------------------------------------------------------------------

    /// Two replicas of one workspace holding the views `names`, made by the first, and the IDs of
    /// the views.
    fn replicas(names: &[&str]) -> (TempDir, Core, Core, Vec<ViewId>) {
        let tmp = TempDir::new();
        let a_dir = tmp.path("a");
        let mut core = create(&a_dir);
        let ids: Vec<ViewId> = names
            .iter()
            .map(|name| make(&mut core, name, ViewScope::Workspace))
            .collect();
        drop(core);
        let b_dir = tmp.path("b");
        copy_dir(&a_dir, &b_dir);
        let a = Core::open(&a_dir, config(1, 201)).unwrap();
        let b = Core::open(&b_dir, config(2, 202)).unwrap();
        (tmp, a, b, ids)
    }

    fn exchange(a: &mut Core, b: &mut Core) {
        let for_b = a.export_updates_since(&b.version().unwrap()).unwrap();
        let for_a = b.export_updates_since(&a.version().unwrap()).unwrap();
        b.import_updates(&for_b).unwrap();
        a.import_updates(&for_a).unwrap();
        assert_eq!(a.canonical_export().unwrap(), b.canonical_export().unwrap());
        assert_eq!(a.version().unwrap(), b.version().unwrap());
    }

    fn both(a: &Core, b: &Core, id: ViewId) -> SavedView {
        let first = get(a, id);
        assert_eq!(first, get(b, id));
        first
    }

    #[test]
    fn rename_vs_delete_merge() {
        let (_tmp, mut a, mut b, ids) = replicas(&["Open work"]);
        let view = ids[0];

        // A renames the view while B deletes it.
        a.execute(&author(1), rename(view, "Renamed by A")).unwrap();
        b.execute(&author(2), delete(view)).unwrap();
        exchange(&mut a, &mut b);

        // Both replicas show it deleted.
        for core in [&a, &b] {
            assert_eq!(names(core, None, false), Vec::<String>::new());
            assert_eq!(names(core, None, true), ["Renamed by A"]);
            assert!(!get(core, view).is_live());
            assert_eq!(get(core, view).tombstone.unwrap().deleted_by, person(2));
        }

        // Restoring it shows A's name, on the replica that restores it and on the other.
        b.execute(&author(2), restore(view)).unwrap();
        exchange(&mut a, &mut b);
        for core in [&a, &b] {
            assert_eq!(names(core, None, false), ["Renamed by A"]);
            assert!(get(core, view).is_live());
        }
        assert_eq!(both(&a, &b, view).name, "Renamed by A");

        // The other way round: B renames while A deletes.
        a.execute(&author(1), delete(view)).unwrap();
        b.execute(&author(2), rename(view, "Renamed by B")).unwrap();
        exchange(&mut a, &mut b);
        assert_eq!(names(&a, None, false), Vec::<String>::new());
        a.execute(&author(1), restore(view)).unwrap();
        exchange(&mut a, &mut b);
        assert_eq!(both(&a, &b, view).name, "Renamed by B");
    }

    #[test]
    fn updates_of_different_parts_both_survive_and_of_one_part_keep_one_whole() {
        let (_tmp, mut a, mut b, ids) = replicas(&["View"]);
        let view = ids[0];
        a.execute(
            &author(1),
            update(view, |c| {
                if let Command::UpdateView { filter, .. } = c {
                    *filter = Patch::Set(priority_filter());
                }
            }),
        )
        .unwrap();
        b.execute(
            &author(2),
            update(view, |c| {
                if let Command::UpdateView { sort, columns, .. } = c {
                    *sort = Patch::Set(by_title());
                    *columns = Patch::Set(vec![ColumnKey::Key]);
                }
            }),
        )
        .unwrap();
        exchange(&mut a, &mut b);
        let merged = both(&a, &b, view);
        assert_eq!(merged.filter, priority_filter());
        assert_eq!(merged.sort, by_title());
        assert_eq!(merged.columns, [ColumnKey::Key]);

        // A rename and an update of the filter and the grouping both survive as well.
        let low = Filter::Predicate(Predicate::Priority {
            priorities: vec![Priority::Low],
        });
        assert_ne!(low, priority_filter());
        a.execute(&author(1), rename(view, "Renamed")).unwrap();
        b.execute(
            &author(2),
            update(view, |c| {
                if let Command::UpdateView {
                    filter, group_by, ..
                } = c
                {
                    *filter = Patch::Set(low.clone());
                    *group_by = Patch::Set(GroupKey::Status);
                }
            }),
        )
        .unwrap();
        exchange(&mut a, &mut b);
        let merged = both(&a, &b, view);
        assert_eq!(merged.name, "Renamed");
        assert_eq!(merged.group_by, Some(GroupKey::Status));
        assert_eq!(merged.filter, low);

        // The same part on both sides: one of the two whole values, the same on both replicas.
        let one = Filter::Predicate(Predicate::Priority {
            priorities: vec![Priority::Urgent],
        });
        let two = Filter::Not(Box::new(Filter::Predicate(Predicate::Deleted {
            deleted: true,
        })));
        for (core, person, filter) in [(&mut a, 1, one.clone()), (&mut b, 2, two.clone())] {
            core.execute(
                &author(person),
                update(view, |c| {
                    if let Command::UpdateView { filter: part, .. } = c {
                        *part = Patch::Set(filter);
                    }
                }),
            )
            .unwrap();
        }
        exchange(&mut a, &mut b);
        let merged = both(&a, &b, view).filter;
        assert!(merged == one || merged == two, "{merged:?}");
    }

    #[test]
    fn views_moved_into_one_gap_by_two_replicas_share_a_rank_and_are_read_by_id() {
        let (_tmp, mut a, mut b, ids) = replicas(&["First", "Second", "Third", "Fourth"]);
        let (first, second, third, fourth) = (ids[0], ids[1], ids[2], ids[3]);
        // Each replica moves a different view between the first two: the same two neighbours
        // give the same rank.
        a.execute(&author(1), reorder(third, (Some(first), Some(second))))
            .unwrap();
        b.execute(&author(2), reorder(fourth, (Some(first), Some(second))))
            .unwrap();
        exchange(&mut a, &mut b);
        assert_eq!(get(&a, third).rank, get(&a, fourth).rank);
        let tied = if third < fourth {
            [third, fourth]
        } else {
            [fourth, third]
        };
        for core in [&a, &b] {
            let order: Vec<ViewId> = list(core, None, false).views.iter().map(|v| v.id).collect();
            assert_eq!(order, [first, tied[0], tied[1], second]);
        }
        // There is no room between two neighbours that share a rank, and nothing repairs them.
        assert!(matches!(
            refused(
                a.execute(&author(1), reorder(first, (Some(third), Some(fourth))))
                    .unwrap_err()
            ),
            ValidationError::Rank(_)
        ));
        // A neighbour with another rank gives room again.
        a.execute(&author(1), reorder(second, (Some(tied[1]), None)))
            .unwrap();
        assert_eq!(
            list(&a, None, false)
                .views
                .iter()
                .map(|v| v.id)
                .collect::<Vec<_>>(),
            [first, tied[0], tied[1], second]
        );
    }

    #[test]
    fn two_replicas_that_create_a_view_each_keep_both() {
        let (_tmp, mut a, mut b, _ids) = replicas(&[]);
        a.execute(&author(1), new_view("Same name", ViewScope::Workspace))
            .unwrap();
        b.execute(&author(2), new_view("Same name", ViewScope::Workspace))
            .unwrap();
        exchange(&mut a, &mut b);
        for core in [&a, &b] {
            assert_eq!(names(core, None, false), ["Same name", "Same name"]);
            assert_eq!(list(core, None, true).unreadable.len(), 0);
        }
    }
}
