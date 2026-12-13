//! The full rebuild: the index holds exactly what the document holds, deterministically, and a
//! rebuild that fails changes nothing.

#![allow(clippy::too_many_lines)]

mod common;

mod rebuild {
    use std::collections::{BTreeSet, HashMap};
    use std::time::Instant;

    use keel_domain::{
        FieldDef, NodeEntry, NodeId, PeerInfo, Person, ReadError, StatusCategory, Workflow,
        Workspace, WorkspaceRead,
    };
    use keel_index::{Index, IndexError, IndexState, RebuildReason};
    use keel_store::WorkspaceDoc;
    use rusqlite::Connection;

    use crate::common::{TempDir, canonical_dump, generate, id, ids, token, value_rows};

    fn count(conn: &Connection, table: &str) -> usize {
        let n: i64 = conn
            .query_row(&format!("SELECT count(*) FROM {table}"), [], |row| {
                row.get(0)
            })
            .unwrap();
        usize::try_from(n).unwrap()
    }

    fn opt(row: &rusqlite::Row<'_>, at: usize) -> Option<String> {
        row.get(at).unwrap()
    }

    /// The project at the root of `entry`'s tree, derived from the document's parent links.
    fn project_of(entries: &HashMap<NodeId, &NodeEntry>, entry: &NodeEntry) -> Option<NodeId> {
        let mut current = entry;
        while let Some(parent) = current.parent {
            current = entries[&parent];
        }
        (current.node.kind == keel_domain::NodeKind::Project).then_some(current.node.id)
    }

    fn rebuilt(doc: &WorkspaceDoc, dir: &TempDir, name: &str) -> Index {
        let (mut index, state) = Index::open(&dir.path(name), &token(doc)).unwrap();
        assert_eq!(state, IndexState::NeedsRebuild(RebuildReason::Missing));
        index.rebuild_from(doc, &token(doc)).unwrap();
        index
    }

