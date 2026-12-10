//! Full-text search: the tokenizer folds diacritics and prefix queries work.

mod common;

mod fts {
    use std::collections::{BTreeMap, BTreeSet};

    use keel_domain::{
        Audit, FixedClock, Node, NodeId, NodeKind, PersonId, Rank, SeededIdSource, Timestamp,
    };
    use keel_index::Index;
    use keel_store::{Position, WorkspaceDoc};
    use rusqlite::Connection;

    use crate::common::{TempDir, commit, id, token};

    fn node(n: u32, kind: NodeKind, key: &str, title: &str) -> Node {
        Node {
            id: id(n),
            kind,
            title: title.to_owned(),
            key: key.parse().unwrap(),
            key_aliases: Vec::new(),
            status: (kind != NodeKind::Project).then(|| id(0x301)),
            workflow: (kind == NodeKind::Project).then(|| id(0x200)),
            enabled_fields: Vec::new(),
            next_item_number: (kind == NodeKind::Project).then_some(1),
            assignees: BTreeSet::new(),
            start_date: None,
            due_date: None,
            priority: None,
            rank: Rank::first(),
            field_values: BTreeMap::new(),
            attachments: Vec::new(),
            audit: Audit::created(Timestamp::from_millis(1), id::<PersonId>(0x100)),
            tombstone: None,
        }
    }

    fn matches(conn: &Connection, query: &str) -> Vec<NodeId> {
        conn.prepare("SELECT node_id FROM nodes_fts WHERE nodes_fts MATCH ?1 ORDER BY node_id")
            .unwrap()
            .query_map([query], |row| row.get::<_, String>(0))
            .unwrap()
            .map(|id| id.unwrap().parse().unwrap())
            .collect()
    }

    #[test]
    fn tokenizer() {
        let clock = FixedClock::new(Timestamp::from_millis(1));
        let mut doc = WorkspaceDoc::new(id(1), &SeededIdSource::new(1), &clock).unwrap();
        doc.create_node(
            &node(1, NodeKind::Project, "KEEL", "Keel"),
            None,
            Position::Last,
        )
        .unwrap();
        for (n, title) in [
            (2, "Überprüfung der Größe"),
            (3, "Grosse Ideen"),
            (4, "Review"),
        ] {
            doc.create_node(
                &node(n, NodeKind::Task, &format!("KEEL-{n}"), title),
                Some(id(1)),
                Position::Last,
            )
            .unwrap();
        }
        doc.splice_description(id(4), 0, 0, "Prüfung der Änderung")
            .unwrap();
        commit(&mut doc, 1);

        let dir = TempDir::new();
        let path = dir.path("index.sqlite");
        let (mut index, _) = Index::open(&path, &token(&doc)).unwrap();
        index.rebuild_from(&doc, &token(&doc)).unwrap();
        let conn = Connection::open(&path).unwrap();

        // The accent-free spelling finds the accented title, and so does a prefix typed with
        // the accent.
        assert_eq!(matches(&conn, "uberprufung"), vec![id(2)]);
        assert_eq!(matches(&conn, "Überprüfung"), vec![id(2)]);
        assert_eq!(matches(&conn, "grö*"), vec![id(2), id(3)]);
        assert_eq!(matches(&conn, "gro*"), vec![id(2), id(3)]);
        // The description is searched too.
        assert_eq!(matches(&conn, "anderung"), vec![id(4)]);
        assert_eq!(matches(&conn, "title:review"), vec![id(4)]);
        assert_eq!(matches(&conn, "nothing"), Vec::<NodeId>::new());
        drop(index);
    }
}
