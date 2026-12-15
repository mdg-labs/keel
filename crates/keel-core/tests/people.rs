//! The person commands and queries: the system person, deleting and restoring people who are
//! assigned to items, and agent identities as authors.

mod common;

mod people {
    use std::collections::{BTreeMap, BTreeSet};
    use std::path::Path;

    use keel_core::{
        AuthorContext, Client, Command, Core, KeelError, NodeKind, Person, PersonError, PersonId,
        PersonKind, Place, Query, QueryResult, SYSTEM_PERSON, ValidationError,
    };
    use keel_domain::{CommandId, CommitMeta, Node, NodeId, Timestamp};
    use keel_store::{PeerPolicy, Store};

    use crate::common::{
        TempDir, assert_commits, author, config, config_for, create, create_person, create_project,
        created_item, people, person, person_id, project_id, projects,
    };

    fn refused(error: KeelError) -> ValidationError {
        match error {
            KeelError::Validation(error) => error,
            other => panic!("not a validation error: {other:?}"),
        }
    }

    /// Creates a task assigned to `assignee` below the project, through the item command, and
    /// returns its ID.
    fn seed_assigned_item(core: &mut Core, project: NodeId, assignee: PersonId) -> NodeId {
        let done = core
            .execute(
                &author(1),
                Command::CreateItem {
                    kind: NodeKind::Task,
                    parent: project,
                    title: "Write the spec".to_owned(),
                    place: Place::Last,
                    status: None,
                    assignees: BTreeSet::from([assignee]),
                    start_date: None,
                    due_date: None,
                    priority: None,
                    fields: BTreeMap::new(),
                },
            )
            .unwrap();
        created_item(&done)
    }

