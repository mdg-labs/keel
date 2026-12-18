//! The history of the commits a document holds that another version of it does not, and the
//! version bytes that name that other version.

mod common;

mod history_since {
    use keel_domain::{
        Client, HistoryEntity, HistoryRecord, PeerId, PeerInfo, Person, PersonKind, Timestamp,
        Tombstone, WorkspaceRead,
    };
    use keel_store::test_support::{ForeignEdit, foreign_update};
    use keel_store::{Position, Version, WorkspaceDoc};

    use crate::common::{audit, commit, fork, id, new_doc, node_id, project, sync, task};

    fn walked(doc: &WorkspaceDoc) -> Vec<HistoryRecord> {
        doc.history_walk()
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap()
    }

    /// The records in an order that does not depend on how the commits were visited.
    fn ordered(mut records: Vec<HistoryRecord>) -> Vec<HistoryRecord> {
        records.sort_by_key(|record| (record.change, record.entity));
        records
    }

    /// How many changes of `peer` the version holds.
    fn held(version: &Version, peer: u64) -> i32 {
        version
            .to_bytes()
            .as_chunks::<12>()
            .0
            .iter()
            .find_map(|entry| {
                (u64::from_be_bytes(entry[..8].try_into().unwrap()) == peer)
                    .then(|| i32::from_be_bytes(entry[8..].try_into().unwrap()))
            })
            .unwrap_or(0)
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
    fn version_bytes_turn_back_into_the_version() {
        let mut a = seeded();
        let mut b = fork(&mut a, 2);
        b.create_node(&task(3, 2), Some(node_id(1)), Position::Last)
            .unwrap();
        commit(&mut b, 3);
        sync(&mut a, &mut b);
        for version in [Version::empty(), a.version().unwrap()] {
            assert_eq!(Version::from_bytes(&version.to_bytes()), Some(version));
        }
        assert_eq!(a.version().unwrap().to_bytes().len() % 12, 0);
    }

    #[test]
    fn bytes_that_are_not_a_version_are_refused() {
        let doc = seeded();
        let good = doc.version().unwrap().to_bytes();
        assert!(Version::from_bytes(&good[..good.len() - 1]).is_none());
        assert!(Version::from_bytes(&[0]).is_none());
        // A count of 0 or less is not written.
        let mut zero = good.clone();
        let at = zero.len();
        zero[at - 4..].copy_from_slice(&0_i32.to_be_bytes());
        assert!(Version::from_bytes(&zero).is_none());
        let mut negative = good.clone();
        negative[at - 4..].copy_from_slice(&(-3_i32).to_be_bytes());
        assert!(Version::from_bytes(&negative).is_none());
        // Peers out of order, or twice.
        let mut twice = good.clone();
        twice.extend_from_slice(&good);
        assert!(Version::from_bytes(&twice).is_none());
        let mut two = Vec::new();
        for peer in [9_u64, 3] {
            two.extend_from_slice(&peer.to_be_bytes());
            two.extend_from_slice(&1_i32.to_be_bytes());
        }
        assert!(Version::from_bytes(&two).is_none());
    }

    #[test]
    fn versions_compare_by_the_changes_they_hold() {
        use std::cmp::Ordering::{Equal, Greater, Less};
        let mut a = seeded();
        let early = a.version().unwrap();
        let mut b = fork(&mut a, 2);
        a.create_node(&task(3, 2), Some(node_id(1)), Position::Last)
            .unwrap();
        commit(&mut a, 3);
        b.create_node(&task(4, 3), Some(node_id(1)), Position::Last)
            .unwrap();
        commit(&mut b, 4);
        let (mine, theirs) = (a.version().unwrap(), b.version().unwrap());
        assert_eq!(mine.compare(&early), Some(Greater));
        assert_eq!(early.compare(&mine), Some(Less));
        assert_eq!(mine.compare(&mine.clone()), Some(Equal));
        assert_eq!(mine.compare(&theirs), None);
        assert_eq!(mine.compare(&Version::empty()), Some(Greater));
    }

    #[test]
    fn the_records_since_a_version_are_those_of_the_commits_it_lacks() {
        let mut a = seeded();
        let since = a.version().unwrap();
        let mut b = fork(&mut a, 2);
        // Concurrent commits of both, on the same node and on different ones, then a merge.
        let mut edited = task(2, 1);
        edited.title = "From A".to_owned();
        a.put_node_fields(&edited).unwrap();
        a.set_description(node_id(2), "A's text").unwrap();
        commit(&mut a, 3);
        a.create_node(&task(5, 3), Some(node_id(1)), Position::Last)
            .unwrap();
        commit(&mut a, 4);
        edited.title = "From B".to_owned();
        b.put_node_fields(&edited).unwrap();
        b.move_node(node_id(2), Some(node_id(1)), Position::First)
            .unwrap();
        commit(&mut b, 5);
        sync(&mut a, &mut b);

        let found = a
            .history_since(&since)
            .unwrap()
            .expect("a version it holds");
        assert!(!found.peers_written);
        let all = walked(&a);
        let wanted: Vec<_> = all
            .into_iter()
            .filter(|record| record.change.counter >= held(&since, record.change.peer.get()))
            .collect();
        assert!(wanted.len() >= 3, "{}", wanted.len());
        assert_eq!(ordered(found.records), ordered(wanted));
        // Nothing since the document's own version.
        let none = a.history_since(&a.version().unwrap()).unwrap().unwrap();
        assert_eq!(none.records, Vec::new());
        // Everything since the empty version is the whole history.
        let every = a.history_since(&Version::empty()).unwrap().unwrap();
        assert_eq!(ordered(every.records), ordered(walked(&a)));
    }

    #[test]
    fn a_version_the_document_does_not_hold_has_no_history_since() {
        let mut a = seeded();
        let mut b = fork(&mut a, 2);
        b.create_node(&task(3, 2), Some(node_id(1)), Position::Last)
            .unwrap();
        commit(&mut b, 3);
        // `b` holds a change `a` lacks; `a` holds none that `b` lacks.
        assert!(a.history_since(&b.version().unwrap()).unwrap().is_none());
        a.create_node(&task(4, 3), Some(node_id(1)), Position::Last)
            .unwrap();
        commit(&mut a, 4);
        assert!(a.history_since(&b.version().unwrap()).unwrap().is_none());
        // A change of a peer the document has never heard of.
        let mut stranger = new_doc(99);
        stranger
            .create_node(&project(7, "ELSE"), None, Position::Last)
            .unwrap();
        commit(&mut stranger, 6);
        assert!(
            a.history_since(&stranger.version().unwrap())
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn a_version_inside_a_commit_has_no_history_since() {
        let mut doc = new_doc(1);
        let before = doc.version().unwrap();
        let mut keel = project(1, "KEEL");
        keel.next_item_number = Some(301);
        doc.create_node(&keel, None, Position::Last).unwrap();
        for at in 0..300 {
            doc.create_node(&task(10 + at, at + 1), Some(node_id(1)), Position::Last)
                .unwrap();
        }
        let big = commit(&mut doc, 1);
        let end = held(&doc.version().unwrap(), 1);
        let start = held(&before, 1);
        assert_eq!(end, big.counter + 1);

        let whole = doc
            .history_since(&before)
            .unwrap()
            .expect("a version it holds");
        assert_eq!(whole.records.len(), 301);

        let bytes_at = |counter: i32| {
            let mut bytes = 1_u64.to_be_bytes().to_vec();
            bytes.extend_from_slice(&counter.to_be_bytes());
            Version::from_bytes(&bytes).unwrap()
        };
        // Every place between the commit's first operation and its last is inside it.
        let mut refused = 0;
        for counter in (start + 1)..end {
            if doc.history_since(&bytes_at(counter)).unwrap().is_none() {
                refused += 1;
            }
        }
        assert_eq!(refused, end - start - 1);
    }

    #[test]
    fn a_commit_that_writes_the_peers_map_is_reported() {
        let mut a = seeded();
        let since = a.version().unwrap();
        a.put_peer(&PeerInfo {
            peer: PeerId::new(1),
            person: id(0x11),
            client: Client::Cli,
            device_label: "laptop".to_owned(),
            first_seen: Timestamp::from_millis(1),
        })
        .unwrap();
        commit(&mut a, 3);
        let found = a.history_since(&since).unwrap().unwrap();
        assert!(found.peers_written);
        assert!(
            found.records.is_empty(),
            "the peers map is left out of history"
        );

        let again = a.version().unwrap();
        a.create_node(&task(3, 2), Some(node_id(1)), Position::Last)
            .unwrap();
        commit(&mut a, 4);
        let found = a.history_since(&again).unwrap().unwrap();
        assert!(!found.peers_written);
        assert!(
            found
                .records
                .iter()
                .any(|record| record.entity == HistoryEntity::Node(node_id(3)))
        );
        assert_eq!(a.peers().unwrap().len(), 1);
    }

    /// Deletes and restores the node in one commit.
    fn set_and_clear_tombstone(doc: &mut WorkspaceDoc, node: u32, n: u32) {
        let tombstone = Tombstone::new(Timestamp::from_millis(i64::from(n)), id(0x11));
        doc.set_tombstone(node_id(node), &tombstone).unwrap();
        doc.clear_tombstone(node_id(node)).unwrap();
        commit(doc, n);
    }

    #[test]
    fn a_write_that_wins_against_a_concurrent_one_is_in_changed_though_no_record_names_it() {
        let mut a = seeded();
        set_and_clear_tombstone(&mut a, 2, 3);
        let mut b = fork(&mut a, 2);
        // Concurrently: B deletes the task, A deletes and restores it again with later writes.
        b.set_tombstone(
            node_id(2),
            &Tombstone::new(Timestamp::from_millis(9), id(0x11)),
        )
        .unwrap();
        commit(&mut b, 4);
        let since = b.version().unwrap();
        a.set_description(node_id(1), "later").unwrap();
        commit(&mut a, 5);
        set_and_clear_tombstone(&mut a, 2, 6);
        let blob = a.export_updates_since(&since).unwrap();
        b.import(&blob).unwrap();
        assert_eq!(b.get_node(node_id(2)).unwrap().unwrap().tombstone, None);

        let found = b.history_since(&since).unwrap().unwrap();
        assert!(
            found
                .records
                .iter()
                .all(|record| record.entity != HistoryEntity::Node(node_id(2))),
            "A's commit changes nothing about the task, taken on its own"
        );
        assert!(found.changed.contains(&HistoryEntity::Node(node_id(2))));
        assert!(found.changed.contains(&HistoryEntity::Node(node_id(1))));
    }

    #[test]
    fn changed_names_what_the_commits_changed_and_nothing_else() {
        let mut a = seeded();
        let since = a.version().unwrap();
        a.create_node(&task(3, 2), Some(node_id(1)), Position::Last)
            .unwrap();
        commit(&mut a, 3);
        let found = a.history_since(&since).unwrap().unwrap();
        assert!(
            found
                .records
                .iter()
                .any(|record| record.entity == HistoryEntity::Node(node_id(3)))
        );
        assert_eq!(
            found.changed,
            [HistoryEntity::Node(node_id(3))],
            "only the task the commit made"
        );
        let none = a.history_since(&a.version().unwrap()).unwrap().unwrap();
        assert_eq!(none.changed, Vec::<HistoryEntity>::new());
    }

    #[test]
    fn commits_that_take_a_container_out_of_the_document_have_no_history_since() {
        let mut a = new_doc(1);
        let full = a.export_updates_since(&Version::empty()).unwrap();
        let view = id(5);
        let first = foreign_update(&full, 0xF00D_0001, ForeignEdit::HalfView(view), None).unwrap();
        a.import(&first).unwrap();
        let since = a.version().unwrap();
        // A first row exists; a second peer writes a row of its own under the same key.
        assert!(a.history_since(&Version::empty()).unwrap().is_some());
        let full = a.export_updates_since(&Version::empty()).unwrap();
        let second = foreign_update(&full, 0xF00D_0002, ForeignEdit::HalfView(view), None).unwrap();
        a.import(&second).unwrap();
        assert!(
            a.history_since(&since).unwrap().is_none(),
            "the commit of the first row is placed by where its container is now"
        );
        // From before both, every commit is described anew.
        assert!(a.history_since(&Version::empty()).unwrap().is_some());
    }

    #[test]
    fn a_node_the_commits_give_another_id_has_no_history_since() {
        let mut a = seeded();
        let since = a.version().unwrap();
        let full = a.export_updates_since(&Version::empty()).unwrap();
        let edit = ForeignEdit::SetNodeId {
            node: node_id(2),
            to: node_id(9),
        };
        a.import(&foreign_update(&full, 0xF00D_0001, edit, None).unwrap())
            .unwrap();
        assert!(
            a.history_since(&since).unwrap().is_none(),
            "the commits that wrote the node are placed by the ID it holds now"
        );
        // From before the node existed, every commit is placed by the ID it holds now.
        assert!(a.history_since(&Version::empty()).unwrap().is_some());
    }

    #[test]
    fn a_node_the_commits_create_may_set_its_id_after_since() {
        let mut a = seeded();
        let since = a.version().unwrap();
        a.create_node(&task(3, 2), Some(node_id(1)), Position::Last)
            .unwrap();
        commit(&mut a, 3);
        // A peer that is not part of the workspace sets nothing but the ID of a node made after
        // `since`, which no row of the index holds yet.
        let full = a.export_updates_since(&Version::empty()).unwrap();
        let edit = ForeignEdit::SetNodeId {
            node: node_id(3),
            to: node_id(9),
        };
        a.import(&foreign_update(&full, 0xF00D_0001, edit, None).unwrap())
            .unwrap();
        let found = a.history_since(&since).unwrap().expect("a node of its own");
        assert_eq!(found.changed, [HistoryEntity::Node(node_id(9))]);
    }

    #[test]
    fn a_node_the_commits_bring_back_into_the_tree_has_no_history_since() {
        let mut a = seeded();
        let full = a.export_updates_since(&Version::empty()).unwrap();
        // Two peers that are not part of the workspace act on the same document: one removes the
        // task from the tree, the other moves it, and the move is the later operation.
        let removed = foreign_update(
            &full,
            0xF00D_0001,
            ForeignEdit::RemoveNode(node_id(2)),
            None,
        )
        .unwrap();
        let moved = foreign_update(
            &full,
            0xF00D_0002,
            ForeignEdit::MoveNodeToTop(node_id(2)),
            None,
        )
        .unwrap();
        a.import(&removed).unwrap();
        let since = a.version().unwrap();
        a.import(&moved).unwrap();
        assert!(
            a.history_since(&since).unwrap().is_none(),
            "the records written while the node was out of the tree belong to it again"
        );
    }

    #[test]
    fn a_node_the_commits_remove_from_the_tree_is_reported_as_unplaced() {
        let mut a = seeded();
        let since = a.version().unwrap();
        let full = a.export_updates_since(&Version::empty()).unwrap();
        let removed = foreign_update(
            &full,
            0xF00D_0001,
            ForeignEdit::RemoveNode(node_id(2)),
            None,
        )
        .unwrap();
        a.import(&removed).unwrap();
        let found = a
            .history_since(&since)
            .unwrap()
            .expect("placed as unplaced");
        assert!(
            found
                .records
                .iter()
                .any(|record| record.entity == HistoryEntity::Unplaced),
            "a catch-up cannot write what says nothing of its rows, so it rebuilds"
        );
    }

    #[test]
    fn a_row_two_replicas_create_under_one_key_stays_one_container() {
        let mut a = seeded();
        let since = a.version().unwrap();
        let mut b = fork(&mut a, 2);
        // Two processes that make the same person (an agent identity both create on first use).
        let agent = Person {
            id: id(0x30),
            kind: PersonKind::Agent,
            display_name: "Agent".to_owned(),
            email: None,
            audit: audit(),
            tombstone: None,
        };
        a.put_person(&agent).unwrap();
        commit(&mut a, 3);
        b.put_person(&agent).unwrap();
        commit(&mut b, 4);
        sync(&mut a, &mut b);
        for doc in [&a, &b] {
            let found = doc
                .history_since(&since)
                .unwrap()
                .expect("no container left");
            assert!(
                found
                    .records
                    .iter()
                    .all(|record| record.entity != HistoryEntity::Unplaced)
            );
            assert!(found.changed.contains(&HistoryEntity::Person(agent.id)));
        }
    }
}
