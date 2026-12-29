//! The hierarchy: positions, moves, and how concurrent moves converge.

mod common;

mod tree {
    use keel_domain::{
        AttachmentRef, Node, NodeId, NodeKind, PersonId, Priority, Timestamp, Tombstone, TreeView,
        WorkspaceRead,
    };
    use keel_store::{Position, StoreError, WorkspaceDoc};

    use crate::common::{commit, fork, id, new_doc, node, node_id, project, sync, task};

    /// A project 1 with epics 2, 3, 4 and, under epic 2, a task 5.
    fn seeded() -> WorkspaceDoc {
        let mut doc = new_doc(1);
        doc.create_node(&project(1, "KEEL"), None, Position::Last)
            .unwrap();
        for n in 2..=4 {
            let epic = node(NodeKind::Epic, n, &format!("KEEL-{n}"), "An epic");
            doc.create_node(&epic, Some(node_id(1)), Position::Last)
                .unwrap();
        }
        doc.create_node(&task(5, 5), Some(node_id(2)), Position::Last)
            .unwrap();
        commit(&mut doc, 1);
        doc
    }

    fn children(doc: &WorkspaceDoc, parent: Option<u32>) -> Vec<NodeId> {
        let parent = parent.map(node_id);
        doc.nodes()
            .unwrap()
            .into_iter()
            .filter(|entry| entry.parent == parent)
            .map(|entry| entry.node.id)
            .collect()
    }

    fn assert_no_cycle(doc: &WorkspaceDoc) {
        let entries = doc.nodes().unwrap();
        for entry in &entries {
            let mut current = Some(entry.node.id);
            for _ in 0..=entries.len() {
                current = current.and_then(|node| doc.parent(node));
            }
            assert_eq!(current, None, "{} is on a parent loop", entry.node.id);
        }
    }

    #[test]
    fn concurrent_cycle_moves() {
        let mut base = seeded();
        let mut a = fork(&mut base, 11);
        let mut b = fork(&mut base, 12);

        a.move_node(node_id(2), Some(node_id(3)), Position::Last)
            .unwrap();
        commit(&mut a, 2);
        b.move_node(node_id(3), Some(node_id(2)), Position::Last)
            .unwrap();
        commit(&mut b, 3);
        sync(&mut a, &mut b);

        assert_eq!(a.canonical_export(), b.canonical_export());
        for doc in [&a, &b] {
            assert_no_cycle(doc);
            for epic in [2, 3] {
                assert!(
                    doc.get_node(node_id(epic)).unwrap().is_some(),
                    "epic {epic} is lost"
                );
            }
            let entries = doc.nodes().unwrap();
            assert_eq!(entries.len(), 5, "no node appears twice or disappears");
            let two_under_three = doc.parent(node_id(2)) == Some(node_id(3));
            let three_under_two = doc.parent(node_id(3)) == Some(node_id(2));
            assert!(
                two_under_three != three_under_two,
                "exactly one of the two moves takes effect"
            );
        }
    }

    #[test]
    fn concurrent_reparent_same_node() {
        let mut base = seeded();
        let mut a = fork(&mut base, 11);
        let mut b = fork(&mut base, 12);

        // A moves task 5 under epic 3 and renames it; B moves it under epic 4 and sets its
        // priority.
        a.move_node(node_id(5), Some(node_id(3)), Position::Last)
            .unwrap();
        let mut renamed = a.get_node(node_id(5)).unwrap().unwrap();
        renamed.title = "Renamed by A".to_owned();
        a.put_node_fields(&renamed).unwrap();
        commit(&mut a, 2);

        b.move_node(node_id(5), Some(node_id(4)), Position::Last)
            .unwrap();
        let mut urgent = b.get_node(node_id(5)).unwrap().unwrap();
        urgent.priority = Some(Priority::Urgent);
        b.put_node_fields(&urgent).unwrap();
        commit(&mut b, 3);
        sync(&mut a, &mut b);

        assert_eq!(a.canonical_export(), b.canonical_export());
        for doc in [&a, &b] {
            let entries = doc.nodes().unwrap();
            assert_eq!(
                entries.iter().filter(|e| e.node.id == node_id(5)).count(),
                1
            );
            let parents: Vec<Option<NodeId>> = entries
                .iter()
                .filter(|e| e.node.id == node_id(5))
                .map(|e| e.parent)
                .collect();
            assert!(
                parents == [Some(node_id(3))] || parents == [Some(node_id(4))],
                "the node ends under exactly one of the two parents: {parents:?}"
            );
            let merged: Node = doc.get_node(node_id(5)).unwrap().unwrap();
            assert_eq!(merged.title, "Renamed by A");
            assert_eq!(merged.priority, Some(Priority::Urgent));
        }
    }