    #[test]
    fn matches_document() {
        let generated = generate(500);
        let doc = &generated.doc;
        let dir = TempDir::new();
        let index = rebuilt(doc, &dir, "index.sqlite");
        let conn = Connection::open(dir.path("index.sqlite")).unwrap();

        let entries = doc.nodes().unwrap();
        assert_eq!(entries.len(), 503, "3 projects and 500 items");
        let deleted = entries.iter().filter(|e| !e.node.is_live()).count();
        assert!(
            deleted > 20 && deleted < entries.len(),
            "live and deleted nodes: {deleted}"
        );
        let by_id: HashMap<NodeId, &NodeEntry> = entries.iter().map(|e| (e.node.id, e)).collect();

        let workflows = doc.workflows().unwrap();
        let expected_category = |entry: &NodeEntry| -> Option<String> {
            let status = entry.node.status?;
            let own = project_of(&by_id, entry)
                .and_then(|project| by_id[&project].node.workflow)
                .and_then(|flow| workflows.iter().find(|w| w.id == flow))
                .and_then(|flow| flow.status(status));
            own.or_else(|| workflows.iter().find_map(|flow| flow.status(status)))
                .map(|found| match found.category {
                    StatusCategory::Todo => "todo".to_owned(),
                    StatusCategory::InProgress => "in_progress".to_owned(),
                    StatusCategory::Done => "done".to_owned(),
                })
        };

        // Nodes: one row each, with the document's values, and no other row.
        assert_eq!(count(&conn, "nodes"), entries.len());
        let mut stmt = conn
            .prepare(
                "SELECT id, kind, key, title, parent_id, project_id, position, workflow_id, \
                 status_id, status_category, start_date, due_date, priority, rank, deleted, \
                 deleted_at, deleted_by, created_at, created_by, updated_at, updated_by \
                 FROM nodes WHERE id = ?1",
            )
            .unwrap();
        for entry in &entries {
            let node = &entry.node;
            let rows: Vec<_> = stmt
                .query_map([node.id.to_string()], |row| {
                    assert_eq!(opt(row, 0).unwrap(), node.id.to_string());
                    assert_eq!(
                        opt(row, 1).unwrap(),
                        format!("{:?}", node.kind).to_lowercase()
                    );
                    assert_eq!(opt(row, 2).unwrap(), node.key.to_string());
                    assert_eq!(opt(row, 3).unwrap(), node.title);
                    assert_eq!(opt(row, 4), entry.parent.map(|p| p.to_string()));
                    assert_eq!(
                        opt(row, 5),
                        project_of(&by_id, entry).map(|p| p.to_string()),
                        "project of {}",
                        node.id
                    );
                    assert_eq!(
                        row.get::<_, i64>(6).unwrap(),
                        i64::try_from(entry.position).unwrap()
                    );
                    assert_eq!(opt(row, 7), node.workflow.map(|w| w.to_string()));
                    assert_eq!(opt(row, 8), node.status.map(|s| s.to_string()));
                    assert_eq!(opt(row, 10), node.start_date.map(|d| d.to_string()));
                    assert_eq!(opt(row, 11), node.due_date.map(|d| d.to_string()));
                    assert_eq!(
                        opt(row, 12),
                        node.priority.map(|p| format!("{p:?}").to_lowercase())
                    );
                    assert_eq!(opt(row, 13).unwrap(), node.rank.as_str());
                    assert_eq!(row.get::<_, bool>(14).unwrap(), !node.is_live());
                    assert_eq!(
                        row.get::<_, Option<i64>>(15).unwrap(),
                        node.tombstone.as_ref().map(|t| t.deleted_at.as_millis())
                    );
                    assert_eq!(
                        opt(row, 16),
                        node.tombstone.as_ref().map(|t| t.deleted_by.to_string())
                    );
                    assert_eq!(
                        row.get::<_, i64>(17).unwrap(),
                        node.audit.created_at.as_millis()
                    );
                    assert_eq!(opt(row, 18).unwrap(), node.audit.created_by.to_string());
                    assert_eq!(
                        row.get::<_, i64>(19).unwrap(),
                        node.audit.updated_at.as_millis()
                    );
                    assert_eq!(opt(row, 20).unwrap(), node.audit.updated_by.to_string());
                    Ok(opt(row, 9))
                })
                .unwrap()
                .map(Result::unwrap)
                .collect();
            assert_eq!(rows.len(), 1, "exactly one row for {}", node.id);
            // The category of the item's status in its project's workflow, else in any workflow,
            // else none.
            assert_eq!(
                rows[0],
                expected_category(entry),
                "status category of {}",
                node.id
            );
        }
        for status in [
            ids::TODO,
            ids::IN_PROGRESS,
            ids::DONE,
            ids::DELETED_STATUS,
            ids::OTHER_STATUS,
            ids::UNKNOWN_STATUS,
        ] {
            assert!(
                entries
                    .iter()
                    .any(|e| e.node.status == Some(id::<keel_domain::StatusId>(status))),
                "an item is on status {status:#x}"
            );
        }

        // Assignments.
        let expected: BTreeSet<(String, String)> = entries
            .iter()
            .flat_map(|e| {
                e.node
                    .assignees
                    .iter()
                    .map(|p| (e.node.id.to_string(), p.to_string()))
            })
            .collect();
        assert!(expected.len() > 100);
        let found: Vec<(String, String)> = conn
            .prepare("SELECT node_id, person_id FROM assignees")
            .unwrap()
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert_eq!(found.len(), expected.len());
        assert_eq!(found.into_iter().collect::<BTreeSet<_>>(), expected);

        // Key aliases.
        let aliases: usize = entries.iter().map(|e| e.node.key_aliases.len()).sum();
        assert!(aliases > 0);
        assert_eq!(count(&conn, "key_aliases"), aliases);

        // Field values: exactly the valid ones the generator wrote, each once. The document
        // holds more values than that; the others read as invalid or belong to no field.
        let stored: usize = entries.iter().map(|e| e.node.field_values.len()).sum();
        assert!(generated.ignored_values > 20);
        assert!(stored > generated.valid_values.len() / 2);
        let rows = value_rows(&conn);
        assert_eq!(
            rows.len(),
            generated.valid_values.len(),
            "no extra and no missing value"
        );
        assert_eq!(
            rows.iter().cloned().collect::<BTreeSet<_>>(),
            generated.valid_values
        );

        // Definitions.
        assert_eq!(count(&conn, "people"), doc.people().unwrap().len());
        let workflows = doc.workflows().unwrap();
        assert_eq!(count(&conn, "workflows"), workflows.len());
        assert_eq!(
            count(&conn, "statuses"),
            workflows.iter().map(|w| w.statuses.len()).sum::<usize>()
        );
        let fields = doc.fields().unwrap();
        assert_eq!(count(&conn, "fields"), fields.len());
        assert_eq!(
            count(&conn, "field_options"),
            fields.iter().map(|f| f.options.len()).sum::<usize>()
        );

        // Full-text rows: one per node, with the title and the description text.
        assert_eq!(count(&conn, "nodes_fts"), entries.len());
        let mut described = 0;
        for entry in &entries {
            let (title, description): (String, String) = conn
                .query_row(
                    "SELECT title, description FROM nodes_fts WHERE node_id = ?1",
                    [entry.node.id.to_string()],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .unwrap();
            assert_eq!(title, entry.node.title);
            assert_eq!(
                description,
                doc.description(entry.node.id).unwrap().unwrap_or_default()
            );
            described += usize::from(!description.is_empty());
        }
        assert!(described > 100);

        assert_eq!(index.doc_version().unwrap(), Some(token(doc)));
    }

    #[test]
    fn deterministic() {
        let generated = generate(500);
        let dir = TempDir::new();
        let mut index = rebuilt(&generated.doc, &dir, "a.sqlite");
        let other = rebuilt(&generated.doc, &dir, "b.sqlite");
        drop(other);
        let first = canonical_dump(&dir.path("a.sqlite"));
        // A second rebuild over the same file.
        index
            .rebuild_from(&generated.doc, &token(&generated.doc))
            .unwrap();
        drop(index);
        let again = canonical_dump(&dir.path("a.sqlite"));
        let separate = canonical_dump(&dir.path("b.sqlite"));
        assert!(first["nodes"].len() > 500);
        assert_eq!(first, again, "rebuilding in place");
        assert_eq!(first, separate, "rebuilding into a new file");
    }

    #[test]
    fn replaces_previous_content() {
        let big = generate(500);
        let small = generate(30);
        let dir = TempDir::new();
        let mut index = rebuilt(&big.doc, &dir, "index.sqlite");
        index.rebuild_from(&small.doc, &token(&small.doc)).unwrap();
        drop(index);
        let reference = rebuilt(&small.doc, &dir, "reference.sqlite");
        drop(reference);
        assert_eq!(
            canonical_dump(&dir.path("index.sqlite")),
            canonical_dump(&dir.path("reference.sqlite")),
            "nothing of the larger document is left"
        );
    }

    /// A document that reads fine until `fail` is reached.
    struct Failing<'a> {
        doc: &'a WorkspaceDoc,
        fail: &'static str,
    }

