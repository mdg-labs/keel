//! Full-text search at the index level: what a text is turned into, that nothing a user types is
//! read as FTS5 syntax, and that a search is one snapshot of the file like every query.
//!
//! `Reference` states which nodes a text finds from the rules alone (split the text, split each
//! term into folded tokens, find the tokens next to each other in a column) and never calls the
//! index or its SQL.

#![allow(clippy::too_many_lines)]

mod common;

mod query {
    use std::cell::RefCell;
    use std::collections::{BTreeMap, BTreeSet};

    use keel_domain::{
        Audit, Filter, FilterError, MAX_SEARCH_TERMS, MAX_SEARCH_TEXT_CHARS, Node, NodeId,
        NodeKind, Page, PersonId, Predicate, Rank, SearchQuery, Timestamp, Tombstone,
    };
    use keel_index::{Index, IndexError, ItemList, search_items_in_document};
    use keel_store::{Position, WorkspaceDoc};
    use rusqlite::Connection;

    use crate::common::{TempDir, commit, id, token};

    /// A node of the corpus: its title and its description.
    type Row = (&'static str, &'static str);

    fn node(n: u32, kind: NodeKind, title: &str, rank: Rank) -> Node {
        Node {
            id: id(n),
            kind,
            title: title.to_owned(),
            key: if kind == NodeKind::Project {
                "KEEL".parse().unwrap()
            } else {
                format!("KEEL-{n}").parse().unwrap()
            },
            key_aliases: Vec::new(),
            status: (kind != NodeKind::Project).then(|| id(0x301)),
            workflow: (kind == NodeKind::Project).then(|| id(0x200)),
            enabled_fields: Vec::new(),
            next_item_number: (kind == NodeKind::Project).then_some(1),
            assignees: BTreeSet::new(),
            start_date: None,
            due_date: None,
            priority: None,
            rank,
            field_values: BTreeMap::new(),
            attachments: Vec::new(),
            audit: Audit::created(Timestamp::from_millis(1), id::<PersonId>(0x100)),
            tombstone: None,
        }
    }

    /// The node `n` of a corpus holds `rows[n - 10]`; node 1 is the project "Keel".
    fn node_id(index: usize) -> NodeId {
        id(10 + u32::try_from(index).unwrap())
    }

    fn corpus(rows: &[Row]) -> WorkspaceDoc {
        let clock = keel_domain::FixedClock::new(Timestamp::from_millis(1));
        let mut doc =
            WorkspaceDoc::new(id(1), &keel_domain::SeededIdSource::new(1), &clock).unwrap();
        doc.create_node(
            &node(1, NodeKind::Project, "Keel", Rank::first()),
            None,
            Position::Last,
        )
        .unwrap();
        let mut rank = Rank::first();
        for (at, (title, description)) in rows.iter().enumerate() {
            rank = Rank::after(&rank);
            let n = 10 + u32::try_from(at).unwrap();
            doc.create_node(
                &node(n, NodeKind::Task, title, rank.clone()),
                Some(id(1)),
                Position::Last,
            )
            .unwrap();
            if !description.is_empty() {
                doc.splice_description(id(n), 0, 0, description).unwrap();
            }
        }
        commit(&mut doc, 1);
        doc
    }

    fn open(doc: &WorkspaceDoc, dir: &TempDir) -> (Index, Vec<u8>) {
        let version = token(doc);
        let (mut index, _) = Index::open(&dir.path("index.sqlite"), &version).unwrap();
        index.rebuild_from(doc, &version).unwrap();
        (index, version)
    }

    fn search(text: &str) -> SearchQuery {
        SearchQuery {
            text: text.to_owned(),
            page: Page {
                limit: 1_000,
                offset: 0,
            },
            ..SearchQuery::default()
        }
    }

    fn found(index: &Index, version: &[u8], query: &SearchQuery) -> Vec<NodeId> {
        match index.search_items(query, version).unwrap() {
            ItemList::Items(rows) => rows.ids(),
            ItemList::OtherVersion => panic!("the file records another version"),
        }
    }

    // ---- the reference -------------------------------------------------------------------

    /// What the tokenizer is specified to do, restated for the characters the corpus uses:
    /// letters and digits (and the combining marks that go with a letter) make a token, case is
    /// folded, the accents of the listed letters are dropped, `ß` stays as it is.
    fn fold(c: char) -> Option<char> {
        if ('\u{300}'..='\u{36f}').contains(&c) {
            return None;
        }
        let lower = c.to_lowercase().next().unwrap();
        Some(match lower {
            'ä' | 'à' | 'á' | 'â' => 'a',
            'ö' | 'ò' | 'ó' | 'ô' => 'o',
            'ü' | 'ù' | 'ú' | 'û' => 'u',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'ñ' => 'n',
            'ç' => 'c',
            other => other,
        })
    }

