//! The read the index answers: the recorded version and the rows come from one state of the
//! file, also while another connection rewrites it.

mod common;

mod read {
    use std::cell::RefCell;

    use keel_domain::{
        Filter, ItemKey, ItemQuery, NodeId, NodeKey, NodeKind, Page, Predicate, SearchQuery,
        Timestamp, Tombstone, WorkspaceRead,
    };
    use keel_index::{Index, IndexError, IndexState, ItemList, KeyLookup, Listing};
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

    /// What the List view asks for: the items, by kind.
    fn items_by_kind(page: Page) -> ItemQuery {
        ItemQuery {
            filter: Filter::Predicate(Predicate::Kind {
                kinds: vec![NodeKind::Epic, NodeKind::Task, NodeKind::Subtask],
            }),
            page,
            ..ItemQuery::default()
        }
    }

    fn search_by_kind(page: Page) -> SearchQuery {
        SearchQuery {
            text: "node".to_owned(),
            filter: items_by_kind(page).filter,
            page,
            include_deleted: false,
        }
    }

    /// The reads that select by kind or list the projects, each answered for the version: an
    /// item query without a filter and with the kind filter of the List view, a search with
    /// it, and the projects with and without the deleted ones.
    fn reads_by_kind(index: &Index, version: &[u8]) -> Vec<Result<(), IndexError>> {
        let page = Page {
            limit: 1_000,
            offset: 0,
        };
        let everything = ItemQuery {
            page,
            ..ItemQuery::default()
        };
        let items = |answer: Result<ItemList, IndexError>| {
            answer.map(|list| assert!(matches!(list, ItemList::Items(_))))
        };
        let projects = |include_deleted| {
            index
                .root_projects(include_deleted, version)
                .map(|list| assert!(matches!(list, Listing::Children(_))))
        };
        vec![
            items(index.query_items(&everything, version)),
            items(index.query_items(&items_by_kind(page), version)),
            items(index.search_items(&search_by_kind(page), version)),
            projects(false),
            projects(true),
        ]
    }

    /// A `kind` that is not a kind tag is damage, reported as an error naming the node and the
    /// tag: the node does not read as one the tree does not hold (which would list nothing
    /// under it), and a read that selects by kind (an item query with a kind filter, a search,
    /// the projects) does not leave the node out unseen. A node the index does not hold stays no
    /// node, and a NULL `parent_id` stays a root.
    #[test]
    fn a_kind_that_is_not_a_tag_fails_the_read() {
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
        assert!(reads_by_kind(&index, &version).iter().all(Result::is_ok));

        let other = Connection::open(&path).unwrap();
        // Tags that sort before, between and after the known ones are all unknown.
        for (tag, row) in [
            ("unknown", item),
            ("", item),
            ("a", item),
            ("epicc", item),
            ("projects", project),
            ("zzz", project),
        ] {
            let original: String = other
                .query_row(
                    "SELECT kind FROM nodes WHERE id = ?1",
                    [row.to_string()],
                    |held| held.get(0),
                )
                .unwrap();
            other
                .execute(
                    "UPDATE nodes SET kind = ?1 WHERE id = ?2",
                    (tag, row.to_string()),
                )
                .unwrap();
            let mut failures = reads_by_kind(&index, &version);
            if row == item {
                failures.push(index.visible_children(item, &version).map(|_| ()));
            }
            for failure in failures {
                let err = failure.unwrap_err();
                let text = err.to_string();
                assert!(matches!(err, IndexError::Read(_)), "{tag:?}: {err}");
                assert!(
                    text.contains(&row.to_string()) && text.contains(&format!("{tag:?}")),
                    "{tag:?}: {err}"
                );
            }
            other
                .execute(
                    "UPDATE nodes SET kind = ?1 WHERE id = ?2",
                    (original, row.to_string()),
                )
                .unwrap();
        }
        assert!(reads_by_kind(&index, &version).iter().all(Result::is_ok));

        // What the index does not hold is no node, and a NULL parent is a root.
        assert_eq!(
            index
                .visible_children(id(ids::NODE + 5_000), &version)
                .unwrap(),
            Listing::NoSuchNode
        );
        assert!(matches!(
            index.visible_children(project, &version).unwrap(),
            Listing::Children(_)
        ));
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
