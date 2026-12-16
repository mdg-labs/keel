//! Where a search matched: the stretches of the title and an excerpt of the description around
//! the match, read from the full-text index when the search runs.
//!
//! Nothing is stored for this. FTS5's `highlight()` returns a column's text with a marker
//! character before and after each stretch the match expression found there, so the stretches are
//! the tokenizer's own: case and diacritics folded, `foo-bar` found as the two tokens it is, and
//! a word the last term of the query is the start of marked whole. The markers are control characters taken from the ones the
//! column's text does not hold, and are removed again by walking the highlighted text beside the
//! stored one.
//!
//! # Units
//!
//! Every position is in **UTF-16 code units** of the text it is about, which is what a
//! JavaScript string is indexed by: `text.slice(start, end)` is the stretch. They are not byte
//! offsets (SQLite's) nor characters; a character outside the Basic Multilingual Plane counts
//! as two.
//!
//! # Limits
//!
//! A text that holds every one of the control characters a marker can be is returned without
//! marks.

use std::collections::HashMap;

use keel_domain::ReadError;
use rusqlite::{Transaction, params_from_iter};

use super::ItemFacts;
use crate::error::IndexError;

/// A stretch of a text: `start` inclusive, `end` exclusive, in UTF-16 code units (see the module
/// docs).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MatchRange {
    pub start: u32,
    pub end: u32,
}

/// A part of a description around the first stretch a search matched there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Excerpt {
    /// The part of the description, as stored (line breaks included).
    pub text: String,
    /// The stretches of `text` the search matched, in order and apart from each other, in UTF-16
    /// code units of `text`.
    pub ranges: Vec<MatchRange>,
    /// Whether the description goes on before `text`.
    pub cut_before: bool,
    /// Whether the description goes on after `text`.
    pub cut_after: bool,
}

/// Where a search matched one node.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    /// The stretches of the node's title the search matched, in order and apart from each other.
    pub title: Vec<MatchRange>,
    /// The description around its first match, when the search matched there.
    pub excerpt: Option<Excerpt>,
}

/// How many characters of context an excerpt keeps before the first match, at most.
const CONTEXT_BEFORE: usize = 32;
/// How long an excerpt is, at most, in UTF-16 code units, unless its first match is longer.
const EXCERPT_LEN: usize = 140;

/// The characters a marker is taken from: the control characters that are not white space.
fn marker_candidates() -> impl Iterator<Item = char> {
    ('\u{1}'..='\u{8}').chain('\u{e}'..='\u{1f}')
}

/// Two characters that `text` does not hold, to open and close a stretch with.
fn markers(text: &str) -> Option<(char, char)> {
    let mut free = marker_candidates().filter(|c| !text.contains(*c));
    Some((free.next()?, free.next()?))
}

/// The stretches `highlighted` marks, in UTF-16 code units of `original`, which it is made of
/// with an `open` before and a `close` after each stretch. FTS5 copies a piece of the text with
/// `%.*s`, which stops at a NUL, so what `highlighted` lacks of `original` is NUL characters and,
/// after a NUL, the rest of that piece up to the next stretch; only the NUL characters are
/// accounted for here. `None` when `highlighted` is not made so; the caller decides whether that
/// is a bug ([`readable`]).
fn marked_ranges(
    original: &str,
    highlighted: &str,
    open: char,
    close: char,
) -> Option<Vec<(usize, usize)>> {
    let mut rest = original.chars();
    let mut at = 0;
    let mut opening = false;
    let mut start = None;
    let mut ranges = Vec::new();
    for c in highlighted.chars() {
        if c == open {
            opening = true;
        } else if c == close {
            ranges.push((start.take()?, at));
        } else {
            let mut stored = rest.next()?;
            while stored == '\0' && c != '\0' {
                at += 1;
                stored = rest.next()?;
            }
            if stored != c {
                return None;
            }
            if opening {
                start = Some(at);
                opening = false;
            }
            at += c.len_utf16();
        }
    }
    (!opening && start.is_none() && rest.all(|c| c == '\0')).then(|| merged(ranges))
}

/// `ranges` sorted, with those that touch or overlap joined.
fn merged(mut ranges: Vec<(usize, usize)>) -> Vec<(usize, usize)> {
    ranges.sort_unstable();
    let mut joined: Vec<(usize, usize)> = Vec::with_capacity(ranges.len());
    for (start, end) in ranges {
        match joined.last_mut() {
            Some(last) if start <= last.1 => last.1 = last.1.max(end),
            _ => joined.push((start, end)),
        }
    }
    joined
}