    fn tokens(text: &str) -> Vec<String> {
        let mut found = Vec::new();
        let mut current = String::new();
        for c in text.chars() {
            if c.is_alphanumeric() || ('\u{300}'..='\u{36f}').contains(&c) {
                current.extend(fold(c));
            } else if !current.is_empty() {
                found.push(std::mem::take(&mut current));
            }
        }
        if !current.is_empty() {
            found.push(current);
        }
        found
    }

    /// Whether `term` is found in `column`: its tokens follow one another there, the last one
    /// as the start of a token.
    fn in_column(term: &[String], column: &[String]) -> bool {
        let Some((last, head)) = term.split_last() else {
            return false;
        };
        column.windows(term.len()).any(|window| {
            window[..head.len()] == *head && window[head.len()].starts_with(last.as_str())
        })
    }

    /// The nodes of `rows` (by index) a text finds: every term is found in the title or in the
    /// description.
    fn expected(rows: &[Row], text: &str) -> BTreeSet<usize> {
        let terms: Vec<Vec<String>> = text
            .split(|c: char| c.is_whitespace() || c == '\0')
            .filter(|piece| piece.chars().any(char::is_alphanumeric))
            .map(tokens)
            .collect();
        if terms.is_empty() {
            return BTreeSet::new();
        }
        rows.iter()
            .enumerate()
            .filter(|(_, (title, description))| {
                let (title, description) = (tokens(title), tokens(description));
                terms
                    .iter()
                    .all(|term| in_column(term, &title) || in_column(term, &description))
            })
            .map(|(at, _)| at)
            .collect()
    }

    fn at(rows_found: &[NodeId]) -> BTreeSet<usize> {
        rows_found
            .iter()
            .filter(|found| **found != id::<NodeId>(1))
            .map(|found| {
                (0..100)
                    .find(|at| node_id(*at) == *found)
                    .expect("a node of the corpus")
            })
            .collect()
    }

    // ---- hostile text --------------------------------------------------------------------

    const CORPUS: [Row; 26] = [
        ("foo", ""),
        ("foo bar", ""),
        ("bar foo", "nothing"),
        ("NOT", ""),
        ("near", "NEAR things"),
        ("NEAR(foo bar)", ""),
        ("title foo", "column title"),
        ("it's", "O'Brien"),
        ("say \"hi\"", "quote"),
        ("a-b", "x -y"),
        ("col: value", "semi; colon"),
        ("star*", "(paren) thesis"),
        ("one two", "OR AND"),
        ("Größe", "Ünïcode"),
        ("GRÖSSE", "ÜBER"),
        ("u\u{308}ber", "decomposed"),
        ("50% done", "-- sql comment"),
        ("'; DROP TABLE nodes; --", ""),
        ("plain", "foo in the description"),
        ("", "only a description"),
        ("Zoë Ñandú", "Çafé"),
        ("foo foo foo", "foo"),
        ("bar", "FOO"),
        ("\u{a0}spaced\u{a0}", ""),
        ("^caret +plus", "~tilde"),
        ("a\"b", "c\"d"),
    ];

    /// Texts that would be a syntax error, an injection or a different query if they reached
    /// SQL or the FTS5 query language raw: the ten of the criterion alone, and mixed with
    /// words.
    const HOSTILE: [&str; 66] = [
        "'",
        "\"",
        "--",
        ";",
        "*",
        "NOT",
        "NEAR(",
        ")",
        ":",
        "-",
        "(",
        "()",
        "\"\"",
        "\"foo",
        "foo\"",
        "\"foo\" bar",
        "foo\" OR \"1",
        "foo NOT bar",
        "NOT foo",
        "foo OR bar",
        "foo AND",
        "AND foo",
        "foo NEAR bar",
        "NEAR(foo bar)",
        "NEAR(foo bar, 1)",
        "title:foo",
        "description:foo",
        "{title}:foo",
        "- foo",
        "-foo",
        "foo-",
        "foo - bar",
        "foo -bar",
        "foo*",
        "fo*",
        "*foo",
        "^foo",
        "+foo",
        "foo+bar",
        "foo:bar",
        "foo)bar",
        "(foo)",
        "foo; bar",
        "foo -- bar",
        "'; DROP TABLE nodes; --",
        "' OR '1'='1",
        "it's",
        "O'Brien",
        "say \"hi\"",
        "a\"b",
        "col: value",
        "star*",
        "50%",
        "NOT NOT",
        "OR AND",
        "foo\0bar",
        "\0",
        "ü",
        "ÜBER",
        "u\u{308}ber",
        "größ",
        "grösse",
        "Ñandú",
        "zoe",
        "\u{a0}foo\u{a0}",
        "foo\u{2028}bar",
    ];

