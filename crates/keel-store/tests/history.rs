//! History derived from the change log: records per commit and entity, with old and new values
//! taken from each change's own causal parents.

mod common;

mod history {
    use keel_domain::{
        Attribution, AuthorContext, Client, CommitMeta, FieldChange, HistoryEntity, HistoryRecord,
        NodeId, PeerId, PeerInfo, Person, PersonId, PersonKind, SYSTEM_PERSON, Timestamp,
        Tombstone,
    };
    use keel_store::test_support::ForeignEdit;
    use keel_store::{Position, WorkspaceDoc};
    use serde_json::{Value, json};

    use crate::common::{audit, commit, fork, id, meta, new_doc, node_id, project, sync, task};

    fn records(doc: &WorkspaceDoc) -> Vec<HistoryRecord> {
        doc.history_walk()
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap()
    }

    fn of_command(records: &[HistoryRecord], command: &str) -> Vec<HistoryRecord> {
        records
            .iter()
            .filter(|record| record.command == command)
            .cloned()
            .collect()
    }

    fn field<'a>(record: &'a HistoryRecord, name: &str) -> &'a FieldChange {
        record
            .changes
            .iter()
            .find(|change| change.field == name)
            .unwrap_or_else(|| panic!("no change of {name} in {:?}", record.changes))
    }

    fn has_field(record: &HistoryRecord, name: &str) -> bool {
        record.changes.iter().any(|change| change.field == name)
    }

    fn seeded() -> WorkspaceDoc {
        let mut doc = new_doc(1);
        doc.create_node(&project(1, "KEEL"), None, Position::Last)
            .unwrap();
        commit(&mut doc, 1);
        doc.create_node(&task(2, 1), Some(node_id(1)), Position::Last)
            .unwrap();
        commit(&mut doc, 2);
        doc
    }

    #[test]
    fn a_created_node_has_no_old_values_and_every_new_one() {
        let doc = seeded();
        let all = records(&doc);
        let created = of_command(&all, "command_2");
        assert_eq!(created.len(), 1);
        let record = &created[0];
        assert_eq!(record.entity, HistoryEntity::Node(node_id(2)));
        let title = field(record, "title");
        assert_eq!((&title.old, &title.new), (&Value::Null, &json!("A task")));
        assert_eq!(field(record, "parent").new, json!(node_id(1).to_string()));
        assert_eq!(field(record, "parent").old, Value::Null);
        assert_eq!(field(record, "kind").new, json!("task"));
        for audit_field in ["created_at", "created_by", "updated_at", "updated_by"] {
            assert!(!has_field(record, audit_field), "{audit_field} is listed");
        }
        let names: Vec<&str> = record.changes.iter().map(|c| c.field.as_str()).collect();
        let mut sorted = names.clone();
        sorted.sort_unstable();
        assert_eq!(names, sorted, "the changes are in field order");
    }

    #[test]
    fn an_edit_lists_the_old_and_the_new_value_of_what_changed_only() {
        let mut doc = seeded();
        let mut edited = task(2, 1);
        edited.title = "Renamed".to_owned();
        edited.priority = Some(keel_domain::Priority::High);
        doc.put_node_fields(&edited).unwrap();
        commit(&mut doc, 3);

        let all = records(&doc);
        let record = &of_command(&all, "command_3")[0];
        let fields: Vec<&str> = record.changes.iter().map(|c| c.field.as_str()).collect();
        assert_eq!(fields, ["priority", "title"]);
        assert_eq!(field(record, "title").old, json!("A task"));
        assert_eq!(field(record, "title").new, json!("Renamed"));
        assert_eq!(field(record, "priority").old, Value::Null);
        assert_eq!(field(record, "priority").new, json!("high"));
    }

    #[test]
    fn custom_values_keep_the_type_tag_they_were_written_with() {
        let mut doc = seeded();
        let mut edited = task(2, 1);
        edited
            .field_values
            .insert(id(0x77), json!({ "type": "number", "value": 3.5 }));
        doc.put_node_fields(&edited).unwrap();
        commit(&mut doc, 3);
        // The value of another type the field has now: stored as it is written.
        edited
            .field_values
            .insert(id(0x77), json!({ "type": "text", "value": "3.5" }));
        doc.put_node_fields(&edited).unwrap();
        commit(&mut doc, 4);

        let all = records(&doc);
        let key = format!("fields.{}", node_id(0x77));
        let set = field(&of_command(&all, "command_3")[0], &key).clone();
        assert_eq!(set.old, Value::Null);
        assert_eq!(set.new, json!({ "type": "number", "value": 3.5 }));
        let retyped = field(&of_command(&all, "command_4")[0], &key).clone();
        assert_eq!(retyped.old, json!({ "type": "number", "value": 3.5 }));
        assert_eq!(retyped.new, json!({ "type": "text", "value": "3.5" }));
    }

    #[test]
    fn a_description_is_summarised_by_the_characters_added_and_removed() {
        let mut doc = seeded();
        doc.set_description(node_id(2), "h\u{e9}llo w\u{f6}rld")
            .unwrap();
        commit(&mut doc, 3);
        doc.set_description(node_id(2), "h\u{e9}llo").unwrap();
        commit(&mut doc, 4);

        let all = records(&doc);
        let first = field(&of_command(&all, "command_3")[0], "description").clone();
        assert_eq!((first.old, first.new), (Value::Null, Value::Null));
        let added = first.delta.unwrap();
        assert_eq!((added.added, added.removed), (11, 0));
        let second = field(&of_command(&all, "command_4")[0], "description")
            .delta
            .unwrap();
        assert_eq!((second.added, second.removed), (0, 6));
        let text = serde_json::to_string(&all).unwrap();
        assert!(!text.contains("w\u{f6}rld"), "the text is in history");
    }

    #[test]
    fn a_delete_and_a_restore_flip_the_deleted_field_and_a_move_lists_parent_and_position() {
        let mut doc = seeded();
        doc.create_node(&task(3, 2), Some(node_id(1)), Position::Last)
            .unwrap();
        commit(&mut doc, 3);
        doc.set_tombstone(
            node_id(2),
            &Tombstone::new(Timestamp::from_millis(9), id(0x10)),
        )
        .unwrap();
        commit(&mut doc, 4);
        doc.clear_tombstone(node_id(2)).unwrap();
        commit(&mut doc, 5);
        doc.move_node(node_id(3), Some(node_id(2)), Position::First)
            .unwrap();
        commit(&mut doc, 6);

        let all = records(&doc);
        let deleted = field(&of_command(&all, "command_4")[0], "deleted").clone();
        assert_eq!((deleted.old, deleted.new), (json!(false), json!(true)));
        assert!(!has_field(&of_command(&all, "command_4")[0], "deleted_at"));
        let restored = field(&of_command(&all, "command_5")[0], "deleted").clone();
        assert_eq!((restored.old, restored.new), (json!(true), json!(false)));
        let moved = &of_command(&all, "command_6")[0];
        assert_eq!(moved.entity, HistoryEntity::Node(node_id(3)));
        assert_eq!(field(moved, "parent").old, json!(node_id(1).to_string()));
        assert_eq!(field(moved, "parent").new, json!(node_id(2).to_string()));
        assert_eq!(field(moved, "position").old, json!(1));
        assert_eq!(field(moved, "position").new, json!(0));
    }

    #[test]
    fn a_command_that_changes_two_entities_makes_a_record_for_each() {
        let mut doc = seeded();
        let mut project = project(1, "KEEL");
        project.title = "Renamed project".to_owned();
        doc.put_node_fields(&project).unwrap();
        let mut task = task(2, 1);
        task.title = "Renamed task".to_owned();
        doc.put_node_fields(&task).unwrap();
        commit(&mut doc, 3);

        let all = records(&doc);
        let both = of_command(&all, "command_3");
        let entities: Vec<HistoryEntity> = both.iter().map(|r| r.entity).collect();
        assert_eq!(entities.len(), 2);
        assert!(entities.contains(&HistoryEntity::Node(node_id(1))));
        assert!(entities.contains(&HistoryEntity::Node(node_id(2))));
        assert_eq!(both[0].command_id, both[1].command_id);
        assert_eq!(both[0].change, both[1].change);
    }

    #[test]
    fn people_workflows_and_the_workspace_have_history_too() {
        let mut doc = new_doc(1);
        let person = Person {
            id: id(0x10),
            kind: PersonKind::Human,
            display_name: "Ada".to_owned(),
            email: None,
            audit: audit(),
            tombstone: None,
        };
        doc.put_person(&person).unwrap();
        commit(&mut doc, 1);
        let mut renamed = person.clone();
        renamed.display_name = "Ada L.".to_owned();
        doc.put_person(&renamed).unwrap();
        commit(&mut doc, 2);

        let all = records(&doc);
        let record = &of_command(&all, "command_2")[0];
        assert_eq!(record.entity, HistoryEntity::Person(id(0x10)));
        assert_eq!(field(record, "display_name").old, json!("Ada"));
        assert_eq!(field(record, "display_name").new, json!("Ada L."));
        let created = of_command(&all, "create_workspace");
        assert_eq!(created.len(), 1);
        assert!(matches!(created[0].entity, HistoryEntity::Workspace(_)));
        assert_eq!(created[0].author, SYSTEM_PERSON);
        assert_eq!(created[0].client, Client::System);
    }

    #[test]
    fn a_long_value_is_bounded() {
        let mut doc = seeded();
        let mut edited = task(2, 1);
        edited.title = "x".repeat(10_000);
        doc.put_node_fields(&edited).unwrap();
        commit(&mut doc, 3);
        let all = records(&doc);
        let title = field(&of_command(&all, "command_3")[0], "title").clone();
        let text = title.new.as_str().unwrap();
        assert_eq!(text.chars().count(), keel_domain::MAX_HISTORY_VALUE_CHARS);
    }

    #[test]
    fn two_commits_of_one_peer_in_one_second_by_different_authors_stay_apart() {
        let mut doc = seeded();
        let same_second = Timestamp::from_millis(1_760_000_100_000);
        let human = CommitMeta::new(
            id(0x900),
            AuthorContext::new(id::<PersonId>(0x10), Client::App),
            "rename",
            same_second,
        );
        let agent = CommitMeta::new(
            id(0x901),
            AuthorContext::new(id::<PersonId>(0x11), Client::Mcp),
            "rename",
            Timestamp::from_millis(1_760_000_100_400),
        );
        let mut edited = task(2, 1);
        edited.title = "By the human".to_owned();
        doc.put_node_fields(&edited).unwrap();
        doc.commit(&human).unwrap().unwrap();
        edited.title = "By the agent".to_owned();
        doc.put_node_fields(&edited).unwrap();
        doc.commit(&agent).unwrap().unwrap();

        let all = records(&doc);
        let renames = of_command(&all, "rename");
        assert_eq!(renames.len(), 2);
        assert_ne!(renames[0].change, renames[1].change);
        assert_eq!(
            (renames[0].author, renames[0].client),
            (id::<PersonId>(0x10), Client::App)
        );
        assert_eq!(
            (renames[1].author, renames[1].client),
            (id::<PersonId>(0x11), Client::Mcp)
        );
        assert_eq!(field(&renames[1], "title").old, json!("By the human"));
    }

    #[test]
    fn a_system_commit_under_a_human_peer_is_the_systems() {
        let mut doc = seeded();
        doc.put_peer(&PeerInfo {
            peer: PeerId::new(1),
            person: id(0x10),
            client: Client::App,
            device_label: "laptop".to_owned(),
            first_seen: Timestamp::from_millis(1),
        })
        .unwrap();
        commit(&mut doc, 3);
        let mut edited = task(2, 1);
        edited.title = "Migrated".to_owned();
        doc.put_node_fields(&edited).unwrap();
        let migration = CommitMeta::new(
            id(0x902),
            AuthorContext::system(),
            "migrate:example",
            Timestamp::from_millis(1_760_000_200_000),
        );
        doc.commit(&migration).unwrap().unwrap();

        let all = records(&doc);
        let record = &of_command(&all, "migrate:example")[0];
        assert_eq!(record.author, SYSTEM_PERSON);
        assert_eq!(record.client, Client::System);
        assert_eq!(record.attribution, Attribution::Commit);
        // The peers row alone, which a command's commit writes next to its own changes, is no
        // entity: the command that registered the peer has no record for it.
        assert!(
            of_command(&all, "command_3")
                .iter()
                .all(|r| !matches!(r.entity, HistoryEntity::Person(_)))
        );
    }

    #[test]
    fn a_commit_without_metadata_is_attributed_through_the_peers_map_or_shown_as_unknown() {
        let mut doc = seeded();
        doc.put_peer(&PeerInfo {
            peer: PeerId::new(1),
            person: id(0x11),
            client: Client::Mcp,
            device_label: "agent".to_owned(),
            first_seen: Timestamp::from_millis(1),
        })
        .unwrap();
        commit(&mut doc, 3);

        let mut edited = task(2, 1);
        edited.title = "Plain message".to_owned();
        doc.put_node_fields(&edited).unwrap();
        let by_text = doc
            .commit_without_metadata(Some("not json"))
            .unwrap()
            .unwrap();
        edited.title = "No message".to_owned();
        doc.put_node_fields(&edited).unwrap();
        let by_none = doc.commit_without_metadata(None).unwrap().unwrap();

        for change in [by_text, by_none] {
            let found = doc.history_of(change).unwrap();
            assert_eq!(found.len(), 1);
            let record = &found[0];
            assert_eq!(record.attribution, Attribution::Peer);
            assert_eq!(record.author, id::<PersonId>(0x11));
            assert_eq!(record.client, Client::Mcp);
            assert_eq!(record.command, "unknown");
            assert_eq!(record.entity, HistoryEntity::Node(node_id(2)));
        }
        // The same change has the same derived command ID on a replica.
        let replica = fork(&mut doc, 9);
        let again = replica.history_of(by_text).unwrap();
        assert_eq!(
            again[0].command_id,
            doc.history_of(by_text).unwrap()[0].command_id
        );
        assert_ne!(
            doc.history_of(by_text).unwrap()[0].command_id,
            doc.history_of(by_none).unwrap()[0].command_id
        );

        // A peer the map does not know: the change still appears, as unknown.
        let mut stranger = fork(&mut doc, 77);
        let mut edited = task(2, 1);
        edited.title = "From a stranger".to_owned();
        stranger.put_node_fields(&edited).unwrap();
        let change = stranger.commit_without_metadata(None).unwrap().unwrap();
        let record = &stranger.history_of(change).unwrap()[0];
        assert_eq!(record.attribution, Attribution::Unknown);
        assert_eq!(record.author, SYSTEM_PERSON);
        assert_eq!(record.client, Client::System);
    }

    #[test]
    fn the_old_value_is_the_one_of_the_changes_own_parents_on_every_replica() {
        let mut base = seeded();
        let mut a = fork(&mut base, 11);
        let mut b = fork(&mut base, 12);
        let mut edited = task(2, 1);
        edited.title = "From A".to_owned();
        a.put_node_fields(&edited).unwrap();
        commit(&mut a, 10);
        edited.title = "From B".to_owned();
        b.put_node_fields(&edited).unwrap();
        commit(&mut b, 11);
        sync(&mut a, &mut b);

        let from_a = records(&a);
        let from_b = records(&b);
        assert_eq!(from_a, from_b, "both replicas derive the same history");
        for (command, new_title) in [("command_10", "From A"), ("command_11", "From B")] {
            let record = &of_command(&from_a, command)[0];
            assert_eq!(field(record, "title").old, json!("A task"), "{command}");
            assert_eq!(field(record, "title").new, json!(new_title), "{command}");
        }

        // A change made after the merge sees the merged state.
        let winner = a.get_node_title(node_id(2));
        let mut later = task(2, 1);
        later.title = "After the merge".to_owned();
        a.put_node_fields(&later).unwrap();
        commit(&mut a, 12);
        let record = &of_command(&records(&a), "command_12")[0];
        assert_eq!(field(record, "title").old, json!(winner));
    }

    #[test]
    fn a_snapshot_round_trip_keeps_the_history() {
        let mut doc = seeded();
        let mut edited = task(2, 1);
        edited.title = "Renamed".to_owned();
        doc.put_node_fields(&edited).unwrap();
        commit(&mut doc, 3);
        let before = records(&doc);
        let snapshot = doc.export_snapshot().unwrap();
        let loaded = WorkspaceDoc::from_snapshot(&snapshot).unwrap();
        assert_eq!(records(&loaded), before);
    }

    #[test]
    fn a_change_alone_gives_the_records_the_walk_gives_for_it() {
        let mut doc = seeded();
        let mut edited = task(2, 1);
        edited.title = "Renamed".to_owned();
        doc.put_node_fields(&edited).unwrap();
        let change = commit(&mut doc, 3);
        let alone = doc.history_of(change).unwrap();
        let from_walk = of_command(&records(&doc), "command_3");
        assert_eq!(alone, from_walk);
    }

    #[test]
    fn history_is_refused_while_writes_are_pending() {
        let mut doc = seeded();
        let mut edited = task(2, 1);
        edited.title = "Pending".to_owned();
        doc.put_node_fields(&edited).unwrap();
        assert!(doc.history_walk().is_err());
    }

    #[test]
    fn identical_commit_messages_merge_into_one_change_and_distinct_ones_do_not() {
        // What the command ID in the commit's metadata is for: two commits of one peer within
        // the library's merge interval whose messages are the same become one change.
        let mut merged = seeded();
        let mut edited = task(2, 1);
        edited.title = "First".to_owned();
        merged.put_node_fields(&edited).unwrap();
        merged
            .commit_without_metadata(Some("same"))
            .unwrap()
            .unwrap();
        edited.title = "Second".to_owned();
        merged.put_node_fields(&edited).unwrap();
        merged
            .commit_without_metadata(Some("same"))
            .unwrap()
            .unwrap();
        let blurred: Vec<_> = records(&merged)
            .into_iter()
            .filter(|record| record.command == "unknown")
            .collect();
        assert_eq!(blurred.len(), 1, "one change for two commits");

        let mut apart = seeded();
        edited.title = "First".to_owned();
        apart.put_node_fields(&edited).unwrap();
        commit(&mut apart, 3);
        edited.title = "Second".to_owned();
        apart.put_node_fields(&edited).unwrap();
        commit(&mut apart, 4);
        let all = records(&apart);
        assert_eq!(of_command(&all, "command_3").len(), 1);
        assert_eq!(of_command(&all, "command_4").len(), 1);
    }

    #[test]
    fn assignees_added_and_removed_are_per_person_changes() {
        let mut doc = seeded();
        let mut edited = task(2, 1);
        edited.assignees.insert(id(0x10));
        doc.put_node_fields(&edited).unwrap();
        commit(&mut doc, 3);
        edited.assignees.clear();
        doc.put_node_fields(&edited).unwrap();
        commit(&mut doc, 4);

        let all = records(&doc);
        let key = format!("assignee_ids.{}", id::<PersonId>(0x10));
        let added = field(&of_command(&all, "command_3")[0], &key).clone();
        assert_eq!((added.old, added.new), (Value::Null, json!(true)));
        let removed = field(&of_command(&all, "command_4")[0], &key).clone();
        assert_eq!((removed.old, removed.new), (json!(true), Value::Null));
    }

    #[test]
    fn a_status_is_listed_under_its_workflow() {
        let mut doc = new_doc(1);
        let ids = keel_domain::SeededIdSource::new(5);
        let mut workflow = keel_domain::default_workflow_template(id(0x20), &ids, audit());
        doc.put_workflow(&workflow).unwrap();
        commit(&mut doc, 1);
        let status = workflow.statuses[0].id;
        workflow.statuses[0].name = "Backlog".to_owned();
        doc.put_workflow(&workflow).unwrap();
        commit(&mut doc, 2);

        let all = records(&doc);
        let record = &of_command(&all, "command_2")[0];
        assert_eq!(record.entity, HistoryEntity::Workflow(id(0x20)));
        let name = field(record, &format!("statuses.{status}.name"));
        assert_eq!(name.new, json!("Backlog"));
        assert_ne!(name.old, Value::Null);
        assert_eq!(record.changes.len(), 1);
    }

    #[test]
    fn the_walk_on_a_copy_gives_what_each_change_gives_on_the_document_itself() {
        let mut base = seeded();
        let mut a = fork(&mut base, 11);
        let mut b = fork(&mut base, 12);
        let mut edited = task(2, 1);
        for n in 10..=13_u32 {
            let doc = if n % 2 == 0 { &mut a } else { &mut b };
            edited.title = format!("Title {n}");
            doc.put_node_fields(&edited).unwrap();
            doc.set_description(node_id(2), &format!("Text {n}"))
                .unwrap();
            doc.move_node(node_id(2), Some(node_id(1)), Position::First)
                .unwrap();
            commit(doc, n);
        }
        sync(&mut a, &mut b);
        let walked = records(&a);
        let mut alone = Vec::new();
        let mut seen = std::collections::BTreeSet::new();
        for record in &walked {
            if seen.insert(record.change) {
                alone.extend(
                    a.history_of(keel_store::ChangeId {
                        peer: record.change.peer,
                        counter: record.change.counter,
                    })
                    .unwrap(),
                );
            }
        }
        assert_eq!(walked, alone);
        assert!(walked.len() >= 7, "{}", walked.len());
    }

    /// A project and `count` tasks written in one commit, so that the library stores it as
    /// several changes.
    fn large_commit(doc: &mut WorkspaceDoc, count: u32, n: u32) -> keel_store::ChangeId {
        let mut project = project(1, "KEEL");
        project.next_item_number = Some(1 + count);
        doc.create_node(&project, None, Position::Last).unwrap();
        for at in 0..count {
            doc.create_node(&task(10 + at, at + 1), Some(node_id(1)), Position::Last)
                .unwrap();
        }
        commit(doc, n)
    }

    /// The changes of everything `doc` holds, as a second library document sees them.
    fn changes_of(doc: &mut WorkspaceDoc) -> Vec<loro::ChangeMeta> {
        let blob = doc
            .export_updates_since(&keel_store::Version::empty())
            .unwrap();
        let raw = loro::LoroDoc::new();
        raw.import(&blob).unwrap();
        let tips: Vec<loro::ID> = raw.oplog_frontiers().iter().collect();
        let mut found = Vec::new();
        raw.travel_change_ancestors(&tips, &mut |meta| {
            found.push(meta);
            std::ops::ControlFlow::Continue(())
        })
        .unwrap();
        found.reverse();
        found
    }

    /// What the library does with a commit too large for one block, which the derivation relies
    /// on: consecutive changes of one peer, each depending on the last operation of the one
    /// before it, with the commit's message and timestamp on every part and no gap in counters or
    /// Lamport times. A change of another commit is never taken for a part, because the message
    /// holds the command ID.
    #[test]
    fn splits_a_large_commit_into_parts() {
        let mut doc = new_doc(1);
        let big = large_commit(&mut doc, 300, 1);
        doc.create_node(&task(5_000, 301), Some(node_id(1)), Position::Last)
            .unwrap();
        commit(&mut doc, 2);

        let all = changes_of(&mut doc);
        let message = meta(1).to_message();
        let parts: Vec<_> = all
            .iter()
            .filter(|change| change.message.as_deref() == Some(message.as_str()))
            .collect();
        assert!(
            parts.len() > 1,
            "the commit was stored as {} change",
            parts.len()
        );
        for pair in parts.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            assert_eq!(b.id.peer, a.id.peer);
            assert_eq!(b.id.counter, a.id.counter + i32::try_from(a.len).unwrap());
            assert_eq!(
                b.deps.as_single(),
                Some(loro::ID::new(a.id.peer, b.id.counter - 1))
            );
            assert_eq!(b.timestamp, a.timestamp);
            assert_eq!(u64::from(b.lamport), u64::from(a.lamport) + a.len as u64);
        }
        let last = parts.last().unwrap();
        assert_eq!(
            last.id.counter + i32::try_from(last.len).unwrap() - 1,
            big.counter
        );
        let next: Vec<_> = all
            .iter()
            .filter(|change| change.message.as_deref() == Some(meta(2).to_message().as_str()))
            .collect();
        assert_eq!(next.len(), 1, "a small commit stays one change");
        assert_ne!(next[0].message, last.message);
    }

    #[test]
    fn a_large_commit_is_one_record_per_entity_whichever_part_is_asked_for() {
        let mut doc = new_doc(1);
        let big = large_commit(&mut doc, 300, 1);
        let mut longer = project(1, "KEEL");
        longer.next_item_number = Some(500);
        doc.put_node_fields(&longer).unwrap();
        doc.set_description(node_id(10), &"w".repeat(10_000))
            .unwrap();
        let described = commit(&mut doc, 2);

        let all = records(&doc);
        let created = of_command(&all, "command_1");
        assert_eq!(created.len(), 301, "one record per entity");
        let mut entities: Vec<_> = created.iter().map(|r| r.entity).collect();
        entities.sort();
        entities.dedup();
        assert_eq!(entities.len(), 301, "no entity twice");
        assert!(created.iter().all(|r| !r.changes.is_empty()));
        let first_counter = created[0].change.counter;
        assert!(created.iter().all(|r| r.change == created[0].change));
        assert!(first_counter < big.counter, "named by the first part");
        let of_project = created
            .iter()
            .find(|r| r.entity == HistoryEntity::Node(node_id(1)))
            .unwrap();
        let counter = field(of_project, "next_item_number");
        assert_eq!((&counter.old, &counter.new), (&Value::Null, &json!(301)));

        // The same records from the commit's last operation, its first, and a middle one.
        for counter in [
            big.counter,
            first_counter,
            i32::midpoint(first_counter, big.counter),
        ] {
            let alone = doc
                .history_of(keel_store::ChangeId {
                    peer: created[0].change.peer,
                    counter,
                })
                .unwrap();
            assert_eq!(alone, created, "asked for operation {counter}");
        }

        // A long description is one record with its size, and a field written in an earlier
        // commit shows its old value.
        let text = of_command(&all, "command_2");
        let delta = field(
            text.iter()
                .find(|r| r.entity == HistoryEntity::Node(node_id(10)))
                .unwrap(),
            "description",
        )
        .delta
        .unwrap();
        assert_eq!((delta.added, delta.removed), (10_000, 0));
        let again = doc.history_of(described).unwrap();
        assert_eq!(again, text);
        let project_edit = text
            .iter()
            .find(|r| r.entity == HistoryEntity::Node(node_id(1)))
            .unwrap();
        assert_eq!(field(project_edit, "next_item_number").old, json!(301));
    }

    #[test]
    fn two_large_commits_in_a_row_stay_two() {
        let mut doc = new_doc(1);
        large_commit(&mut doc, 200, 1);
        for at in 0..200 {
            let mut edited = task(10 + at, at + 1);
            edited.title = format!("Edited {at}");
            doc.put_node_fields(&edited).unwrap();
        }
        commit(&mut doc, 2);
        let all = records(&doc);
        let second = of_command(&all, "command_2");
        assert_eq!(second.len(), 200);
        assert!(
            second
                .iter()
                .all(|r| field(r, "title").old == json!("A task"))
        );
        assert_eq!(of_command(&all, "command_1").len(), 201);
    }

    fn foreign(doc: &mut WorkspaceDoc, edit: ForeignEdit, message: Option<&str>) {
        let full = doc
            .export_updates_since(&keel_store::Version::empty())
            .unwrap();
        let blob = keel_store::test_support::foreign_update(&full, 0xF00D, edit, message).unwrap();
        doc.import(&blob).unwrap();
    }

    fn saved_view() -> keel_domain::SavedView {
        keel_domain::SavedView {
            id: id(0x20),
            name: "Open work".to_owned(),
            kind: keel_domain::ViewKind::List,
            scope: keel_domain::ViewScope::Workspace,
            filter: keel_domain::Filter::default(),
            sort: Vec::new(),
            group_by: None,
            columns: Vec::new(),
            rank: keel_domain::Rank::first(),
            audit: audit(),
            tombstone: None,
        }
    }

    #[test]
    fn a_saved_view_has_history_of_its_own_and_none_of_it_is_unplaced() {
        let mut doc = new_doc(1);
        let view = saved_view();
        doc.put_view(&view).unwrap();
        commit(&mut doc, 1);
        let renamed = keel_domain::SavedView {
            name: "Triage".to_owned(),
            ..view.clone()
        };
        doc.put_view(&renamed).unwrap();
        commit(&mut doc, 2);
        let deleted = keel_domain::SavedView {
            tombstone: Some(Tombstone::new(Timestamp::from_millis(9), id(0x10))),
            ..renamed
        };
        doc.put_view(&deleted).unwrap();
        commit(&mut doc, 3);

        let all = records(&doc);
        assert_eq!(unplaced(&all), []);
        let entity = HistoryEntity::View(view.id);
        let created = &of_command(&all, "command_1")[0];
        assert_eq!(created.entity, entity);
        assert_eq!(field(created, "name").old, Value::Null);
        assert_eq!(field(created, "name").new, json!("Open work"));
        assert_eq!(
            field(created, "scope").new,
            json!(r#"{"type":"workspace"}"#)
        );
        let rename = &of_command(&all, "command_2")[0];
        assert_eq!(rename.entity, entity);
        assert_eq!(field(rename, "name").old, json!("Open work"));
        assert_eq!(field(rename, "name").new, json!("Triage"));
        assert_eq!(rename.changes.len(), 1, "{:?}", rename.changes);
        let delete = &of_command(&all, "command_3")[0];
        assert_eq!(delete.entity, entity);
        assert_eq!(field(delete, "deleted").old, json!(false));
        assert_eq!(field(delete, "deleted").new, json!(true));
    }

    #[test]
    fn a_row_of_views_another_client_left_half_written_is_listed_under_its_view() {
        let mut doc = new_doc(1);
        let message = meta(900).to_message();
        foreign(&mut doc, ForeignEdit::HalfView(id(0x21)), Some(&message));
        let all = records(&doc);
        assert_eq!(unplaced(&all), []);
        let record = &of_command(&all, "command_900")[0];
        assert_eq!(record.entity, HistoryEntity::View(id(0x21)));
        assert_eq!(field(record, "name").new, json!("Half"));
    }

    fn unplaced(all: &[HistoryRecord]) -> Vec<HistoryRecord> {
        all.iter()
            .filter(|record| record.entity == HistoryEntity::Unplaced)
            .cloned()
            .collect()
    }

    #[test]
    fn a_change_history_cannot_place_is_listed_as_unplaced_and_the_rest_of_the_walk_goes_on() {
        let message = meta(900).to_message();
        for (edit, container, why) in [
            (
                ForeignEdit::UnknownRootMap,
                "mystery",
                "a root container history does not know",
            ),
            (
                ForeignEdit::MapInListUnderMeta,
                "Normal(Map",
                "a path step that is not a key",
            ),
            (
                ForeignEdit::BadRowKey,
                "Normal(Map",
                "the row key is not a person ID",
            ),
            (
                ForeignEdit::NonFiniteValue(node_id(2)),
                "Normal",
                "not finite",
            ),
        ] {
            let mut doc = seeded();
            let before = records(&doc);
            foreign(&mut doc, edit, Some(&message));
            let mut edited = task(2, 1);
            edited.title = "After the foreign change".to_owned();
            doc.put_node_fields(&edited).unwrap();
            commit(&mut doc, 3);

            let all = records(&doc);
            let found = unplaced(&all);
            assert_eq!(found.len(), 1, "{edit:?}");
            let record = &found[0];
            assert_eq!(record.command, "command_900");
            assert_eq!(record.author, id::<PersonId>(0x10));
            assert_eq!(record.attribution, Attribution::Commit);
            assert_eq!(record.change.peer, PeerId::new(0xF00D));
            let text = format!("{:?}", record.changes);
            assert!(text.contains(container), "{edit:?}: {text}");
            assert!(text.contains(why), "{edit:?}: {text}");
            // Everything before it is as it was, and a command after it is described.
            assert!(all.len() > before.len());
            assert_eq!(&all[..before.len()], &before[..]);
            assert_eq!(of_command(&all, "command_3").len(), 1);
        }
    }

    #[test]
    fn an_unknown_key_on_a_node_is_listed_as_a_field_of_the_node() {
        let mut doc = seeded();
        foreign(
            &mut doc,
            ForeignEdit::UnknownKey(node_id(2)),
            Some(&meta(900).to_message()),
        );
        let all = records(&doc);
        let record = &of_command(&all, "command_900")[0];
        assert_eq!(record.entity, HistoryEntity::Node(node_id(2)));
        assert_eq!(field(record, "mystery").new, json!(5));
        assert_eq!(unplaced(&all), []);
    }

    #[test]
    fn a_foreign_commit_with_unreadable_metadata_still_appears_attributed_to_nobody() {
        for message in [None, Some("not json")] {
            let mut doc = seeded();
            foreign(&mut doc, ForeignEdit::UnknownKey(node_id(2)), message);
            let all = records(&doc);
            let found: Vec<_> = all
                .iter()
                .filter(|r| r.change.peer == PeerId::new(0xF00D))
                .collect();
            assert_eq!(found.len(), 1, "{message:?}");
            assert_eq!(found[0].attribution, Attribution::Unknown);
            assert_eq!(found[0].author, SYSTEM_PERSON);
            assert_eq!(found[0].command, "unknown");
        }
    }

    /// A replica that holds only the first part of another replica's large commit describes the
    /// part it has, under the commit's identity; once the rest arrives it describes the whole
    /// commit, as the writer does.
    #[test]
    fn a_commit_whose_parts_arrive_in_two_blobs_is_described_by_what_is_there() {
        let mut base = seeded();
        let mut writer = fork(&mut base, 11);
        let mut reader = fork(&mut base, 12);
        let since = base.version().unwrap();
        for at in 0..300 {
            writer
                .create_node(&task(100 + at, 100 + at), Some(node_id(1)), Position::Last)
                .unwrap();
        }
        commit(&mut writer, 10);
        let everything = writer.export_updates_since(&since).unwrap();

        let raw = loro::LoroDoc::new();
        raw.import(
            &base
                .export_updates_since(&keel_store::Version::empty())
                .unwrap(),
        )
        .unwrap();
        raw.import(&everything).unwrap();
        let message = meta(10).to_message();
        let mut parts = Vec::new();
        raw.travel_change_ancestors(
            &raw.oplog_frontiers().iter().collect::<Vec<_>>(),
            &mut |change| {
                if change.message.as_deref() == Some(message.as_str()) {
                    parts.push(change);
                }
                std::ops::ControlFlow::Continue(())
            },
        )
        .unwrap();
        parts.reverse();
        assert!(parts.len() > 2, "{} parts", parts.len());
        let first = &parts[0];
        let first_only = raw
            .export(loro::ExportMode::updates_in_range(vec![loro::IdSpan::new(
                first.id.peer,
                first.id.counter,
                first.id.counter + i32::try_from(first.len).unwrap(),
            )]))
            .unwrap();

        reader.import(&first_only).unwrap();
        let partial = of_command(&records(&reader), "command_10");
        assert!(!partial.is_empty() && partial.len() < 300);
        assert!(partial.iter().all(|r| r.change.counter == first.id.counter));

        reader.import(&everything).unwrap();
        let whole = of_command(&records(&reader), "command_10");
        assert_eq!(whole.len(), 300);
        assert_eq!(whole, of_command(&records(&writer), "command_10"));
        assert!(whole.iter().all(|r| r.change == partial[0].change));
    }

    /// The reasons of the one unplaced record of the commit `command`.
    fn unplaced_of(all: &[HistoryRecord], command: &str) -> HistoryRecord {
        let found: Vec<_> = of_command(all, command)
            .into_iter()
            .filter(|record| record.entity == HistoryEntity::Unplaced)
            .collect();
        assert_eq!(found.len(), 1, "{found:?}");
        found[0].clone()
    }

    #[test]
    fn a_value_nested_far_deeper_than_keel_writes_is_unplaced_not_a_crash() {
        let mut doc = seeded();
        foreign(
            &mut doc,
            ForeignEdit::DeepValue(100_000),
            Some(&meta(900).to_message()),
        );
        let all = records(&doc);
        let record = unplaced_of(&all, "command_900");
        let text = format!("{:?}", record.changes);
        assert!(text.contains("nested deeper than"), "{text}");
        // A value just inside the limit is shown.
        let mut fine = seeded();
        foreign(
            &mut fine,
            ForeignEdit::DeepValue(keel_domain::MAX_HISTORY_VALUE_DEPTH - 1),
            Some(&meta(901).to_message()),
        );
        let shown = of_command(&records(&fine), "command_901");
        assert!(shown.iter().all(|r| r.entity != HistoryEntity::Unplaced));
        assert_eq!(field(&shown[0], "deep").old, Value::Null);
    }

    #[test]
    fn many_unplaceable_containers_make_a_bounded_record() {
        let mut doc = seeded();
        foreign(
            &mut doc,
            ForeignEdit::UnknownRootMaps(20_000),
            Some(&meta(900).to_message()),
        );
        let all = records(&doc);
        let record = unplaced_of(&all, "command_900");
        assert_eq!(record.changes.len(), 101, "100 containers and a count");
        let last = record.changes.last().unwrap();
        assert_eq!(last.field, "\u{2026}");
        assert_eq!(last.new, json!("19900 more containers were not examined"));
        // The same on every walk and on a replica.
        assert_eq!(records(&doc), all);
        let replica = WorkspaceDoc::from_snapshot(&doc.export_snapshot().unwrap()).unwrap();
        assert_eq!(records(&replica), all);
    }

    #[test]
    fn containers_nested_far_deeper_than_keel_writes_are_unplaced_without_quadratic_work() {
        let mut doc = seeded();
        foreign(
            &mut doc,
            ForeignEdit::DeepContainers(2_000),
            Some(&meta(900).to_message()),
        );
        let all = records(&doc);
        let record = unplaced_of(&all, "command_900");
        assert!(record.changes.len() <= 101);
        let text = format!("{:?}", record.changes);
        assert!(text.contains("nested deeper than"), "{text}");
    }

    fn timed<T>(work: impl FnOnce() -> T) -> (T, std::time::Duration) {
        let start = std::time::Instant::now();
        let found = work();
        (found, start.elapsed())
    }

    /// A document that took in a commit nesting `depth` containers, and one ordinary commit after.
    fn with_deep_update(depth: usize) -> WorkspaceDoc {
        let mut doc = seeded();
        foreign(
            &mut doc,
            ForeignEdit::DeepContainers(depth),
            Some(&meta(900).to_message()),
        );
        let mut edited = task(2, 1);
        edited.title = String::from("After the deep update");
        doc.put_node_fields(&edited).unwrap();
        commit(&mut doc, 3);
        doc
    }

    #[test]
    fn a_commit_acting_on_deeply_nested_containers_is_unplaced_in_time_linear_in_its_size() {
        // 20,000 and 80,000 deep: the library's diff of such a commit grows with the square of
        // the depth, so a walk that handed it to the diff would take 16 times as long.
        let small_doc = with_deep_update(20_000);
        let large_doc = with_deep_update(80_000);
        let (small, t_small) = timed(|| records(&small_doc));
        let (large, t_large) = timed(|| records(&large_doc));
        for found in [&small, &large] {
            let record = unplaced_of(found, "command_900");
            assert_eq!(record.changes.len(), 1);
            assert_eq!(
                record.changes[0].new,
                json!("it touches a container nested deeper than 8 containers")
            );
            // The commit after it is described as usual.
            assert_eq!(of_command(found, "command_3").len(), 1);
        }
        let floor = std::time::Duration::from_millis(500);
        assert!(
            t_large < 8 * t_small.max(floor),
            "20,000 deep took {t_small:?}, 80,000 deep took {t_large:?}"
        );
        assert!(t_large < std::time::Duration::from_secs(60), "{t_large:?}");
    }

    #[test]
    fn an_update_acting_on_deeply_nested_containers_leaves_what_comes_after_it_as_cheap() {
        let ordinary = |doc: &mut WorkspaceDoc| {
            for n in 10..60 {
                let mut edited = task(2, 1);
                edited.title = format!("Edit {n}");
                doc.put_node_fields(&edited).unwrap();
                commit(doc, n);
            }
        };
        let mut plain = seeded();
        ordinary(&mut plain);
        let (_, t_plain) = timed(|| records(&plain));

        let mut deep = seeded();
        foreign(
            &mut deep,
            ForeignEdit::DeepContainers(40_000),
            Some(&meta(900).to_message()),
        );
        ordinary(&mut deep);
        let (found, t_deep) = timed(|| records(&deep));
        assert_eq!(of_command(&found, "command_59").len(), 1);

        // A small import into the document that holds the deep update, then a walk again.
        let mut other = fork(&mut deep, 99);
        let mut edited = task(2, 1);
        edited.title = "From a replica".to_owned();
        other.put_node_fields(&edited).unwrap();
        commit(&mut other, 100);
        let blob = other
            .export_updates_since(&deep.version().unwrap())
            .unwrap();
        let (_, t_import) = timed(|| deep.import(&blob).unwrap());
        let (found, t_again) = timed(|| records(&deep));
        assert_eq!(of_command(&found, "command_100").len(), 1);

        // The deep commit costs its import into the walk's copy, not a diff: bounds that a
        // quadratic walk misses by orders of magnitude and a loaded machine does not reach.
        let slack = std::time::Duration::from_secs(10);
        assert!(
            t_deep < 20 * t_plain + slack,
            "{t_plain:?} against {t_deep:?}"
        );
        assert!(
            t_again < 20 * t_plain + slack,
            "{t_plain:?} against {t_again:?}"
        );
        assert!(t_import < slack, "{t_import:?}");
    }

    #[test]
    fn a_hundred_thousand_nested_containers_are_unplaced_without_a_diff() {
        let doc = with_deep_update(100_000);
        let found = records(&doc);
        assert_eq!(unplaced_of(&found, "command_900").changes.len(), 1);
        assert_eq!(of_command(&found, "command_3").len(), 1);
    }

    #[test]
    fn the_depths_the_walk_learns_are_the_depths_of_the_paths() {
        let mut doc = seeded();
        let mut edited = task(2, 1);
        edited.assignees.insert(id(0x10));
        edited
            .field_values
            .insert(id(0x77), json!({ "type": "text", "value": "x" }));
        doc.put_node_fields(&edited).unwrap();
        doc.set_description(node_id(2), "words").unwrap();
        doc.put_person(&Person {
            id: id(0x10),
            kind: PersonKind::Human,
            display_name: "Ada".to_owned(),
            email: None,
            audit: audit(),
            tombstone: None,
        })
        .unwrap();
        let ids = keel_domain::SeededIdSource::new(5);
        doc.put_workflow(&keel_domain::default_workflow_template(
            id(0x20),
            &ids,
            audit(),
        ))
        .unwrap();
        commit(&mut doc, 3);
        doc.move_node(node_id(2), None, Position::Last).unwrap();
        commit(&mut doc, 4);
        foreign(
            &mut doc,
            ForeignEdit::DeepContainers(40),
            Some(&meta(900).to_message()),
        );
        foreign(&mut doc, ForeignEdit::MapInListUnderMeta, None);
        let checked = doc.check_history_depths().unwrap();
        assert!(checked > 20, "{checked}");
    }

    #[test]
    fn a_value_is_cut_at_the_size_limit_in_bytes_not_characters() {
        let at = keel_domain::MAX_HISTORY_VALUE_SIZE - 1;
        // One node and the bytes of the string: exactly the limit is shown, one more is not.
        for (character, bytes_each) in [('x', 1), ('\u{e9}', 2), ('\u{20ac}', 3), ('\u{1f99c}', 4)]
        {
            let fits = at / bytes_each;
            for (count, shown) in [(fits, true), (fits + 1, false)] {
                let mut doc = seeded();
                foreign(
                    &mut doc,
                    ForeignEdit::LongString { character, count },
                    Some(&meta(900).to_message()),
                );
                let found = records(&doc);
                let record = &of_command(&found, "command_900")[0];
                let bytes = count * bytes_each;
                assert_eq!(
                    record.entity != HistoryEntity::Unplaced,
                    shown && bytes <= at,
                    "{count} of {character:?} ({bytes} bytes)"
                );
                if record.entity == HistoryEntity::Unplaced {
                    assert!(
                        format!("{:?}", record.changes).contains("a value larger than 65536"),
                        "{:?}",
                        record.changes
                    );
                }
            }
        }
    }

    #[test]
    fn the_unplaceable_containers_described_are_the_first_in_the_order_of_their_ids() {
        let mut doc = seeded();
        foreign(
            &mut doc,
            ForeignEdit::UnknownRootMaps(150),
            Some(&meta(900).to_message()),
        );
        let all = records(&doc);
        let record = unplaced_of(&all, "command_900");
        let mut expected: Vec<String> = (0..150)
            .map(|at| format!("cid:root-unknown{at}:Map"))
            .collect();
        expected.sort();
        expected.truncate(100);
        let mut described: Vec<String> = record
            .changes
            .iter()
            .filter(|change| change.field != "\u{2026}")
            .map(|change| {
                let name = change.field.split('"').nth(1).unwrap().to_owned();
                format!("cid:root-{name}:Map")
            })
            .collect();
        described.sort();
        assert_eq!(described, expected);
        assert_eq!(
            record.changes.last().unwrap().new,
            json!("50 more containers were not examined")
        );
    }

    trait Titles {
        fn get_node_title(&self, node: NodeId) -> String;
    }

    impl Titles for WorkspaceDoc {
        fn get_node_title(&self, node: NodeId) -> String {
            self.get_node(node).unwrap().unwrap().title
        }
    }
}
