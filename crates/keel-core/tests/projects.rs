//! The project commands and queries: creation in list order, key prefixes, rename, and the
//! tombstone that deletes and restores a project.

mod common;

mod projects {
    use keel_core::{Command, KeelError, NodeId, NodeKey, NodeKind, PersonKind, ValidationError};

    use crate::common::{
        TempDir, assert_commits, author, create, create_project, people, person, project,
        project_id, projects, workflows,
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
}
