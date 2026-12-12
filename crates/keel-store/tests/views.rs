//! Saved views in the document: the `views` root map, how its rows merge between replicas, and
//! that a stored view survives what the store does to a document (snapshots, compaction).

mod common;

mod views {
    use std::fs;
    use std::path::PathBuf;

    use keel_domain::{
        ColumnKey, Direction, FieldId, Filter, FixedClock, GroupKey, MAX_FILTER_DEPTH, NodeId,
        PersonId, Predicate, Rank, SavedView, SeededIdSource, SortKey, SortSpec, StatusId, TextOp,
        Timestamp, Tombstone, ViewKind, ViewScope,
    };
    use keel_store::{PeerPolicy, Store, WorkspaceDoc};

    use crate::common::{audit, commit, fork, id, meta, new_doc, sync};

    fn view(n: u32, name: &str) -> SavedView {
        SavedView {
            id: id(0x6000 + n),
            name: name.to_owned(),
            kind: ViewKind::Board,
            scope: ViewScope::Workspace,
            filter: Filter::Predicate(Predicate::Title {
                op: TextOp::Contains,
                value: "api".to_owned(),
            }),
            sort: vec![SortSpec {
                key: SortKey::DueDate,
                direction: Direction::Descending,
            }],
            group_by: Some(GroupKey::Status),
            columns: vec![ColumnKey::Title, ColumnKey::Status],
            rank: Rank::first(),
            audit: audit(),
            tombstone: None,
        }
    }

    fn other_filter() -> Filter {
        Filter::Predicate(Predicate::Unassigned)
    }

    fn put(doc: &mut WorkspaceDoc, view: &SavedView, n: u32) {
        doc.put_view(view).unwrap();
        commit(doc, n);
    }

    /// A document that holds `base` and two replicas of it.
    fn replicas(base: &SavedView) -> (WorkspaceDoc, WorkspaceDoc) {
        let mut origin = new_doc(1);
        put(&mut origin, base, 1);
        let a = fork(&mut origin, 2);
        let b = fork(&mut origin, 3);
        (a, b)
    }

