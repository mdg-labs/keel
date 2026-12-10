//! The person commands and queries: the system person, deleting and restoring people who are
//! assigned to items, and agent identities as authors.

mod common;

mod people {
    use std::collections::BTreeSet;
    use std::path::Path;

    use keel_core::{
        Audit, AuthorContext, Client, Command, Core, KeelError, NodeKind, Person, PersonId,
        PersonKind, Query, QueryResult, Rank, SYSTEM_PERSON, Timestamp, ValidationError,
    };
    use keel_domain::{CommandId, CommitMeta, Node, NodeId, NodeKey, StatusId};
    use keel_store::{PeerPolicy, Position, Store};

    use crate::common::{
        TempDir, assert_commits, author, config, config_for, create, create_person, create_project,
        people, person, person_id, project_id, projects, workflows,
    };

    fn refused(error: KeelError) -> ValidationError {
        match error {
            KeelError::Validation(error) => error,
            other => panic!("not a validation error: {other:?}"),
        }
    }

    fn item_id() -> NodeId {
        "01900000-0000-7000-8000-0000000000a1".parse().unwrap()
    }

    /// Writes a task assigned to `assignee` into the project, below the command layer: the
    /// item commands arrive later, and no command can make an assignment yet. The folder must
    /// not be open.
    fn seed_assigned_item(dir: &Path, project: NodeId, assignee: PersonId, status: StatusId) {
        let (mut store, _) = Store::open(dir, &PeerPolicy::new(author(1))).unwrap();
        let task = Node {
            id: item_id(),
            kind: NodeKind::Task,
            title: "Write the spec".to_owned(),
            key: NodeKey::Item("ABC-1".parse().unwrap()),
            key_aliases: Vec::new(),
            status: Some(status),
            workflow: None,
            enabled_fields: Vec::new(),
            next_item_number: None,
            assignees: BTreeSet::from([assignee]),
            start_date: None,
            due_date: None,
            priority: None,
            rank: Rank::first(),
            field_values: std::collections::BTreeMap::new(),
            attachments: Vec::new(),
            audit: Audit::created(Timestamp::from_millis(1_770_000_000_000), person(1)),
            tombstone: None,
        };
        let meta = CommitMeta::new(
            "01900000-0000-7000-8000-0000000000b1"
                .parse::<CommandId>()
                .unwrap(),
            author(1),
            "seed_item",
            Timestamp::from_millis(1_770_000_000_000),
        );
        store
            .command(&meta, |doc| {
                doc.create_node(&task, Some(project), Position::Last)
            })
            .unwrap();
    }

    fn item(dir: &Path) -> Node {
        let (store, _) = Store::open(dir, &PeerPolicy::new(author(1))).unwrap();
        store.doc().get_node(item_id()).unwrap().unwrap()
    }

    fn find(core: &Core, id: PersonId, include_deleted: bool) -> Option<Person> {
        people(core, include_deleted)
            .into_iter()
            .find(|person| person.id == id)
    }

    #[test]
    fn rules() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut core = create(&dir);
        core.execute(&author(1), create_person(PersonKind::Human, "Bob"))
            .unwrap();
        core.execute(&author(1), crate::common::create_project("Alpha", "ABC"))
            .unwrap();
        let bob = person_id(&core, "Bob");
        let alpha = project_id(&core, "ABC");
        drop(core);
        let status = workflows(&dir)[0].statuses[0].id;
        seed_assigned_item(&dir, alpha, bob, status);
        let seeded = item(&dir);
        assert_eq!(seeded.assignees, BTreeSet::from([bob]));

        // The system person cannot be edited, deleted or restored.
        let mut core = Core::open(&dir, config(1, 200)).unwrap();
        let version = core.version().unwrap();
        let export = core.canonical_export().unwrap();
        for command in [
            Command::UpdatePerson {
                id: SYSTEM_PERSON,
                display_name: "Somebody".to_owned(),
                email: None,
            },
            Command::DeletePerson { id: SYSTEM_PERSON },
            Command::RestorePerson { id: SYSTEM_PERSON },
        ] {
            let error = core.execute(&author(1), command).unwrap_err();
            assert_eq!(refused(error), ValidationError::SystemPerson);
        }
        assert_eq!(core.version().unwrap(), version);
        assert_eq!(core.canonical_export().unwrap(), export);

