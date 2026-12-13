//! Item queries at the index level: values the caller supplies never reach the SQL text, the
//! read is one snapshot of the file, and a query beyond the limits is refused before anything is
//! read.

#![allow(clippy::too_many_lines)]

mod common;

mod query {
    use std::cell::RefCell;
    use std::collections::BTreeMap;

    use keel_domain::{
        CustomOp, DateFilter, Direction, FieldValue, Filter, FilterError, ItemQuery,
        MAX_FILTER_DEPTH, MAX_LIST_VALUES, NodeId, NodeKind, Page, PersonId, Predicate, SortKey,
        SortSpec, TextOp, Timestamp, Tombstone, WorkspaceRead, fallback_status_among,
    };
    use keel_index::{Index, IndexError, ItemList, query_items_in_document};
    use keel_store::WorkspaceDoc;

    use crate::common::{TempDir, commit, generate, id, ids, token};

    const HOSTILE: [&str; 24] = [
        "'",
        "\"",
        "--",
        ";",
        "%",
        "_",
        "%_%",
        "\\",
        "' OR '1'='1",
        "'; DROP TABLE nodes; --",
        "\" OR \"\"=\"",
        "SELECT * FROM nodes",
        "UNION SELECT id FROM people",
        "/* c */",
        "?1",
        ":name",
        "$x",
        "@x",
        "NULL",
        "0x41",
        "item_1",
        "50%",
        "Ünïcode Größe",
        "É",
    ];

    fn everything() -> ItemQuery {
        ItemQuery {
            include_deleted: true,
            page: Page {
                limit: 1_000,
                offset: 0,
            },
            ..ItemQuery::default()
        }
    }

    fn filtered(predicate: Predicate) -> ItemQuery {
        ItemQuery {
            filter: Filter::Predicate(predicate),
            ..everything()
        }
    }

    fn ascii_lower(text: &str) -> String {
        text.to_ascii_lowercase()
    }

    /// The nodes of the document in the order the index sorts them by default: rank, then ID.
    fn by_rank(doc: &WorkspaceDoc) -> Vec<(NodeId, String, String)> {
        let mut nodes: Vec<_> = doc
            .nodes()
            .unwrap()
            .into_iter()
            .map(|entry| {
                (
                    entry.node.id,
                    entry.node.title,
                    entry.node.rank.as_str().to_owned(),
                )
            })
            .collect();
        nodes.sort_by(|a, b| a.2.cmp(&b.2).then_with(|| a.0.cmp(&b.0)));
        nodes
    }

    fn open(doc: &WorkspaceDoc, dir: &TempDir) -> (Index, Vec<u8>) {
        let version = token(doc);
        let (mut index, _) = Index::open(&dir.path("index.sqlite"), &version).unwrap();
        index.rebuild_from(doc, &version).unwrap();
        (index, version)
    }

    fn ids_of(list: ItemList) -> Vec<NodeId> {
        match list {
            ItemList::Items(rows) => rows.ids(),
            ItemList::OtherVersion => panic!("the file records another version"),
        }
    }

    /// Titles and a text field's values are replaced with the hostile strings: each is a whole
    /// title on some nodes and sits inside a longer one on others, and likewise for the field.
    fn hostile_document() -> WorkspaceDoc {
        let mut generated = generate(80);
        let doc = &mut generated.doc;
        let nodes = doc.nodes().unwrap();
        for (at, entry) in nodes.iter().enumerate() {
            let mut node = entry.node.clone();
            let probe = HOSTILE[at % HOSTILE.len()];
            let round = at / HOSTILE.len();
            node.title = if round.is_multiple_of(2) {
                probe.to_owned()
            } else {
                format!("lead {probe} tail")
            };
            node.field_values.insert(
                id(ids::TEXT),
                FieldValue::Text(if round.is_multiple_of(3) {
                    probe.to_owned()
                } else {
                    format!("{probe}{round}")
                })
                .to_json(),
            );
            doc.put_node_fields(&node).unwrap();
        }
        commit(doc, 2);
        generated.doc
    }

    fn expected_ids(
        doc: &WorkspaceDoc,
        wanted: impl Fn(&str, Option<&str>) -> bool,
    ) -> Vec<NodeId> {
        let text: BTreeMap<NodeId, Option<String>> = doc
            .nodes()
            .unwrap()
            .into_iter()
            .map(|entry| {
                let value = entry
                    .node
                    .field_values
                    .get(&id(ids::TEXT))
                    .and_then(keel_domain::FieldValue::from_stored)
                    .and_then(|value| match value {
                        FieldValue::Text(text) => Some(text),
                        _ => None,
                    });
                (entry.node.id, value)
            })
            .collect();
        by_rank(doc)
            .into_iter()
            .filter(|(node, title, _)| wanted(title, text[node].as_deref()))
            .map(|(node, ..)| node)
            .collect()
    }