    #[test]
    fn concurrent_inserts_into_one_gap_land_in_one_order() {
        let mut base = seeded();
        let mut a = fork(&mut base, 11);
        let mut b = fork(&mut base, 12);
        a.create_node(&task(6, 6), Some(node_id(1)), Position::First)
            .unwrap();
        commit(&mut a, 2);
        b.create_node(&task(7, 7), Some(node_id(1)), Position::First)
            .unwrap();
        commit(&mut b, 3);
        sync(&mut a, &mut b);

        assert_eq!(a.canonical_export(), b.canonical_export());
        let order = children(&a, Some(1));
        assert_eq!(order, children(&b, Some(1)));
        assert_eq!(order.len(), 5);
        assert!(
            order[..2] == [node_id(6), node_id(7)] || order[..2] == [node_id(7), node_id(6)],
            "the two inserted nodes come first, in either order: {:?}",
            &order[..2]
        );
        assert_eq!(&order[2..], [node_id(2), node_id(3), node_id(4)]);
    }

    #[test]
    fn positions_place_a_node_among_its_siblings() {
        let mut doc = seeded();
        assert_eq!(
            children(&doc, Some(1)),
            [node_id(2), node_id(3), node_id(4)]
        );

        doc.move_node(node_id(4), Some(node_id(1)), Position::First)
            .unwrap();
        assert_eq!(
            children(&doc, Some(1)),
            [node_id(4), node_id(2), node_id(3)]
        );

        doc.move_node(node_id(4), Some(node_id(1)), Position::After(node_id(2)))
            .unwrap();
        assert_eq!(
            children(&doc, Some(1)),
            [node_id(2), node_id(4), node_id(3)]
        );

        doc.move_node(node_id(3), Some(node_id(1)), Position::Before(node_id(2)))
            .unwrap();
        assert_eq!(
            children(&doc, Some(1)),
            [node_id(3), node_id(2), node_id(4)]
        );

        doc.move_node(node_id(3), Some(node_id(1)), Position::Last)
            .unwrap();
        assert_eq!(
            children(&doc, Some(1)),
            [node_id(2), node_id(4), node_id(3)]
        );

        // Across parents: task 5 leaves epic 2 and goes between epics 4 and 3 of project 1.
        doc.move_node(node_id(5), Some(node_id(1)), Position::After(node_id(4)))
            .unwrap();
        assert_eq!(
            children(&doc, Some(1)),
            [node_id(2), node_id(4), node_id(5), node_id(3)]
        );
        assert_eq!(children(&doc, Some(2)), []);
        let entries = doc.nodes().unwrap();
        let positions: Vec<usize> = entries
            .iter()
            .filter(|entry| entry.parent == Some(node_id(1)))
            .map(|entry| entry.position)
            .collect();
        assert_eq!(positions, [0, 1, 2, 3]);
    }

    #[test]
    fn nodes_come_in_outline_order() {
        let doc = seeded();
        let order: Vec<NodeId> = doc
            .nodes()
            .unwrap()
            .into_iter()
            .map(|e| e.node.id)
            .collect();
        assert_eq!(
            order,
            [1, 2, 5, 3, 4].map(node_id),
            "a node is followed by its subtree before its next sibling"
        );
    }

    #[test]
    fn a_move_into_the_nodes_own_subtree_is_refused_and_writes_nothing() {
        let mut doc = seeded();
        for (moved, under) in [(1, 2), (1, 5), (2, 5), (2, 2)] {
            let err = doc
                .move_node(node_id(moved), Some(node_id(under)), Position::Last)
                .unwrap_err();
            assert_eq!(
                err,
                StoreError::WouldCreateCycle {
                    node: node_id(moved),
                    parent: node_id(under)
                }
            );
        }
        assert_eq!(doc.commit(&crate::common::meta(2)).unwrap(), None);
    }