const fn is_low_surrogate(unit: u16) -> bool {
    matches!(unit, 0xdc00..=0xdfff)
}

fn is_space(unit: u16) -> bool {
    char::from_u32(u32::from(unit)).is_some_and(char::is_whitespace)
}

/// What [`excerpt_of`] cuts out of a description.
struct Cut {
    text: String,
    ranges: Vec<(usize, usize)>,
    before: bool,
    after: bool,
}

/// The part of `description` around its first stretch in `ranges`, or `None` when there is none:
/// it starts at a word start up to [`CONTEXT_BEFORE`] code units before that stretch when there
/// is one, runs to [`EXCERPT_LEN`] code units and never splits a surrogate pair. The stretches
/// that reach into it are cut to it and moved to its own positions.
fn excerpt_of(description: &str, ranges: &[(usize, usize)]) -> Option<Cut> {
    let &(first_start, first_end) = ranges.first()?;
    let units: Vec<u16> = description.encode_utf16().collect();
    let mut start = first_start.saturating_sub(CONTEXT_BEFORE);
    if start > 0 {
        if let Some(space) = units[start..first_start].iter().position(|u| is_space(*u)) {
            start += space + 1;
        } else if is_low_surrogate(units[start]) {
            start -= 1;
        }
    }
    let mut end = (start + EXCERPT_LEN).max(first_end).min(units.len());
    if end < units.len() && is_low_surrogate(units[end]) {
        end += 1;
    }
    let ranges = ranges
        .iter()
        .filter(|(from, to)| *from < end && *to > start)
        .map(|(from, to)| ((*from).max(start) - start, (*to).min(end) - start))
        .collect();
    Some(Cut {
        text: String::from_utf16_lossy(&units[start..end]),
        ranges,
        before: start > 0,
        after: end < units.len(),
    })
}

fn to_ranges(ranges: &[(usize, usize)]) -> Result<Vec<MatchRange>, IndexError> {
    let unit = |at: usize| {
        u32::try_from(at).map_err(|_| {
            IndexError::Read(ReadError::new(
                "a title or description is too long to give a position in it".to_owned(),
            ))
        })
    };
    ranges
        .iter()
        .map(|&(start, end)| {
            Ok(MatchRange {
                start: unit(start)?,
                end: unit(end)?,
            })
        })
        .collect()
}

/// The markers the page is highlighted with; a text that holds either is highlighted again with
/// markers of its own ([`column_ranges`]).
const OPEN: char = '\u{1}';
const CLOSE: char = '\u{2}';

/// `marked`, the stretches [`marked_ranges`] read out of the highlight of `text`. A text with a NUL
/// character can come back from FTS5 with more than the NUL characters missing, so it is read as
/// having no match instead of failing the search of every other row; any other text whose
/// highlight is not made of it is an error.
fn readable(
    node: &str,
    text: &str,
    marked: Option<Vec<(usize, usize)>>,
) -> Result<Vec<(usize, usize)>, IndexError> {
    match marked {
        Some(ranges) => Ok(ranges),
        None if text.contains('\0') => Ok(Vec::new()),
        None => Err(IndexError::Read(ReadError::new(format!(
            "the highlight of the search entry of node {node} is not its text"
        )))),
    }
}

/// The stretches `column` of the search entry of `node` has matched by `expression`, in UTF-16
/// code units of `text`, the column's text, found with markers `text` does not hold.
fn column_ranges(
    snapshot: &Transaction<'_>,
    node: &str,
    expression: &str,
    column: u8,
    text: &str,
) -> Result<Vec<(usize, usize)>, IndexError> {
    let Some((open, close)) = markers(text) else {
        return Ok(Vec::new());
    };
    let highlighted: String = snapshot
        .prepare_cached(
            "SELECT highlight(nodes_fts, ?3, ?4, ?5) FROM nodes_fts WHERE nodes_fts MATCH ?1 \
             AND rowid = (SELECT rowid FROM search_rows WHERE node_id = ?2)",
        )?
        .query_row(
            (
                expression,
                node,
                i64::from(column),
                open.to_string(),
                close.to_string(),
            ),
            |row| row.get(0),
        )?;
    readable(node, text, marked_ranges(text, &highlighted, open, close))
}