    /// Strings with quotes, comment markers, `LIKE` wildcards and SQL keywords are values: they
    /// match what a plain substring or equality test of the document matches, never raise a
    /// syntax error and never reach the tables (which are all still there afterwards).
    #[test]
    fn hostile_input() {
        let doc = hostile_document();
        let dir = TempDir::new();
        let (index, version) = open(&doc, &dir);
        let total = doc.nodes().unwrap().len();
        let mut matched_something = 0;
        let mut matched_a_strict_subset = 0;

        for probe in HOSTILE {
            let folded = ascii_lower(probe);
            for (op, label) in [(TextOp::Contains, "contains"), (TextOp::Equals, "equals")] {
                let title = filtered(Predicate::Title {
                    op,
                    value: probe.to_owned(),
                });
                let found = ids_of(index.query_items(&title, &version).unwrap());
                let wanted = expected_ids(&doc, |title, _| match op {
                    TextOp::Contains => ascii_lower(title).contains(&folded),
                    TextOp::Equals => ascii_lower(title) == folded,
                });
                assert_eq!(found, wanted, "title {label} {probe:?}");
                matched_something += usize::from(!found.is_empty());
                matched_a_strict_subset += usize::from(!found.is_empty() && found.len() < total);

                let field = filtered(Predicate::Custom {
                    field: id(ids::TEXT),
                    op: CustomOp::Text {
                        op,
                        value: probe.to_owned(),
                    },
                });
                let found = ids_of(index.query_items(&field, &version).unwrap());
                let wanted = expected_ids(&doc, |_, text| {
                    text.is_some_and(|text| match op {
                        TextOp::Contains => ascii_lower(text).contains(&folded),
                        TextOp::Equals => ascii_lower(text) == folded,
                    })
                });
                assert_eq!(found, wanted, "text field {label} {probe:?}");
            }
        }
        assert!(
            matched_something >= 2 * HOSTILE.len() - 4,
            "most probes match something: {matched_something}"
        );
        assert!(
            matched_a_strict_subset > HOSTILE.len(),
            "the probes tell nodes apart: {matched_a_strict_subset}"
        );

        // A wildcard is a character: `%` and `_` match only the titles that contain them.
        for wildcard in ["%", "_"] {
            let found = ids_of(
                index
                    .query_items(
                        &filtered(Predicate::Title {
                            op: TextOp::Contains,
                            value: wildcard.to_owned(),
                        }),
                        &version,
                    )
                    .unwrap(),
            );
            assert!(!found.is_empty() && found.len() < total, "{wildcard}");
            for node in found {
                let title = doc.get_node(node).unwrap().unwrap().title;
                assert!(title.contains(wildcard), "{title:?} has no {wildcard:?}");
            }
        }

        // Non-ASCII letters compare exactly: the folding is for ASCII only.
        let upper = filtered(Predicate::Title {
            op: TextOp::Contains,
            value: "ünïcode".to_owned(),
        });
        assert!(
            ids_of(index.query_items(&upper, &version).unwrap()).is_empty(),
            "`Ü` is not folded onto `ü`"
        );
        let exact = filtered(Predicate::Title {
            op: TextOp::Contains,
            value: "ünïcode größe".to_owned(),
        });
        assert_eq!(
            ids_of(index.query_items(&exact, &version).unwrap()),
            Vec::<NodeId>::new()
        );
        let ascii_folded = filtered(Predicate::Title {
            op: TextOp::Contains,
            value: "select * from NODES".to_owned(),
        });
        assert_ne!(
            ids_of(index.query_items(&ascii_folded, &version).unwrap()),
            Vec::<NodeId>::new()
        );

        // The empty text is contained in every title and equals none.
        for (op, count) in [(TextOp::Contains, total), (TextOp::Equals, 0)] {
            let empty = filtered(Predicate::Title {
                op,
                value: String::new(),
            });
            assert_eq!(
                ids_of(index.query_items(&empty, &version).unwrap()).len(),
                count
            );
        }

        // The injection probes did not run: every table is as it was.
        assert_eq!(
            ids_of(index.query_items(&everything(), &version).unwrap()).len(),
            total
        );
        assert_eq!(index.canonical_dump().unwrap()["nodes"].len(), total);
        assert_eq!(index.canonical_dump().unwrap()["people"].len(), 4);
    }