    #[test]
    fn bad_arguments_are_refused_and_write_nothing() {
        let mut doc = seeded();
        let before = doc.canonical_export();
        assert_eq!(
            doc.create_node(&task(5, 5), None, Position::Last)
                .unwrap_err(),
            StoreError::NodeExists(node_id(5))
        );
        assert_eq!(
            doc.create_node(&task(9, 9), Some(node_id(99)), Position::Last)
                .unwrap_err(),
            StoreError::UnknownNode(node_id(99))
        );
        assert_eq!(
            doc.move_node(node_id(99), None, Position::Last)
                .unwrap_err(),
            StoreError::UnknownNode(node_id(99))
        );
        // Epic 3 is a child of project 1, not of epic 2.
        assert_eq!(
            doc.move_node(node_id(5), Some(node_id(2)), Position::After(node_id(3)))
                .unwrap_err(),
            StoreError::BadAnchor { anchor: node_id(3) }
        );
        assert_eq!(
            doc.move_node(node_id(3), Some(node_id(1)), Position::After(node_id(3)))
                .unwrap_err(),
            StoreError::BadAnchor { anchor: node_id(3) }
        );
        let mut huge = task(9, 9);
        huge.field_values
            .insert(id(0x30), serde_json::json!(u64::MAX));
        assert!(matches!(
            doc.create_node(&huge, None, Position::Last).unwrap_err(),
            StoreError::Malformed { .. }
        ));
        assert_eq!(doc.commit(&crate::common::meta(2)).unwrap(), None);
        assert_eq!(doc.canonical_export(), before);
        assert!(doc.get_node(node_id(9)).unwrap().is_none());
    }

    #[test]
    fn a_deleted_node_keeps_its_place_and_its_children() {
        let mut doc = seeded();
        let tombstone = Tombstone::new(Timestamp::from_millis(5_000), id(0x10));
        doc.set_tombstone(node_id(2), &tombstone).unwrap();
        commit(&mut doc, 2);

        let epic = doc.get_node(node_id(2)).unwrap().unwrap();
        assert_eq!(epic.tombstone, Some(tombstone));
        assert_eq!(doc.parent(node_id(2)), Some(node_id(1)));
        assert_eq!(doc.parent(node_id(5)), Some(node_id(2)));
        assert_eq!(
            children(&doc, Some(1)),
            [node_id(2), node_id(3), node_id(4)]
        );

        // Writing the node's fields again does not bring it back.
        doc.put_node_fields(&epic).unwrap();
        assert!(
            doc.get_node(node_id(2))
                .unwrap()
                .unwrap()
                .tombstone
                .is_some()
        );
    }

    #[test]
    fn clearing_a_tombstone_restores_the_node_unchanged() {
        let mut doc = seeded();
        let before = doc.get_node(node_id(2)).unwrap().unwrap();
        let tombstone = Tombstone::new(Timestamp::from_millis(5_000), id(0x10));
        doc.set_tombstone(node_id(2), &tombstone).unwrap();
        commit(&mut doc, 2);
        assert!(
            doc.get_node(node_id(2))
                .unwrap()
                .unwrap()
                .tombstone
                .is_some()
        );

        doc.clear_tombstone(node_id(2)).unwrap();
        commit(&mut doc, 3);
        assert_eq!(doc.get_node(node_id(2)).unwrap().unwrap(), before);
        assert_eq!(doc.parent(node_id(5)), Some(node_id(2)));
        assert_eq!(
            children(&doc, Some(1)),
            [node_id(2), node_id(3), node_id(4)]
        );

        // Clearing a tombstone that is not set writes nothing.
        let export = doc.canonical_export();
        doc.clear_tombstone(node_id(2)).unwrap();
        assert_eq!(doc.commit(&crate::common::meta(4)).unwrap(), None);
        assert_eq!(doc.canonical_export(), export);

        // The restored node survives a round trip through a snapshot.
        let other = fork(&mut doc, 11);
        assert_eq!(other.get_node(node_id(2)).unwrap().unwrap(), before);
        assert_eq!(other.canonical_export(), doc.canonical_export());
    }

