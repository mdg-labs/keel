//! The project commands and queries: creation in list order, key prefixes, rename, and the
//! tombstone that deletes and restores a project.

mod common;

mod projects {
    use keel_core::{
        Client, Command, HistoryEntity, KeelError, NodeId, NodeKey, NodeKind, Page, PersonKind,
        Query, QueryResult, ValidationError,
    };

    use crate::common::{
        TempDir, assert_commits, author, create, create_item, create_project, get_item, make,
        people, person, project, project_id, projects, workflows,
    };

    fn rename(id: NodeId, name: &str) -> Command {
        Command::RenameProject {
            id,
            name: name.to_owned(),
        }
    }

    fn refused(error: KeelError) -> ValidationError {
        match error {
            KeelError::Validation(error) => error,
            other => panic!("not a validation error: {other:?}"),
        }
    }

    #[test]
    fn create_and_list() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut core = create(&dir);

        // A new workspace lists one human person: its creator.
        let people = people(&core, false);
        assert_eq!(people.len(), 1);
        assert_eq!(people[0].kind, PersonKind::Human);
        assert_eq!(people[0].id, person(1));
        assert_eq!(projects(&core, false).len(), 0);

        let mut done = Vec::new();
        for (name, prefix) in [("Alpha", "ABC"), ("Beta", "DEF"), ("Gamma", "GHI")] {
            done.push(
                core.execute(&author(1), create_project(name, prefix))
                    .unwrap(),
            );
        }
        let listed = projects(&core, false);
        let keys: Vec<String> = listed.iter().map(|node| node.key.to_string()).collect();
        assert_eq!(keys, ["ABC", "DEF", "GHI"], "creation order");
        let titles: Vec<&str> = listed.iter().map(|node| node.title.as_str()).collect();
        assert_eq!(titles, ["Alpha", "Beta", "Gamma"]);

        // Each project is a live root with the default workflow and a counter at 1; none of
        // them shares a rank.
        let on_disk_workflows = {
            drop(core);
            workflows(&dir)
        };
        assert_eq!(on_disk_workflows.len(), 1);
        for node in &listed {
            assert_eq!(node.kind, NodeKind::Project);
            assert!(node.is_live());
            assert_eq!(node.workflow, Some(on_disk_workflows[0].id));
            assert_eq!(node.next_item_number, Some(1));
            assert_eq!(node.audit.created_by, person(1));
        }
        assert!(listed.windows(2).all(|pair| pair[0].rank < pair[1].rank));

        // Each command's commit records its name, author and client.
        let expected: Vec<_> = done
            .iter()
            .map(|done| (done, "create_project", author(1)))
            .collect();
        assert_commits(&dir, author(1), &expected);