    /// Every hostile text returns exactly the nodes the rules say, with no error, and leaves
    /// the index as it was.
    #[test]
    fn hostile_search_text() {
        let doc = corpus(&CORPUS);
        let dir = TempDir::new();
        let (index, version) = open(&doc, &dir);
        let count = || -> i64 {
            Connection::open(dir.path("index.sqlite"))
                .unwrap()
                .query_row("SELECT count(*) FROM nodes", [], |row| row.get(0))
                .unwrap()
        };
        let before = count();
        let mut non_empty = 0;
        let mut empty_with_terms = 0;
        for text in HOSTILE {
            let list = found(&index, &version, &search(text));
            let distinct: BTreeSet<_> = list.iter().collect();
            assert_eq!(distinct.len(), list.len(), "{text:?} found a node twice");
            let want = expected(&CORPUS, text);
            assert_eq!(at(&list), want, "text {text:?}");
            if !want.is_empty() {
                non_empty += 1;
            } else if text.chars().any(char::is_alphanumeric) {
                empty_with_terms += 1;
            }
        }
        // The cases are not all empty answers, nor all full ones.
        assert!(non_empty >= 25, "{non_empty} hostile texts found something");
        assert!(empty_with_terms >= 3);
        assert_eq!(count(), before, "no statement of a text ran");
        // The same texts through a document alone give the same answers.
        for text in HOSTILE {
            let list = search_items_in_document(&doc, &search(text)).unwrap().ids();
            assert_eq!(
                at(&list),
                expected(&CORPUS, text),
                "in the document: {text:?}"
            );
        }
    }

    /// The criterion's ten texts alone, each by name: punctuation is no term, words that are
    /// FTS5 operators are words.
    #[test]
    fn hostile_search_text_alone() {
        let doc = corpus(&CORPUS);
        let dir = TempDir::new();
        let (index, version) = open(&doc, &dir);
        for text in ["'", "\"", "--", ";", "*", ")", ":", "-"] {
            assert_eq!(found(&index, &version, &search(text)), []);
        }
        // `NOT` and `NEAR(` are the words the nodes hold, found with their prefix star
        // ("nothing" starts with "not").
        assert_eq!(
            at(&found(&index, &version, &search("NOT"))),
            BTreeSet::from([2, 3])
        );
        assert_eq!(
            at(&found(&index, &version, &search("NEAR("))),
            BTreeSet::from([4, 5])
        );
        assert_eq!(
            at(&found(&index, &version, &search("title:foo"))),
            BTreeSet::from([6])
        );
        // A `-` or `)` next to a word is a separator: it does not exclude the word.
        assert_eq!(
            at(&found(&index, &version, &search("-foo"))),
            expected(&CORPUS, "foo")
        );
        // `NOT` between words is one more term, not an exclusion: only "bar foo" / "nothing"
        // holds all three.
        assert_eq!(
            at(&found(&index, &version, &search("foo NOT bar"))),
            BTreeSet::from([2])
        );
    }

    // ---- what a text finds ---------------------------------------------------------------

    #[test]
    fn titles_descriptions_prefixes_case_and_diacritics() {
        let doc = corpus(&CORPUS);
        let dir = TempDir::new();
        let (index, version) = open(&doc, &dir);
        for (text, want) in [
            // A title, a description, either column, both terms in different columns.
            ("foo", expected(&CORPUS, "foo")),
            ("description foo", BTreeSet::from([18])),
            ("only", BTreeSet::from([19])),
            ("title column", BTreeSet::from([6])),
            // A prefix, and a term that is a phrase of two tokens with the star on the last.
            ("fo", expected(&CORPUS, "foo")),
            ("dec", BTreeSet::from([15])),
            ("bar fo", BTreeSet::from([1, 2, 5, 22])),
            ("foo-ba", BTreeSet::from([1, 5])),
            // Case.
            ("FOO", expected(&CORPUS, "foo")),
            ("Plain", BTreeSet::from([18])),
            // Diacritics: either spelling finds either, composed or decomposed, upper or lower.
            ("uber", BTreeSet::from([14, 15])),
            ("Über", BTreeSet::from([14, 15])),
            ("ÜBER", BTreeSet::from([14, 15])),
            ("u\u{308}ber", BTreeSet::from([14, 15])),
            ("grosse", BTreeSet::from([14])),
            ("gro", BTreeSet::from([13, 14])),
            ("größ", BTreeSet::from([13])),
            ("zoe nandu", BTreeSet::from([20])),
            ("CAFE", BTreeSet::from([20])),
            // `ß` is a letter of its own: it is not read as `ss`.
            ("große", BTreeSet::from([13])),
            ("grösse", BTreeSet::from([14])),
            // Nothing matches.
            ("absent", BTreeSet::new()),
            ("foo absent", BTreeSet::new()),
        ] {
            assert_eq!(
                at(&found(&index, &version, &search(text))),
                want,
                "text {text:?}"
            );
            assert_eq!(want, expected(&CORPUS, text), "the reference for {text:?}");
        }
    }

