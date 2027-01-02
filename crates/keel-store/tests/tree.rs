//! The hierarchy: positions, moves, and how concurrent moves converge.

mod common;

mod tree {
    use keel_domain::{
        AttachmentRef, FieldId, HistoryEntity, HistoryRecord, MAX_HISTORY_VALUE_DEPTH,
        MAX_HISTORY_VALUE_SIZE, Node, NodeId, NodeKind, PersonId, Priority, Timestamp, Tombstone,
        TreeView, WorkspaceRead,
    };
    use keel_store::{ChangeId, Position, StoreError, Version, WorkspaceDoc};

    use crate::common::{commit, fork, id, meta, new_doc, node, node_id, project, sync, task};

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

    /// A value of `levels` levels of lists and objects, the value itself being one.
    fn nested(levels: usize) -> serde_json::Value {
        (1..levels).fold(serde_json::json!(1), |value, level| {
            if level % 2 == 0 {
                serde_json::json!([value])
            } else {
                serde_json::json!({ "in": value })
            }
        })
    }

    /// The refusal of a field value that nests one level deeper than it is read.
    fn too_deep(node: u32) -> StoreError {
        StoreError::Malformed {
            entity: "node",
            id: node_id(node).to_string(),
            reason: format!("fields: a value nested deeper than {MAX_HISTORY_VALUE_DEPTH} levels"),
        }
    }

    #[test]
    fn a_node_with_a_field_value_deeper_than_it_is_read_is_not_created() {
        let mut doc = seeded();
        let before = doc.canonical_export();
        let mut deep = task(9, 9);
        deep.field_values
            .insert(id(0x30), nested(MAX_HISTORY_VALUE_DEPTH + 1));

        assert_eq!(
            doc.create_node(&deep, Some(node_id(2)), Position::Last),
            Err(too_deep(9))
        );

        assert_eq!(doc.commit(&crate::common::meta(2)).unwrap(), None);
        assert_eq!(doc.canonical_export(), before);
        assert!(doc.get_node(node_id(9)).unwrap().is_none());
    }

    #[test]
    fn a_field_value_deeper_than_it_is_read_writes_no_field_of_its_node() {
        let mut doc = seeded();
        let before = doc.canonical_export();
        // The title would be written ahead of the value if the value were not judged first.
        let mut epic = doc.get_node(node_id(2)).unwrap().unwrap();
        epic.title = "Renamed".to_owned();
        epic.field_values
            .insert(id(0x30), nested(MAX_HISTORY_VALUE_DEPTH + 1));

        assert_eq!(doc.put_node_fields(&epic), Err(too_deep(2)));

        assert_eq!(doc.commit(&crate::common::meta(2)).unwrap(), None);
        assert_eq!(doc.canonical_export(), before);
    }