        // Deleting a person who is assigned to an item hides them from the list and keeps the
        // assignment.
        let before = find(&core, bob, false).unwrap();
        let deleted = core
            .execute(&author(1), Command::DeletePerson { id: bob })
            .unwrap();
        assert!(find(&core, bob, false).is_none());
        assert_eq!(people(&core, false).len(), 1);
        let gone = find(&core, bob, true).expect("a deleted person is still resolvable");
        assert!(!gone.is_live());
        assert_eq!(gone.tombstone.unwrap().deleted_by, person(1));
        assert_eq!(gone.display_name, "Bob");
        drop(core);
        let after_delete = item(&dir);
        assert_eq!(after_delete, seeded, "the item is as it was");
        assert_eq!(after_delete.assignees, BTreeSet::from([bob]));

        // Restoring shows the person again, as they were.
        let mut core = Core::open(&dir, config(1, 201)).unwrap();
        let restored = core
            .execute(&author(1), Command::RestorePerson { id: bob })
            .unwrap();
        assert_eq!(find(&core, bob, false), Some(before));
        assert_eq!(people(&core, false).len(), 2);
        drop(core);
        assert_eq!(item(&dir), seeded);
        assert_commits(
            &dir,
            author(1),
            &[
                (&deleted, "delete_person", author(1)),
                (&restored, "restore_person", author(1)),
            ],
        );
    }

    #[test]
    fn deleted_and_unknown_people_are_refused() {
        let tmp = TempDir::new();
        let mut core = create(&tmp.path("ws"));
        core.execute(&author(1), create_person(PersonKind::Human, "Bob"))
            .unwrap();
        let bob = person_id(&core, "Bob");
        core.execute(&author(1), Command::DeletePerson { id: bob })
            .unwrap();
        // A deleted person cannot be deleted again or edited; a person that is not deleted
        // cannot be restored; nobody else exists to act on.
        let version = core.version().unwrap();
        let error = core
            .execute(&author(1), Command::DeletePerson { id: bob })
            .unwrap_err();
        assert!(matches!(
            refused(error),
            ValidationError::AlreadyDeleted {
                entity: "person",
                ..
            }
        ));
        let error = core
            .execute(
                &author(1),
                Command::UpdatePerson {
                    id: bob,
                    display_name: "Robert".to_owned(),
                    email: None,
                },
            )
            .unwrap_err();
        assert!(matches!(
            refused(error),
            ValidationError::EntityDeleted {
                entity: "person",
                ..
            }
        ));
        let error = core
            .execute(&author(1), Command::RestorePerson { id: person(1) })
            .unwrap_err();
        assert!(matches!(
            refused(error),
            ValidationError::NotDeleted {
                entity: "person",
                ..
            }
        ));
        let nobody = "01900000-0000-7000-8000-00000000ffff".parse().unwrap();
        for command in [
            Command::DeletePerson { id: nobody },
            Command::RestorePerson { id: nobody },
            Command::UpdatePerson {
                id: nobody,
                display_name: "Nobody".to_owned(),
                email: None,
            },
        ] {
            assert!(matches!(
                core.execute(&author(1), command).unwrap_err(),
                KeelError::NotFound {
                    entity: "person",
                    ..
                }
            ));
        }
        assert_eq!(core.version().unwrap(), version);
    }

    #[test]
    fn update_changes_name_and_email_and_nothing_else() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut core = create(&dir);
        let before = find(&core, person(1), false).unwrap();
        assert_eq!(before.display_name, "Ada");

        let update = |name: &str, email: Option<&str>| Command::UpdatePerson {
            id: person(1),
            display_name: name.to_owned(),
            email: email.map(str::to_owned),
        };
        let done = core
            .execute(&author(1), update("Ada L.", Some("ada@example.org")))
            .unwrap();
        let after = find(&core, person(1), false).unwrap();
        assert_eq!(after.display_name, "Ada L.");
        assert_eq!(after.email.as_deref(), Some("ada@example.org"));
        assert_eq!(after.kind, PersonKind::Human);
        assert_eq!(after.audit.created_at, before.audit.created_at);
        assert!(after.audit.updated_at > before.audit.updated_at);

        // The same values change nothing; a blank name is refused; an email can be cleared.
        let version = core.version().unwrap();
        let same = core
            .execute(&author(1), update("Ada L.", Some("ada@example.org")))
            .unwrap();
        assert_eq!(same.change, None);
        assert_eq!(core.version().unwrap(), version);
        assert!(matches!(
            refused(core.execute(&author(1), update("  ", None)).unwrap_err()),
            ValidationError::Person(_)
        ));
        assert_eq!(core.version().unwrap(), version);
        core.execute(&author(1), update("Ada L.", None)).unwrap();
        assert_eq!(find(&core, person(1), false).unwrap().email, None);
        drop(core);
        assert_commits(&dir, author(1), &[(&done, "update_person", author(1))]);
    }

    #[test]
    fn agent_person() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut core = create(&dir);
        let created = core
            .execute(
                &author(1),
                create_person(PersonKind::Agent, "Claude via MCP"),
            )
            .unwrap();
        let agent_id = person_id(&core, "Claude via MCP");
        let agent_row = find(&core, agent_id, false).unwrap();
        assert_eq!(agent_row.kind, PersonKind::Agent);
        assert_ne!(agent_id, person(1));
        let human_peer = core.peer_id().unwrap();
        drop(core);

        // The agent is the author of a following command, through a core opened as the agent.
        let agent = AuthorContext::new(agent_id, Client::Mcp);
        let mut as_agent = Core::open(&dir, config_for(agent, 300)).unwrap();
        let agent_peer = as_agent.peer_id().unwrap();
        assert_ne!(agent_peer, human_peer);
        let made = as_agent
            .execute(&agent, crate::common::create_project("By agent", "AGT"))
            .unwrap();
        let project = projects(&as_agent, false).pop().unwrap();
        assert_eq!(project.audit.created_by, agent_id);

        // The human cannot be impersonated through the agent's core, nor the agent through a
        // human's: each peer belongs to one person and client.
        let version = as_agent.version().unwrap();
        let error = as_agent
            .execute(&author(1), create_project("Not mine", "BAD"))
            .unwrap_err();
        assert_eq!(
            refused(error),
            ValidationError::ForeignAuthor {
                expected: agent,
                given: author(1),
            }
        );
        let error = as_agent
            .execute(
                &AuthorContext::new(agent_id, Client::Cli),
                create_project("Not mine", "BAD"),
            )
            .unwrap_err();
        assert!(matches!(
            refused(error),
            ValidationError::ForeignAuthor { .. }
        ));
        assert_eq!(as_agent.version().unwrap(), version);

        // The commit records the agent and the client, and the document credits the agent's
        // peer to the agent, apart from the human's.
        let peers = match as_agent.query(&Query::Peers).unwrap() {
            QueryResult::Peers(peers) => peers,
            other => panic!("not peers: {other:?}"),
        };
        drop(as_agent);
        assert_commits(
            &dir,
            author(1),
            &[
                (&created, "create_person", author(1)),
                (&made, "create_project", agent),
            ],
        );
        let of = |peer| peers.iter().find(|row| row.peer == peer).unwrap();
        assert_eq!(of(human_peer).person, person(1));
        assert_eq!(of(human_peer).client, Client::Cli);
        assert_eq!(of(agent_peer).person, agent_id);
        assert_eq!(of(agent_peer).client, Client::Mcp);
    }

    #[test]
    fn a_core_refuses_an_author_that_is_not_its_own() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut core = create(&dir);
        let events = core.subscribe();
        let version = core.version().unwrap();
        let export = core.canonical_export().unwrap();

        let other_person = author(2);
        let other_client = AuthorContext::new(person(1), Client::App);
        let system = AuthorContext::system();
        for given in [other_person, other_client, system] {
            let error = core
                .execute(&given, create_person(PersonKind::Human, "Intruder"))
                .unwrap_err();
            assert_eq!(
                refused(error),
                ValidationError::ForeignAuthor {
                    expected: author(1),
                    given,
                }
            );
        }
        assert_eq!(core.version().unwrap(), version);
        assert_eq!(core.canonical_export().unwrap(), export);
        assert!(events.try_recv().is_none());
        // Its own author still works.
        core.execute(&author(1), create_person(PersonKind::Human, "Bob"))
            .unwrap();
    }
}