    #[test]
    fn a_text_without_a_term_finds_nothing_and_reads_nothing() {
        let doc = corpus(&CORPUS);
        let dir = TempDir::new();
        let (index, version) = open(&doc, &dir);
        for text in ["", " ", " \t\n ", "- : ) ( ' \" * ;", "\0"] {
            assert_eq!(found(&index, &version, &search(text)), [], "{text:?}");
            // The file may record any version: the answer does not depend on it.
            assert_eq!(
                index.search_items(&search(text), b"another").unwrap(),
                ItemList::Items(keel_index::ItemRows {
                    rows: Vec::new(),
                    total: 0
                })
            );
            assert_eq!(
                search_items_in_document(&doc, &search(text)).unwrap().ids(),
                []
            );
        }
    }

    #[test]
    fn the_text_and_its_terms_are_bounded() {
        let doc = corpus(&CORPUS);
        let dir = TempDir::new();
        let (index, version) = open(&doc, &dir);
        let terms = |n: usize| vec!["zz"; n].join(" ");
        assert_eq!(
            found(&index, &version, &search(&terms(MAX_SEARCH_TERMS))),
            []
        );
        let too_many = search(&terms(MAX_SEARCH_TERMS + 1));
        let too_long = search(&"é".repeat(MAX_SEARCH_TEXT_CHARS + 1));
        assert_eq!(
            found(
                &index,
                &version,
                &search(&"é".repeat(MAX_SEARCH_TEXT_CHARS))
            ),
            []
        );
        for (query, refusal) in [
            (too_many, FilterError::TooManySearchTerms),
            (too_long, FilterError::SearchTextTooLong),
            (
                SearchQuery {
                    page: Page {
                        limit: 0,
                        offset: 0,
                    },
                    ..search("foo")
                },
                FilterError::PageLimit,
            ),
        ] {
            assert!(matches!(
                index.search_items(&query, &version),
                Err(IndexError::Query(found)) if found == refusal
            ));
            assert!(matches!(
                search_items_in_document(&doc, &query),
                Err(IndexError::Query(found)) if found == refusal
            ));
        }
        // Pieces that are not terms do not count against the limit.
        let punctuation = format!("foo {}", vec!["-"; 100].join(" "));
        assert_eq!(
            at(&found(&index, &version, &search(&punctuation))),
            expected(&CORPUS, "foo")
        );
    }

    // ---- candidates ----------------------------------------------------------------------

    #[test]
    fn deleted_nodes_are_candidates_only_when_asked_for() {
        let mut doc = corpus(&CORPUS);
        doc.set_tombstone(
            node_id(0),
            &Tombstone::new(Timestamp::from_millis(9_000), id(0x100)),
        )
        .unwrap();
        commit(&mut doc, 2);
        let dir = TempDir::new();
        let (index, version) = open(&doc, &dir);
        let live = found(&index, &version, &search("foo"));
        assert!(!live.contains(&node_id(0)));
        assert_eq!(at(&live), &expected(&CORPUS, "foo") - &BTreeSet::from([0]));
        let all = found(
            &index,
            &version,
            &SearchQuery {
                include_deleted: true,
                ..search("foo")
            },
        );
        assert_eq!(at(&all), expected(&CORPUS, "foo"));
        // The filter's `Deleted` predicate picks among the candidates, it adds none.
        let only_deleted = |include_deleted| SearchQuery {
            include_deleted,
            filter: Filter::Predicate(Predicate::Deleted { deleted: true }),
            ..search("foo")
        };
        assert_eq!(found(&index, &version, &only_deleted(false)), []);
        assert_eq!(found(&index, &version, &only_deleted(true)), [node_id(0)]);
    }