/// A search entry as the page reads it: its two texts, and each highlighted with [`OPEN`] and
/// [`CLOSE`].
struct Entry {
    title: String,
    description: String,
    title_marked: String,
    description_marked: String,
}

/// The entries of the nodes of `rows` that `expression` matches, by node ID, in one read of the
/// full-text index.
fn entries(
    snapshot: &Transaction<'_>,
    rows: &[ItemFacts],
    expression: &str,
) -> Result<HashMap<String, Entry>, IndexError> {
    let marks: Vec<String> = (4..4 + rows.len()).map(|at| format!("?{at}")).collect();
    let sql = format!(
        "SELECT node_id, title, description, highlight(nodes_fts, 1, ?2, ?3), \
         highlight(nodes_fts, 2, ?2, ?3) FROM nodes_fts WHERE nodes_fts MATCH ?1 AND rowid IN \
         (SELECT rowid FROM search_rows WHERE node_id IN ({}))",
        marks.join(", "),
    );
    let mut statement = snapshot.prepare(&sql)?;
    let ids = rows.iter().map(|row| row.id.to_string());
    let params = [expression.to_owned(), OPEN.to_string(), CLOSE.to_string()]
        .into_iter()
        .chain(ids);
    let found = statement
        .query_map(params_from_iter(params), |row| {
            Ok((
                row.get::<_, String>(0)?,
                Entry {
                    title: row.get(1)?,
                    description: row.get(2)?,
                    title_marked: row.get(3)?,
                    description_marked: row.get(4)?,
                },
            ))
        })?
        .collect::<Result<_, _>>()?;
    Ok(found)
}