    /// Whatever the page and the sort say, the answer is the document's nodes in rank order
    /// windowed by the page, and a window past the end is empty.
    #[test]
    fn pages_are_windows_of_one_total_order() {
        let generated = generate(60);
        let dir = TempDir::new();
        let (index, version) = open(&generated.doc, &dir);
        let all: Vec<NodeId> = by_rank(&generated.doc)
            .into_iter()
            .map(|(node, ..)| node)
            .collect();
        for (limit, offset) in [(1, 0), (7, 0), (7, 7), (7, 56), (1_000, 0), (5, 1_000)] {
            let query = ItemQuery {
                page: Page { limit, offset },
                ..everything()
            };
            let found = ids_of(index.query_items(&query, &version).unwrap());
            let from = usize::try_from(offset).unwrap().min(all.len());
            let to = (from + usize::try_from(limit).unwrap()).min(all.len());
            assert_eq!(found, all[from..to], "limit {limit} offset {offset}");
        }
    }

    /// The total counts every match whatever the page (the page past the last and a page of one
    /// included), and the rows carry the project, the shown parent and the shown status.
    #[test]
    fn the_total_counts_every_match_and_rows_carry_their_facts() {
        let generated = generate(30);
        let dir = TempDir::new();
        let (index, version) = open(&generated.doc, &dir);
        let rows = |query: &ItemQuery| match index.query_items(query, &version).unwrap() {
            ItemList::Items(rows) => rows,
            ItemList::OtherVersion => panic!("the file records another version"),
        };
        let whole = rows(&everything());
        let all = whole.ids();
        assert_eq!(whole.total, all.len() as u64);
        for (limit, offset) in [
            (1, 0),
            (1, 5),
            (7, 0),
            (7, 28),
            (1_000, 0),
            (5, 500),
            (5, u32::MAX),
        ] {
            let page = rows(&ItemQuery {
                page: Page { limit, offset },
                ..everything()
            });
            assert_eq!(
                page.total,
                all.len() as u64,
                "limit {limit} offset {offset}"
            );
            let from = usize::try_from(offset).unwrap().min(all.len());
            let to = (from + usize::try_from(limit).unwrap()).min(all.len());
            assert_eq!(page.ids(), all[from..to]);
            assert_eq!(page.rows, whole.rows[from..to]);
        }
        // A filter counts what it selects, not what the page holds.
        let tasks = Filter::Predicate(Predicate::Kind {
            kinds: vec![NodeKind::Task],
        });
        let narrow = rows(&ItemQuery {
            filter: tasks.clone(),
            page: Page {
                limit: 2,
                offset: 1,
            },
            ..everything()
        });
        let wide = rows(&ItemQuery {
            filter: tasks,
            ..everything()
        });
        assert!(wide.total > 2);
        assert_eq!(narrow.total, wide.total);
        assert_eq!(narrow.rows.len(), 2);

        // The facts of each row are those of the node it describes.
        let entries = generated.doc.nodes().unwrap();
        let workflows = generated.doc.workflows().unwrap();
        for row in &whole.rows {
            let entry = entries
                .iter()
                .find(|entry| entry.node.id == row.id)
                .unwrap();
            assert_eq!(row.shown_parent, entry.parent, "parent of {}", row.id);
            if entry.node.kind == NodeKind::Project {
                assert_eq!(row.project, row.id);
                assert_eq!(row.shown_status, None);
            } else {
                let mut top = entry;
                while let Some(parent) = top.parent {
                    top = entries.iter().find(|up| up.node.id == parent).unwrap();
                }
                assert_eq!(row.project, top.node.id);
                let workflow = workflows
                    .iter()
                    .find(|workflow| Some(workflow.id) == top.node.workflow);
                let wanted = match (entry.node.status, workflow) {
                    (Some(stored), Some(workflow)) => {
                        fallback_status_among(workflow, stored, &workflows)
                    }
                    (stored, _) => stored,
                };
                assert_eq!(row.shown_status, wanted, "status of {}", row.id);
            }
        }
    }