        // The same list after a restart.
        let core = keel_core::Core::open(&dir, crate::common::config(1, 100)).unwrap();
        assert_eq!(projects(&core, false), listed);
    }

    #[test]
    fn key_prefixes_are_read_in_capitals_and_checked() {
        let tmp = TempDir::new();
        let mut core = create(&tmp.path("ws"));
        core.execute(&author(1), create_project("Lower", "abc"))
            .unwrap();
        assert_eq!(projects(&core, false)[0].key.to_string(), "ABC");

        let version = core.version().unwrap();
        for bad in ["", "A", "ABCDEFGHIJK", "AB1", "A B", "ÄB", " AB"] {
            let error = core
                .execute(&author(1), create_project("Bad", bad))
                .unwrap_err();
            assert!(
                matches!(refused(error), ValidationError::Key(_)),
                "{bad:?} is refused as a key"
            );
        }
        for bad in ["", "  ", &"x".repeat(501)] {
            let error = core
                .execute(&author(1), create_project(bad, "XYZ"))
                .unwrap_err();
            assert!(
                matches!(refused(error), ValidationError::Node(_)),
                "{bad:?} is refused as a name"
            );
        }
        let unknown = "01900000-0000-7000-8000-00000000ffff".parse().unwrap();
        let error = core
            .execute(
                &author(1),
                Command::CreateProject {
                    name: "Odd".to_owned(),
                    key_prefix: "XYZ".to_owned(),
                    workflow: Some(unknown),
                },
            )
            .unwrap_err();
        assert_eq!(refused(error), ValidationError::UnknownWorkflow(unknown));
        assert_eq!(core.version().unwrap(), version, "nothing was written");
    }

    #[test]
    fn key_prefix_unique() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut core = create(&dir);
        core.execute(&author(1), create_project("Alpha", "ABC"))
            .unwrap();
        let version = core.version().unwrap();
        let export = core.canonical_export().unwrap();

        // A prefix a live project has is refused, whatever its case.
        for prefix in ["ABC", "abc", "AbC"] {
            let error = core
                .execute(&author(1), create_project("Again", prefix))
                .unwrap_err();
            let ValidationError::KeyPrefixTaken(key) = refused(error) else {
                panic!("{prefix} is not refused as taken");
            };
            assert_eq!(key.as_str(), "ABC");
        }
        // So are two new projects with one prefix in one batch, as a whole.
        let twice = Command::Batch {
            commands: vec![create_project("One", "NEW"), create_project("Two", "new")],
        };
        let error = core.execute(&author(1), twice).unwrap_err();
        assert!(matches!(refused(error), ValidationError::KeyPrefixTaken(_)));
        assert_eq!(core.version().unwrap(), version);
        assert_eq!(core.canonical_export().unwrap(), export);

        // The prefix of a deleted project stays reserved: its item keys must resolve.
        let alpha = project_id(&core, "ABC");
        core.execute(&author(1), Command::DeleteProject { id: alpha })
            .unwrap();
        assert_eq!(projects(&core, false).len(), 0);
        let error = core
            .execute(&author(1), create_project("Reuse", "ABC"))
            .unwrap_err();
        assert!(matches!(refused(error), ValidationError::KeyPrefixTaken(_)));
        // And it is reserved after a restart.
        drop(core);
        let mut core = keel_core::Core::open(&dir, crate::common::config(1, 101)).unwrap();
        let error = core
            .execute(&author(1), create_project("Reuse", "abc"))
            .unwrap_err();
        assert!(matches!(refused(error), ValidationError::KeyPrefixTaken(_)));
        // A different prefix is fine, and a batch may create two different ones.
        core.execute(
            &author(1),
            Command::Batch {
                commands: vec![create_project("One", "NEW"), create_project("Two", "OLD")],
            },
        )
        .unwrap();
        assert_eq!(projects(&core, false).len(), 2);
    }

    #[test]
    fn delete_and_restore() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut core = create(&dir);
        let mut done = Vec::new();
        for (name, prefix) in [("Alpha", "ABC"), ("Beta", "DEF"), ("Gamma", "GHI")] {
            core.execute(&author(1), create_project(name, prefix))
                .unwrap();
        }
        let beta = project_id(&core, "DEF");
        let original = project(&core, beta).unwrap();

        // Deleting hides the project from the list and keeps its node, prefix and counter.
        let deleted = core
            .execute(&author(1), Command::DeleteProject { id: beta })
            .unwrap();
        done.push((deleted, "delete_project"));
        let keys: Vec<String> = projects(&core, false)
            .iter()
            .map(|node| node.key.to_string())
            .collect();
        assert_eq!(keys, ["ABC", "GHI"]);
        let kept = project(&core, beta).expect("the node is still in the document");
        assert!(!kept.is_live());
        assert_eq!(kept.tombstone.unwrap().deleted_by, person(1));
        assert_eq!(kept.key, NodeKey::Project("DEF".parse().unwrap()));
        assert_eq!(kept.next_item_number, original.next_item_number);
        assert_eq!(kept.title, "Beta");
        assert_eq!(
            projects(&core, true)
                .iter()
                .map(|node| node.id)
                .collect::<Vec<_>>()
                .len(),
            3
        );

        // A second delete is refused and writes nothing; so is editing the deleted project.
        let version = core.version().unwrap();
        let export = core.canonical_export().unwrap();
        let error = core
            .execute(&author(1), Command::DeleteProject { id: beta })
            .unwrap_err();
        assert!(matches!(
            refused(error),
            ValidationError::AlreadyDeleted {
                entity: "project",
                ..
            }
        ));
        let error = core
            .execute(&author(1), rename(beta, "Renamed"))
            .unwrap_err();
        assert!(matches!(
            refused(error),
            ValidationError::EntityDeleted {
                entity: "project",
                ..
            }
        ));
        let twice = Command::Batch {
            commands: vec![
                Command::RestoreProject { id: beta },
                Command::RestoreProject { id: beta },
            ],
        };
        assert!(matches!(
            refused(core.execute(&author(1), twice).unwrap_err()),
            ValidationError::NotDeleted { .. }
        ));
        assert_eq!(core.version().unwrap(), version);
        assert_eq!(core.canonical_export().unwrap(), export);

        // A project created while it is deleted goes after it, and restoring brings the
        // project back unchanged, in its old place.
        core.execute(&author(1), create_project("Delta", "JKL"))
            .unwrap();
        let restored = core
            .execute(&author(1), Command::RestoreProject { id: beta })
            .unwrap();
        done.push((restored, "restore_project"));
        assert_eq!(project(&core, beta).unwrap(), original);
        let keys: Vec<String> = projects(&core, false)
            .iter()
            .map(|node| node.key.to_string())
            .collect();
        assert_eq!(keys, ["ABC", "DEF", "GHI", "JKL"]);
        let error = core
            .execute(&author(1), Command::RestoreProject { id: beta })
            .unwrap_err();
        assert!(matches!(
            refused(error),
            ValidationError::NotDeleted {
                entity: "project",
                ..
            }
        ));

        // The commits record who ran which command.
        drop(core);
        let expected: Vec<_> = done
            .iter()
            .map(|(done, command)| (done, *command, author(1)))
            .collect();
        assert_commits(&dir, author(1), &expected);
    }

    #[test]
    fn rename_keeps_the_key_and_the_place() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut core = create(&dir);
        core.execute(&author(1), create_project("Alpha", "ABC"))
            .unwrap();
        let alpha = project_id(&core, "ABC");
        let before = project(&core, alpha).unwrap();

        let renamed = core
            .execute(&author(1), rename(alpha, "Alpha two"))
            .unwrap();
        let after = project(&core, alpha).unwrap();
        assert_eq!(after.title, "Alpha two");
        assert_eq!(after.key, before.key, "the key prefix does not change");
        assert_eq!(after.next_item_number, before.next_item_number);
        assert_eq!(after.rank, before.rank);
        assert_eq!(after.audit.created_at, before.audit.created_at);
        assert!(after.audit.updated_at > before.audit.updated_at);

        // The same name is a command that changes nothing.
        let version = core.version().unwrap();
        let same = core
            .execute(&author(1), rename(alpha, "Alpha two"))
            .unwrap();
        assert_eq!(same.change, None);
        assert_eq!(core.version().unwrap(), version);

        // A blank name and a project that does not exist are refused.
        assert!(matches!(
            refused(core.execute(&author(1), rename(alpha, " ")).unwrap_err()),
            ValidationError::Node(_)
        ));
        let missing: NodeId = "01900000-0000-7000-8000-00000000ffff".parse().unwrap();
        assert!(matches!(
            core.execute(&author(1), rename(missing, "Nobody"))
                .unwrap_err(),
            KeelError::NotFound {
                entity: "project",
                ..
            }
        ));
        assert_eq!(project(&core, missing), None);
        drop(core);
        assert_commits(&dir, author(1), &[(&renamed, "rename_project", author(1))]);
    }

    #[test]
    fn a_delete_and_a_restore_in_one_batch_leave_the_project_as_it_was() {
        let tmp = TempDir::new();
        let mut core = create(&tmp.path("ws"));
        core.execute(&author(1), create_project("Beta", "DEF"))
            .unwrap();
        let beta = project_id(&core, "DEF");
        let original = project(&core, beta).unwrap();
        let both = Command::Batch {
            commands: vec![
                Command::DeleteProject { id: beta },
                Command::RestoreProject { id: beta },
            ],
        };
        core.execute(&author(1), both).unwrap();
        assert_eq!(project(&core, beta).unwrap(), original);
    }

    #[test]
    fn a_deleted_project_stays_deleted_after_a_restart() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut core = create(&dir);
        core.execute(&author(1), create_project("Alpha", "ABC"))
            .unwrap();
        core.execute(&author(1), create_project("Beta", "DEF"))
            .unwrap();
        let beta = project_id(&core, "DEF");
        core.execute(&author(1), Command::DeleteProject { id: beta })
            .unwrap();
        drop(core);
        let core = keel_core::Core::open(&dir, crate::common::config(1, 103)).unwrap();
        assert!(!project(&core, beta).unwrap().is_live());
        assert_eq!(projects(&core, false).len(), 1);
    }

    // ---- SetProjectKeyPrefix ---------------------------------------------------------------

    fn set_prefix(project: NodeId, prefix: &str) -> Command {
        Command::SetProjectKeyPrefix {
            project,
            key_prefix: prefix.to_owned(),
        }
    }

    fn any_item(core: &keel_core::Core, id: NodeId) -> keel_core::Node {
        get_item(core, id, true)
            .unwrap_or_else(|| panic!("no item {id}"))
            .node
    }

    fn by_key(core: &keel_core::Core, key: &str, include_deleted: bool) -> Option<NodeId> {
        let asked = Query::ItemByKey {
            key: key.to_owned(),
            include_deleted,
        };
        match core.query(&asked).unwrap() {
            QueryResult::Item(item) => item.map(|detail| detail.node.id),
            other => panic!("not an item: {other:?}"),
        }
    }

    fn aliases(node: &keel_core::Node) -> Vec<String> {
        node.key_aliases.iter().map(ToString::to_string).collect()
    }

    /// A project `KEEL` with an epic holding a task, a loose task that is deleted, a task that is
    /// deleted with its subtask (which a deletion above hides) and a live task. Returns the
    /// project and the items in key order, KEEL-1 to KEEL-6.
    fn keel_with_every_kind_of_item(core: &mut keel_core::Core) -> (NodeId, [NodeId; 6]) {
        core.execute(&author(1), create_project("Keel", "KEEL"))
            .unwrap();
        let keel = project_id(core, "KEEL");
        let epic = make(core, NodeKind::Epic, keel, "Epic");
        let in_epic = make(core, NodeKind::Task, epic, "In the epic");
        let deleted = make(core, NodeKind::Task, keel, "Deleted");
        let parent = make(core, NodeKind::Task, keel, "Deleted parent");
        let hidden = make(core, NodeKind::Subtask, parent, "Hidden");
        let live = make(core, NodeKind::Task, keel, "Live");
        for id in [deleted, parent] {
            core.execute(&author(1), Command::DeleteItem { id })
                .unwrap();
        }
        (keel, [epic, in_epic, deleted, parent, hidden, live])
    }

    #[test]
    fn set_key_prefix_rewrites_every_key_keeps_aliases_and_counter() {
        let tmp = TempDir::new();
        let mut core = create(&tmp.path("ws"));
        let (keel, items) = keel_with_every_kind_of_item(&mut core);
        assert!(
            !any_item(&core, items[4]).is_live(),
            "the subtask is hidden by its parent"
        );
        let before_project = project(&core, keel).unwrap();
        let before: Vec<_> = items.iter().map(|id| any_item(&core, *id)).collect();

        let done = core.execute(&author(1), set_prefix(keel, "new")).unwrap();
        assert!(done.change.is_some());
        assert_eq!(done.inverse, None, "the command has no inverse");

        // The project: the new prefix, its audit touched, everything else as it was.
        let after_project = project(&core, keel).unwrap();
        assert_eq!(after_project.key, NodeKey::Project("NEW".parse().unwrap()));
        assert_eq!(
            after_project.next_item_number,
            before_project.next_item_number
        );
        assert!(after_project.audit.updated_at > before_project.audit.updated_at);
        assert_eq!(
            keel_core::Node {
                key: before_project.key.clone(),
                audit: before_project.audit,
                ..after_project
            },
            before_project
        );

        // Every item, deleted and hidden ones included: the number kept under the new prefix, the
        // old key an alias, nothing else changed (the audit fields included).
        for (number, (id, held)) in (1..).zip(items.iter().zip(&before)) {
            let now = any_item(&core, *id);
            assert_eq!(now.key.to_string(), format!("NEW-{number}"));
            assert_eq!(
                aliases(&now),
                [format!("KEEL-{number}"), format!("NEW-{number}")]
            );
            assert_eq!(
                keel_core::Node {
                    key: held.key.clone(),
                    key_aliases: Vec::new(),
                    ..now
                },
                *held,
                "item {number} changed more than its key"
            );
        }
        let mut changed: Vec<keel_core::ChangedEntity> = done.changed.clone();
        changed.sort_by_key(|entity| format!("{entity:?}"));
        let mut wanted: Vec<keel_core::ChangedEntity> = items
            .iter()
            .map(|id| keel_core::ChangedEntity::Item(*id))
            .chain([keel_core::ChangedEntity::Project(keel)])
            .collect();
        wanted.sort_by_key(|entity| format!("{entity:?}"));
        assert_eq!(changed, wanted);

        // Both keys resolve to the item, through the index and, with the index unavailable,
        // through the document.
        let resolves = |core: &keel_core::Core| {
            for (number, id) in (1..).zip(items.iter()) {
                for key in [format!("NEW-{number}"), format!("KEEL-{number}")] {
                    assert_eq!(by_key(core, &key, true), Some(*id), "{key}");
                }
            }
            assert_eq!(by_key(core, "keel-6", false), Some(items[5]));
            assert_eq!(
                by_key(core, "KEEL-3", false),
                None,
                "a deleted item is hidden"
            );
        };
        assert!(core.index_is_current());
        resolves(&core);
        core.fail_next_index_update();
        core.execute(&author(1), create_project("Stale", "STL"))
            .unwrap();
        assert!(!core.index_is_current());
        resolves(&core);

        // The counter did not move, so the next item takes the next number under the new prefix.
        let next = make(&mut core, NodeKind::Task, keel, "Next");
        assert_eq!(any_item(&core, next).key.to_string(), "NEW-7");
        assert_eq!(aliases(&any_item(&core, next)), Vec::<String>::new());
    }

    #[test]
    fn set_key_prefix_keeps_the_aliases_an_item_already_has_and_a_second_change_adds_to_them() {
        let tmp = TempDir::new();
        let mut core = create(&tmp.path("ws"));
        let (keel, items) = keel_with_every_kind_of_item(&mut core);
        core.execute(&author(1), set_prefix(keel, "ONE")).unwrap();
        core.execute(&author(1), set_prefix(keel, "TWO")).unwrap();
        // Back to the first prefix: the old key is an alias of the item, and so is the key it
        // had then.
        core.execute(&author(1), set_prefix(keel, "KEEL")).unwrap();
        for (number, id) in (1..).zip(items.iter()) {
            let node = any_item(&core, *id);
            assert_eq!(node.key.to_string(), format!("KEEL-{number}"));
            assert_eq!(
                aliases(&node),
                [
                    format!("KEEL-{number}"),
                    format!("ONE-{number}"),
                    format!("TWO-{number}")
                ]
            );
            for key in [format!("ONE-{number}"), format!("TWO-{number}")] {
                assert_eq!(by_key(&core, &key, true), Some(*id), "{key}");
            }
        }
    }

    #[test]
    fn set_key_prefix_is_refused_without_writing() {
        let tmp = TempDir::new();
        let mut core = create(&tmp.path("ws"));
        let (keel, _) = keel_with_every_kind_of_item(&mut core);
        core.execute(&author(1), create_project("Live", "LIV"))
            .unwrap();
        core.execute(&author(1), create_project("Gone", "GON"))
            .unwrap();
        let gone = project_id(&core, "GON");
        core.execute(&author(1), Command::DeleteProject { id: gone })
            .unwrap();
        let version = core.version().unwrap();
        let export = core.canonical_export().unwrap();

        // The prefix of a live project and of a deleted one, whatever the case.
        for prefix in ["LIV", "liv", "GON", "Gon"] {
            let error = core
                .execute(&author(1), set_prefix(keel, prefix))
                .unwrap_err();
            let ValidationError::KeyPrefixTaken(key) = refused(error) else {
                panic!("{prefix} is not refused as taken");
            };
            assert_eq!(key.as_str(), prefix.to_ascii_uppercase());
        }
        // A prefix that is not 2 to 10 letters.
        for bad in ["", "A", "ABCDEFGHIJK", "AB1", "A B", "ÄB", " AB", "AB-"] {
            let error = core.execute(&author(1), set_prefix(keel, bad)).unwrap_err();
            assert!(
                matches!(refused(error), ValidationError::Key(_)),
                "{bad:?} is refused as a key"
            );
        }
        // A deleted project, and one that does not exist.
        let error = core
            .execute(&author(1), set_prefix(gone, "FREE"))
            .unwrap_err();
        assert!(matches!(
            refused(error),
            ValidationError::EntityDeleted {
                entity: "project",
                ..
            }
        ));
        let missing: NodeId = "01900000-0000-7000-8000-00000000ffff".parse().unwrap();
        assert!(matches!(
            core.execute(&author(1), set_prefix(missing, "FREE"))
                .unwrap_err(),
            KeelError::NotFound {
                entity: "project",
                ..
            }
        ));
        // A batch that is refused as a whole: the prefix is taken by a command in the batch.
        for batch in [
            vec![set_prefix(keel, "FRESH"), create_project("Same", "FRESH")],
            vec![create_project("Same", "FRESH"), set_prefix(keel, "FRESH")],
            vec![
                set_prefix(keel, "FRESH"),
                set_prefix(project_id(&core, "LIV"), "FRESH"),
            ],
        ] {
            let error = core
                .execute(&author(1), Command::Batch { commands: batch })
                .unwrap_err();
            assert!(matches!(refused(error), ValidationError::KeyPrefixTaken(_)));
        }
        assert_eq!(core.version().unwrap(), version, "nothing was written");
        assert_eq!(core.canonical_export().unwrap(), export);
    }

    #[test]
    fn set_key_prefix_is_refused_in_a_read_only_workspace() {
        use keel_store::test_support::Migration;
        use keel_store::{PeerPolicy, Store};

        const TO_V2: &[Migration] = &[Migration {
            from: keel_store::CURRENT_SCHEMA_VERSION,
            to: keel_store::CURRENT_SCHEMA_VERSION + 1,
            name: "test-noop",
            apply: |_, _| Ok(()),
        }];
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut core = create(&dir);
        let (keel, items) = keel_with_every_kind_of_item(&mut core);
        drop(core);
        let (newer, _) = Store::open_with_registry(
            &dir,
            &PeerPolicy::new(author(1)),
            &crate::common::ahead_of_this_build(TO_V2),
            &keel_core::SteppingClock::new(keel_core::Timestamp::from_millis(1_770_000_000_000), 1),
        )
        .unwrap();
        drop(newer);
        let mut core = keel_core::Core::open(&dir, crate::common::config(1, 104)).unwrap();
        assert!(core.is_read_only());
        let error = core
            .execute(&author(1), set_prefix(keel, "NEW"))
            .unwrap_err();
        assert!(matches!(error, KeelError::ReadOnly { .. }), "{error:?}");
        assert_eq!(any_item(&core, items[0]).key.to_string(), "KEEL-1");
        assert_eq!(project(&core, keel).unwrap().key.to_string(), "KEEL");
    }

    #[test]
    fn set_key_prefix_to_the_own_prefix_makes_no_commit() {
        let tmp = TempDir::new();
        let mut core = create(&tmp.path("ws"));
        let (keel, items) = keel_with_every_kind_of_item(&mut core);
        let version = core.version().unwrap();
        let export = core.canonical_export().unwrap();
        for prefix in ["KEEL", "keel", "Keel"] {
            let same = core.execute(&author(1), set_prefix(keel, prefix)).unwrap();
            assert_eq!(same.change, None);
            assert_eq!(same.inverse, None);
            assert_eq!(same.changed, Vec::<keel_core::ChangedEntity>::new());
        }
        assert_eq!(core.version().unwrap(), version);
        assert_eq!(core.canonical_export().unwrap(), export);
        assert_eq!(any_item(&core, items[0]).key_aliases, []);
    }

    #[test]
    fn set_key_prefix_survives_closing_and_reopening_the_workspace() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut core = create(&dir);
        let (keel, items) = keel_with_every_kind_of_item(&mut core);
        core.execute(&author(1), set_prefix(keel, "NEW")).unwrap();
        let export = core.canonical_export().unwrap();
        drop(core);

        let core = keel_core::Core::open(&dir, crate::common::config(1, 105)).unwrap();
        assert_eq!(core.canonical_export().unwrap(), export);
        assert_eq!(project(&core, keel).unwrap().key.to_string(), "NEW");
        for (number, id) in (1..).zip(items.iter()) {
            let node = any_item(&core, *id);
            assert_eq!(node.key.to_string(), format!("NEW-{number}"));
            assert_eq!(
                aliases(&node),
                [format!("KEEL-{number}"), format!("NEW-{number}")]
            );
            assert_eq!(by_key(&core, &format!("KEEL-{number}"), true), Some(*id));
        }
        assert!(core.index_is_current());
        assert_eq!(
            core.index_dump().unwrap().unwrap(),
            core.rebuilt_index_dump().unwrap()
        );
    }

    #[test]
    fn set_key_prefix_is_listed_in_the_history_of_the_project_with_author_and_client() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut core = create(&dir);
        let (keel, items) = keel_with_every_kind_of_item(&mut core);
        let done = core.execute(&author(1), set_prefix(keel, "NEW")).unwrap();
        let history = |entity: HistoryEntity| match core
            .query(&Query::History {
                entity,
                page: Page::default(),
            })
            .unwrap()
        {
            QueryResult::History(page) => page.entries,
            other => panic!("not history: {other:?}"),
        };
        let entries = history(HistoryEntity::Node(keel));
        let entry = &entries[0];
        assert_eq!(entry.command, "set_project_key_prefix");
        assert_eq!(entry.command_id, done.command_id);
        assert_eq!(entry.author, person(1));
        assert_eq!(entry.client, Client::Cli);
        let key = entry
            .changes
            .iter()
            .find(|change| change.field == "key")
            .expect("the key change is listed");
        assert_eq!(key.old, serde_json::json!("KEEL"));
        assert_eq!(key.new, serde_json::json!("NEW"));
        // The items it rewrote list the same commit with their old and new key.
        let entries = history(HistoryEntity::Node(items[1]));
        assert_eq!(entries[0].command_id, done.command_id);
        assert_eq!(entries[0].author, person(1));
        let key = entries[0]
            .changes
            .iter()
            .find(|change| change.field == "key")
            .expect("the item's key change is listed");
        assert_eq!(key.old, serde_json::json!("KEEL-2"));
        assert_eq!(key.new, serde_json::json!("NEW-2"));
        drop(core);
        assert_commits(
            &dir,
            author(1),
            &[(&done, "set_project_key_prefix", author(1))],
        );
    }

    #[test]
    fn set_key_prefix_in_a_batch_rewrites_the_items_the_batch_made_and_has_no_inverse() {
        let tmp = TempDir::new();
        let mut core = create(&tmp.path("ws"));
        let (keel, _) = keel_with_every_kind_of_item(&mut core);
        let done = core
            .execute(
                &author(1),
                Command::Batch {
                    commands: vec![
                        create_item(NodeKind::Task, keel, "Before"),
                        set_prefix(keel, "NEW"),
                        create_item(NodeKind::Task, keel, "After"),
                        retitle_command(keel),
                    ],
                },
            )
            .unwrap();
        assert_eq!(
            done.inverse, None,
            "a batch that holds the command has none"
        );
        let [before, after]: [NodeId; 2] = done
            .created
            .iter()
            .map(|entity| match entity {
                keel_core::ChangedEntity::Item(id) => *id,
                other => panic!("not an item: {other:?}"),
            })
            .collect::<Vec<_>>()
            .try_into()
            .unwrap();
        assert_eq!(any_item(&core, before).key.to_string(), "NEW-7");
        assert_eq!(aliases(&any_item(&core, before)), ["KEEL-7", "NEW-7"]);
        assert_eq!(any_item(&core, after).key.to_string(), "NEW-8");
        assert_eq!(aliases(&any_item(&core, after)), Vec::<String>::new());
        assert_eq!(project(&core, keel).unwrap().next_item_number, Some(9));
        assert_eq!(by_key(&core, "KEEL-7", false), Some(before));

        // A batch that holds it and changes nothing else is a batch that changes nothing.
        let same = core
            .execute(
                &author(1),
                Command::Batch {
                    commands: vec![set_prefix(keel, "NEW")],
                },
            )
            .unwrap();
        assert_eq!((same.change, same.inverse), (None, None));
    }

    fn retitle_command(project: NodeId) -> Command {
        Command::RenameProject {
            id: project,
            name: "Keel, renamed".to_owned(),
        }
    }

    #[test]
    fn set_key_prefix_frees_the_old_prefix_and_a_current_key_wins_over_an_alias() {
        let tmp = TempDir::new();
        let mut core = create(&tmp.path("ws"));
        let (keel, items) = keel_with_every_kind_of_item(&mut core);
        core.execute(&author(1), set_prefix(keel, "NEW")).unwrap();
        // The project has left the prefix, so another project can take it.
        core.execute(&author(1), create_project("Again", "KEEL"))
            .unwrap();
        let again = project_id(&core, "KEEL");
        assert_ne!(again, keel);
        // Until it has an item with the number, the old key resolves to the item that held it.
        assert_eq!(by_key(&core, "KEEL-1", true), Some(items[0]));
        let first = make(&mut core, NodeKind::Task, again, "First of the new project");
        assert_eq!(any_item(&core, first).key.to_string(), "KEEL-1");
        // Then the key resolves to the item that holds it now; the alias is still on the old one.
        assert_eq!(by_key(&core, "KEEL-1", true), Some(first));
        assert_eq!(aliases(&any_item(&core, items[0])), ["KEEL-1", "NEW-1"]);
        assert_eq!(by_key(&core, "NEW-1", true), Some(items[0]));
        assert_eq!(by_key(&core, "KEEL-2", true), Some(items[1]));
    }

    /// `cargo test --release -p keel-core --test projects -- --ignored --nocapture benchmark`
    #[test]
    #[ignore = "benchmark: run with --release -- --ignored"]
    fn benchmark_set_key_prefix_with_2000_items() {
        let tmp = TempDir::new();
        let mut core = create(&tmp.path("ws"));
        core.execute(&author(1), create_project("Keel", "KEEL"))
            .unwrap();
        let keel = project_id(&core, "KEEL");
        let commands = (0..2_000)
            .map(|n| create_item(NodeKind::Task, keel, &format!("Task {n}")))
            .collect();
        core.execute(&author(1), Command::Batch { commands })
            .unwrap();
        let started = std::time::Instant::now();
        let done = core.execute(&author(1), set_prefix(keel, "NEW")).unwrap();
        let took = started.elapsed();
        assert_eq!(done.changed.len(), 2_001);
        eprintln!("SetProjectKeyPrefix over 2,000 items: {took:?}");
    }
}
