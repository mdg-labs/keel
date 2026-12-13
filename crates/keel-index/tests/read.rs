//! The read the index answers: the recorded version and the rows come from one state of the
//! file, also while another connection rewrites it.

mod common;

mod read {
    use std::cell::RefCell;

    use keel_domain::{ItemKey, NodeId, NodeKey, NodeKind, Timestamp, Tombstone, WorkspaceRead};
    use keel_index::{Index, IndexError, IndexState, KeyLookup, Listing};
    use rusqlite::Connection;

    use crate::common::{TempDir, commit, generate, id, ids, token};

    fn live_children(doc: &keel_store::WorkspaceDoc, parent: NodeId) -> Vec<NodeId> {
        doc.children(Some(parent))
            .unwrap()
            .into_iter()
            .filter(|child| doc.get_node(*child).unwrap().unwrap().is_live())
            .collect()
    }

    /// A `parent_id` that is not an ID is damage, reported as an error: the node does not read as
    /// a root, and a missing parent (NULL) stays the root's own.
    #[test]
    fn a_parent_that_is_not_an_id_fails_the_read() {
        let generated = generate(30);
        let doc = &generated.doc;
        let dir = TempDir::new();
        let path = dir.path("index.sqlite");
        let version = token(doc);
        let (mut index, _) = Index::open(&path, &version).unwrap();
        index.rebuild_from(doc, &version).unwrap();
        let project: NodeId = id(ids::NODE);
        let item = live_children(doc, project)[0];
        assert!(matches!(
            index.visible_children(item, &version).unwrap(),
            Listing::Children(_)
        ));
        assert!(matches!(
            index.visible_children(project, &version).unwrap(),
            Listing::Children(_)
        ));

        let other = Connection::open(&path).unwrap();
        other
            .execute(
                "UPDATE nodes SET parent_id = 'not an id' WHERE id = ?1",
                [item.to_string()],
            )
            .unwrap();
        let err = index.visible_children(item, &version).unwrap_err();
        assert!(matches!(err, IndexError::Read(_)), "{err}");
        assert!(err.to_string().contains("not an id"), "{err}");
    }

    /// A rebuild by another connection that commits between the version check and the row reads
    /// of a listing does not reach it: the listing is that of the version it checked.
    #[test]
    fn a_listing_is_one_snapshot_of_the_file() {
        let mut generated = generate(30);
        let doc = &mut generated.doc;
        let dir = TempDir::new();
        let path = dir.path("index.sqlite");
        let project: NodeId = id(ids::NODE);

        let first = token(doc);
        let (mut reader, _) = Index::open(&path, &first).unwrap();
        reader.rebuild_from(doc, &first).unwrap();
        let before = live_children(doc, project);
        assert!(before.len() > 1);

        // Another process rebuilds the file from a document in which a child is deleted.
        let (writer, state) = Index::open(&path, &first).unwrap();
        assert_eq!(state, IndexState::Fresh);
        doc.set_tombstone(
            before[0],
            &Tombstone::new(Timestamp::from_millis(9_000), id(0x100)),
        )
        .unwrap();
        // The deletion marks what hangs below the node, as `DeleteItem` writes it.
        let mut below = doc.children(Some(before[0])).unwrap();
        while let Some(node) = below.pop() {
            below.extend(doc.children(Some(node)).unwrap());
            doc.set_mark(node, before[0]).unwrap();
        }
        commit(doc, 2);
        let second = token(doc);
        let after = live_children(doc, project);
        assert_eq!(after.len(), before.len() - 1);
        let writer = RefCell::new(writer);

        let listing = reader
            .visible_children_with(project, &first, &|| {
                writer.borrow_mut().rebuild_from(&*doc, &second).unwrap();
            })
            .unwrap();
        assert_eq!(listing, Listing::Children(before));

        // Asked again, the file records the other version: the old one is refused, the new one
        // answers.
        assert_eq!(
            reader.visible_children(project, &first).unwrap(),
            Listing::OtherVersion
        );
        assert_eq!(
            reader.visible_children(project, &second).unwrap(),
            Listing::Children(after)
        );
        assert_eq!(
            reader.visible_children(id(0xdead), &second).unwrap(),
            Listing::NoSuchNode
        );
    }

