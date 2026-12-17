//! The incremental update at the index level: the rows it writes again equal a rebuild, also for
//! the dependencies between rows that a list of changed entities does not name, and a failing
//! update changes nothing.

#![allow(clippy::too_many_lines)]

mod common;

mod incremental {
    use keel_domain::{
        Direction, FieldDef, FieldId, FieldOption, FieldType, FieldValue, Filter, ItemQuery, Node,
        NodeEntry, NodeId, Page, Person, PersonId, Predicate, Rank, ReadError, SortKey, SortSpec,
        StatusCategory, Timestamp, Tombstone, TreeView, Workflow, WorkflowId, Workspace,
        WorkspaceRead,
    };
    use keel_index::{Applied, Index, IndexChange, IndexSource, IndexState, dump_of_rebuild};
    use keel_store::{Position, StoreError, WorkspaceDoc};
    use rusqlite::Connection;

    use crate::common::{TempDir, commit, generate, id, ids, latest_commit_history, token};

    /// The document as the index reads it, with an optional node whose read fails.
    struct Src<'a> {
        doc: &'a WorkspaceDoc,
        broken: Option<NodeId>,
    }

    fn unreadable(err: &StoreError) -> ReadError {
        ReadError::new(err.to_string())
    }

    impl WorkspaceRead for Src<'_> {
        fn workspace(&self) -> Result<Option<Workspace>, ReadError> {
            self.doc.workspace()
        }
        fn people(&self) -> Result<Vec<Person>, ReadError> {
            self.doc.people()
        }
        fn peers(&self) -> Result<Vec<keel_domain::PeerInfo>, ReadError> {
            self.doc.peers()
        }
        fn workflows(&self) -> Result<Vec<Workflow>, ReadError> {
            self.doc.workflows()
        }
        fn fields(&self) -> Result<Vec<FieldDef>, ReadError> {
            self.doc.fields()
        }
        fn nodes(&self) -> Result<Vec<NodeEntry>, ReadError> {
            self.doc.nodes()
        }
        fn description(&self, node: NodeId) -> Result<Option<String>, ReadError> {
            self.doc.description(node)
        }
        fn history(&self) -> Result<keel_domain::HistoryRecords<'_>, ReadError> {
            self.doc.history()
        }
    }

    impl IndexSource for Src<'_> {
        fn person(&self, id: PersonId) -> Result<Option<Person>, ReadError> {
            self.doc.get_person(id).map_err(|err| unreadable(&err))
        }
        fn workflow(&self, id: WorkflowId) -> Result<Option<Workflow>, ReadError> {
            self.doc.get_workflow(id).map_err(|err| unreadable(&err))
        }
        fn field(&self, id: FieldId) -> Result<Option<FieldDef>, ReadError> {
            self.doc.get_field(id).map_err(|err| unreadable(&err))
        }
        fn node(&self, id: NodeId) -> Result<Option<(Node, Option<NodeId>)>, ReadError> {
            if self.broken == Some(id) {
                return Err(ReadError::new("this node cannot be read"));
            }
            Ok(self
                .doc
                .get_node(id)
                .map_err(|err| unreadable(&err))?
                .map(|node| (node, self.doc.parent(id))))
        }
        fn children(&self, parent: Option<NodeId>) -> Result<Vec<NodeId>, ReadError> {
            self.doc.children(parent).map_err(|err| unreadable(&err))
        }
    }

    fn src(doc: &WorkspaceDoc) -> Src<'_> {
        Src { doc, broken: None }
    }

    /// An index built from `doc`, stored in `dir`.
    fn built(doc: &WorkspaceDoc, dir: &TempDir) -> Index {
        let (mut index, state) = Index::open(&dir.path("index.sqlite"), &token(doc)).unwrap();
        assert!(matches!(state, IndexState::NeedsRebuild(_)));
        index.rebuild_from(doc, &token(doc)).unwrap();
        index
    }

    fn assert_equals_rebuild(index: &Index, doc: &WorkspaceDoc) {
        let held = index.canonical_dump().unwrap();
        let fresh = dump_of_rebuild(doc).unwrap();
        for (table, rows) in &fresh {
            assert_eq!(held.get(table), Some(rows), "table {table} differs");
        }
    }

    fn project(n: u32) -> NodeId {
        id(ids::NODE + n)
    }

    /// The item of the generated workspace that is item number `i`.
    fn item(i: u32) -> NodeId {
        id(ids::NODE + 3 + i)
    }

    /// Writes the changes of `doc` (already committed) to `index`, which holds the document as
    /// of `before`, and returns how.
    fn apply(
        index: &mut Index,
        doc: &WorkspaceDoc,
        changes: &[IndexChange],
        before: &[u8],
    ) -> Applied {
        index
            .apply_changes(
                &src(doc),
                changes,
                &latest_commit_history(doc),
                before,
                &token(doc),
            )
            .unwrap()
    }

    #[test]
    fn a_created_node_shifts_the_positions_after_it() {
        let mut generated = generate(60);
        let dir = TempDir::new();
        let mut index = built(&generated.doc, &dir);
        let before = token(&generated.doc);
        let doc = &mut generated.doc;

        // A new task goes right after the first child of the first project: every later child
        // moves down one place, and only the new node is named.
        let first = doc.children(Some(project(0))).unwrap()[0];
        let mut added = doc.get_node(item(12)).unwrap().unwrap();
        added.id = id(0x7_0001);
        added.key = "AAA-900".parse().unwrap();
        added.title = "Added".to_owned();
        doc.create_node(&added, Some(project(0)), Position::After(first))
            .unwrap();
        commit(doc, 2);

        let rows_before = index.canonical_dump().unwrap()["nodes"].clone();
        assert_eq!(
            apply(&mut index, doc, &[IndexChange::Node(added.id)], &before),
            Applied::Incremental
        );
        assert_ne!(index.canonical_dump().unwrap()["nodes"], rows_before);
        assert_equals_rebuild(&index, doc);
        assert_eq!(index.doc_version().unwrap(), Some(token(doc)));
    }

    #[test]
    fn a_moved_subtree_follows_its_new_project_and_both_parents_are_renumbered() {
        let mut generated = generate(60);
        let dir = TempDir::new();
        let mut index = built(&generated.doc, &dir);
        let before = token(&generated.doc);
        let doc = &mut generated.doc;

        // Item 0 is an epic of the first project with tasks below it. Moving it to the second
        // project names only the epic: its tasks' project, and the positions in both parents,
        // follow from it.
        let epic = item(0);
        assert_ne!(doc.children(Some(epic)).unwrap().len(), 0);
        doc.move_node(epic, Some(project(1)), Position::Last)
            .unwrap();
        commit(doc, 2);
        assert_eq!(
            apply(&mut index, doc, &[IndexChange::Node(epic)], &before),
            Applied::Incremental
        );
        assert_equals_rebuild(&index, doc);
        let nodes = &index.canonical_dump().unwrap()["nodes"];
        let second = format!("'{}'", project(1));
        let below_epic = doc.children(Some(epic)).unwrap()[0];
        let row = nodes
            .iter()
            .find(|row| row.starts_with(&format!("'{below_epic}'")))
            .unwrap();
        assert!(row.contains(&second), "{row}");
    }

    #[test]
    fn a_project_that_follows_another_workflow_takes_its_items_with_it() {
        let mut generated = generate(30);
        let doc = &mut generated.doc;
        // A merged document can hold one status in two workflows (a status moved by one side
        // while the other added it elsewhere); the project's own workflow decides its category.
        let mut other = doc.get_workflow(id(ids::OTHER_WORKFLOW)).unwrap().unwrap();
        let mut shared = doc
            .get_workflow(id(ids::WORKFLOW))
            .unwrap()
            .unwrap()
            .status(id(ids::TODO))
            .unwrap()
            .clone();
        shared.category = StatusCategory::Done;
        other.statuses.push(shared);
        doc.put_workflow(&other).unwrap();
        commit(doc, 2);
        let dir = TempDir::new();
        let mut index = built(doc, &dir);
        let before = token(doc);
        assert!(
            index.canonical_dump().unwrap()["nodes"]
                .iter()
                .any(|row| row.contains("'todo'"))
        );

        // The project switches workflow; only the project is named, and the category of the
        // items on the shared status is read from the new workflow.
        let mut first = doc.get_node(project(0)).unwrap().unwrap();
        first.workflow = Some(id(ids::OTHER_WORKFLOW));
        doc.put_node_fields(&first).unwrap();
        commit(doc, 3);
        assert_eq!(
            apply(&mut index, doc, &[IndexChange::Node(first.id)], &before),
            Applied::Incremental
        );
        assert_equals_rebuild(&index, doc);
    }

    #[test]
    fn a_field_type_change_rebuilds_because_values_that_did_not_read_now_do() {
        let mut generated = generate(60);
        let doc = &mut generated.doc;
        // An item holds a number under the text field: it does not read as text, so it has no
        // row, and it will read as a number.
        let mut holder = doc
            .nodes()
            .unwrap()
            .into_iter()
            .find(|entry| !entry.node.field_values.contains_key(&id(ids::TEXT)))
            .unwrap()
            .node;
        holder
            .field_values
            .insert(id(ids::TEXT), FieldValue::Number(42.0).to_json());
        doc.put_node_fields(&holder).unwrap();
        commit(doc, 1);
        let dir = TempDir::new();
        let mut index = built(doc, &dir);
        let mut before = token(doc);
        let text_rows = || {
            let conn = Connection::open(dir.path("index.sqlite")).unwrap();
            conn.query_row(
                "SELECT count(*) FROM field_values WHERE node_id = ?1 AND field_id = ?2",
                [holder.id.to_string(), id::<FieldId>(ids::TEXT).to_string()],
                |row| row.get::<_, i64>(0),
            )
            .unwrap()
        };
        assert_eq!(text_rows(), 0);

        // Renaming a field is an incremental update.
        let mut text = doc.get_field(id(ids::TEXT)).unwrap().unwrap();
        text.name = "Renamed".to_owned();
        doc.put_field(&text).unwrap();
        commit(doc, 2);
        let changes = [IndexChange::Field(text.id)];
        assert_eq!(
            apply(&mut index, doc, &changes, &before),
            Applied::Incremental
        );
        assert_equals_rebuild(&index, doc);
        before = token(doc);

        // Giving it another type changes how the values of every item read, including values
        // that were stored as that type and had no row until now, and none of the items is
        // named.
        let rows_before = index.canonical_dump().unwrap()["field_values"].clone();
        text.field_type = FieldType::Number;
        doc.put_field(&text).unwrap();
        commit(doc, 3);
        assert_eq!(apply(&mut index, doc, &changes, &before), Applied::Rebuilt);
        assert_equals_rebuild(&index, doc);
        assert_ne!(index.canonical_dump().unwrap()["field_values"], rows_before);
        assert_eq!(text_rows(), 1);
    }

    #[test]
    fn a_new_option_of_a_field_rebuilds_because_values_naming_it_now_read() {
        let mut generated = generate(60);
        let doc = &mut generated.doc;
        // Some items hold a value naming an option the field does not define: no row.
        let unknown = id(ids::SINGLE_OPTION + 9);
        let holders = doc
            .nodes()
            .unwrap()
            .iter()
            .filter(|entry| {
                entry.node.field_values.get(&id(ids::SINGLE))
                    == Some(&keel_domain::FieldValue::SingleSelect(unknown).to_json())
            })
            .count();
        assert!(holders > 0);
        let dir = TempDir::new();
        let mut index = built(doc, &dir);
        let before = token(doc);
        let rows_before = index.canonical_dump().unwrap()["field_values"].clone();

        // The field gains that option; only the field is named, and the items holding a value
        // of it now read as having one.
        let mut single = doc.get_field(id(ids::SINGLE)).unwrap().unwrap();
        let last = single.options.last().unwrap().rank.clone();
        single.options.push(FieldOption {
            id: unknown,
            name: "Late".to_owned(),
            rank: Rank::after(&last),
            tombstone: None,
        });
        doc.put_field(&single).unwrap();
        commit(doc, 2);
        let changes = [IndexChange::Field(single.id)];
        assert_eq!(apply(&mut index, doc, &changes, &before), Applied::Rebuilt);
        assert_equals_rebuild(&index, doc);
        assert_eq!(
            index.canonical_dump().unwrap()["field_values"].len(),
            rows_before.len() + holders
        );
    }

    #[test]
    fn renaming_moving_or_deleting_the_options_a_field_has_is_incremental() {
        let mut generated = generate(60);
        let doc = &mut generated.doc;
        let dir = TempDir::new();
        let mut index = built(doc, &dir);
        let before = token(doc);

        let mut single = doc.get_field(id(ids::SINGLE)).unwrap().unwrap();
        single.options[0].name = "Renamed".to_owned();
        single.options[1].rank = Rank::after(&single.options[3].rank);
        single.options[2].tombstone = single.options[3].tombstone;
        doc.put_field(&single).unwrap();
        commit(doc, 2);
        let changes = [IndexChange::Field(single.id)];
        assert_eq!(
            apply(&mut index, doc, &changes, &before),
            Applied::Incremental
        );
        assert_equals_rebuild(&index, doc);
    }

    /// The deleted nodes in the order a sort by the time of deletion gives, ID by ID.
    fn by_deletion(index: &Index, doc: &WorkspaceDoc, direction: Direction) -> Vec<NodeId> {
        let query = ItemQuery {
            filter: Filter::Predicate(Predicate::Deleted { deleted: true }),
            sort: vec![SortSpec {
                key: SortKey::DeletedAt,
                direction,
            }],
            include_deleted: true,
            page: Page {
                limit: 1_000,
                offset: 0,
            },
        };
        match index.query_items(&query, &token(doc)).unwrap() {
            keel_index::ItemList::Items(rows) => rows.ids(),
            keel_index::ItemList::OtherVersion => panic!("the file records another version"),
        }
    }

    /// `order` without the nodes that are not in `wanted`: the generated workspace has deleted
    /// nodes of its own.
    fn among(order: &[NodeId], wanted: &[NodeId]) -> Vec<NodeId> {
        order
            .iter()
            .copied()
            .filter(|node| wanted.contains(node))
            .collect()
    }

    #[test]
    fn the_deletion_order_of_an_updated_index_is_that_of_a_rebuilt_one() {
        let mut generated = generate(60);
        let doc = &mut generated.doc;
        let dir = TempDir::new();
        let mut index = built(doc, &dir);
        let (first_dir, restored_dir, deleted_again_dir) =
            (TempDir::new(), TempDir::new(), TempDir::new());

        // Deleted in an order that is neither the rank order nor the ID order of the items.
        let victims = [item(20), item(3), item(11)];
        let mut at = 2;
        for (round, victim) in victims.into_iter().enumerate() {
            let before = token(doc);
            doc.set_tombstone(
                victim,
                &Tombstone::new(
                    Timestamp::from_millis(5_000 + 1_000 * i64::try_from(round).unwrap()),
                    id::<PersonId>(0x100),
                ),
            )
            .unwrap();
            commit(doc, at);
            at += 1;
            assert_eq!(
                apply(&mut index, doc, &[IndexChange::Node(victim)], &before),
                Applied::Incremental
            );
        }
        let fresh = built(doc, &first_dir);
        assert_equals_rebuild(&index, doc);
        for direction in [Direction::Ascending, Direction::Descending] {
            let updated = by_deletion(&index, doc, direction);
            assert_eq!(updated, by_deletion(&fresh, doc, direction));
            let mut wanted = victims.to_vec();
            if direction == Direction::Descending {
                wanted.reverse();
            }
            assert_eq!(among(&updated, &victims), wanted);
        }

        // Restoring the newest deletion takes it out of the order; deleting it again puts it
        // at the front.
        let restored = victims[2];
        let before = token(doc);
        doc.clear_tombstone(restored).unwrap();
        commit(doc, at);
        at += 1;
        assert_eq!(
            apply(&mut index, doc, &[IndexChange::Node(restored)], &before),
            Applied::Incremental
        );
        let fresh = built(doc, &restored_dir);
        assert_equals_rebuild(&index, doc);
        assert_eq!(
            among(&by_deletion(&index, doc, Direction::Descending), &victims),
            [victims[1], victims[0]]
        );
        assert_eq!(
            by_deletion(&index, doc, Direction::Descending),
            by_deletion(&fresh, doc, Direction::Descending)
        );

        let before = token(doc);
        doc.set_tombstone(
            restored,
            &Tombstone::new(Timestamp::from_millis(9_000), id::<PersonId>(0x100)),
        )
        .unwrap();
        commit(doc, at);
        assert_eq!(
            apply(&mut index, doc, &[IndexChange::Node(restored)], &before),
            Applied::Incremental
        );
        let fresh = built(doc, &deleted_again_dir);
        assert_equals_rebuild(&index, doc);
        assert_eq!(
            among(&by_deletion(&index, doc, Direction::Descending), &victims),
            [restored, victims[1], victims[0]]
        );
        assert_eq!(
            by_deletion(&index, doc, Direction::Ascending),
            by_deletion(&fresh, doc, Direction::Ascending)
        );
    }

    /// The nodes whose search entry is stored under the rowid its `search_rows` row names, and
    /// the number of search entries.
    fn search_entries(path: &std::path::Path) -> (i64, i64) {
        let conn = Connection::open(path).unwrap();
        let count = |sql: &str| conn.query_row(sql, [], |row| row.get::<_, i64>(0)).unwrap();
        (
            count(
                "SELECT count(*) FROM nodes_fts f JOIN search_rows s ON s.rowid = f.rowid \
                 WHERE s.node_id = f.node_id",
            ),
            count("SELECT count(*) FROM nodes_fts"),
        )
    }

    fn found(path: &std::path::Path, word: &str) -> Vec<String> {
        let conn = Connection::open(path).unwrap();
        conn.prepare("SELECT node_id FROM nodes_fts WHERE nodes_fts MATCH ?1")
            .unwrap()
            .query_map([word], |row| row.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    }

    #[test]
    fn a_rewritten_node_keeps_one_search_entry_that_is_stored_by_rowid() {
        let mut generated = generate(60);
        let dir = TempDir::new();
        let path = dir.path("index.sqlite");
        let mut index = built(&generated.doc, &dir);
        let (stored_by_rowid, entries) = search_entries(&path);
        assert_eq!(entries, 63);
        assert_eq!(stored_by_rowid, entries, "after a rebuild");
        let before = token(&generated.doc);
        let doc = &mut generated.doc;

        let mut changed = doc.get_node(item(1)).unwrap().unwrap();
        let old_title = std::mem::replace(&mut changed.title, "Zebrafish".to_owned());
        doc.put_node_fields(&changed).unwrap();
        commit(doc, 2);
        assert_eq!(
            apply(&mut index, doc, &[IndexChange::Node(changed.id)], &before),
            Applied::Incremental
        );
        assert_equals_rebuild(&index, doc);
        assert_eq!(search_entries(&path), (entries, entries), "after an update");
        assert_eq!(found(&path, "zebrafish"), vec![changed.id.to_string()]);
        let old = found(&path, &format!("title:\"{old_title}\""));
        assert!(!old.contains(&changed.id.to_string()), "{old:?}");
    }

    #[test]
    fn an_index_recorded_at_another_version_is_not_patched_and_not_written() {
        let mut generated = generate(30);
        let doc = &mut generated.doc;
        let dir = TempDir::new();
        let mut index = built(doc, &dir);
        let held = index.canonical_dump().unwrap();
        let recorded = index.doc_version().unwrap();

        let mut changed = doc.get_node(item(1)).unwrap().unwrap();
        changed.title = "Changed".to_owned();
        doc.put_node_fields(&changed).unwrap();
        // A second, unnamed change: patching would miss it.
        let mut other = doc.get_node(item(2)).unwrap().unwrap();
        other.title = "Unnamed".to_owned();
        doc.put_node_fields(&other).unwrap();
        commit(doc, 2);
        let applied = apply(
            &mut index,
            doc,
            &[IndexChange::Node(changed.id)],
            b"a version the index does not record",
        );
        assert_eq!(applied, Applied::Stale);
        assert_eq!(index.canonical_dump().unwrap(), held, "nothing was written");
        assert_eq!(index.doc_version().unwrap(), recorded);
    }

    #[test]
    fn a_rebuild_that_needs_the_whole_index_is_refused_when_the_file_moved() {
        let mut generated = generate(60);
        let doc = &mut generated.doc;
        let dir = TempDir::new();
        let mut index = built(doc, &dir);
        let before = token(doc);
        let held = index.canonical_dump().unwrap();

        // The field gains an option, which makes the update rebuild; the file records another
        // version than the one the update expects, so nothing is written.
        let mut single = doc.get_field(id(ids::SINGLE)).unwrap().unwrap();
        let last = single.options.last().unwrap().rank.clone();
        single.options.push(FieldOption {
            id: id(ids::SINGLE_OPTION + 9),
            name: "Late".to_owned(),
            rank: Rank::after(&last),
            tombstone: None,
        });
        doc.put_field(&single).unwrap();
        commit(doc, 2);
        let applied = apply(
            &mut index,
            doc,
            &[IndexChange::Field(single.id)],
            b"another version",
        );
        assert_eq!(applied, Applied::Stale);
        assert_eq!(index.canonical_dump().unwrap(), held);
        assert_eq!(index.doc_version().unwrap(), Some(before));
    }

    #[test]
    fn a_guarded_rebuild_writes_only_a_file_that_records_what_it_expects() {
        let mut generated = generate(30);
        let doc = &mut generated.doc;
        let dir = TempDir::new();
        let (mut index, _) = Index::open(&dir.path("index.sqlite"), &token(doc)).unwrap();
        let source = src(doc);
        let first = token(doc);

        // A file with no completed rebuild records nothing.
        assert!(
            !index
                .rebuild_from_if_recorded(&source, &first, Some(b"something"))
                .unwrap()
        );
        assert_eq!(index.doc_version().unwrap(), None);
        assert!(
            index
                .rebuild_from_if_recorded(&source, &first, None)
                .unwrap()
        );
        assert_eq!(index.doc_version().unwrap(), Some(first.clone()));

        // Now it records `first`: an expectation of nothing, or of another version, is refused
        // and the rows and the version stay as they are.
        let held = index.canonical_dump().unwrap();
        assert!(
            !index
                .rebuild_from_if_recorded(&source, b"second", None)
                .unwrap()
        );
        assert!(
            !index
                .rebuild_from_if_recorded(&source, b"second", Some(b"another"))
                .unwrap()
        );
        assert_eq!(index.doc_version().unwrap(), Some(first.clone()));
        assert_eq!(index.canonical_dump().unwrap(), held);
        assert!(
            index
                .rebuild_from_if_recorded(&source, b"second", Some(&first))
                .unwrap()
        );
        assert_eq!(index.doc_version().unwrap(), Some(b"second".to_vec()));
    }

    #[test]
    fn a_failed_update_changes_nothing() {
        let mut generated = generate(30);
        let doc = &mut generated.doc;
        let dir = TempDir::new();
        let mut index = built(doc, &dir);
        let before = token(doc);
        let rows = index.canonical_dump().unwrap();

        let mut first = doc.get_node(item(1)).unwrap().unwrap();
        first.title = "Changed".to_owned();
        doc.put_node_fields(&first).unwrap();
        let mut second = doc.get_node(item(2)).unwrap().unwrap();
        second.title = "Unreadable".to_owned();
        doc.put_node_fields(&second).unwrap();
        commit(doc, 2);

        // The first node is written, then the second cannot be read: nothing stays.
        let broken = Src {
            doc,
            broken: Some(second.id),
        };
        let changes = [IndexChange::Node(first.id), IndexChange::Node(second.id)];
        let error = index
            .apply_changes(
                &broken,
                &changes,
                &latest_commit_history(doc),
                &before,
                &token(doc),
            )
            .unwrap_err();
        assert!(matches!(error, keel_index::IndexError::Read(_)), "{error}");
        assert_eq!(index.canonical_dump().unwrap(), rows);
        assert_eq!(index.doc_version().unwrap(), Some(before.clone()));

        // The same update with a readable document goes through.
        assert_eq!(
            apply(&mut index, doc, &changes, &before),
            Applied::Incremental
        );
        assert_equals_rebuild(&index, doc);
    }

    #[test]
    fn people_and_workflows_are_written_again_with_their_dependents() {
        let mut generated = generate(60);
        let doc = &mut generated.doc;
        let dir = TempDir::new();
        let mut index = built(doc, &dir);
        let before = token(doc);

        let mut ada = doc.get_person(id(0x100)).unwrap().unwrap();
        ada.display_name = "Ada Lovelace".to_owned();
        doc.put_person(&ada).unwrap();
        // A status changes category: the items on it, which are not named, follow.
        let mut workflow = doc.get_workflow(id(ids::WORKFLOW)).unwrap().unwrap();
        for status in &mut workflow.statuses {
            if status.id == id(ids::TODO) {
                status.category = StatusCategory::Done;
            }
        }
        doc.put_workflow(&workflow).unwrap();
        commit(doc, 2);
        let changes = [
            IndexChange::Person(ada.id),
            IndexChange::Workflow(workflow.id),
        ];
        assert_eq!(
            apply(&mut index, doc, &changes, &before),
            Applied::Incremental
        );
        assert_equals_rebuild(&index, doc);
    }

    #[test]
    fn the_entities_the_history_since_a_version_names_catch_the_index_up() {
        let mut generated = generate(60);
        let dir = TempDir::new();
        let mut index = built(&generated.doc, &dir);
        let before = token(&generated.doc);
        let since = generated.doc.version().unwrap();
        let doc = &mut generated.doc;

        // Two commits: an item is retitled and given a description, and a new one is added.
        let mut edited = doc.get_node(item(5)).unwrap().unwrap();
        edited.title = "Retitled".to_owned();
        doc.put_node_fields(&edited).unwrap();
        doc.set_description(edited.id, "found by search").unwrap();
        commit(doc, 2);
        let first = doc.children(Some(project(0))).unwrap()[0];
        let mut added = doc.get_node(item(12)).unwrap().unwrap();
        added.id = id(0x7_0001);
        added.key = "AAA-900".parse().unwrap();
        added.title = "Added".to_owned();
        doc.create_node(&added, Some(project(0)), Position::After(first))
            .unwrap();
        commit(doc, 3);

        let found = doc
            .history_since(&since)
            .unwrap()
            .expect("a version it holds");
        let changes = IndexChange::from_history_since(&found.records, &found.changed)
            .expect("everything placed");
        assert_eq!(changes.len(), 2);
        assert!(changes.contains(&IndexChange::Node(edited.id)));
        assert!(changes.contains(&IndexChange::Node(added.id)));
        assert_eq!(
            index
                .apply_changes(&src(doc), &changes, &found.records, &before, &token(doc))
                .unwrap(),
            Applied::Incremental
        );
        assert_equals_rebuild(&index, doc);
    }

    #[test]
    fn history_that_names_no_entity_leaves_the_rows_to_a_rebuild() {
        let mut generated = generate(10);
        let doc = &mut generated.doc;
        let since = doc.version().unwrap();
        let mut edited = doc.get_node(item(1)).unwrap().unwrap();
        edited.title = "Retitled".to_owned();
        doc.put_node_fields(&edited).unwrap();
        commit(doc, 2);
        let mut records = doc.history_since(&since).unwrap().unwrap().records;
        assert!(IndexChange::from_history_since(&records, &[]).is_some());
        let mut unplaced = records[0].clone();
        unplaced.entity = keel_domain::HistoryEntity::Unplaced;
        records.push(unplaced);
        assert_eq!(IndexChange::from_history_since(&records, &[]), None);
        // The workspace and a saved view have no rows; naming them asks for nothing.
        records.pop();
        let mut workspace = records[0].clone();
        workspace.entity = keel_domain::HistoryEntity::Workspace(id(1));
        let mut view = records[0].clone();
        view.entity = keel_domain::HistoryEntity::View(id(2));
        records.extend([workspace, view]);
        assert_eq!(
            IndexChange::from_history_since(&records, &[]),
            Some(vec![IndexChange::Node(edited.id)])
        );
    }

    #[test]
    fn nodes_marked_by_a_deletion_read_the_tombstone_that_wins_a_concurrent_one() {
        let mut generated = generate(60);
        let doc = &mut generated.doc;
        let template = doc.get_node(item(12)).unwrap().unwrap();
        let make = |number: u32, title: &str| {
            let mut node = template.clone();
            node.id = id(0x7_0000 + number);
            node.key = format!("AAA-{}", 900 + number).parse().unwrap();
            node.title = title.to_owned();
            node
        };
        // A task with two subtasks.
        let (parent, first, second) = (make(1, "Parent"), make(2, "First"), make(3, "Second"));
        doc.create_node(&parent, Some(project(0)), Position::Last)
            .unwrap();
        doc.create_node(&first, Some(parent.id), Position::Last)
            .unwrap();
        doc.create_node(&second, Some(parent.id), Position::Last)
            .unwrap();
        commit(doc, 2);
        let dir = TempDir::new();
        let mut index = built(doc, &dir);
        let mut other = WorkspaceDoc::from_snapshot(&doc.export_snapshot().unwrap()).unwrap();
        other.set_peer_id(keel_domain::PeerId::new(2)).unwrap();

        // Both delete the parent, each marking one subtask; the other replica's deletion wins.
        let deleted =
            |at: i64, by: u32| Tombstone::new(Timestamp::from_millis(at), id::<PersonId>(by));
        let base = token(doc);
        doc.set_tombstone(parent.id, &deleted(5_000, 0x100))
            .unwrap();
        doc.set_mark(first.id, parent.id).unwrap();
        commit(doc, 3);
        assert_eq!(
            apply(
                &mut index,
                doc,
                &[IndexChange::Node(parent.id), IndexChange::Node(first.id)],
                &base,
            ),
            Applied::Incremental
        );
        let mut retitled = other.get_node(item(1)).unwrap().unwrap();
        retitled.title = "Raises the clock".to_owned();
        other.put_node_fields(&retitled).unwrap();
        commit(&mut other, 4);
        other
            .set_tombstone(parent.id, &deleted(9_000, 0x101))
            .unwrap();
        other.set_mark(second.id, parent.id).unwrap();
        commit(&mut other, 5);

        let before = token(doc);
        let since = doc.version().unwrap();
        let blob = other.export_updates_since(&since).unwrap();
        doc.import(&blob).unwrap();
        assert_eq!(
            doc.get_node(first.id)
                .unwrap()
                .unwrap()
                .tombstone
                .unwrap()
                .deleted_by,
            id::<PersonId>(0x101),
            "the marked subtask reads the tombstone that won"
        );
        let found = doc.history_since(&since).unwrap().unwrap();
        let changes = IndexChange::from_history_since(&found.records, &[]).unwrap();
        assert!(
            !changes.contains(&IndexChange::Node(first.id)),
            "the commits do not name it"
        );
        assert_eq!(
            index
                .apply_changes(&src(doc), &changes, &found.records, &before, &token(doc))
                .unwrap(),
            Applied::Incremental
        );
        assert_equals_rebuild(&index, doc);
    }

    #[test]
    fn a_node_whose_state_changed_without_a_record_naming_it_is_written_again() {
        let mut generated = generate(60);
        let doc = &mut generated.doc;
        let task = item(5);
        let deleted = |at: i64| Tombstone::new(Timestamp::from_millis(at), id::<PersonId>(0x100));
        // The task is deleted and restored in one commit, once before the replicas part.
        doc.set_tombstone(task, &deleted(1_000)).unwrap();
        doc.clear_tombstone(task).unwrap();
        commit(doc, 2);
        let mut other = WorkspaceDoc::from_snapshot(&doc.export_snapshot().unwrap()).unwrap();
        other.set_peer_id(keel_domain::PeerId::new(2)).unwrap();

        // This replica deletes the task. The other deletes and restores it in a commit whose
        // writes are the later ones: the task is live in the merged document, and the other's
        // commit, taken on its own, changes nothing about it.
        doc.set_tombstone(task, &deleted(5_000)).unwrap();
        commit(doc, 3);
        let dir = TempDir::new();
        let mut index = built(doc, &dir);
        for round in 0..3 {
            let mut edited = other.get_node(item(1)).unwrap().unwrap();
            edited.title = format!("Edit {round}");
            other.put_node_fields(&edited).unwrap();
            commit(&mut other, 4 + round);
        }
        other.set_tombstone(task, &deleted(9_000)).unwrap();
        other.clear_tombstone(task).unwrap();
        commit(&mut other, 8);

        let before = token(doc);
        let since = doc.version().unwrap();
        let blob = other.export_updates_since(&since).unwrap();
        doc.import(&blob).unwrap();
        assert_eq!(doc.get_node(task).unwrap().unwrap().tombstone, None);
        let found = doc.history_since(&since).unwrap().unwrap();
        assert!(
            !IndexChange::from_history_since(&found.records, &[])
                .unwrap()
                .contains(&IndexChange::Node(task)),
            "the records do not name the task"
        );
        let changes = IndexChange::from_history_since(&found.records, &found.changed).unwrap();
        assert!(changes.contains(&IndexChange::Node(task)));
        assert_eq!(
            index
                .apply_changes(&src(doc), &changes, &found.records, &before, &token(doc))
                .unwrap(),
            Applied::Incremental
        );
        assert_equals_rebuild(&index, doc);
    }

    #[test]
    fn entities_that_changed_are_listed_once_with_the_ones_the_records_name() {
        let mut generated = generate(10);
        let doc = &mut generated.doc;
        let since = doc.version().unwrap();
        let mut edited = doc.get_node(item(1)).unwrap().unwrap();
        edited.title = "Retitled".to_owned();
        doc.put_node_fields(&edited).unwrap();
        commit(doc, 2);
        let found = doc.history_since(&since).unwrap().unwrap();
        let named = keel_domain::HistoryEntity::Node(item(1));
        assert!(found.changed.contains(&named));
        assert_eq!(
            IndexChange::from_history_since(&found.records, &found.changed),
            Some(vec![IndexChange::Node(edited.id)])
        );
        let mut unplaced = found.changed.clone();
        unplaced.push(keel_domain::HistoryEntity::Unplaced);
        assert_eq!(
            IndexChange::from_history_since(&found.records, &unplaced),
            None
        );
    }
}