/// Sets `found` on every row of `rows`: where `expression`, the match expression of the search
/// that listed them, matched each one.
///
/// # Errors
///
/// [`IndexError::Sqlite`] when the database cannot be read, [`IndexError::Read`] when a listed
/// node has no search entry or the highlight of a text without a NUL character is not that text.
pub(super) fn attach(
    snapshot: &Transaction<'_>,
    rows: &mut [ItemFacts],
    expression: &str,
) -> Result<(), IndexError> {
    if rows.is_empty() {
        return Ok(());
    }
    let mut entries = entries(snapshot, rows, expression)?;
    for row in rows {
        let node = row.id.to_string();
        let entry = entries.remove(&node).ok_or_else(|| {
            IndexError::Read(ReadError::new(format!(
                "the index lists node {node} and holds no search entry for it"
            )))
        })?;
        let ranges = |column: u8, text: &str, marked: &str| {
            if text.contains([OPEN, CLOSE]) {
                column_ranges(snapshot, &node, expression, column, text)
            } else {
                readable(&node, text, marked_ranges(text, marked, OPEN, CLOSE))
            }
        };
        let in_title = ranges(1, &entry.title, &entry.title_marked)?;
        let in_description = ranges(2, &entry.description, &entry.description_marked)?;
        let excerpt = excerpt_of(&entry.description, &in_description)
            .map(|cut| {
                Ok::<_, IndexError>(Excerpt {
                    ranges: to_ranges(&cut.ranges)?,
                    text: cut.text,
                    cut_before: cut.before,
                    cut_after: cut.after,
                })
            })
            .transpose()?;
        row.found = Some(Found {
            title: to_ranges(&in_title)?,
            excerpt,
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const OPEN: char = '\u{1}';
    const CLOSE: char = '\u{2}';

    fn marked(text: &str, highlighted: &str) -> Option<Vec<(usize, usize)>> {
        marked_ranges(text, highlighted, OPEN, CLOSE)
    }

    #[test]
    fn markers_are_two_control_characters_the_text_does_not_hold() {
        assert_eq!(markers("plain"), Some(('\u{1}', '\u{2}')));
        assert_eq!(markers("a\u{1}b"), Some(('\u{2}', '\u{3}')));
        let all: String = marker_candidates().collect();
        assert_eq!(markers(&all), None);
        let all_but_one: String = marker_candidates().skip(1).collect();
        assert_eq!(markers(&all_but_one), None);
        let all_but_two: String = marker_candidates().skip(2).collect();
        assert_eq!(markers(&all_but_two), Some(('\u{1}', '\u{2}')));
    }

    #[test]
    fn ranges_count_utf16_code_units_not_bytes_or_characters() {
        // "é" is 2 bytes and 1 unit; the emoji is 4 bytes and 2 units.
        let text = "é😀 grö foo";
        let highlighted = "é😀 \u{1}grö\u{2} \u{1}foo\u{2}";
        assert_eq!(marked(text, highlighted), Some(vec![(4, 7), (8, 11)]));
    }

    #[test]
    fn ranges_that_touch_are_joined() {
        assert_eq!(marked("ab", "\u{1}a\u{2}\u{1}b\u{2}"), Some(vec![(0, 2)]));
    }

    #[test]
    fn a_highlight_that_is_not_the_text_is_refused() {
        assert_eq!(marked("abc", "a\u{1}x\u{2}c"), None);
        assert_eq!(marked("abc", "ab"), None);
        assert_eq!(marked("abc", "abcd"), None);
        assert_eq!(marked("abc", "\u{2}abc"), None);
        assert_eq!(marked("abc", "\u{1}abc"), None);
    }

    #[test]
    fn the_nul_characters_fts5_leaves_out_are_counted() {
        assert_eq!(marked("ab\0cd", "\u{1}ab\u{2}cd"), Some(vec![(0, 2)]));
        assert_eq!(marked("ab\0cd", "ab\u{1}cd\u{2}"), Some(vec![(3, 5)]));
        assert_eq!(marked("a\0\0b\0", "a\u{1}b\u{2}"), Some(vec![(3, 4)]));
    }

    #[test]
    fn a_highlight_that_lost_more_than_a_nul_is_an_error_unless_the_text_has_a_nul() {
        // FTS5 drops a NUL and the rest of its piece: "b " is gone from the highlight.
        let text = "a\0b needle";
        let highlighted = "a\u{1}needle\u{2}";
        let marked = marked(text, highlighted);
        assert_eq!(marked, None);
        assert_eq!(readable("n", text, marked).unwrap(), vec![]);
        assert!(readable("n", "abc", None).is_err());
        assert_eq!(readable("n", "abc", Some(vec![(0, 1)])).unwrap(), [(0, 1)]);
    }

    #[test]
    fn an_excerpt_starts_at_a_word_before_the_match_and_cuts_the_ranges_to_it() {
        let description = format!("{} the target and more", "word ".repeat(30));
        let from = description.find("target").unwrap();
        let cut = excerpt_of(&description, &[(from, from + 6)]).unwrap();
        assert!(cut.before);
        assert!(!cut.after);
        assert!(cut.text.starts_with("word ") || cut.text.starts_with("the "));
        assert_eq!(&cut.text[cut.ranges[0].0..cut.ranges[0].1], "target");
    }

    #[test]
    fn an_excerpt_of_a_short_description_is_all_of_it() {
        let cut = excerpt_of("a foo b", &[(2, 5)]).unwrap();
        assert_eq!(
            (cut.text.as_str(), cut.before, cut.after),
            ("a foo b", false, false)
        );
        assert_eq!(cut.ranges, vec![(2, 5)]);
    }

    #[test]
    fn white_space_at_the_start_of_a_description_is_not_a_cut() {
        let cut = excerpt_of("  foo", &[(2, 5)]).unwrap();
        assert_eq!(cut.text, "  foo");
        assert!(!cut.before);
    }

    #[test]
    fn an_excerpt_never_splits_a_surrogate_pair() {
        // The context starts on the second unit of an emoji, and the end falls on one.
        let description = format!("{}afoob{}", "😀".repeat(60), "😀".repeat(100));
        let cut = excerpt_of(&description, &[(121, 124)]).unwrap();
        assert!(cut.before && cut.after);
        assert!(!cut.text.contains('\u{fffd}'));
        let units: Vec<u16> = cut.text.encode_utf16().collect();
        assert_eq!(
            String::from_utf16_lossy(&units[cut.ranges[0].0..cut.ranges[0].1]),
            "foo"
        );
    }

    #[test]
    fn a_match_longer_than_the_excerpt_is_kept_whole() {
        let description = "x".repeat(400);
        let cut = excerpt_of(&description, &[(0, 300)]).unwrap();
        assert_eq!(cut.text.len(), 300);
        assert_eq!(cut.ranges, vec![(0, 300)]);
        assert!(cut.after);
    }

    #[test]
    fn there_is_no_excerpt_without_a_match() {
        assert!(excerpt_of("abc", &[]).is_none());
    }
}
