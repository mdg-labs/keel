//! Full-text search through `Core::query`: what a text finds in titles and descriptions, the
//! filter and deleted-item rules it shares with item queries, a total order that pages never
//! repeat or skip, and what it answers when the index cannot. Every test works in a temporary
//! directory it creates and removes.

#![allow(clippy::too_many_lines)]

mod common;

mod query {
    use std::collections::BTreeSet;
    use std::time::{Duration, Instant};

    use keel_core::{
        ChangedEntity, Command, Core, Filter, FilterError, ItemQuery, KeelError, MAX_PAGE_LIMIT,
        MAX_SEARCH_TERMS, MAX_SEARCH_TEXT_CHARS, Node, NodeId, NodeKind, Page, Predicate, Priority,
        Query, QueryResult, SearchMatch, SearchQuery, StatusCategory, StatusId, TextRange,
        ValidationError,
    };

    use crate::common::{
        TempDir, author, config, copy_dir, create, create_item, create_project, make, project_id,
        retitle,
    };

    // ---- helpers -------------------------------------------------------------------------

    fn run(core: &mut Core, command: Command) -> keel_core::Executed {
        core.execute(&author(1), command).unwrap()
    }

    fn workspace() -> (TempDir, Core, NodeId) {
        let tmp = TempDir::new();
        let mut core = create(&tmp.path("ws"));
        run(&mut core, create_project("Keel", "KEEL"));
        let keel = project_id(&core, "KEEL");
        (tmp, core, keel)
    }

    fn describe(core: &mut Core, id: NodeId, text: &str) {
        run(
            core,
            Command::SetDescription {
                id,
                text: text.to_owned(),
            },
        );
    }

    fn search(text: &str) -> SearchQuery {
        SearchQuery {
            text: text.to_owned(),
            page: Page {
                limit: MAX_PAGE_LIMIT,
                offset: 0,
            },
            ..SearchQuery::default()
        }
    }

    fn nodes(core: &Core, query: SearchQuery) -> Vec<Node> {
        match core.query(&Query::Search(query)).unwrap() {
            QueryResult::Items(page) => page.rows.into_iter().map(|row| row.node).collect(),
            other => panic!("not items: {other:?}"),
        }
    }

    fn ids(core: &Core, query: SearchQuery) -> Vec<NodeId> {
        nodes(core, query).into_iter().map(|node| node.id).collect()
    }

    fn found(core: &Core, text: &str) -> BTreeSet<NodeId> {
        ids(core, search(text)).into_iter().collect()
    }

    fn titles(core: &Core, text: &str) -> BTreeSet<String> {
        nodes(core, search(text))
            .into_iter()
            .map(|node| node.title)
            .collect()
    }

    fn set<const N: usize>(titles: [&str; N]) -> BTreeSet<String> {
        titles.into_iter().map(str::to_owned).collect()
    }

    fn refused(core: &Core, query: SearchQuery) -> KeelError {
        core.query(&Query::Search(query)).unwrap_err()
    }

    // ---- what a text finds ---------------------------------------------------------------

    #[test]
    fn search_finds_titles_descriptions_prefixes_and_ignores_case_and_accents() {
        let (_tmp, mut core, keel) = workspace();
        let planning = make(&mut core, NodeKind::Task, keel, "Quarterly Planning");
        describe(&mut core, planning, "Review the **budget** with finance");
        make(&mut core, NodeKind::Task, keel, "Größe der Überprüfung");
        make(&mut core, NodeKind::Task, keel, "Grosse Ideen");
        make(&mut core, NodeKind::Task, keel, "Café menu");
        make(&mut core, NodeKind::Task, keel, "CAFÉ OPENING");
        make(&mut core, NodeKind::Task, keel, "Cafe\u{301} tasting");
        make(&mut core, NodeKind::Task, keel, "Unrelated");

        // Title words, description words (Markdown syntax is not a word), prefixes.
        assert_eq!(titles(&core, "quarterly"), set(["Quarterly Planning"]));
        assert_eq!(titles(&core, "budget"), set(["Quarterly Planning"]));
        assert_eq!(titles(&core, "fin"), set(["Quarterly Planning"]));
        assert_eq!(titles(&core, "plan"), set(["Quarterly Planning"]));
        assert_eq!(found(&core, "plan"), BTreeSet::from([planning]));
        // A prefix is the start of a word, not any part of it.
        assert_eq!(titles(&core, "arterly"), set([]));
        // Every term must be found, in the title or in the description.
        assert_eq!(
            titles(&core, "budget quarterly"),
            set(["Quarterly Planning"])
        );
        assert_eq!(titles(&core, "budget absent"), set([]));
        // Case.
        assert_eq!(
            titles(&core, "QUARTERLY planning"),
            set(["Quarterly Planning"])
        );
        // Accents, in either direction and in either form.
        let big = set(["Größe der Überprüfung"]);
        assert_eq!(titles(&core, "uberprufung"), big);
        assert_eq!(titles(&core, "Überprüfung"), big);
        assert_eq!(titles(&core, "ÜBERPRÜFUNG"), big);
        assert_eq!(titles(&core, "U\u{308}berpru\u{308}fung"), big);
        let cafes = set(["Café menu", "CAFÉ OPENING", "Cafe\u{301} tasting"]);
        assert_eq!(titles(&core, "cafe"), cafes);
        assert_eq!(titles(&core, "café"), cafes);
        assert_eq!(titles(&core, "CAFE\u{301}"), cafes);
        // The tokenizer folds the accents and the case, nothing more: `ß` is a letter of its
        // own and is not read as `ss`.
        assert_eq!(titles(&core, "große"), big);
        assert_eq!(titles(&core, "grosse"), set(["Grosse Ideen"]));
        assert_eq!(
            titles(&core, "gro"),
            set(["Größe der Überprüfung", "Grosse Ideen"])
        );
    }

