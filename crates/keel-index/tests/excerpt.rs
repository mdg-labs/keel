//! Where a search matched: the ranges in the title and the excerpt of the description that
//! `Index::search_items` returns with each row, read from the full-text index when the search
//! runs. Every position is in UTF-16 code units of the text it is about (the unit a JavaScript
//! string is indexed by), so the tests cut the texts by that unit.

mod common;

use std::collections::{BTreeMap, BTreeSet};

use keel_domain::{
    Audit, FixedClock, Node, NodeId, NodeKind, Page, PersonId, Rank, SearchQuery, SeededIdSource,
    Timestamp,
};
use keel_index::{Excerpt, Found, Index, ItemList, MatchRange, search_items_in_document};
use keel_store::{Position, WorkspaceDoc};

use common::{TempDir, commit, id, token};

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

/// The document with one task per `(title, description)`: task `n` is the node `10 + n`.
fn corpus(rows: &[(&str, &str)]) -> WorkspaceDoc {
    let clock = FixedClock::new(Timestamp::from_millis(1));
    let mut doc = WorkspaceDoc::new(id(1), &SeededIdSource::new(1), &clock).unwrap();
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

fn search(text: &str) -> SearchQuery {
    SearchQuery {
        text: text.to_owned(),
        page: Page {
            limit: 100,
            offset: 0,
        },
        ..SearchQuery::default()
    }
}

/// What `text` finds in `rows`, as `(task number, found)` in the order of the answer, from an
/// index file rebuilt from the document and from the document alone, which must agree.
fn found_in(rows: &[(&str, &str)], text: &str) -> Vec<(usize, Found)> {
    let doc = corpus(rows);
    let dir = TempDir::new();
    let version = token(&doc);
    let (mut index, _) = Index::open(&dir.path("index.sqlite"), &version).unwrap();
    index.rebuild_from(&doc, &version).unwrap();
    let ItemList::Items(page) = index.search_items(&search(text), &version).unwrap() else {
        panic!("the file records another version");
    };
    let in_document = search_items_in_document(&doc, &search(text)).unwrap();
    assert_eq!(page, in_document, "the file and the document answer alike");
    page.rows
        .into_iter()
        .map(|row| {
            let at = (0..rows.len())
                .find(|at| id::<NodeId>(10 + u32::try_from(*at).unwrap()) == row.id)
                .unwrap();
            (at, row.found.expect("a search row says where it matched"))
        })
        .collect()
}

/// The part of `text` a range covers, cut by UTF-16 code units.
fn cut(text: &str, range: MatchRange) -> String {
    let units: Vec<u16> = text.encode_utf16().collect();
    String::from_utf16(&units[range.start as usize..range.end as usize]).unwrap()
}

fn cuts(text: &str, ranges: &[MatchRange]) -> Vec<String> {
    ranges.iter().map(|range| cut(text, *range)).collect()
}

fn excerpt(found: &Found) -> &Excerpt {
    found.excerpt.as_ref().expect("the description matched")
}

#[test]
fn a_title_match_has_title_ranges_and_no_excerpt() {
    let rows = [("Storage layer", "Nothing here"), ("Other", "")];
    let found = found_in(&rows, "layer");
    assert_eq!(found.len(), 1);
    let (at, found) = &found[0];
    assert_eq!(cuts(rows[*at].0, &found.title), ["layer"]);
    assert_eq!(found.excerpt, None);
}

#[test]
fn a_description_match_has_an_excerpt_and_no_title_ranges() {
    let rows = [("Plain title", "The retry budget is three attempts")];
    let found = found_in(&rows, "budget");
    let (_, found) = &found[0];
    assert_eq!(found.title, []);
    let excerpt = excerpt(found);
    assert_eq!(excerpt.text, rows[0].1);
    assert_eq!(cuts(&excerpt.text, &excerpt.ranges), ["budget"]);
    assert!(!excerpt.cut_before && !excerpt.cut_after);
}

#[test]
fn a_match_in_both_marks_both() {
    let rows = [("Retry policy", "How the retry works, and why retries stop")];
    let found = found_in(&rows, "retr");
    let (_, found) = &found[0];
    assert_eq!(cuts(rows[0].0, &found.title), ["Retry"]);
    let excerpt = excerpt(found);
    assert_eq!(cuts(&excerpt.text, &excerpt.ranges), ["retry", "retries"]);
}

#[test]
fn a_prefix_marks_the_whole_word_it_begins() {
    let rows = [("Storage engine", "")];
    let found = found_in(&rows, "STO eng");
    let (_, found) = &found[0];
    assert_eq!(cuts(rows[0].0, &found.title), ["Storage", "engine"]);
}

#[test]
fn terms_found_in_different_columns_are_each_marked_where_they_are() {
    let rows = [("Alpha", "contains beta")];
    let found = found_in(&rows, "alpha beta");
    let (_, found) = &found[0];
    assert_eq!(cuts(rows[0].0, &found.title), ["Alpha"]);
    let excerpt = excerpt(found);
    assert_eq!(cuts(&excerpt.text, &excerpt.ranges), ["beta"]);
}

#[test]
fn punctuation_in_the_text_and_in_the_matched_text_follows_the_tokenizer() {
    let rows = [
        ("The foo-bar rule", "See foo-bar, (foo) and bar."),
        ("foo apart bar", ""),
    ];
    // `foo-ba` is the phrase of the tokens `foo` and `ba*`: it marks `foo-bar` as one stretch,
    // and does not find the words apart.
    let found = found_in(&rows, "foo-ba");
    assert_eq!(found.len(), 1);
    let (at, found) = &found[0];
    assert_eq!(*at, 0);
    assert_eq!(cuts(rows[0].0, &found.title), ["foo-bar"]);
    let first = excerpt(found);
    assert_eq!(cuts(&first.text, &first.ranges), ["foo-bar"]);

    // What the user types around a word is not part of it, and is not query syntax.
    let found = found_in(&rows, "(foo) \"bar\"");
    assert_eq!(found.len(), 2);
    let by_row: BTreeMap<usize, &Found> = found.iter().map(|(at, found)| (*at, found)).collect();
    assert_eq!(cuts(rows[0].0, &by_row[&0].title), ["foo", "bar"]);
    assert_eq!(cuts(rows[1].0, &by_row[&1].title), ["foo", "bar"]);
    let excerpt = excerpt(by_row[&0]);
    assert_eq!(
        cuts(&excerpt.text, &excerpt.ranges),
        ["foo", "bar", "foo", "bar"]
    );

    assert_eq!(found_in(&rows, "\"foo\" (bar) -x OR NEAR").len(), 0);
}

#[test]
fn an_empty_description_has_no_excerpt() {
    let rows = [("Storage", "")];
    let found = found_in(&rows, "storage");
    assert_eq!(found[0].1.excerpt, None);
    assert_eq!(found[0].1.title, [MatchRange { start: 0, end: 7 }]);
}

#[test]
fn diacritics_fold_and_the_ranges_cover_the_text_as_stored() {
    let rows = [("Grüße: Über uns", ""), ("Ubers", "u\u{308}ber decomposed")];
    let found = found_in(&rows, "uber");
    assert_eq!(found.len(), 2);
    let by_row: BTreeMap<usize, &Found> = found.iter().map(|(at, found)| (*at, found)).collect();
    assert_eq!(cuts(rows[0].0, &by_row[&0].title), ["Über"]);
    assert_eq!(cuts(rows[1].0, &by_row[&1].title), ["Ubers"]);
    let excerpt = excerpt(by_row[&1]);
    assert_eq!(cuts(&excerpt.text, &excerpt.ranges), ["u\u{308}ber"]);
}

#[test]
fn positions_are_utf16_code_units_after_non_ascii_text() {
    // "é" is two bytes and one unit, the emoji four bytes and two units, "ß" two and one; the
    // emoji is not part of a word.
    let title = "é😀ßß marked 😀 marker";
    let description = "Größe é😀 wide; the 😀😀 needle sits here";
    let rows = [(title, description)];
    let found = found_in(&rows, "mark needle");
    let (_, found) = &found[0];
    assert_eq!(cuts(title, &found.title), ["marked", "marker"]);
    assert_eq!(
        found.title[0].start, 6,
        "units, not bytes (11) or characters (5)"
    );
    let excerpt = excerpt(found);
    assert_eq!(cuts(&excerpt.text, &excerpt.ranges), ["needle"]);
    assert_eq!(
        excerpt.ranges[0].start, 25,
        "units, not bytes (34) or characters (22)"
    );
}

#[test]
fn a_long_description_is_cut_around_the_match_at_word_boundaries() {
    let before = "lorem ipsum ".repeat(40);
    let after = " dolor sit amet".repeat(40);
    let description = format!("😀 {before}the needle is here{after}");
    let rows = [("Title", description.as_str())];
    let found = found_in(&rows, "needle");
    let excerpt = excerpt(&found[0].1);
    assert!(excerpt.cut_before && excerpt.cut_after);
    assert!(excerpt.text.encode_utf16().count() < 200);
    assert!(excerpt.text.contains("the needle is here"));
    assert!(description.contains(&excerpt.text));
    assert!(!excerpt.text.starts_with(char::is_whitespace));
    assert!(
        ["lorem", "ipsum", "the"]
            .iter()
            .any(|word| excerpt.text.starts_with(word))
    );
    assert_eq!(cuts(&excerpt.text, &excerpt.ranges), ["needle"]);
}

#[test]
fn a_description_with_control_characters_is_still_marked_right() {
    // The marker characters the highlight uses are not in the text, whichever the text holds.
    let description = "\u{1}\u{2}\u{3} lead needle \u{4}";
    let rows = [("Title", description)];
    let found = found_in(&rows, "needle");
    let excerpt = excerpt(&found[0].1);
    assert_eq!(excerpt.text, description);
    assert_eq!(cuts(&excerpt.text, &excerpt.ranges), ["needle"]);
}

#[test]
fn an_embedded_nul_does_not_shift_the_ranges() {
    let rows = [("Ti\0tle", "needle then\0\0needle after")];
    let found = found_in(&rows, "needle tle");
    let (_, found) = &found[0];
    assert_eq!(cuts(rows[0].0, &found.title), ["tle"]);
    let excerpt = excerpt(found);
    assert_eq!(excerpt.text, rows[0].1);
    assert_eq!(cuts(&excerpt.text, &excerpt.ranges), ["needle", "needle"]);
    assert_eq!(excerpt.ranges[1].start, 13);
}

#[test]
fn a_nul_before_a_character_that_is_no_word_never_fails_the_search() {
    // FTS5 drops the rest of a piece after a NUL, so the highlight of these texts is not them
    // with marks added; the other rows are still answered, and so is the row itself.
    let rows = [
        ("Plain", "a\0b needle"),
        ("x\0- needle", ""),
        ("Title needle", "zz\0yy"),
        ("Clean needle", "a needle here"),
    ];
    let found = found_in(&rows, "needle");
    let ats: Vec<usize> = found.iter().map(|(at, _)| *at).collect();
    assert_eq!(ats.len(), 4, "every row is answered: {ats:?}");
    for (at, found) in &found {
        match at {
            // Not read back: no marks, which is a row that matched with nothing to mark.
            0 => assert_eq!(found.excerpt, None),
            1 => assert_eq!(found.title, []),
            // The match is in the title; the unmatched description has no excerpt.
            2 => {
                assert_eq!(found.excerpt, None);
            }
            3 => {
                assert_eq!(cuts(rows[3].0, &found.title), ["needle"]);
                let excerpt = excerpt(found);
                assert_eq!(cuts(&excerpt.text, &excerpt.ranges), ["needle"]);
            }
            other => panic!("unexpected row {other}"),
        }
    }
}

#[test]
fn a_description_that_holds_every_marker_character_is_returned_without_marks() {
    let all: String = ('\u{1}'..='\u{8}').chain('\u{e}'..='\u{1f}').collect();
    let description = format!("{all} needle");
    let rows = [("Title", description.as_str())];
    let found = found_in(&rows, "needle");
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].1.excerpt, None);
}

#[test]
fn rows_of_an_item_query_say_nothing_of_a_match() {
    let doc = corpus(&[("Storage", "needle")]);
    let dir = TempDir::new();
    let version = token(&doc);
    let (mut index, _) = Index::open(&dir.path("index.sqlite"), &version).unwrap();
    index.rebuild_from(&doc, &version).unwrap();
    let ItemList::Items(page) = index
        .query_items(&keel_domain::ItemQuery::default(), &version)
        .unwrap()
    else {
        panic!("the file records another version");
    };
    assert!(page.rows.iter().any(|row| row.id == id::<NodeId>(10)));
    assert!(page.rows.iter().all(|row| row.found.is_none()));
}