    #[test]
    fn a_restore_and_a_concurrent_edit_of_another_field_both_survive() {
        let mut base = seeded();
        base.set_tombstone(
            node_id(2),
            &Tombstone::new(Timestamp::from_millis(5_000), id(0x10)),
        )
        .unwrap();
        commit(&mut base, 2);
        let mut a = fork(&mut base, 11);
        let mut b = fork(&mut base, 12);

        a.clear_tombstone(node_id(2)).unwrap();
        commit(&mut a, 3);
        let mut renamed = b.get_node(node_id(2)).unwrap().unwrap();
        renamed.title = "Renamed".to_owned();
        b.put_node_fields(&renamed).unwrap();
        commit(&mut b, 4);
        sync(&mut a, &mut b);

        assert_eq!(a.canonical_export(), b.canonical_export());
        for doc in [&a, &b] {
            let epic = doc.get_node(node_id(2)).unwrap().unwrap();
            assert_eq!(epic.tombstone, None);
            assert_eq!(epic.title, "Renamed");
        }
    }

    #[test]
    fn clearing_the_tombstone_of_an_unknown_node_is_refused() {
        let mut doc = seeded();
        assert_eq!(
            doc.clear_tombstone(node_id(9)).unwrap_err(),
            StoreError::UnknownNode(node_id(9))
        );
    }

    #[test]
    fn a_child_moved_into_a_concurrently_deleted_parent_stays_there() {
        let mut base = seeded();
        let mut a = fork(&mut base, 11);
        let mut b = fork(&mut base, 12);
        a.set_tombstone(
            node_id(2),
            &Tombstone::new(Timestamp::from_millis(5_000), id(0x10)),
        )
        .unwrap();
        commit(&mut a, 2);
        // B moves a child into the epic that A deletes.
        b.move_node(node_id(4), Some(node_id(2)), Position::Last)
            .unwrap();
        commit(&mut b, 3);
        sync(&mut a, &mut b);

        assert_eq!(a.canonical_export(), b.canonical_export());
        for doc in [&a, &b] {
            assert!(
                doc.get_node(node_id(2))
                    .unwrap()
                    .unwrap()
                    .tombstone
                    .is_some()
            );
            assert_eq!(doc.parent(node_id(4)), Some(node_id(2)));
            assert!(
                doc.get_node(node_id(4))
                    .unwrap()
                    .unwrap()
                    .tombstone
                    .is_none()
            );
        }
    }

    #[test]
    fn children_lists_the_siblings_in_order_with_deleted_ones() {
        let mut doc = seeded();
        assert_eq!(
            doc.children(Some(node_id(1))).unwrap(),
            [2, 3, 4].map(node_id)
        );
        assert_eq!(doc.children(Some(node_id(2))).unwrap(), [node_id(5)]);
        assert_eq!(doc.children(Some(node_id(3))).unwrap(), []);
        assert_eq!(doc.children(None).unwrap(), [node_id(1)]);

        doc.set_tombstone(
            node_id(3),
            &Tombstone::new(Timestamp::from_millis(5_000), id(0x10)),
        )
        .unwrap();
        doc.move_node(node_id(4), Some(node_id(1)), Position::First)
            .unwrap();
        assert_eq!(
            doc.children(Some(node_id(1))).unwrap(),
            [4, 2, 3].map(node_id),
            "a deleted node keeps its place"
        );
        assert_eq!(
            doc.children(Some(node_id(99))).unwrap_err(),
            StoreError::UnknownNode(node_id(99))
        );
    }

    #[test]
    fn is_placed_says_whether_a_move_would_change_nothing() {
        let doc = seeded();
        let project = Some(node_id(1));
        // Epics 2, 3, 4 under project 1.
        for (node, position, placed) in [
            (2, Position::First, true),
            (2, Position::Before(node_id(3)), true),
            (2, Position::After(node_id(3)), false),
            (3, Position::After(node_id(2)), true),
            (3, Position::Last, false),
            (4, Position::Last, true),
            (4, Position::After(node_id(3)), true),
            (4, Position::First, false),
        ] {
            assert_eq!(
                doc.is_placed(node_id(node), project, position).unwrap(),
                placed,
                "{node} at {position:?}"
            );
        }
        // Another parent is never the place a node already holds.
        assert!(!doc.is_placed(node_id(5), project, Position::Last).unwrap());
        assert!(
            doc.is_placed(node_id(5), Some(node_id(2)), Position::Last)
                .unwrap()
        );
        assert_eq!(
            doc.is_placed(node_id(2), project, Position::After(node_id(2)))
                .unwrap_err(),
            StoreError::BadAnchor { anchor: node_id(2) }
        );
    }