    impl WorkspaceRead for Failing<'_> {
        fn workspace(&self) -> Result<Option<Workspace>, ReadError> {
            self.doc.workspace()
        }
        fn people(&self) -> Result<Vec<Person>, ReadError> {
            self.doc.people()
        }
        fn peers(&self) -> Result<Vec<PeerInfo>, ReadError> {
            self.doc.peers()
        }
        fn workflows(&self) -> Result<Vec<Workflow>, ReadError> {
            if self.fail == "workflows" {
                return Err(ReadError::new("workflows are damaged"));
            }
            self.doc.workflows()
        }
        fn fields(&self) -> Result<Vec<FieldDef>, ReadError> {
            self.doc.fields()
        }
        fn nodes(&self) -> Result<Vec<NodeEntry>, ReadError> {
            self.doc.nodes()
        }
        fn description(&self, node: NodeId) -> Result<Option<String>, ReadError> {
            if self.fail == "description" && node == id(ids::NODE + 40) {
                return Err(ReadError::new("a description is damaged"));
            }
            self.doc.description(node)
        }
        fn history(&self) -> Result<keel_domain::HistoryRecords<'_>, ReadError> {
            let records = self.doc.history()?;
            if self.fail == "history" {
                // The walk gets going and then fails.
                return Ok(Box::new(records.take(3).chain(std::iter::once(Err(
                    ReadError::new("a commit is damaged"),
                )))));
            }
            Ok(records)
        }
    }

    #[test]
    fn read_error_keeps_previous_index() {
        let old = generate(30);
        let new = generate(60);
        let dir = TempDir::new();
        let mut index = rebuilt(&old.doc, &dir, "index.sqlite");
        let before = canonical_dump(&dir.path("index.sqlite"));
        for fail in ["workflows", "description", "history"] {
            let failing = Failing {
                doc: &new.doc,
                fail,
            };
            let err = index.rebuild_from(&failing, &token(&new.doc)).unwrap_err();
            assert!(matches!(err, IndexError::Read(_)), "{err}");
            assert_eq!(index.doc_version().unwrap(), Some(token(&old.doc)));
            assert_eq!(
                canonical_dump(&dir.path("index.sqlite")),
                before,
                "after {fail}"
            );
        }
    }

    #[test]
    fn write_error_keeps_previous_index() {
        let old = generate(30);
        let new = generate(60);
        let dir = TempDir::new();
        let mut index = rebuilt(&old.doc, &dir, "index.sqlite");
        let before = canonical_dump(&dir.path("index.sqlite"));
        // A trigger that refuses the first assignment row fails the rebuild after it already
        // emptied the tables and wrote people, workflows, fields and nodes.
        let other = Connection::open(dir.path("index.sqlite")).unwrap();
        other
            .execute_batch(
                "CREATE TRIGGER refuse BEFORE INSERT ON assignees \
                 BEGIN SELECT RAISE(ABORT, 'refused'); END;",
            )
            .unwrap();
        drop(other);
        let err = index.rebuild_from(&new.doc, &token(&new.doc)).unwrap_err();
        assert!(matches!(err, IndexError::Sqlite(_)), "{err}");
        assert_eq!(index.doc_version().unwrap(), Some(token(&old.doc)));
        // The trigger is the only difference.
        let conn = Connection::open(dir.path("index.sqlite")).unwrap();
        conn.execute_batch("DROP TRIGGER refuse").unwrap();
        drop(conn);
        let after = canonical_dump(&dir.path("index.sqlite"));
        assert_eq!(after, before);
    }

    #[test]
    fn dumps_tell_texts_apart_after_an_embedded_nul() {
        let dir = TempDir::new();
        let mut indexes = Vec::new();
        for (name, display_name) in [("a.sqlite", "A"), ("b.sqlite", "A\0B")] {
            let (index, _) = Index::open(&dir.path(name), b"").unwrap();
            let other = Connection::open(dir.path(name)).unwrap();
            other
                .execute(
                    "INSERT INTO people (id, kind, display_name, email, deleted) \
                     VALUES ('p', 'human', ?1, NULL, 0)",
                    [display_name],
                )
                .unwrap();
            indexes.push(index);
        }
        assert_ne!(
            indexes[0].canonical_dump().unwrap(),
            indexes[1].canonical_dump().unwrap(),
            "the library dump"
        );
        drop(indexes);
        assert_ne!(
            canonical_dump(&dir.path("a.sqlite")),
            canonical_dump(&dir.path("b.sqlite")),
            "the test dump"
        );
    }

    #[test]
    fn an_empty_document_gives_an_empty_index() {
        let clock = keel_domain::FixedClock::new(keel_domain::Timestamp::from_millis(1));
        let doc = WorkspaceDoc::new(id(1), &keel_domain::SeededIdSource::new(1), &clock).unwrap();
        let dir = TempDir::new();
        let index = rebuilt(&doc, &dir, "index.sqlite");
        drop(index);
        let dump = canonical_dump(&dir.path("index.sqlite"));
        for table in ["nodes", "people", "field_values", "nodes_fts", "assignees"] {
            assert!(dump[table].is_empty(), "{table}");
        }
    }

    #[test]
    #[ignore = "benchmark: run with --release -- --ignored rebuild_10k"]
    fn rebuild_10k() {
        let started = Instant::now();
        let generated = generate(10_000);
        println!(
            "generated the 10,000-item workspace in {:?}",
            started.elapsed()
        );
        let dir = TempDir::new();
        let (mut index, _) =
            Index::open(&dir.path("index.sqlite"), &token(&generated.doc)).unwrap();
        let started = Instant::now();
        index
            .rebuild_from(&generated.doc, &token(&generated.doc))
            .unwrap();
        let elapsed = started.elapsed();
        println!("rebuild_10k: rebuilt 10,003 nodes in {elapsed:?} (target: at most 5 s)");
        drop(index);
        let conn = Connection::open(dir.path("index.sqlite")).unwrap();
        assert_eq!(count(&conn, "nodes"), 10_003);
        assert_eq!(value_rows(&conn).len(), generated.valid_values.len());
        assert_eq!(generated.items, 10_000);
    }
}