    #[test]
    fn search_follows_edits_of_titles_and_descriptions() {
        let (_tmp, mut core, keel) = workspace();
        let item = make(&mut core, NodeKind::Task, keel, "Before");
        describe(&mut core, item, "first words");
        assert_eq!(found(&core, "first"), BTreeSet::from([item]));
        describe(&mut core, item, "second words");
        assert!(found(&core, "first").is_empty());
        assert_eq!(found(&core, "second"), BTreeSet::from([item]));
        run(&mut core, retitle(item, "After"));
        assert!(found(&core, "before").is_empty());
        assert_eq!(found(&core, "after"), BTreeSet::from([item]));
        assert!(core.index_is_current());
    }

    #[test]
    fn search_reads_user_text_as_words_never_as_query_syntax() {
        let (_tmp, mut core, keel) = workspace();
        let near = make(&mut core, NodeKind::Task, keel, "NEAR(foo bar) and NOT");
        let foo = make(&mut core, NodeKind::Task, keel, "foo");
        let both = make(&mut core, NodeKind::Task, keel, "foo bar");
        make(
            &mut core,
            NodeKind::Task,
            keel,
            "O'Brien; \"quoted\" -- 50%",
        );
        // Punctuation alone is no search; it neither fails nor matches everything.
        for text in ["'", "\"", "--", ";", "*", ")", ":", "-", "(", "\"\"", ""] {
            assert!(found(&core, text).is_empty(), "{text:?}");
        }
        // Operators are words; a `-` in front of a word excludes nothing.
        assert_eq!(found(&core, "foo NOT bar"), BTreeSet::from([near]));
        assert_eq!(found(&core, "foo -bar"), BTreeSet::from([near, both]));
        assert_eq!(found(&core, "foo OR zzz"), BTreeSet::new());
        assert_eq!(found(&core, "title:foo"), BTreeSet::new());
        assert_eq!(found(&core, "fo*"), BTreeSet::from([near, foo, both]));
        assert_eq!(
            titles(&core, "O'Brien"),
            set(["O'Brien; \"quoted\" -- 50%"])
        );
        assert_eq!(
            titles(&core, "\"quoted\" 50%"),
            set(["O'Brien; \"quoted\" -- 50%"])
        );
        assert_eq!(
            found(&core, "'; DROP TABLE nodes; --"),
            BTreeSet::new(),
            "no word of it is in a title"
        );
        // The nodes are still there.
        assert_eq!(found(&core, "foo").len(), 3);
    }

    #[test]
    fn search_refuses_a_query_beyond_the_limits() {
        let (_tmp, core, _) = workspace();
        let page = |limit| Page { limit, offset: 0 };
        for (query, refusal) in [
            (
                search(&"x".repeat(MAX_SEARCH_TEXT_CHARS + 1)),
                FilterError::SearchTextTooLong,
            ),
            (
                search(&vec!["x"; MAX_SEARCH_TERMS + 1].join(" ")),
                FilterError::TooManySearchTerms,
            ),
            (
                SearchQuery {
                    page: page(0),
                    ..search("x")
                },
                FilterError::PageLimit,
            ),
            (
                SearchQuery {
                    page: page(MAX_PAGE_LIMIT + 1),
                    ..search("x")
                },
                FilterError::PageLimit,
            ),
            // A text with no term is empty, but it is still checked against the limits.
            (
                SearchQuery {
                    page: page(0),
                    ..search("")
                },
                FilterError::PageLimit,
            ),
        ] {
            assert_eq!(
                refused(&core, query),
                KeelError::Validation(ValidationError::Filter(refusal))
            );
        }
        // At the limits it is answered.
        assert_eq!(
            ids(&core, search(&"x".repeat(MAX_SEARCH_TEXT_CHARS))),
            Vec::<NodeId>::new()
        );
    }