    /// The key of three items is held as a current key by one and as an alias by the two others,
    /// whose creation times and IDs run opposite ways. The lookup itself, which the core's
    /// document fallback would hide a fault in, answers: the current key first, then the
    /// earlier by creation time whatever the IDs, deleted items and items shown nowhere only
    /// when asked for, and nothing for another version of the file.
    #[test]
    fn a_key_resolves_to_its_holder_then_the_earliest_alias_holder() {
        let mut generated = generate(150);
        let doc = &mut generated.doc;
        let (project, mut items) = doc
            .nodes()
            .unwrap()
            .into_iter()
            .filter(|entry| entry.node.kind == NodeKind::Project && entry.node.is_live())
            .map(|entry| (entry.node.id, live_children(doc, entry.node.id)))
            .find(|(_, children)| children.len() >= 3)
            .expect("a project with three live items");
        items.sort();
        // `current` holds the key and was created last; of the two alias holders `late` has the
        // smaller ID and `early` the earlier creation time.
        let (current, late, early) = (items[0], items[1], items[2]);
        let key: ItemKey = "ZZZZ-7".parse().unwrap();
        for (item, created, holds) in [
            (current, 9_000, true),
            (late, 5_000, false),
            (early, 1_000, false),
        ] {
            let mut node = doc.get_node(item).unwrap().unwrap();
            node.audit.created_at = Timestamp::from_millis(created);
            if holds {
                node.key = NodeKey::Item(key.clone());
            } else {
                node.key_aliases = vec![key.clone()];
            }
            doc.put_node_fields(&node).unwrap();
        }
        commit(doc, 2);
        let dir = TempDir::new();
        let path = dir.path("index.sqlite");
        let first = token(doc);
        let (mut index, _) = Index::open(&path, &first).unwrap();
        index.rebuild_from(doc, &first).unwrap();
        let found = |index: &Index, deleted: bool, version: &[u8]| {
            index.item_by_key(&key, deleted, version).unwrap()
        };
        let deleted_at = Tombstone::new(Timestamp::from_millis(9_500), id(0x100));

        for deleted in [false, true] {
            assert_eq!(found(&index, deleted, &first), KeyLookup::Found(current));
        }
        let unknown: ItemKey = "ZZZZ-8".parse().unwrap();
        assert_eq!(
            index.item_by_key(&unknown, true, &first).unwrap(),
            KeyLookup::NotFound
        );
        assert_eq!(found(&index, false, b"another"), KeyLookup::OtherVersion);

        // The holder of the current key is deleted: without `include_deleted` the alias holders
        // are all that is left, and the earlier created of them wins.
        let mut step = 3;
        let mut change = |doc: &mut keel_store::WorkspaceDoc,
                          index: &mut Index,
                          edit: &dyn Fn(&mut keel_store::WorkspaceDoc)| {
            edit(doc);
            commit(doc, step);
            step += 1;
            let version = token(doc);
            index.rebuild_from(&*doc, &version).unwrap();
            version
        };
        let version = change(doc, &mut index, &|doc| {
            doc.set_tombstone(current, &deleted_at).unwrap();
        });
        assert_eq!(found(&index, false, &version), KeyLookup::Found(early));
        assert_eq!(found(&index, true, &version), KeyLookup::Found(current));
        let version = change(doc, &mut index, &|doc| {
            doc.set_tombstone(early, &deleted_at).unwrap();
        });
        assert_eq!(found(&index, false, &version), KeyLookup::Found(late));
        assert_eq!(found(&index, true, &version), KeyLookup::Found(current));

        // Nothing is deleted but the project: its items are live and shown nowhere.
        let version = change(doc, &mut index, &|doc| {
            doc.clear_tombstone(current).unwrap();
            doc.clear_tombstone(early).unwrap();
            doc.set_tombstone(project, &deleted_at).unwrap();
        });
        assert_eq!(found(&index, false, &version), KeyLookup::NotFound);
        assert_eq!(found(&index, true, &version), KeyLookup::Found(current));
    }
}