    #[test]
    fn a_filter_narrows_the_matches() {
        let doc = corpus(&CORPUS);
        let dir = TempDir::new();
        let (index, version) = open(&doc, &dir);
        let title = |value: &str| {
            Filter::Predicate(Predicate::Title {
                op: keel_domain::TextOp::Contains,
                value: value.to_owned(),
            })
        };
        let narrowed = |filter| SearchQuery {
            filter,
            ..search("foo")
        };
        let list = found(&index, &version, &narrowed(title("bar")));
        assert_eq!(at(&list), BTreeSet::from([1, 2, 5, 22]));
        let none = found(&index, &version, &narrowed(Filter::Or(Vec::new())));
        assert_eq!(none, []);
        let not = found(
            &index,
            &version,
            &narrowed(Filter::Not(Box::new(title("bar")))),
        );
        assert_eq!(
            at(&not),
            &expected(&CORPUS, "foo") - &BTreeSet::from([1, 2, 5, 22])
        );
    }

    // ---- paging and the snapshot ---------------------------------------------------------

    #[test]
    fn a_page_is_a_window_of_the_ranked_result() {
        let doc = corpus(&CORPUS);
        let dir = TempDir::new();
        let (index, version) = open(&doc, &dir);
        let all = found(&index, &version, &search("foo"));
        assert!(all.len() > 4);
        for (limit, offset) in [(1, 0), (2, 1), (3, 3), (50, 2), (4, 100)] {
            let page = SearchQuery {
                page: Page { limit, offset },
                ..search("foo")
            };
            let from = usize::try_from(offset).unwrap().min(all.len());
            let to = (from + usize::try_from(limit).unwrap()).min(all.len());
            assert_eq!(found(&index, &version, &page), all[from..to]);
        }
    }

    /// Equal scores are ordered by `rank` and equal ranks by ID (a merged document can hold
    /// equal ranks): nodes with the same text and the same rank, created in the reverse of their
    /// ID order, come out by ID.
    #[test]
    fn equal_scores_and_ranks_are_ordered_by_id() {
        let clock = keel_domain::FixedClock::new(Timestamp::from_millis(1));
        let mut doc =
            WorkspaceDoc::new(id(1), &keel_domain::SeededIdSource::new(1), &clock).unwrap();
        doc.create_node(
            &node(1, NodeKind::Project, "Keel", Rank::first()),
            None,
            Position::Last,
        )
        .unwrap();
        for n in (10..30).rev() {
            doc.create_node(
                &node(n, NodeKind::Task, "same words", Rank::first()),
                Some(id(1)),
                Position::Last,
            )
            .unwrap();
        }
        commit(&mut doc, 1);
        let dir = TempDir::new();
        let (index, version) = open(&doc, &dir);
        let list = found(&index, &version, &search("same"));
        let ordered: Vec<NodeId> = (10..30).map(id).collect();
        assert_eq!(list, ordered);
    }

    #[test]
    fn a_search_is_one_snapshot_of_the_file() {
        let mut doc = corpus(&CORPUS);
        let dir = TempDir::new();
        let path = dir.path("index.sqlite");
        let first = token(&doc);
        let (mut reader, _) = Index::open(&path, &first).unwrap();
        reader.rebuild_from(&doc, &first).unwrap();
        let query = search("foo");
        let rows_of = |list: ItemList| match list {
            ItemList::Items(rows) => rows,
            ItemList::OtherVersion => panic!("the file records another version"),
        };
        let before_rows = rows_of(reader.search_items(&query, &first).unwrap());
        let before = before_rows.ids();

        let (writer, _) = Index::open(&path, &first).unwrap();
        doc.set_tombstone(
            before[0],
            &Tombstone::new(Timestamp::from_millis(9_000), id(0x100)),
        )
        .unwrap();
        commit(&mut doc, 2);
        let second = token(&doc);
        let writer = RefCell::new(writer);

        // Another process rebuilds the file between the version check and the row reads.
        let during = rows_of(
            reader
                .search_items_with(&query, &first, &|| {
                    writer.borrow_mut().rebuild_from(&doc, &second).unwrap();
                })
                .unwrap(),
        );
        assert_eq!(during, before_rows, "the rows and their total");
        assert_eq!(
            reader.search_items(&query, &first).unwrap(),
            ItemList::OtherVersion
        );
        let after_rows = rows_of(reader.search_items(&query, &second).unwrap());
        let after = after_rows.ids();
        assert!(!after.contains(&before[0]));
        assert_eq!(after.len(), before.len() - 1);
        assert_eq!(after_rows.total, before_rows.total - 1);
    }
}