    /// The item as the document holds it, read with the core closed.
    fn item(dir: &Path, id: NodeId) -> Node {
        let (store, _) = Store::open(dir, &PeerPolicy::new(author(1))).unwrap();
        store.doc().get_node(id).unwrap().unwrap()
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
        let task = seed_assigned_item(&mut core, alpha, bob);
        drop(core);
        let seeded = item(&dir, task);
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
        let after_delete = item(&dir, task);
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
        assert_eq!(item(&dir, task), seeded);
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

    /// A person's email as the document holds it, written below the command layer as a stored
    /// value no command accepts. The folder must not be open.
    fn store_email(dir: &Path, id: PersonId, email: &str) {
        let (mut store, _) = Store::open(dir, &PeerPolicy::new(author(1))).unwrap();
        let meta = CommitMeta::new(
            "01900000-0000-7000-8000-00000000b001"
                .parse::<CommandId>()
                .unwrap(),
            author(1),
            "seed",
            Timestamp::from_millis(1_770_000_000_000),
        );
        store
            .command(&meta, |doc| {
                let mut person = doc.get_person(id)?.expect("the person exists");
                person.email = Some(email.to_owned());
                doc.put_person(&person)
            })
            .unwrap();
    }

    fn email_of(core: &Core, id: PersonId) -> Option<String> {
        find(core, id, false).unwrap().email
    }

    /// An address of exactly `chars` characters.
    fn address_of(chars: usize) -> String {
        format!("{}@b.c", "a".repeat(chars - 4))
    }

    #[test]
    fn an_email_that_breaks_the_light_rule_is_refused_on_create_and_update() {
        let tmp = TempDir::new();
        let mut core = create(&tmp.path("ws"));
        let version = core.version().unwrap();
        let export = core.canonical_export().unwrap();
        let create_with = |email: &str| Command::CreatePerson {
            kind: PersonKind::Human,
            display_name: "Bob".to_owned(),
            email: Some(email.to_owned()),
        };
        let update_with = |email: &str| Command::UpdatePerson {
            id: person(1),
            display_name: "Ada".to_owned(),
            email: Some(email.to_owned()),
        };

        for email in [
            "",
            "plain",
            "a@@b.c",
            "a@b@c.d",
            "@b.c",
            "a@",
            "@",
            "a b@c.d",
            "a@b .c",
            "a@b.c\n",
            " a@b.c",
            "a@b.c\u{a0}",
        ] {
            for command in [create_with(email), update_with(email)] {
                let error = refused(core.execute(&author(1), command).unwrap_err());
                assert_eq!(
                    error,
                    ValidationError::Person(PersonError::InvalidEmail {
                        email: email.to_owned()
                    }),
                    "{email:?}"
                );
                assert!(error.to_string().contains(&format!("{email:?}")), "{error}");
            }
        }
        for command in [
            create_with(&address_of(Person::MAX_EMAIL_CHARS + 1)),
            update_with(&address_of(Person::MAX_EMAIL_CHARS + 1)),
        ] {
            assert!(matches!(
                refused(core.execute(&author(1), command).unwrap_err()),
                ValidationError::Person(PersonError::InvalidEmail { .. })
            ));
        }
        assert_eq!(core.version().unwrap(), version);
        assert_eq!(core.canonical_export().unwrap(), export);
        assert_eq!(people(&core, true).len(), 1);
        assert_eq!(
            email_of(&core, person(1)).as_deref(),
            Some("ada@example.com")
        );

        // A light rule: a host without a dot, a plus tag and the longest address pass.
        for (name, email) in [
            ("Bob", "bob@localhost".to_owned()),
            ("Cy", "cy+tag@example.org".to_owned()),
            ("Di", address_of(Person::MAX_EMAIL_CHARS)),
        ] {
            core.execute(
                &author(1),
                Command::CreatePerson {
                    kind: PersonKind::Human,
                    display_name: name.to_owned(),
                    email: Some(email.clone()),
                },
            )
            .unwrap();
            assert_eq!(email_of(&core, person_id(&core, name)), Some(email));
        }
        core.execute(&author(1), update_with("ada@localhost"))
            .unwrap();
        assert_eq!(email_of(&core, person(1)).as_deref(), Some("ada@localhost"));
    }

    #[test]
    fn a_stored_email_that_breaks_the_rule_stays_readable_and_can_be_kept() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut core = create(&dir);
        core.execute(&author(1), create_person(PersonKind::Human, "Bob"))
            .unwrap();
        let bob = person_id(&core, "Bob");
        drop(core);
        store_email(&dir, bob, "bob at work");

        let mut core = Core::open(&dir, config(1, 201)).unwrap();
        assert_eq!(email_of(&core, bob).as_deref(), Some("bob at work"));
        let update = |name: &str, email: Option<&str>| Command::UpdatePerson {
            id: bob,
            display_name: name.to_owned(),
            email: email.map(str::to_owned),
        };

        // Keeping the stored value is not a change of the email; another value that breaks the
        // rule is.
        let kept = core
            .execute(&author(1), update("Robert", Some("bob at work")))
            .unwrap();
        assert!(kept.change.is_some());
        assert_eq!(email_of(&core, bob).as_deref(), Some("bob at work"));
        assert_eq!(
            kept.inverse,
            Some(update("Bob", Some("bob at work"))),
            "the email is the same on both sides, so the undo is still available"
        );
        let version = core.version().unwrap();
        assert_eq!(
            refused(
                core.execute(&author(1), update("Robert", Some("bob at home")))
                    .unwrap_err()
            ),
            ValidationError::Person(PersonError::InvalidEmail {
                email: "bob at home".to_owned()
            })
        );
        assert_eq!(core.version().unwrap(), version);

        // Replacing it with a valid address works, and so does clearing it. The old value would
        // be refused by an undo, so these changes have none.
        let replaced = core
            .execute(&author(1), update("Robert", Some("bob@example.com")))
            .unwrap();
        assert!(replaced.change.is_some());
        assert_eq!(replaced.inverse, None);
        assert_eq!(email_of(&core, bob).as_deref(), Some("bob@example.com"));
        drop(core);

        store_email(&dir, bob, "bob at work");
        let mut core = Core::open(&dir, config(1, 202)).unwrap();
        let cleared = core.execute(&author(1), update("Robert", None)).unwrap();
        assert_eq!(cleared.inverse, None);
        assert_eq!(email_of(&core, bob), None);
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