    /// A reference to the content whose digest is the hex digit `digit`, repeated.
    fn attachment(digit: char, name: &str, added_at: i64) -> AttachmentRef {
        AttachmentRef::new(
            &digit.to_string().repeat(64),
            name,
            3,
            "text/plain",
            id::<PersonId>(0x10),
            Timestamp::from_millis(added_at),
        )
        .unwrap()
    }

    /// Makes node 5 hold `attachments`, as command `n`.
    fn attach(doc: &mut WorkspaceDoc, attachments: &[AttachmentRef], n: u32) {
        let mut node = doc.get_node(node_id(5)).unwrap().unwrap();
        node.attachments = attachments.to_vec();
        doc.put_node_fields(&node).unwrap();
        commit(doc, n);
    }

    fn attachments(doc: &WorkspaceDoc) -> Vec<AttachmentRef> {
        doc.get_node(node_id(5)).unwrap().unwrap().attachments
    }

    /// How many entries the list of node 5 stores, a repeated content counted each time.
    fn stored_entries(doc: &WorkspaceDoc) -> usize {
        fn find(value: &serde_json::Value) -> Option<usize> {
            match value {
                serde_json::Value::Object(map) => match map.get("attachments") {
                    Some(serde_json::Value::Array(list))
                        if map.get("title").is_some_and(|title| title == "A task") =>
                    {
                        Some(list.len())
                    }
                    _ => map.values().find_map(find),
                },
                serde_json::Value::Array(list) => list.iter().find_map(find),
                _ => None,
            }
        }
        find(&doc.canonical_export()).expect("the task is in the export")
    }

    #[test]
    fn concurrently_removed_attachments_stay_removed() {
        let mut base = seeded();
        let (first, second, third) = (
            attachment('a', "a.txt", 10),
            attachment('b', "b.txt", 20),
            attachment('c', "c.txt", 30),
        );
        attach(
            &mut base,
            &[first.clone(), second.clone(), third.clone()],
            2,
        );
        let mut a = fork(&mut base, 11);
        let mut b = fork(&mut base, 12);

        attach(&mut a, &[second.clone(), third.clone()], 3);
        attach(&mut b, &[first, third.clone()], 4);
        sync(&mut a, &mut b);

        for doc in [&a, &b] {
            assert_eq!(attachments(doc), std::slice::from_ref(&third));
            assert_eq!(stored_entries(doc), 1);
        }
    }

    #[test]
    fn a_content_added_concurrently_reads_as_the_earlier_entry() {
        let mut base = seeded();
        let later = attachment('a', "later.txt", 20);
        let earlier = attachment('a', "earlier.txt", 10);
        let mut a = fork(&mut base, 11);
        let mut b = fork(&mut base, 12);
        attach(&mut a, std::slice::from_ref(&later), 2);
        attach(&mut b, std::slice::from_ref(&earlier), 3);
        sync(&mut a, &mut b);

        assert_eq!(a.canonical_export(), b.canonical_export());
        for doc in [&a, &b] {
            assert_eq!(attachments(doc), std::slice::from_ref(&earlier));
            assert_eq!(stored_entries(doc), 2, "reading writes nothing");
        }

        // An edit of something else leaves the two entries alone.
        let mut renamed = a.get_node(node_id(5)).unwrap().unwrap();
        renamed.title = "A task".to_owned();
        renamed.priority = Some(Priority::Urgent);
        a.put_node_fields(&renamed).unwrap();
        commit(&mut a, 4);
        assert_eq!(stored_entries(&a), 2);

        // Another content is added after them, and removing this one removes both entries.
        let other = attachment('b', "other.txt", 30);
        attach(&mut a, &[earlier.clone(), other.clone()], 5);
        assert_eq!(stored_entries(&a), 3);
        attach(&mut a, std::slice::from_ref(&other), 6);
        assert_eq!(attachments(&a), std::slice::from_ref(&other));
        assert_eq!(stored_entries(&a), 1);
    }

    #[test]
    fn a_removed_content_can_be_put_back_with_another_name() {
        let mut doc = seeded();
        let old = attachment('a', "old.txt", 10);
        let kept = attachment('b', "kept.txt", 20);
        attach(&mut doc, &[old, kept.clone()], 2);
        let new = attachment('a', "new.txt", 30);
        attach(&mut doc, &[kept.clone(), new.clone()], 3);
        assert_eq!(attachments(&doc), [kept, new]);
        assert_eq!(stored_entries(&doc), 2);
    }
}