    #[test]
    fn a_query_is_one_snapshot_of_the_file() {
        let mut generated = generate(30);
        let doc = &mut generated.doc;
        let dir = TempDir::new();
        let path = dir.path("index.sqlite");
        let first = token(doc);
        let (mut reader, _) = Index::open(&path, &first).unwrap();
        reader.rebuild_from(doc, &first).unwrap();
        let before = ids_of(reader.query_items(&everything(), &first).unwrap());
        let visible = ItemQuery {
            include_deleted: false,
            ..everything()
        };
        let ItemList::Items(visible_rows) = reader.query_items(&visible, &first).unwrap() else {
            panic!("the file records the version");
        };
        let visible_before = visible_rows.ids();
        assert!(visible_before.len() < before.len());
        assert_eq!(visible_rows.total, visible_before.len() as u64);

        let (writer, _) = Index::open(&path, &first).unwrap();
        let victim = *visible_before.last().unwrap();
        doc.set_tombstone(
            victim,
            &Tombstone::new(Timestamp::from_millis(9_000), id(0x100)),
        )
        .unwrap();
        commit(doc, 2);
        let second = token(doc);
        let writer = RefCell::new(writer);

        // Another process rebuilds the file between the version check and the row reads.
        // The page, the count and the facts of its rows all come from the state the version was
        // read from.
        let seen = match reader
            .query_items_with(&visible, &first, &|| {
                writer.borrow_mut().rebuild_from(&*doc, &second).unwrap();
            })
            .unwrap()
        {
            ItemList::Items(rows) => rows,
            ItemList::OtherVersion => panic!("the version was checked before the write"),
        };
        assert_eq!(seen, visible_rows);

        assert_eq!(
            reader.query_items(&visible, &first).unwrap(),
            ItemList::OtherVersion
        );
        let ItemList::Items(after_rows) = reader.query_items(&visible, &second).unwrap() else {
            panic!("the file records the version");
        };
        let after = after_rows.ids();
        assert!(!after.contains(&victim));
        assert!(after.len() < visible_before.len());
        assert_eq!(after_rows.total, visible_rows.total - 1);
        assert_eq!(
            reader.root_projects(true, &first).unwrap(),
            keel_index::Listing::OtherVersion
        );
    }

    /// The projects are listed by rank and then ID (the three generated ones share a rank), the
    /// deleted one only when asked for.
    #[test]
    fn root_projects_are_the_projects_in_list_order() {
        let mut generated = generate(10);
        let doc = &mut generated.doc;
        let dir = TempDir::new();
        let all: Vec<NodeId> = (0..3).map(|n| id(ids::NODE + n)).collect();
        let first = token(doc);
        let (mut index, _) = Index::open(&dir.path("index.sqlite"), &first).unwrap();
        index.rebuild_from(doc, &first).unwrap();
        assert_eq!(
            index.root_projects(false, &first).unwrap(),
            keel_index::Listing::Children(all.clone())
        );

        doc.set_tombstone(
            all[1],
            &Tombstone::new(Timestamp::from_millis(9_000), id(0x100)),
        )
        .unwrap();
        commit(doc, 2);
        let second = token(doc);
        index.rebuild_from(doc, &second).unwrap();
        assert_eq!(
            index.root_projects(false, &second).unwrap(),
            keel_index::Listing::Children(vec![all[0], all[2]])
        );
        assert_eq!(
            index.root_projects(true, &second).unwrap(),
            keel_index::Listing::Children(all)
        );
    }

    #[test]
    fn the_document_alone_answers_as_the_index_does() {
        let generated = generate(60);
        let dir = TempDir::new();
        let (index, version) = open(&generated.doc, &dir);
        let queries = [
            everything(),
            ItemQuery {
                filter: Filter::Not(Box::new(Filter::Predicate(Predicate::Unassigned))),
                sort: vec![SortSpec {
                    key: SortKey::Title,
                    direction: Direction::Descending,
                }],
                ..ItemQuery::default()
            },
            ItemQuery {
                filter: Filter::Predicate(Predicate::Custom {
                    field: id(ids::NUMBER),
                    op: CustomOp::IsEmpty,
                }),
                sort: vec![SortSpec {
                    key: SortKey::Custom {
                        field: id(ids::DATE),
                    },
                    direction: Direction::Ascending,
                }],
                ..ItemQuery::default()
            },
        ];
        for query in queries {
            let ItemList::Items(indexed) = index.query_items(&query, &version).unwrap() else {
                panic!("the file records the version");
            };
            assert_eq!(
                query_items_in_document(&generated.doc, &query).unwrap(),
                indexed
            );
        }
    }