    /// A client sends the query as JSON: the search sits next to the `type` tag, and only the
    /// text is required.
    #[test]
    fn search_query_is_plain_data() {
        let query = Query::Search(SearchQuery {
            text: "foo bar".to_owned(),
            filter: Filter::Predicate(Predicate::Unassigned),
            page: Page {
                limit: 5,
                offset: 10,
            },
            include_deleted: true,
        });
        let json = serde_json::to_value(&query).unwrap();
        assert_eq!(json["type"], "search");
        assert_eq!(json["text"], "foo bar");
        assert_eq!(json["page"]["limit"], 5);
        assert_eq!(serde_json::from_value::<Query>(json).unwrap(), query);
        let bare = serde_json::from_str::<Query>(r#"{"type":"search","text":"x"}"#).unwrap();
        assert_eq!(
            bare,
            Query::Search(SearchQuery {
                text: "x".to_owned(),
                ..SearchQuery::default()
            })
        );
        assert!(serde_json::from_str::<Query>(r#"{"type":"search"}"#).is_err());
    }

    // ---- candidates and filters ----------------------------------------------------------

    #[test]
    fn search_excludes_deleted_items_unless_asked_for() {
        let (_tmp, mut core, keel) = workspace();
        let epic = make(&mut core, NodeKind::Epic, keel, "Alpha epic");
        let below = make(&mut core, NodeKind::Task, epic, "Alpha below");
        let loose = make(&mut core, NodeKind::Task, keel, "Alpha loose");
        let gone = make(&mut core, NodeKind::Task, keel, "Alpha gone");
        run(&mut core, Command::DeleteItem { id: gone });
        let with_deleted = |text: &str, filter| SearchQuery {
            include_deleted: true,
            filter,
            ..search(text)
        };
        let all = BTreeSet::from([epic, below, loose, gone]);
        let to_set = |ids: Vec<NodeId>| ids.into_iter().collect::<BTreeSet<_>>();

        assert_eq!(found(&core, "alpha"), BTreeSet::from([epic, below, loose]));
        assert_eq!(
            to_set(ids(&core, with_deleted("alpha", Filter::default()))),
            all
        );

        // What was below a deleted node is deleted with it.
        run(&mut core, Command::DeleteItem { id: epic });
        assert_eq!(found(&core, "alpha"), BTreeSet::from([loose]));
        assert_eq!(
            to_set(ids(&core, with_deleted("alpha", Filter::default()))),
            all
        );
        // The filter's `Deleted` predicate picks among the candidates and adds none.
        let only_deleted = Filter::Predicate(Predicate::Deleted { deleted: true });
        assert_eq!(
            ids(
                &core,
                SearchQuery {
                    filter: only_deleted.clone(),
                    ..search("alpha")
                }
            ),
            Vec::<NodeId>::new()
        );
        assert_eq!(
            to_set(ids(&core, with_deleted("alpha", only_deleted))),
            BTreeSet::from([epic, below, gone])
        );

        run(&mut core, Command::RestoreItem { id: epic });
        assert_eq!(found(&core, "alpha"), BTreeSet::from([epic, below, loose]));
    }

    #[test]
    fn search_filter_narrows_the_matches() {
        let (_tmp, mut core, keel) = workspace();
        let with_priority = |core: &mut Core, title: &str, priority| {
            let mut create = create_item(NodeKind::Task, keel, title);
            if let Command::CreateItem { priority: p, .. } = &mut create {
                *p = priority;
            }
            crate::common::created_item(&run(core, create))
        };
        let high = with_priority(&mut core, "Report high", Some(Priority::High));
        let low = with_priority(&mut core, "Report low", Some(Priority::Low));
        let none = with_priority(&mut core, "Report none", None);
        with_priority(&mut core, "Other high", Some(Priority::High));
        let narrowed = |filter| SearchQuery {
            filter,
            ..search("report")
        };
        let priority = |priorities| Filter::Predicate(Predicate::Priority { priorities });
        assert_eq!(found(&core, "report"), BTreeSet::from([high, low, none]));
        assert_eq!(ids(&core, narrowed(priority(vec![Priority::High]))), [high]);
        assert_eq!(
            ids(
                &core,
                narrowed(Filter::Not(Box::new(priority(vec![Priority::High]))))
            )
            .into_iter()
            .collect::<BTreeSet<_>>(),
            BTreeSet::from([low, none])
        );
        assert_eq!(
            ids(&core, narrowed(Filter::Or(Vec::new()))),
            Vec::<NodeId>::new()
        );
        assert_eq!(
            ids(&core, narrowed(Filter::Predicate(Predicate::NoPriority))),
            [none]
        );
    }

    /// An item whose stored status was deleted concurrently is shown with the first live status
    /// of its category, and a search narrowed by that status finds it, as an item query does.
    #[test]
    fn search_filter_sees_the_status_an_item_is_shown_with() {
        let (tmp, mut core, keel) = workspace();
        let flow = &crate::common::list_workflows(&core, false)[0];
        let by_category = |wanted| {
            flow.statuses
                .iter()
                .find(|status| status.category == wanted)
                .unwrap()
                .id
        };
        let (todo, doing) = (
            by_category(StatusCategory::Todo),
            by_category(StatusCategory::InProgress),
        );
        let workflow = flow.id;
        let review = match run(
            &mut core,
            Command::AddStatus {
                workflow,
                name: "Review".to_owned(),
                category: StatusCategory::InProgress,
                color: "blue".to_owned(),
                after: Some(doing),
            },
        )
        .created
        .as_slice()
        {
            [ChangedEntity::Workflow(_), ChangedEntity::Status(status)]
            | [ChangedEntity::Status(status)] => *status,
            other => panic!("not a status: {other:?}"),
        };
        let stuck = make(&mut core, NodeKind::Task, keel, "Report stuck");
        let steady = make(&mut core, NodeKind::Task, keel, "Report steady");

        // One replica moves "stuck" to Review while the other deletes Review.
        let dir = tmp.path("ws");
        drop(core);
        let replica_dir = tmp.path("replica");
        copy_dir(&dir, &replica_dir);
        let mut a = Core::open(&dir, config(1, 601)).unwrap();
        let mut b = Core::open(&replica_dir, config(2, 602)).unwrap();
        let since = b.version().unwrap();
        b.execute(
            &author(2),
            Command::SetStatus {
                id: stuck,
                status: review,
            },
        )
        .unwrap();
        a.execute(
            &author(1),
            Command::DeleteStatus {
                status: review,
                move_items_to: doing,
            },
        )
        .unwrap();
        a.import_updates(&b.export_updates_since(&since).unwrap())
            .unwrap();
        let core = a;

        let on = |statuses: Vec<StatusId>| {
            let filter = Filter::Predicate(Predicate::Status { statuses });
            let searched = ids(
                &core,
                SearchQuery {
                    filter: filter.clone(),
                    ..search("report")
                },
            );
            // The item query with the same filter, narrowed to the matches by hand.
            let listed: Vec<Node> = match core
                .query(&Query::Items(ItemQuery {
                    filter,
                    page: Page {
                        limit: MAX_PAGE_LIMIT,
                        offset: 0,
                    },
                    ..ItemQuery::default()
                }))
                .unwrap()
            {
                QueryResult::Items(page) => page.rows.into_iter().map(|row| row.node).collect(),
                other => panic!("{other:?}"),
            };
            let listed: Vec<NodeId> = listed
                .into_iter()
                .filter(|node| node.title.starts_with("Report"))
                .map(|node| node.id)
                .collect();
            assert_eq!(
                searched.iter().collect::<BTreeSet<_>>(),
                listed.iter().collect::<BTreeSet<_>>()
            );
            searched
        };
        assert_eq!(on(vec![doing]), [stuck]);
        assert_eq!(on(vec![review]), Vec::<NodeId>::new());
        assert_eq!(on(vec![todo]), [steady]);
        let category = Filter::Predicate(Predicate::StatusCategory {
            categories: vec![StatusCategory::InProgress],
        });
        assert_eq!(
            ids(
                &core,
                SearchQuery {
                    filter: category,
                    ..search("report")
                }
            ),
            [stuck]
        );
    }

    // ---- order and paging ----------------------------------------------------------------

    /// 300 matches whose scores tie in three groups (the same title and description in a
    /// hundred items each) are paged by 50: every match comes exactly once, the pages put
    /// together are the one big page, and the items of a group are in `rank` order. The
    /// descriptions are written in the reverse of the creation order, so the index holds the
    /// rows of a group in the reverse of their ranks and only the tie-break puts them right.
    #[test]
    fn search_pagination_stable() {
        let (_tmp, mut core, keel) = workspace();
        let titles = ["needle", "needle gamma", "needle gamma delta epsilon"];
        let mut created = Vec::new();
        for chunk in (0..300).collect::<Vec<usize>>().chunks(100) {
            let commands = chunk
                .iter()
                .map(|n| create_item(NodeKind::Task, keel, titles[n % 3]))
                .collect();
            let done = run(&mut core, Command::Batch { commands });
            created.extend(done.created.iter().filter_map(|entity| match entity {
                ChangedEntity::Item(id) => Some(*id),
                _ => None,
            }));
        }
        assert_eq!(created.len(), 300);
        for chunk in created
            .iter()
            .rev()
            .copied()
            .collect::<Vec<_>>()
            .chunks(100)
        {
            let commands = chunk
                .iter()
                .map(|id| Command::SetDescription {
                    id: *id,
                    text: "shared words".to_owned(),
                })
                .collect();
            run(&mut core, Command::Batch { commands });
        }
        for n in 0..40 {
            make(&mut core, NodeKind::Task, keel, &format!("haystack {n}"));
        }
        let query = |offset| SearchQuery {
            page: Page { limit: 50, offset },
            ..search("needle")
        };
        let mut seen = Vec::new();
        for page in 0..7 {
            let found = nodes(&core, query(page * 50));
            assert_eq!(found.len(), if page < 6 { 50 } else { 0 }, "page {page}");
            seen.extend(found);
        }
        assert_eq!(seen.len(), 300);
        let distinct: BTreeSet<_> = seen.iter().map(|node| node.id).collect();
        assert_eq!(distinct.len(), 300, "no match twice");
        assert!(seen.iter().all(|node| node.title.starts_with("needle")));

        let whole = nodes(&core, search("needle"));
        assert_eq!(
            seen.iter().map(|node| node.id).collect::<Vec<_>>(),
            whole.iter().map(|node| node.id).collect::<Vec<_>>(),
            "the pages are the big page"
        );
        // The ties are real: three titles, and each group is one run in `rank` order.
        let mut runs: Vec<(&str, Vec<&str>)> = Vec::new();
        for node in &whole {
            match runs.last_mut() {
                Some((title, ranks)) if *title == node.title => ranks.push(node.rank.as_str()),
                _ => runs.push((&node.title, vec![node.rank.as_str()])),
            }
        }
        assert_eq!(runs.len(), 3, "each group of equal scores is one run");
        for (title, ranks) in &runs {
            assert_eq!(ranks.len(), 100, "{title}");
            assert!(ranks.windows(2).all(|pair| pair[0] < pair[1]), "{title}");
        }
        // Another page size gives the same order.
        let small: Vec<NodeId> = (0..10)
            .flat_map(|page| {
                ids(
                    &core,
                    SearchQuery {
                        page: Page {
                            limit: 30,
                            offset: page * 30,
                        },
                        ..search("needle")
                    },
                )
            })
            .collect();
        assert_eq!(small, whole.iter().map(|node| node.id).collect::<Vec<_>>());
    }

    /// Two matches that tie on the score and on the `rank` (the first item of two different
    /// projects, whose ranks are counted apart) are ordered by their IDs, and a page boundary between them shows each of them
    /// once. The descriptions are written in the reverse of the creation order, so the index
    /// holds the rows in the reverse of the IDs and only the last tie-break puts them right.
    #[test]
    fn search_pages_split_matches_that_tie_on_score_and_rank() {
        let (_tmp, mut core, keel) = workspace();
        run(&mut core, create_project("Other", "OTH"));
        let other = project_id(&core, "OTH");
        let earlier = make(&mut core, NodeKind::Task, keel, "needle twin");
        let later = make(&mut core, NodeKind::Task, other, "needle twin");
        describe(&mut core, later, "shared words");
        describe(&mut core, earlier, "shared words");
        for n in 0..5 {
            make(&mut core, NodeKind::Task, keel, &format!("haystack {n}"));
        }
        assert!(earlier < later, "the IDs follow the creation order");

        let whole = nodes(&core, search("needle"));
        assert_eq!(whole.len(), 2);
        assert_eq!(whole[0].rank, whole[1].rank, "the ranks tie");
        assert_eq!(
            whole.iter().map(|node| node.id).collect::<Vec<_>>(),
            [earlier, later],
            "the IDs decide"
        );

        let paged: Vec<NodeId> = (0..3)
            .flat_map(|offset| {
                ids(
                    &core,
                    SearchQuery {
                        page: Page { limit: 1, offset },
                        ..search("needle")
                    },
                )
            })
            .collect();
        assert_eq!(
            paged,
            [earlier, later],
            "each match comes once, in ID order"
        );
    }

    // ---- when the index cannot answer ----------------------------------------------------

    // ---- where a search matched ----------------------------------------------------------

    /// The rows `text` finds, by title, with where each matched.
    fn matches(core: &Core, text: &str) -> Vec<(String, Option<SearchMatch>)> {
        match core.query(&Query::Search(search(text))).unwrap() {
            QueryResult::Items(page) => page
                .rows
                .into_iter()
                .map(|row| (row.node.title, row.search))
                .collect(),
            other => panic!("not items: {other:?}"),
        }
    }

    /// The only row `text` finds, and where it matched.
    fn matched(core: &Core, text: &str) -> (String, SearchMatch) {
        let mut rows = matches(core, text);
        assert_eq!(rows.len(), 1, "{text:?} finds {rows:?}");
        let (title, search) = rows.remove(0);
        (title, search.expect("a search row says where it matched"))
    }

    /// The part of `text` a range covers, cut by UTF-16 code units, as `text.slice` does.
    fn cut(text: &str, range: TextRange) -> String {
        let units: Vec<u16> = text.encode_utf16().collect();
        String::from_utf16(&units[range.start as usize..range.end as usize]).unwrap()
    }

    fn cuts(text: &str, ranges: &[TextRange]) -> Vec<String> {
        ranges.iter().map(|range| cut(text, *range)).collect()
    }

    #[test]
    fn a_search_row_says_where_the_text_matched_the_title_and_the_description() {
        let (_tmp, mut core, keel) = workspace();
        let both = make(&mut core, NodeKind::Task, keel, "Retry policy");
        describe(&mut core, both, "How the retry works");
        let description_only = make(&mut core, NodeKind::Task, keel, "Plain");
        describe(
            &mut core,
            description_only,
            "A **budget** line, see foo-bar.",
        );
        make(&mut core, NodeKind::Task, keel, "Foo-bar title");

        // A title match: ranges in the title, no excerpt.
        let (title, found) = matched(&core, "policy");
        assert_eq!(title, "Retry policy");
        assert_eq!(cuts(&title, &found.title), ["policy"]);
        assert_eq!(found.excerpt, None);

        // A description match: no title ranges, an excerpt with its own.
        let (title, found) = matched(&core, "budget");
        assert_eq!(title, "Plain");
        assert_eq!(found.title, []);
        let excerpt = found.excerpt.expect("the description matched");
        assert_eq!(excerpt.text, "A **budget** line, see foo-bar.");
        assert_eq!(cuts(&excerpt.text, &excerpt.ranges), ["budget"]);
        assert!(!excerpt.cut_before && !excerpt.cut_after);

        // Both, and a prefix, which marks the whole word it begins.
        let (_, found) = matched(&core, "retr");
        assert_eq!(cuts("Retry policy", &found.title), ["Retry"]);
        let excerpt = found.excerpt.unwrap();
        assert_eq!(cuts(&excerpt.text, &excerpt.ranges), ["retry"]);

        // Punctuation: `foo-ba` is the word `foo-bar`, wherever it is; what the user types around
        // a word is not part of it.
        let rows = matches(&core, "foo-ba");
        assert_eq!(rows.len(), 2);
        for (title, found) in rows {
            let found = found.unwrap();
            match title.as_str() {
                "Foo-bar title" => assert_eq!(cuts(&title, &found.title), ["Foo-bar"]),
                "Plain" => {
                    let excerpt = found.excerpt.unwrap();
                    assert_eq!(cuts(&excerpt.text, &excerpt.ranges), ["foo-bar"]);
                }
                other => panic!("unexpected {other:?}"),
            }
        }
        let (title, found) = matched(&core, "(budget) \"line\",");
        assert_eq!(title, "Plain");
        let excerpt = found.excerpt.unwrap();
        assert_eq!(cuts(&excerpt.text, &excerpt.ranges), ["budget", "line"]);
    }

    #[test]
    fn an_item_without_a_description_has_no_excerpt() {
        let (_tmp, mut core, keel) = workspace();
        make(&mut core, NodeKind::Task, keel, "Storage engine");
        let (_, found) = matched(&core, "stor");
        assert_eq!(found.title, [TextRange { start: 0, end: 7 }]);
        assert_eq!(found.excerpt, None);
    }

    #[test]
    fn the_ranges_of_a_search_row_are_utf16_code_units_after_non_ascii_text() {
        let (_tmp, mut core, keel) = workspace();
        // The emoji is two units (four bytes), "é" and "ß" one (two bytes) and none is a word.
        let title = "é😀ßß Über marker";
        let task = make(&mut core, NodeKind::Task, keel, title);
        let description = "Größe é😀 wide; the 😀😀 needle sits here";
        describe(&mut core, task, description);

        let (_, found) = matched(&core, "uber needle");
        assert_eq!(cuts(title, &found.title), ["Über"]);
        assert_eq!(found.title, [TextRange { start: 6, end: 10 }]);
        let excerpt = found.excerpt.unwrap();
        assert_eq!(excerpt.text, description);
        assert_eq!(cuts(&excerpt.text, &excerpt.ranges), ["needle"]);
        assert_eq!(excerpt.ranges, [TextRange { start: 25, end: 31 }]);
    }

    #[test]
    fn a_nul_in_one_item_never_fails_the_search_of_the_others() {
        let (_tmp, mut core, keel) = workspace();
        let in_description = make(&mut core, NodeKind::Task, keel, "Plain");
        describe(&mut core, in_description, "a\0b needle");
        make(&mut core, NodeKind::Task, keel, "x\0- needle");
        let in_other_column = make(&mut core, NodeKind::Task, keel, "Title needle");
        describe(&mut core, in_other_column, "zz\0yy");
        let clean = make(&mut core, NodeKind::Task, keel, "Clean");
        describe(&mut core, clean, "a needle here");

        let rows = matches(&core, "needle");
        assert_eq!(rows.len(), 4, "every item is answered: {rows:?}");
        let (_, found) = rows
            .iter()
            .find(|(title, _)| title == "Clean")
            .expect("the clean item is found");
        let excerpt = found.clone().unwrap().excerpt.unwrap();
        assert_eq!(cuts(&excerpt.text, &excerpt.ranges), ["needle"]);
        assert!(rows.iter().all(|(_, found)| found.is_some()));
    }

    #[test]
    fn a_long_description_is_cut_around_the_match() {
        let (_tmp, mut core, keel) = workspace();
        let task = make(&mut core, NodeKind::Task, keel, "Long");
        let description = format!(
            "{}the needle is here{}",
            "lorem ipsum ".repeat(40),
            " dolor sit amet".repeat(40)
        );
        describe(&mut core, task, &description);
        let (_, found) = matched(&core, "needle");
        let excerpt = found.excerpt.unwrap();
        assert!(excerpt.cut_before && excerpt.cut_after);
        assert!(description.contains(&excerpt.text));
        assert!(excerpt.text.encode_utf16().count() < 200);
        assert_eq!(cuts(&excerpt.text, &excerpt.ranges), ["needle"]);
    }

    #[test]
    fn the_rows_of_an_item_query_say_nothing_of_a_match() {
        let (_tmp, mut core, keel) = workspace();
        let task = make(&mut core, NodeKind::Task, keel, "Storage");
        describe(&mut core, task, "needle");
        let QueryResult::Items(page) = core.query(&Query::Items(ItemQuery::default())).unwrap()
        else {
            panic!("not items");
        };
        assert!(page.rows.iter().any(|row| row.node.id == task));
        assert!(page.rows.iter().all(|row| row.search.is_none()));
    }

    #[test]
    fn where_a_search_matched_follows_edits_and_is_the_same_from_the_document() {
        let (_tmp, mut core, keel) = workspace();
        let task = make(&mut core, NodeKind::Task, keel, "Draft");
        describe(&mut core, task, "first needle text");
        let before = matches(&core, "needle");
        assert_eq!(
            cuts(
                "first needle text",
                &before[0]
                    .1
                    .as_ref()
                    .unwrap()
                    .excerpt
                    .as_ref()
                    .unwrap()
                    .ranges
            ),
            ["needle"]
        );

        // Edits that the index takes in as they are made.
        run(&mut core, retitle(task, "Needle draft"));
        describe(&mut core, task, "second text, then another needle here");
        let edited = matches(&core, "needle");
        let found = edited[0].1.as_ref().unwrap();
        assert_eq!(cuts("Needle draft", &found.title), ["Needle"]);
        let excerpt = found.excerpt.as_ref().unwrap();
        assert_eq!(excerpt.text, "second text, then another needle here");
        assert_eq!(cuts(&excerpt.text, &excerpt.ranges), ["needle"]);

        // The same answer from a temporary index built from the document alone.
        core.fail_next_index_update();
        make(&mut core, NodeKind::Task, keel, "Unrelated");
        assert!(!core.index_is_current());
        assert_eq!(matches(&core, "needle"), edited);
    }

    #[test]
    fn search_is_answered_from_the_document_when_the_index_cannot() {
        let (tmp, mut core, keel) = workspace();
        let one = make(&mut core, NodeKind::Task, keel, "Needle one");
        describe(&mut core, one, "with a description word: kumquat");
        assert!(core.index_is_current());
        assert_eq!(found(&core, "needle"), BTreeSet::from([one]));

        // The file records another process's document: this core's own state answers.
        let dir = tmp.path("ws");
        let mut other = Core::open(&dir, config(2, 800)).unwrap();
        let theirs = crate::common::created_item(
            &other
                .execute(
                    &author(2),
                    create_item(NodeKind::Task, keel, "Needle from the other"),
                )
                .unwrap(),
        );
        assert_eq!(found(&core, "needle"), BTreeSet::from([one]));
        assert_eq!(found(&other, "needle"), BTreeSet::from([one, theirs]));
        assert_eq!(found(&core, "kumquat"), BTreeSet::from([one]));
        drop(other);

        // An index that failed to update is unavailable, and the document answers, filter and
        // deleted-item rules included.
        core.fail_next_index_update();
        let two = make(&mut core, NodeKind::Task, keel, "Needle two");
        assert!(!core.index_is_current());
        assert_eq!(found(&core, "needle"), BTreeSet::from([one, two]));
        assert_eq!(found(&core, "kumquat"), BTreeSet::from([one]));
        assert_eq!(found(&core, "NEEDLE two"), BTreeSet::from([two]));
        assert_eq!(found(&core, "ne"), BTreeSet::from([one, two]));
        run(&mut core, Command::DeleteItem { id: two });
        assert_eq!(found(&core, "needle"), BTreeSet::from([one]));
        assert_eq!(
            ids(
                &core,
                SearchQuery {
                    include_deleted: true,
                    filter: Filter::Predicate(Predicate::Deleted { deleted: true }),
                    ..search("needle")
                }
            ),
            [two]
        );
        // The limits and the empty text are the same there.
        assert!(found(&core, "- )").is_empty());
        assert_eq!(
            refused(&core, search(&"x".repeat(MAX_SEARCH_TEXT_CHARS + 1))),
            KeelError::Validation(ValidationError::Filter(FilterError::SearchTextTooLong))
        );
    }

    #[test]
    fn search_in_a_read_only_workspace_is_answered_from_the_document() {
        use keel_store::test_support::Migration;
        use keel_store::{PeerPolicy, Store};

        const TO_V2: &[Migration] = &[Migration {
            from: keel_store::CURRENT_SCHEMA_VERSION,
            to: keel_store::CURRENT_SCHEMA_VERSION + 1,
            name: "test-noop",
            apply: |_, _| Ok(()),
        }];
        let (tmp, mut core, keel) = workspace();
        let one = make(&mut core, NodeKind::Task, keel, "Needle");
        describe(&mut core, one, "über alles");
        drop(core);
        let dir = tmp.path("ws");
        let (newer, _) = Store::open_with_registry(
            &dir,
            &PeerPolicy::new(author(1)),
            &crate::common::ahead_of_this_build(TO_V2),
            &keel_core::SteppingClock::new(keel_core::Timestamp::from_millis(1_770_000_000_000), 1),
        )
        .unwrap();
        drop(newer);
        let core = Core::open(&dir, config(2, 5)).unwrap();
        assert!(core.is_read_only());
        assert!(!core.index_is_current());
        assert_eq!(found(&core, "needle"), BTreeSet::from([one]));
        assert_eq!(found(&core, "UBER"), BTreeSet::from([one]));
        assert!(found(&core, "absent").is_empty());
    }

    // ---- the benchmark -------------------------------------------------------------------

    const VOCABULARY: usize = 600;

    /// A word of the benchmark's vocabulary: a pronounceable stem and a number, so that the
    /// words share short prefixes the way real text does.
    fn word(n: usize) -> String {
        const STEMS: [&str; 12] = [
            "alpha", "beta", "carbon", "delta", "echo", "flux", "gamma", "helix", "iron", "jade",
            "kilo", "lumen",
        ];
        format!("{}{}", STEMS[n % STEMS.len()], n / STEMS.len())
    }

    fn big_workspace(items: usize) -> (TempDir, Core, NodeId) {
        let (tmp, mut core, keel) = workspace();
        let mut state = 0x2545_F491_4F6C_DD1D_u64;
        let mut next = move || {
            state ^= state >> 12;
            state ^= state << 25;
            state ^= state >> 27;
            usize::try_from(state.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 33).unwrap()
        };
        let mut created = Vec::new();
        for chunk in (0..items).collect::<Vec<_>>().chunks(500) {
            let commands = chunk
                .iter()
                .map(|_| {
                    let title: Vec<String> = (0..4).map(|_| word(next() % VOCABULARY)).collect();
                    create_item(NodeKind::Task, keel, &title.join(" "))
                })
                .collect();
            let done = run(&mut core, Command::Batch { commands });
            created.extend(done.created.iter().filter_map(|entity| match entity {
                ChangedEntity::Item(id) => Some(*id),
                _ => None,
            }));
        }
        assert_eq!(created.len(), items);
        // A third of the items carry a description of 30 words.
        for chunk in created
            .iter()
            .step_by(3)
            .copied()
            .collect::<Vec<_>>()
            .chunks(500)
        {
            let commands = chunk
                .iter()
                .map(|id| {
                    let text: Vec<String> = (0..30).map(|_| word(next() % VOCABULARY)).collect();
                    Command::SetDescription {
                        id: *id,
                        text: text.join(" "),
                    }
                })
                .collect();
            run(&mut core, Command::Batch { commands });
        }
        (tmp, core, keel)
    }

    fn time(core: &Core, query: &SearchQuery) -> (Duration, usize) {
        let mut times = Vec::new();
        let mut count = 0;
        for _ in 0..15 {
            let start = Instant::now();
            count = ids(core, query.clone()).len();
            times.push(start.elapsed());
        }
        times.sort();
        (times[times.len() / 2], count)
    }

    /// Searches over 10,000 items, a third with a description. Run with
    /// `cargo test --release -p keel-core --test search -- --ignored --nocapture benchmark`.
    #[test]
    #[ignore = "benchmark: run with --release -- --ignored"]
    fn search_benchmark_with_10k_items() {
        let (_tmp, mut core, keel) = big_workspace(10_000);
        assert!(core.index_is_current());
        let page = Page {
            limit: 100,
            offset: 0,
        };
        let query = |text: &str| SearchQuery {
            page,
            ..search(text)
        };
        let typical = [
            ("one word", word(17)),
            ("two words", format!("{} {}", word(17), word(250))),
            ("another word", word(599)),
            ("a three letter prefix", "alp".to_owned()),
            ("a word prefix", "alpha1".to_owned()),
        ];
        let worst = [
            ("a one letter prefix", "a".to_owned()),
            ("a two letter prefix", "al".to_owned()),
            ("two one letter prefixes", "a b".to_owned()),
        ];
        println!("indexed:");
        for (name, text) in &typical {
            let (median, count) = time(&core, &query(text));
            println!("  {name} ({text:?}): median {median:?}, {count} on the page");
            assert!(
                median <= Duration::from_millis(100),
                "{name} took {median:?}"
            );
        }
        // A filter that reads the status each item is shown with joins every match to its
        // project's workflow.
        let in_todo = SearchQuery {
            filter: Filter::Predicate(Predicate::StatusCategory {
                categories: vec![StatusCategory::Todo],
            }),
            ..query(&word(17))
        };
        let (median, count) = time(&core, &in_todo);
        println!("  one word in the todo category: median {median:?}, {count} on the page");
        assert!(median <= Duration::from_millis(100), "took {median:?}");
        for (name, text) in &worst {
            let (median, count) = time(&core, &query(text));
            println!("  {name} ({text:?}): median {median:?}, {count} on the page");
        }

        // The temporary index built from the document, FTS table included.
        core.fail_next_index_update();
        make(&mut core, NodeKind::Task, keel, "after the failure");
        assert!(!core.index_is_current());
        println!("from the document:");
        for (name, text) in typical.iter().take(2).chain(worst.iter().take(1)) {
            let start = Instant::now();
            let count = ids(&core, query(text)).len();
            println!(
                "  {name} ({text:?}): {:?}, {count} on the page",
                start.elapsed()
            );
        }
    }
}