    #[test]
    fn a_field_value_as_deep_as_it_is_read_is_stored_and_read_back() {
        let mut doc = seeded();
        let mut deep = task(9, 9);
        deep.field_values
            .insert(id(0x30), nested(MAX_HISTORY_VALUE_DEPTH));

        doc.create_node(&deep, Some(node_id(2)), Position::Last)
            .unwrap();
        commit(&mut doc, 2);

        let read = doc.get_node(node_id(9)).unwrap().unwrap();
        assert_eq!(read.field_values, deep.field_values);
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

    // ---- the enabled fields of a project ---------------------------------------------------

    fn field_id(n: u32) -> FieldId {
        id(0x30 + n)
    }

    fn fields(numbers: &[u32]) -> Vec<FieldId> {
        numbers.iter().map(|n| field_id(*n)).collect()
    }

    fn enabled(doc: &WorkspaceDoc) -> Vec<FieldId> {
        doc.get_node(node_id(1)).unwrap().unwrap().enabled_fields
    }

    /// Writes the project with these enabled fields, as command `n`.
    fn set_enabled(doc: &mut WorkspaceDoc, n: u32, numbers: &[u32]) {
        let mut keel = doc.get_node(node_id(1)).unwrap().unwrap();
        keel.enabled_fields = fields(numbers);
        doc.put_node_fields(&keel).unwrap();
        commit(doc, n);
    }

    fn meta_of(doc: &WorkspaceDoc, n: u32) -> serde_json::Value {
        let export = doc.canonical_export();
        export["tree"]
            .as_array()
            .unwrap()
            .iter()
            .chain(export["tree"][0]["children"].as_array().unwrap())
            .map(|node| node["meta"].clone())
            .find(|meta| meta["id"] == serde_json::json!(node_id(n)))
            .unwrap()
    }

    /// `doc` after `write` was done to the metadata map of the project by another client, or by
    /// a build of another version.
    fn written_elsewhere(doc: &mut WorkspaceDoc, write: impl FnOnce(&loro::LoroMap)) {
        written_by(doc, 99, write);
    }

    /// The same, by the client with this peer ID. Each write is a commit of its own.
    fn written_by(doc: &mut WorkspaceDoc, peer: u64, write: impl FnOnce(&loro::LoroMap)) {
        let other = loro::LoroDoc::new();
        other.import(&doc.export_snapshot().unwrap()).unwrap();
        other.set_peer_id(peer).unwrap();
        let before = other.oplog_vv();
        let tree = other.get_tree("tree");
        let project = tree.roots()[0];
        write(&tree.get_meta(project).unwrap());
        // Without a message of its own, the library keeps a peer's commits together as one.
        other.set_next_commit_message(&format!("{:?}", other.oplog_frontiers()));
        other.commit();
        let update = other.export(loro::ExportMode::updates(&before)).unwrap();
        doc.import(&update).unwrap();
    }

    /// The write of a build of schema version 5 or below: the whole list.
    fn listed_elsewhere(doc: &mut WorkspaceDoc, numbers: &[u32]) {
        let list: Vec<String> = fields(numbers).iter().map(ToString::to_string).collect();
        written_elsewhere(doc, |meta| {
            meta.insert("field_ids", loro::LoroValue::from(list))
                .unwrap();
        });
    }

    #[test]
    fn enabled_fields_read_in_the_order_they_were_written() {
        let mut doc = seeded();
        assert!(meta_of(&doc, 1).get("field_states").is_none());

        set_enabled(&mut doc, 2, &[4, 0, 2]);
        assert_eq!(enabled(&doc), fields(&[4, 0, 2]));
        set_enabled(&mut doc, 3, &[4, 0, 2, 1]);
        assert_eq!(enabled(&doc), fields(&[4, 0, 2, 1]));
        // Another order of the same fields, and one of them taken out.
        set_enabled(&mut doc, 4, &[1, 2, 4]);
        assert_eq!(enabled(&doc), fields(&[1, 2, 4]));
        // A field named twice counts once.
        set_enabled(&mut doc, 5, &[1, 2, 4, 2, 3, 3]);
        assert_eq!(enabled(&doc), fields(&[1, 2, 4, 3]));
        set_enabled(&mut doc, 6, &[]);
        assert_eq!(enabled(&doc), fields(&[]));
        // A disabled field keeps an entry, and nothing is written for a list that reads so.
        let states = &meta_of(&doc, 1)["field_states"];
        assert_eq!(states.as_object().unwrap().len(), 5);
        assert!(
            states
                .as_object()
                .unwrap()
                .values()
                .all(|state| state == false)
        );
        assert!(meta_of(&doc, 1).get("field_ids").is_none());

        // Items have no map of them.
        let epic = doc.get_node(node_id(2)).unwrap().unwrap();
        doc.put_node_fields(&epic).unwrap();
        assert_eq!(doc.commit(&meta(7)).unwrap(), None);
        assert!(meta_of(&doc, 2).get("field_states").is_none());
    }

    #[test]
    fn fields_that_two_replicas_enable_or_disable_at_once_are_merged() {
        // From no enabled field, and from two.
        for before in [&[][..], &[0, 1][..]] {
            let mut base = seeded();
            if !before.is_empty() {
                set_enabled(&mut base, 2, before);
            }
            let mut a = fork(&mut base, 11);
            let mut b = fork(&mut base, 12);
            set_enabled(&mut a, 3, &[before, &[5, 2]].concat());
            set_enabled(&mut b, 4, &[before, &[3]].concat());
            sync(&mut a, &mut b);

            assert_eq!(a.canonical_export(), b.canonical_export());
            // The ones enabled before, then the new ones by rank and, for one rank, by ID.
            assert_eq!(enabled(&a), fields(&[before, &[3, 5, 2]].concat()));
            assert_eq!(enabled(&a), enabled(&b));
        }

        // Each takes another field out.
        let mut base = seeded();
        set_enabled(&mut base, 2, &[0, 1, 2]);
        let mut a = fork(&mut base, 11);
        let mut b = fork(&mut base, 12);
        set_enabled(&mut a, 3, &[1, 2]);
        set_enabled(&mut b, 4, &[0, 2]);
        sync(&mut a, &mut b);
        assert_eq!(a.canonical_export(), b.canonical_export());
        assert_eq!(enabled(&a), fields(&[2]));
    }

    #[test]
    fn one_field_that_two_replicas_change_at_once_keeps_one_write_whole() {
        // A replica that finds the field as it wants it writes nothing, so the other's change
        // stands.
        let mut base = seeded();
        set_enabled(&mut base, 2, &[0]);
        let mut a = fork(&mut base, 11);
        let mut b = fork(&mut base, 12);
        let keel = a.get_node(node_id(1)).unwrap().unwrap();
        a.put_node_fields(&keel).unwrap();
        assert_eq!(a.commit(&meta(3)).unwrap(), None);
        set_enabled(&mut b, 4, &[]);
        sync(&mut a, &mut b);
        assert_eq!((enabled(&a), enabled(&b)), (fields(&[]), fields(&[])));

        // Both write the field's entry: the write with the higher Lamport time wins, whether
        // that is the replica that leaves the field enabled or the one that leaves it disabled,
        // and whichever peer ID it has.
        for (again_peer, once_peer) in [(11, 12), (12, 11)] {
            let mut base = seeded();
            set_enabled(&mut base, 2, &[0]);
            let mut again = fork(&mut base, again_peer);
            let mut once = fork(&mut base, once_peer);
            set_enabled(&mut again, 3, &[]);
            set_enabled(&mut again, 4, &[0]);
            set_enabled(&mut once, 5, &[]);
            sync(&mut again, &mut once);
            assert_eq!(again.canonical_export(), once.canonical_export());
            assert_eq!(enabled(&again), fields(&[0]));

            let mut base = seeded();
            set_enabled(&mut base, 2, &[0]);
            let mut again = fork(&mut base, again_peer);
            let mut once = fork(&mut base, once_peer);
            set_enabled(&mut again, 3, &[]);
            set_enabled(&mut again, 4, &[0]);
            // Other work first, so that its removal is the later write.
            for n in 5..=8 {
                set_enabled(&mut once, n, &[0, n]);
            }
            set_enabled(&mut once, 9, &[5, 6, 7, 8]);
            sync(&mut again, &mut once);
            assert_eq!(again.canonical_export(), once.canonical_export());
            assert_eq!(enabled(&again), fields(&[5, 6, 7, 8]));
        }
    }

    #[test]
    fn a_list_written_by_an_older_build_counts_for_the_fields_without_an_entry() {
        let mut doc = seeded();
        listed_elsewhere(&mut doc, &[2, 0]);
        assert_eq!(enabled(&doc), fields(&[2, 0]));
        // A change of this build writes the field it changes and leaves the list as it is.
        set_enabled(&mut doc, 2, &[0, 4]);
        assert_eq!(enabled(&doc), fields(&[0, 4]));
        let held = meta_of(&doc, 1);
        assert_eq!(
            held["field_ids"],
            serde_json::json!([field_id(2), field_id(0)])
        );
        assert_eq!(held["field_states"].as_object().unwrap().len(), 2);

        // The older build, which knows of neither change, enables two fields: the one nobody
        // has decided since counts, the one that was disabled stays so.
        listed_elsewhere(&mut doc, &[2, 0, 1]);
        assert_eq!(enabled(&doc), fields(&[0, 1, 4]));
        // It takes out one nobody has decided, which goes, and one that has an entry, which
        // stays.
        listed_elsewhere(&mut doc, &[]);
        assert_eq!(enabled(&doc), fields(&[4]));
        // A list that names a field twice reads it once.
        listed_elsewhere(&mut doc, &[3, 1, 3]);
        assert_eq!(enabled(&doc), fields(&[3, 1, 4]));
    }

    /// What another client does to the project's metadata map.
    type Write = Box<dyn FnOnce(&loro::LoroMap)>;

    /// The fields these records say were enabled (`true`) or disabled (`false`), in the order
    /// of the records and, within one, of the fields.
    fn told(records: &[HistoryRecord]) -> Vec<(FieldId, bool)> {
        records
            .iter()
            .flat_map(|record| &record.changes)
            .filter_map(|change| {
                let field = change.field.strip_prefix("field_ids.")?;
                let enabled = change.new == serde_json::json!(true);
                let was = if enabled {
                    serde_json::Value::Null
                } else {
                    serde_json::json!(true)
                };
                assert_eq!(change.old, was, "{change:?}");
                Some((field.parse().unwrap(), enabled))
            })
            .collect()
    }

    fn told_since(doc: &WorkspaceDoc, since: &Version) -> Vec<(FieldId, bool)> {
        told(&doc.history_since(since).unwrap().unwrap().records)
    }

    fn state_entry(meta: &loro::LoroMap, field: u32, value: impl Into<loro::LoroValue>) {
        meta.ensure_mergeable_map("field_states")
            .unwrap()
            .insert(&field_id(field).to_string(), value)
            .unwrap();
    }

    fn list_value(numbers: &[u32]) -> loro::LoroValue {
        let list: Vec<String> = fields(numbers).iter().map(ToString::to_string).collect();
        loro::LoroValue::from(list)
    }

    /// Imported commits can write any entry over any state. The list `field_ids` names the
    /// fields `0` and `1` before each of the commits below.
    #[test]
    fn history_judges_an_imported_entry_by_what_held_before_its_commit() {
        type Case = (&'static str, Vec<Write>, Vec<(FieldId, bool)>);
        let cases: Vec<Case> = vec![
            (
                "a first entry that states what held",
                vec![Box::new(|meta: &loro::LoroMap| {
                    state_entry(meta, 0, "80");
                    state_entry(meta, 2, false);
                })],
                vec![],
            ),
            (
                "a first entry that changes it",
                vec![Box::new(|meta: &loro::LoroMap| {
                    state_entry(meta, 1, false);
                    state_entry(meta, 3, "80");
                })],
                vec![(field_id(1), false), (field_id(3), true)],
            ),
            (
                "a new rank over the rank of an enabled field",
                vec![
                    Box::new(|meta: &loro::LoroMap| state_entry(meta, 1, "80")),
                    Box::new(|meta: &loro::LoroMap| state_entry(meta, 1, "c0")),
                ],
                vec![],
            ),
            (
                "entries and the list in one commit, each entry stating what held before it",
                vec![Box::new(|meta: &loro::LoroMap| {
                    meta.insert("field_ids", list_value(&[1, 4])).unwrap();
                    state_entry(meta, 0, "80");
                    state_entry(meta, 4, false);
                })],
                vec![],
            ),
            (
                "entries and the list in one commit, each entry changing what held before it",
                vec![Box::new(|meta: &loro::LoroMap| {
                    meta.insert("field_ids", list_value(&[1, 4])).unwrap();
                    state_entry(meta, 0, false);
                    state_entry(meta, 4, "80");
                })],
                vec![(field_id(0), false), (field_id(4), true)],
            ),
            (
                "the entry of a listed field removed while it was enabled",
                vec![
                    Box::new(|meta: &loro::LoroMap| state_entry(meta, 0, "80")),
                    Box::new(|meta: &loro::LoroMap| {
                        let states = meta.ensure_mergeable_map("field_states").unwrap();
                        states.delete(&field_id(0).to_string()).unwrap();
                    }),
                ],
                vec![],
            ),
            (
                "the entry of a listed field removed while it was disabled",
                vec![
                    Box::new(|meta: &loro::LoroMap| state_entry(meta, 0, false)),
                    Box::new(|meta: &loro::LoroMap| {
                        let states = meta.ensure_mergeable_map("field_states").unwrap();
                        states.delete(&field_id(0).to_string()).unwrap();
                    }),
                ],
                vec![(field_id(0), true)],
            ),
        ];
        for (what, mut writes, expected) in cases {
            let mut doc = seeded();
            listed_elsewhere(&mut doc, &[0, 1]);
            let last = writes.pop().unwrap();
            for write in writes {
                written_elsewhere(&mut doc, write);
            }
            let since = doc.version().unwrap();
            written_elsewhere(&mut doc, last);
            assert_eq!(told_since(&doc, &since), expected, "{what}");
        }
    }

    #[test]
    fn history_of_a_commit_that_creates_a_node_starts_from_no_list() {
        let mut doc = seeded();
        let other = loro::LoroDoc::new();
        other.import(&doc.export_snapshot().unwrap()).unwrap();
        other.set_peer_id(99).unwrap();
        let before = other.oplog_vv();
        let tree = other.get_tree("tree");
        let meta = tree.get_meta(tree.create(None).unwrap()).unwrap();
        meta.insert("id", node_id(40).to_string()).unwrap();
        meta.insert("field_ids", list_value(&[0])).unwrap();
        state_entry(&meta, 0, "80");
        other.commit();
        let update = other.export(loro::ExportMode::updates(&before)).unwrap();
        let since = doc.version().unwrap();
        doc.import(&update).unwrap();
        assert_eq!(told_since(&doc, &since), [(field_id(0), true)]);
    }

    /// The list a commit is judged by is the one it saw, not the one the document holds when
    /// its history is derived: an older build may have written the list since, or beside it.
    #[test]
    fn history_judges_an_entry_by_the_list_as_its_commit_saw_it() {
        for concurrent in [false, true] {
            let mut doc = seeded();
            listed_elsewhere(&mut doc, &[0]);
            let mut older = fork(&mut doc, 12);
            let since = doc.version().unwrap();
            written_elsewhere(&mut doc, |meta| {
                state_entry(meta, 0, "80");
                state_entry(meta, 2, false);
            });
            let commit = doc.history_since(&since).unwrap().unwrap().records[0].change;
            if concurrent {
                written_by(&mut older, 98, |meta| {
                    meta.insert("field_ids", list_value(&[2])).unwrap();
                });
                sync(&mut doc, &mut older);
            } else {
                listed_elsewhere(&mut doc, &[2]);
            }

            let walked: Vec<HistoryRecord> = doc
                .history_walk()
                .unwrap()
                .collect::<Result<_, _>>()
                .unwrap();
            assert_eq!(told(&walked), [], "concurrent: {concurrent}");
            let alone = doc
                .history_of(ChangeId {
                    peer: commit.peer,
                    counter: commit.counter,
                })
                .unwrap();
            assert_eq!(told(&alone), [], "concurrent: {concurrent}");
            assert_eq!(told_since(&doc, &since), [], "concurrent: {concurrent}");
        }
    }

    /// Every record of the document, derived in one walk.
    fn walked(doc: &WorkspaceDoc) -> Vec<HistoryRecord> {
        doc.history_walk()
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    }

    fn alone(doc: &WorkspaceDoc, record: &HistoryRecord) -> Vec<HistoryRecord> {
        doc.history_of(ChangeId {
            peer: record.change.peer,
            counter: record.change.counter,
        })
        .unwrap()
    }

    /// The reasons of the unplaced changes that name the list `field_ids`.
    fn not_compared(records: &[HistoryRecord]) -> Vec<String> {
        records
            .iter()
            .filter(|record| record.entity == HistoryEntity::Unplaced)
            .flat_map(|record| &record.changes)
            .map(|change| change.new.to_string())
            .filter(|reason| reason.contains("the list field_ids"))
            .collect()
    }

    /// History reads the list `field_ids` for commits that need not hold it, so only as far as a
    /// value history describes. Reading the project has no such limit.
    #[test]
    fn history_compares_an_entry_with_a_list_up_to_the_size_of_a_history_value() {
        // The list itself, then one node and 36 bytes for each ID.
        let longest = u32::try_from((MAX_HISTORY_VALUE_SIZE - 1) / 37).unwrap();
        for (length, compared) in [(longest, true), (longest + 1, false)] {
            let mut doc = seeded();
            let numbers: Vec<u32> = (0..length).collect();
            listed_elsewhere(&mut doc, &numbers);
            let since = doc.version().unwrap();
            written_elsewhere(&mut doc, |meta| state_entry(meta, 0, false));

            let records = doc.history_since(&since).unwrap().unwrap().records;
            assert_eq!(alone(&doc, &records[0]), records, "{length}");
            assert!(walked(&doc).ends_with(&records), "{length}");
            if compared {
                assert_eq!(told(&records), [(field_id(0), false)]);
                assert_eq!(not_compared(&records), Vec::<String>::new());
            } else {
                assert_eq!(told(&records), []);
                let reasons = not_compared(&records);
                assert_eq!(reasons.len(), 1);
                assert!(reasons[0].contains("a value larger than"), "{reasons:?}");
            }
            assert_eq!(enabled(&doc), fields(&numbers[1..]), "{length}");
        }
    }

    #[test]
    fn history_compares_each_commit_with_the_list_it_saw_within_one_walk() {
        let long: Vec<u32> = (0..2_000).collect();
        let mut doc = seeded();
        let since = doc.version().unwrap();
        for (list, field) in [
            (&[0, 1][..], 0),
            (&[1, 2][..], 2),
            (&long[..], 3),
            (&[4][..], 4),
        ] {
            listed_elsewhere(&mut doc, list);
            written_elsewhere(&mut doc, |meta| state_entry(meta, field, false));
        }

        let records = doc.history_since(&since).unwrap().unwrap().records;
        assert_eq!(
            told(&records),
            [
                (field_id(0), false),
                (field_id(2), false),
                (field_id(4), false)
            ]
        );
        assert_eq!(not_compared(&records).len(), 1);
        assert!(walked(&doc).ends_with(&records));
    }

    /// One commit that gives entries to two projects is compared with each project's own list, as
    /// the commit saw it, also beside a later write of the lists; reading the history leaves the
    /// document as it was.
    #[test]
    fn history_compares_one_commit_with_the_lists_of_every_node_it_writes() {
        let mut doc = seeded();
        doc.create_node(&project(9, "SIDE"), None, Position::Last)
            .unwrap();
        commit(&mut doc, 2);
        let lists = |doc: &mut WorkspaceDoc, peer: u64, numbers: [u32; 2]| {
            let other = loro::LoroDoc::new();
            other.import(&doc.export_snapshot().unwrap()).unwrap();
            other.set_peer_id(peer).unwrap();
            let before = other.oplog_vv();
            let tree = other.get_tree("tree");
            for (root, number) in tree.roots().into_iter().zip(numbers) {
                let meta = tree.get_meta(root).unwrap();
                meta.insert("field_ids", list_value(&[number])).unwrap();
            }
            other.commit();
            let update = other.export(loro::ExportMode::updates(&before)).unwrap();
            doc.import(&update).unwrap();
        };
        lists(&mut doc, 99, [0, 1]);
        let since = doc.version().unwrap();
        let other = loro::LoroDoc::new();
        other.import(&doc.export_snapshot().unwrap()).unwrap();
        other.set_peer_id(98).unwrap();
        let before = other.oplog_vv();
        let tree = other.get_tree("tree");
        for root in tree.roots() {
            let meta = tree.get_meta(root).unwrap();
            state_entry(&meta, 0, false);
            state_entry(&meta, 1, false);
        }
        other.commit();
        let update = other.export(loro::ExportMode::updates(&before)).unwrap();
        lists(&mut doc, 97, [5, 6]);
        doc.import(&update).unwrap();

        let held = doc.canonical_export();
        let records = doc.history_since(&since).unwrap().unwrap().records;
        let entries: Vec<HistoryRecord> = records
            .into_iter()
            .filter(|record| record.change.peer.get() == 98)
            .collect();
        let mut fields_told = told(&entries);
        fields_told.sort();
        assert_eq!(fields_told, [(field_id(0), false), (field_id(1), false)]);
        assert_eq!(alone(&doc, &entries[0]), entries);
        let walk: Vec<HistoryRecord> = walked(&doc)
            .into_iter()
            .filter(|record| record.change.peer.get() == 98)
            .collect();
        assert_eq!(walk, entries);
        assert_eq!(doc.canonical_export(), held);
        set_enabled(&mut doc, 3, &[2]);
        assert_eq!(enabled(&doc), fields(&[2]));
    }

    /// A list that is not compared counts among the containers history does not describe, of
    /// which a commit's record names a limited number.
    #[test]
    fn a_list_that_is_not_compared_counts_among_the_containers_not_described() {
        let mut doc = seeded();
        written_elsewhere(&mut doc, |meta| {
            meta.insert("field_ids", loro::LoroValue::from(vec!["x".repeat(70_000)]))
                .unwrap();
        });
        let since = doc.version().unwrap();
        let other = loro::LoroDoc::new();
        other.import(&doc.export_snapshot().unwrap()).unwrap();
        other.set_peer_id(98).unwrap();
        let before = other.oplog_vv();
        let tree = other.get_tree("tree");
        // A map container of its own, which is examined before the root maps below.
        let meta = tree.get_meta(tree.roots()[0]).unwrap();
        let states = meta
            .insert_container("field_states", loro::LoroMap::new())
            .unwrap();
        states.insert(&field_id(0).to_string(), false).unwrap();
        for at in 0..100 {
            let unknown = other.get_map(format!("unknown{at}"));
            unknown.insert("x", 1).unwrap();
        }
        other.commit();
        doc.import(&other.export(loro::ExportMode::updates(&before)).unwrap())
            .unwrap();

        let records = doc.history_since(&since).unwrap().unwrap().records;
        let unplaced = records
            .iter()
            .find(|record| record.entity == HistoryEntity::Unplaced)
            .unwrap();
        // A hundred named containers and the count of the one left out.
        assert_eq!(unplaced.changes.len(), 101);
        assert_eq!(not_compared(&records), Vec::<String>::new());
        let counted = unplaced
            .changes
            .iter()
            .any(|change| change.new == serde_json::json!("1 more containers were not described"));
        assert!(counted, "{:?}", unplaced.changes);
    }

    #[test]
    fn field_states_of_another_shape_leave_the_project_out() {
        const ID: &str = "01900000-0000-7000-8000-0000000000ab";
        let entry = |key: &'static str, value: loro::LoroValue| {
            move |meta: &loro::LoroMap| {
                let states = meta.ensure_mergeable_map("field_states").unwrap();
                states.insert(key, value).unwrap();
            }
        };
        let cases: Vec<(&str, Write)> = vec![
            ("not a rank", Box::new(entry(ID, "first".into()))),
            ("true", Box::new(entry(ID, true.into()))),
            ("a number", Box::new(entry(ID, 1_i64.into()))),
            ("null", Box::new(entry(ID, loro::LoroValue::Null))),
            ("not a field ID", Box::new(entry("size", "80".into()))),
            (
                "an ID in another form",
                Box::new(entry("01900000-0000-7000-8000-0000000000AB", "80".into())),
            ),
            (
                "a container as an entry",
                Box::new(|meta: &loro::LoroMap| {
                    let states = meta.ensure_mergeable_map("field_states").unwrap();
                    states.insert_container(ID, loro::LoroMap::new()).unwrap();
                }),
            ),
            (
                "a value in place of the map",
                Box::new(|meta: &loro::LoroMap| meta.insert("field_states", "80").unwrap()),
            ),
            (
                "a list in place of the map",
                Box::new(|meta: &loro::LoroMap| {
                    meta.insert_container("field_states", loro::LoroList::new())
                        .unwrap();
                }),
            ),
        ];
        for (what, write) in cases {
            let mut doc = seeded();
            written_elsewhere(&mut doc, write);
            assert_eq!(doc.get_node(node_id(1)).unwrap(), None, "{what}");
            let skipped = doc.unreadable();
            assert_eq!(skipped.len(), 1, "{what}: {skipped:?}");
            assert_eq!(skipped[0].id, node_id(1).to_string(), "{what}");
            assert!(
                skipped[0].reason.contains("field_states"),
                "{what}: {skipped:?}"
            );
        }
    }
}