    #[test]
    fn a_query_beyond_the_limits_is_refused_before_anything_is_read() {
        let generated = generate(5);
        let dir = TempDir::new();
        let (index, version) = open(&generated.doc, &dir);
        let too_deep =
            (1..=MAX_FILTER_DEPTH).fold(Filter::default(), |inner, _| Filter::Not(Box::new(inner)));
        let query = ItemQuery {
            filter: too_deep,
            ..everything()
        };
        assert!(matches!(
            index.query_items(&query, &version),
            Err(IndexError::Query(FilterError::TooDeep))
        ));
        // The refusal does not depend on the file recording the version asked for.
        assert!(matches!(
            index.query_items(&query, b"another"),
            Err(IndexError::Query(FilterError::TooDeep))
        ));
        let zero = ItemQuery {
            page: Page {
                limit: 0,
                offset: 0,
            },
            ..ItemQuery::default()
        };
        assert!(matches!(
            query_items_in_document(&generated.doc, &zero),
            Err(IndexError::Query(FilterError::PageLimit))
        ));
    }

    /// The largest query the limits allow still fits SQLite's limits on bound parameters and
    /// expression depth, and answers like the smallest one that means the same.
    #[test]
    fn the_largest_allowed_query_runs() {
        let generated = generate(20);
        let dir = TempDir::new();
        let (index, version) = open(&generated.doc, &dir);
        let people: Vec<PersonId> = (0..MAX_LIST_VALUES)
            .map(|n| id(0x9000 + u32::try_from(n).unwrap()))
            .collect();
        let leaves = keel_domain::MAX_FILTER_NODES - 2;
        let wide = Filter::Or(
            (0..leaves)
                .map(|_| {
                    Filter::Predicate(Predicate::Assignee {
                        people: people.clone(),
                    })
                })
                .collect(),
        );
        let query = ItemQuery {
            filter: Filter::Not(Box::new(wide)),
            ..everything()
        };
        query.validate().unwrap();
        // Nobody is assigned to those people, so `Not(Or(...))` is everything.
        assert_eq!(
            ids_of(index.query_items(&query, &version).unwrap()).len(),
            generated.doc.nodes().unwrap().len()
        );

        // The deepest allowed nesting: an odd number of negations is a negation.
        let deep = (1..MAX_FILTER_DEPTH).fold(
            Filter::Predicate(Predicate::Deleted { deleted: true }),
            |inner, _| Filter::Not(Box::new(inner)),
        );
        let deep = ids_of(
            index
                .query_items(
                    &ItemQuery {
                        filter: deep,
                        ..everything()
                    },
                    &version,
                )
                .unwrap(),
        );
        let live = ids_of(
            index
                .query_items(&filtered(Predicate::Deleted { deleted: false }), &version)
                .unwrap(),
        );
        assert_ne!(live, Vec::<NodeId>::new());
        assert_eq!(deep, live);
    }

    /// A date filter's values are bound too, and the dates compare as calendar dates.
    #[test]
    fn dates_are_compared_as_dates() {
        let generated = generate(60);
        let dir = TempDir::new();
        let (index, version) = open(&generated.doc, &dir);
        // The fixture has due dates before, on and after this day, so a comparison that
        // includes the day itself gives another answer.
        let day = keel_domain::LocalDate::new(2026, 1, 9).unwrap();
        let dues: Vec<_> = generated
            .doc
            .nodes()
            .unwrap()
            .iter()
            .filter_map(|entry| entry.node.due_date)
            .collect();
        assert!(dues.iter().any(|due| *due < day));
        assert!(dues.contains(&day));
        assert!(dues.iter().any(|due| *due > day));
        let before = ids_of(
            index
                .query_items(
                    &filtered(Predicate::DueDate {
                        date: DateFilter::Before { date: day },
                    }),
                    &version,
                )
                .unwrap(),
        );
        let wanted: Vec<NodeId> = by_rank(&generated.doc)
            .into_iter()
            .filter(|(node, ..)| {
                generated
                    .doc
                    .get_node(*node)
                    .unwrap()
                    .unwrap()
                    .due_date
                    .is_some_and(|due| due < day)
            })
            .map(|(node, ..)| node)
            .collect();
        assert_ne!(wanted, Vec::<NodeId>::new());
        assert_eq!(before, wanted);
        let earlier = dues.iter().filter(|due| **due < day).count();
        assert_eq!(
            before.len(),
            earlier,
            "the day itself is not before the day"
        );
    }
}