    // A view a newer build wrote can carry a field this build does not know in its scope, filter,
    // sort, grouping or columns. The types are lenient where the document is read, so the view is
    // read with the field dropped; only a command or a query (`create_view`, `items`) refuses
    // one (`wire_format.rs` in `keel-core`). The row is written the way another build writes it,
    // as JSON text under the keys `put_view` uses, not through a command.
    #[test]
    fn a_stored_view_with_an_unknown_nested_field_still_reads() {
        let project = id::<NodeId>(1);
        let written = SavedView {
            scope: ViewScope::Project { project },
            filter: Filter::And(vec![Filter::Predicate(Predicate::Unassigned)]),
            sort: vec![SortSpec {
                key: SortKey::Title,
                direction: Direction::Ascending,
            }],
            group_by: Some(GroupKey::Status),
            columns: vec![ColumnKey::Title],
            ..view(1, "From a newer build")
        };
        let mut doc = new_doc(1);
        put(&mut doc, &written, 1);

        let raw = loro::LoroDoc::new();
        raw.import(&doc.export_snapshot().unwrap()).unwrap();
        let Some(loro::ValueOrContainer::Container(loro::Container::Map(row))) =
            raw.get_map("views").get(&written.id.to_string())
        else {
            panic!("the view is a row of the views map");
        };
        let newer = [
            (
                "scope",
                format!(r#"{{"type":"project","project":"{project}","archived":true}}"#),
            ),
            (
                "filter",
                r#"{"type":"and","value":[{"type":"predicate","value":{"type":"unassigned","people":[]},"hint":1}],"future":true}"#.to_owned(),
            ),
            (
                "sort",
                r#"[{"key":{"type":"title","collate":"nocase"},"direction":"ascending","nulls":"last"}]"#.to_owned(),
            ),
            ("group_by", r#"{"type":"status","collapsed":true}"#.to_owned()),
            ("columns", r#"[{"type":"title","width":10}]"#.to_owned()),
        ];
        for (key, json) in newer {
            row.insert(key, json).unwrap();
        }
        raw.commit();
        let loaded =
            WorkspaceDoc::from_snapshot(&raw.export(loro::ExportMode::Snapshot).unwrap()).unwrap();

        assert_ne!(
            loaded.canonical_export(),
            doc.canonical_export(),
            "the row was rewritten"
        );
        assert_eq!(loaded.get_view(written.id).unwrap(), Some(written.clone()));
        let stored = loaded.views().unwrap();
        assert_eq!(stored.views, [written]);
        assert_eq!(stored.unreadable.len(), 0);
    }

    #[test]
    fn a_view_reads_back_as_written() {
        let mut doc = new_doc(1);
        let written = SavedView {
            scope: ViewScope::Project {
                project: id::<NodeId>(1),
            },
            group_by: Some(GroupKey::Custom {
                field: id::<FieldId>(0x30),
            }),
            ..view(1, "Sprint")
        };
        put(&mut doc, &written, 1);
        assert_eq!(doc.get_view(written.id).unwrap(), Some(written.clone()));
        let none = SavedView {
            group_by: None,
            ..view(2, "No grouping")
        };
        put(&mut doc, &none, 2);
        let stored = doc.views().unwrap();
        assert_eq!(stored.views, [written, none]);
        assert_eq!(stored.unreadable.len(), 0);
        assert_eq!(doc.get_view(id(0x7777)).unwrap(), None);
        // A document survives a snapshot round trip with its views.
        let bytes = doc.export_snapshot().unwrap();
        let loaded = WorkspaceDoc::from_snapshot(&bytes).unwrap();
        assert_eq!(loaded.views().unwrap(), stored);
        assert_eq!(loaded.canonical_export(), doc.canonical_export());
    }

    #[test]
    fn concurrent_edits_of_different_properties_merge() {
        let base = view(1, "Open work");
        let (mut a, mut b) = replicas(&base);

        // A renames the view; B changes its filter.
        let renamed = SavedView {
            name: "Open work, renamed".to_owned(),
            ..base.clone()
        };
        let refiltered = SavedView {
            filter: other_filter(),
            ..base.clone()
        };
        put(&mut a, &renamed, 10);
        put(&mut b, &refiltered, 11);
        sync(&mut a, &mut b);

        let expected = SavedView {
            name: renamed.name.clone(),
            filter: other_filter(),
            ..base.clone()
        };
        assert_eq!(a.get_view(base.id).unwrap(), Some(expected.clone()));
        assert_eq!(b.get_view(base.id).unwrap(), Some(expected));
        assert_eq!(a.canonical_export(), b.canonical_export());
        assert_eq!(a.views().unwrap().views.len(), 1);
    }

    #[test]
    fn concurrent_edits_of_every_other_property_merge_too() {
        let base = view(1, "Open work");
        let (mut a, mut b) = replicas(&base);
        let by_a = SavedView {
            kind: ViewKind::List,
            sort: Vec::new(),
            columns: vec![ColumnKey::Key],
            ..base.clone()
        };
        let by_b = SavedView {
            group_by: None,
            rank: Rank::after(&Rank::first()),
            scope: ViewScope::Project {
                project: id::<NodeId>(1),
            },
            ..base.clone()
        };
        put(&mut a, &by_a, 10);
        put(&mut b, &by_b, 11);
        sync(&mut a, &mut b);
        let merged = SavedView {
            kind: by_a.kind,
            sort: by_a.sort.clone(),
            columns: by_a.columns.clone(),
            group_by: by_b.group_by,
            rank: by_b.rank.clone(),
            scope: by_b.scope,
            ..base.clone()
        };
        assert_eq!(a.get_view(base.id).unwrap(), Some(merged.clone()));
        assert_eq!(b.get_view(base.id).unwrap(), Some(merged));
    }

    #[test]
    fn two_replicas_that_change_the_filter_keep_one_whole_filter() {
        let base = view(1, "Open work");
        let (mut a, mut b) = replicas(&base);
        let by_a = SavedView {
            filter: other_filter(),
            ..base.clone()
        };
        let by_b = SavedView {
            filter: Filter::Not(Box::new(Filter::Predicate(Predicate::NoPriority))),
            ..base.clone()
        };
        put(&mut a, &by_a, 10);
        put(&mut b, &by_b, 11);
        sync(&mut a, &mut b);
        let on_a = a.get_view(base.id).unwrap().unwrap();
        let on_b = b.get_view(base.id).unwrap().unwrap();
        assert_eq!(on_a, on_b, "both replicas read one filter");
        assert!(
            on_a.filter == by_a.filter || on_a.filter == by_b.filter,
            "the filter is one of the two written, not a mix: {:?}",
            on_a.filter
        );
    }

    #[test]
    fn a_rename_and_a_delete_of_one_view_both_survive() {
        let base = view(1, "Open work");
        let (mut a, mut b) = replicas(&base);
        let tombstone = Tombstone::new(Timestamp::from_millis(9_000), id::<PersonId>(0x10));
        let deleted = SavedView {
            tombstone: Some(tombstone),
            ..base.clone()
        };
        let renamed = SavedView {
            name: "Renamed meanwhile".to_owned(),
            ..base.clone()
        };
        put(&mut a, &deleted, 10);
        put(&mut b, &renamed, 11);
        sync(&mut a, &mut b);
        for doc in [&a, &b] {
            let merged = doc.get_view(base.id).unwrap().unwrap();
            assert_eq!(merged.tombstone, Some(tombstone), "the view stays deleted");
            assert_eq!(merged.name, "Renamed meanwhile", "the edit is kept");
        }
        assert_eq!(a.canonical_export(), b.canonical_export());
    }

    #[test]
    fn views_created_on_two_replicas_are_both_kept() {
        let mut origin = new_doc(1);
        commit_nothing(&mut origin);
        let mut a = fork(&mut origin, 2);
        let mut b = fork(&mut origin, 3);
        put(&mut a, &view(1, "From A"), 10);
        put(&mut b, &view(2, "From B"), 11);
        sync(&mut a, &mut b);
        for doc in [&a, &b] {
            let names: Vec<String> = doc
                .views()
                .unwrap()
                .views
                .into_iter()
                .map(|view| view.name)
                .collect();
            assert_eq!(names, ["From A", "From B"]);
        }
        assert_eq!(a.canonical_export(), b.canonical_export());
    }

    fn commit_nothing(doc: &mut WorkspaceDoc) {
        assert!(doc.commit(&meta(0)).unwrap().is_none());
    }

    #[test]
    fn rewriting_what_the_document_holds_adds_no_change() {
        let mut doc = new_doc(1);
        let written = view(1, "Open work");
        put(&mut doc, &written, 1);
        doc.put_view(&written).unwrap();
        assert!(doc.commit(&meta(2)).unwrap().is_none());
    }

    #[test]
    fn a_view_that_cannot_be_encoded_writes_nothing() {
        let mut doc = new_doc(1);
        let broken = SavedView {
            filter: Filter::Predicate(Predicate::Custom {
                field: id::<FieldId>(0x30),
                op: keel_domain::CustomOp::Number {
                    op: keel_domain::Compare::Equals,
                    value: f64::NAN,
                },
            }),
            ..view(1, "Broken")
        };
        assert!(doc.put_view(&broken).is_err());
        assert!(
            doc.commit(&meta(1)).unwrap().is_none(),
            "nothing was written"
        );
        assert_eq!(doc.views().unwrap().views.len(), 0);
    }

    #[test]
    fn a_view_naming_things_that_do_not_exist_loads_as_stored() {
        // Nothing in this document is a field, status, person or project with these IDs, and the
        // filter and name are beyond what `validate` accepts: the read returns it unchanged.
        let mut deep = Filter::default();
        for _ in 0..=MAX_FILTER_DEPTH {
            deep = Filter::Not(Box::new(deep));
        }
        let dangling = SavedView {
            name: "  ".to_owned(),
            scope: ViewScope::Project {
                project: id::<NodeId>(0x99),
            },
            filter: Filter::And(vec![
                Filter::Predicate(Predicate::Status {
                    statuses: vec![id::<StatusId>(0x98)],
                }),
                Filter::Predicate(Predicate::Assignee {
                    people: vec![id::<PersonId>(0x97)],
                }),
                deep,
            ]),
            sort: vec![
                SortSpec {
                    key: SortKey::Custom {
                        field: id::<FieldId>(0x96)
                    },
                    direction: Direction::Ascending
                };
                20
            ],
            group_by: Some(GroupKey::Custom {
                field: id::<FieldId>(0x96),
            }),
            columns: vec![ColumnKey::Custom {
                field: id::<FieldId>(0x96),
            }],
            ..view(1, "unused")
        };
        assert!(dangling.validate().is_err());
        let mut doc = new_doc(1);
        put(&mut doc, &dangling, 1);
        let before = doc.canonical_export();
        assert_eq!(doc.get_view(dangling.id).unwrap(), Some(dangling.clone()));
        assert_eq!(doc.views().unwrap().views, [dangling]);
        assert_eq!(doc.canonical_export(), before, "reading writes nothing");
        assert!(doc.commit(&meta(2)).unwrap().is_none());
    }

    struct Folder(PathBuf);

    impl Drop for Folder {
        fn drop(&mut self) {
            // The directory is this test's own.
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn folder(name: &str) -> Folder {
        let path = std::env::temp_dir().join(format!(
            "keel-views-{}-{name}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        Folder(path)
    }

    #[test]
    fn views_survive_a_close_a_compaction_and_a_reopen() {
        let dir = folder("compact");
        let clock = FixedClock::new(Timestamp::from_millis(1_760_000_000_000));
        Store::create(&dir.0, id(1), &SeededIdSource::new(7), &clock).unwrap();
        let policy = PeerPolicy::new(keel_domain::AuthorContext::new(
            id::<PersonId>(0x10),
            keel_domain::Client::Cli,
        ));
        let (mut store, report) = Store::open(&dir.0, &policy).unwrap();
        assert_eq!(report.migrated.len(), 0);
        let one = view(1, "One");
        let deleted = SavedView {
            tombstone: Some(Tombstone::new(
                Timestamp::from_millis(9),
                id::<PersonId>(0x10),
            )),
            ..view(2, "Two")
        };
        for (n, written) in [(1, &one), (2, &deleted)] {
            store
                .command(&meta(n), |doc| doc.put_view(written))
                .unwrap()
                .unwrap();
        }
        let export = store.doc().canonical_export();
        assert_eq!(export["views"].as_object().unwrap().len(), 2);

        store.compact().unwrap();
        assert_eq!(store.doc().canonical_export(), export);
        drop(store);

        let (store, report) = Store::open(&dir.0, &policy).unwrap();
        assert!(report.migrated.is_empty() && !report.read_only);
        assert_eq!(store.doc().canonical_export(), export);
        assert_eq!(store.doc().views().unwrap().views, [one, deleted]);
    }
}
