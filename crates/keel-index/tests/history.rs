//! The history table at the index level: rows come from the document's change log, are read
//! newest first from one state of the file, and a history that cannot be derived writes nothing.

mod common;

mod history {
    use std::cell::RefCell;

    use keel_domain::{
        Attribution, AuthorKind, FilterError, HistoryEntity, MAX_PAGE_LIMIT, NodeId, Page,
        Timestamp, Tombstone, WorkspaceRead,
    };
    use keel_index::{HistoryList, HistoryScope, Index, IndexError, history_in_document};

    use crate::common::{TempDir, commit, generate, id, ids, token};

    fn page_of(list: HistoryList) -> keel_domain::HistoryPage {
        match list {
            HistoryList::Page(page) => page,
            HistoryList::OtherVersion => panic!("another version"),
        }
    }

    fn all() -> Page {
        Page {
            limit: MAX_PAGE_LIMIT,
            offset: 0,
        }
    }

    #[test]
    fn a_rebuild_writes_one_row_per_commit_and_entity_and_reads_them_newest_first() {
        let generated = generate(30);
        let dir = TempDir::new();
        let version = token(&generated.doc);
        let (mut index, _) = Index::open(&dir.path("index.sqlite"), &version).unwrap();
        index.rebuild_from(&generated.doc, &version).unwrap();

        let records: Vec<_> = generated
            .doc
            .history()
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_ne!(records.len(), 0);
        let everything = page_of(
            index
                .query_history(&HistoryScope::Activity { since: None }, all(), &version)
                .unwrap(),
        );
        assert_eq!(everything.total, records.len() as u64);
        let order: Vec<_> = everything
            .entries
            .iter()
            .map(|entry| (entry.ts, entry.change.lamport))
            .collect();
        let mut sorted = order.clone();
        sorted.sort_by(|a, b| b.cmp(a));
        assert_eq!(order, sorted, "newest first");

        // One entity: the rows of that entity only, and the author's kind is read from people.
        let node = everything
            .entries
            .iter()
            .find_map(|entry| match entry.entity {
                HistoryEntity::Node(node) => Some(node),
                _ => None,
            })
            .unwrap();
        let of_node = page_of(
            index
                .query_history(
                    &HistoryScope::Entity(HistoryEntity::Node(node)),
                    all(),
                    &version,
                )
                .unwrap(),
        );
        assert!(of_node.total >= 1);
        assert!(
            of_node
                .entries
                .iter()
                .all(|entry| entry.entity == HistoryEntity::Node(node)
                    && entry.attribution == Attribution::Commit)
        );
        assert!(
            of_node
                .entries
                .iter()
                .all(|entry| entry.author_kind != AuthorKind::Unknown),
            "{:?}",
            of_node.entries.iter().map(|e| e.author).collect::<Vec<_>>()
        );

        // A page window and an out-of-range page.
        let window = page_of(
            index
                .query_history(
                    &HistoryScope::Activity { since: None },
                    Page {
                        limit: 2,
                        offset: 1,
                    },
                    &version,
                )
                .unwrap(),
        );
        assert_eq!(window.entries, everything.entries[1..3]);
        assert_eq!(window.total, everything.total);
    }

    #[test]
    fn a_page_beyond_the_limits_is_refused_before_anything_is_read() {
        let dir = TempDir::new();
        let index = Index::open(&dir.path("index.sqlite"), b"v").unwrap().0;
        for limit in [0, MAX_PAGE_LIMIT + 1] {
            let error = index
                .query_history(
                    &HistoryScope::Activity { since: None },
                    Page { limit, offset: 0 },
                    b"other",
                )
                .unwrap_err();
            assert!(
                matches!(error, IndexError::Query(FilterError::PageLimit)),
                "{error}"
            );
        }
    }

    /// A rebuild by another connection between the version check and the row reads does not
    /// reach the read: the page is that of the version it checked.
    #[test]
    fn a_page_is_one_snapshot_of_the_file() {
        let mut generated = generate(30);
        let dir = TempDir::new();
        let path = dir.path("index.sqlite");
        let first = token(&generated.doc);
        let (mut reader, _) = Index::open(&path, &first).unwrap();
        reader.rebuild_from(&generated.doc, &first).unwrap();
        let (writer, _) = Index::open(&path, &first).unwrap();
        let scope = HistoryScope::Activity { since: None };
        let before = page_of(reader.query_history(&scope, all(), &first).unwrap());

        let doc = &mut generated.doc;
        doc.set_tombstone(
            id::<NodeId>(ids::NODE),
            &Tombstone::new(Timestamp::from_millis(9_000), id(0x100)),
        )
        .unwrap();
        commit(doc, 2);
        let second = token(doc);
        let writer = RefCell::new(writer);
        let during = page_of(
            reader
                .query_history_with(&scope, all(), &first, &|| {
                    writer.borrow_mut().rebuild_from(&*doc, &second).unwrap();
                })
                .unwrap(),
        );
        assert_eq!(during, before);
        assert_eq!(
            reader.query_history(&scope, all(), &first).unwrap(),
            HistoryList::OtherVersion
        );
        let after = page_of(reader.query_history(&scope, all(), &second).unwrap());
        assert_eq!(after.total, before.total + 1);
    }

    #[test]
    fn the_document_alone_gives_the_same_page() {
        let generated = generate(30);
        let dir = TempDir::new();
        let version = token(&generated.doc);
        let (mut index, _) = Index::open(&dir.path("index.sqlite"), &version).unwrap();
        index.rebuild_from(&generated.doc, &version).unwrap();
        let scope = HistoryScope::Activity { since: None };
        let indexed = page_of(index.query_history(&scope, all(), &version).unwrap());
        let in_memory = history_in_document(&generated.doc, &scope, all()).unwrap();
        assert_eq!(in_memory, indexed);
        assert!(matches!(
            history_in_document(
                &generated.doc,
                &scope,
                Page {
                    limit: 0,
                    offset: 0
                }
            ),
            Err(IndexError::Query(FilterError::PageLimit))
        ));
    }

    #[test]
    fn the_index_says_whether_it_holds_history_of_commits_without_metadata() {
        let mut generated = generate(10);
        let dir = TempDir::new();
        let version = token(&generated.doc);
        let (mut index, _) = Index::open(&dir.path("index.sqlite"), &version).unwrap();
        index.rebuild_from(&generated.doc, &version).unwrap();
        assert!(!index.has_unattributed_history().unwrap());

        // A commit that carries no metadata, attributed through the `peers` map or to nobody.
        let first = generated.doc.children(None).unwrap()[0];
        let mut edited = generated.doc.get_node(first).unwrap().unwrap();
        edited.title = "Edited by a client that writes no metadata".to_owned();
        generated.doc.put_node_fields(&edited).unwrap();
        generated
            .doc
            .commit_without_metadata(Some("not a command"))
            .unwrap()
            .unwrap();
        let version = token(&generated.doc);
        index.rebuild_from(&generated.doc, &version).unwrap();
        assert!(index.has_unattributed_history().unwrap());
    }
}
