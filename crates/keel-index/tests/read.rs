//! The read the index answers: the recorded version and the rows come from one state of the
//! file, also while another connection rewrites it.

mod common;

mod read {
    use std::cell::RefCell;

    use keel_domain::{NodeId, Timestamp, Tombstone};
    use keel_index::{Index, IndexState, Listing};

    use crate::common::{TempDir, commit, generate, id, ids, token};

    fn live_children(doc: &keel_store::WorkspaceDoc, parent: NodeId) -> Vec<NodeId> {
        doc.children(Some(parent))
            .unwrap()
            .into_iter()
            .filter(|child| doc.get_node(*child).unwrap().unwrap().is_live())
            .collect()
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
}
