//! Full-text search: a [`keel_domain::SearchQuery`] run against `nodes_fts` (see
//! `crate::fts` for the table and its tokenizer) and the filter compiler.
//!
//! # User text never reaches the FTS5 query language
//!
//! The text is split into [`search_terms`]; each term becomes one FTS5 string (its double quotes
//! doubled) followed by `*`, and the strings are joined with `AND`. That expression is the only
//! thing bound to `MATCH`, as a parameter, and it contains nothing but those strings, the star
//! and `AND`: a column filter (`title:x`), `NEAR`, `NOT`, `OR`, `^`, `+`, `-` or a parenthesis
//! typed by the user sits inside a string, where the tokenizer reads it as the separator or
//! the word it is. A term with no letter or digit would be an empty phrase, which FTS5 treats as
//! matching nothing even inside an `AND`; such pieces are not terms (`search_terms`), so they
//! never narrow a search.
//!
//! The star applies to the last token of each string: `foo-ba*` matches `foo-bar`, whose tokens
//! `foo` and `bar` follow one another. Each term is its own phrase, so the terms of a text may
//! be found in any order and in either column.
//!
//! # What a read sees and when it answers from the document
//!
//! As for item queries (see the module docs of `query`): the recorded document version and the
//! rows are one read transaction, and [`ItemList::OtherVersion`] is the answer of a file that
//! records another version than the one asked for. [`search_items_in_document`] answers from the
//! document alone through an index built in memory, FTS table included.
//!
//! # Where a row matched
//!
//! Each row of a search page carries [`Found`](super::Found): the ranges of its title and an
//! excerpt of its description that the expression matched, read in the same transaction as the
//! page (see `excerpt` for how, and for the unit of a position).
//!
//! # Order
//!
//! `bm25` ascending (FTS5 scores a better match lower, and the score of one row depends on the
//! statistics of the whole table), then the node's `rank`, then its ID. Rows with the same text
//! have the same score, so the last two decide the order of any ties.

use keel_domain::{SearchQuery, WorkspaceRead, search_terms};

use super::{ItemList, ItemRows, compile, excerpt, read_page};
use crate::error::IndexError;
use crate::open::Index;
use crate::read::check_kinds;
use crate::rebuild::Expect;

/// The FTS5 expression for `terms`, or `None` when there is none (nothing can match).
fn match_expression<'a>(terms: impl Iterator<Item = &'a str>) -> Option<String> {
    let strings: Vec<String> = terms
        .map(|term| format!("\"{}\"*", term.replace('"', "\"\"")))
        .collect();
    (!strings.is_empty()).then(|| strings.join(" AND "))
}

impl Index {
    /// The page of nodes `query` finds, best match first, with the facts each row is shown by
    /// and the number of nodes the whole search finds. An empty page with a total of 0 when the
    /// text has no term, whatever the file records.
    ///
    /// # Errors
    ///
    /// [`IndexError::Query`] when the query is beyond the limits of the text, the filter or the
    /// page, [`IndexError::Sqlite`] when the database cannot be read or refuses the statement
    /// (an error is never an empty page), [`IndexError::Read`] when it holds an ID that is not
    /// one, or when the `kind` of any row of `nodes` is not a tag (a filter on kind would leave
    /// such a row out unseen).
    pub fn search_items(
        &self,
        query: &SearchQuery,
        version: &[u8],
    ) -> Result<ItemList, IndexError> {
        self.search_items_with(query, version, &|| {})
    }

    /// [`search_items`](Self::search_items) that calls `between` after the version was read and
    /// before the rows are, so that a test can write to the file at that point. Not part of the
    /// API.
    ///
    /// # Errors
    ///
    /// Those of [`search_items`](Self::search_items).
    #[doc(hidden)]
    pub fn search_items_with(
        &self,
        query: &SearchQuery,
        version: &[u8],
        between: &dyn Fn(),
    ) -> Result<ItemList, IndexError> {
        query.validate()?;
        let Some(expression) = match_expression(search_terms(&query.text)) else {
            return Ok(ItemList::Items(ItemRows {
                rows: Vec::new(),
                total: 0,
            }));
        };
        let snapshot = self.conn.unchecked_transaction()?;
        let recorded: Option<Vec<u8>> = snapshot.query_row(
            "SELECT doc_version FROM index_meta WHERE id = 1",
            [],
            |row| row.get(0),
        )?;
        if recorded.as_deref() != Some(version) {
            return Ok(ItemList::OtherVersion);
        }
        between();
        check_kinds(&snapshot)?;
        let compiled = compile::compile_search(&snapshot, query, &expression)?;
        let mut page = read_page(&snapshot, &compiled, query.include_deleted)?;
        excerpt::attach(&snapshot, &mut page.rows, &expression)?;
        Ok(ItemList::Items(page))
    }
}

/// The page of rows `query` finds in the document `doc`, answered by an index built from it in
/// memory for this one query (without history rows, which no search reads): the way to answer
/// when there is no usable index file (a read-only workspace has none, another process may have
/// rewritten the file, or a read of it failed). It costs a read of the whole document and the
/// tokenizing of every title and description, and is exactly as right as the document. A text
/// with no term gets its empty page without reading the document.
///
/// # Errors
///
/// [`IndexError::Query`] when the query is beyond the limits of the text, the filter or the page,
/// [`IndexError::Read`] when the document cannot be read, [`IndexError::Sqlite`] when the
/// database fails.
pub fn search_items_in_document(
    doc: &dyn WorkspaceRead,
    query: &SearchQuery,
) -> Result<ItemRows, IndexError> {
    const VERSION: &[u8] = b"document";
    query.validate()?;
    if search_terms(&query.text).next().is_none() {
        return Ok(ItemRows {
            rows: Vec::new(),
            total: 0,
        });
    }
    let mut index = Index::in_memory()?;
    index.rebuild(doc, VERSION, false, Expect::Anything)?;
    match index.search_items(query, VERSION)? {
        ItemList::Items(rows) => Ok(rows),
        ItemList::OtherVersion => unreachable!("the index was just rebuilt at this version"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn expression(text: &str) -> Option<String> {
        match_expression(search_terms(text))
    }

    #[test]
    fn terms_become_quoted_prefix_strings_joined_by_and() {
        assert_eq!(expression("foo"), Some("\"foo\"*".to_owned()));
        assert_eq!(
            expression("  foo\tbar-baz "),
            Some("\"foo\"* AND \"bar-baz\"*".to_owned())
        );
        assert_eq!(expression("a\"b"), Some("\"a\"\"b\"*".to_owned()));
    }

    #[test]
    fn what_is_not_a_term_is_dropped_and_nothing_is_left_raw() {
        assert_eq!(expression(""), None);
        assert_eq!(expression(" \t\n"), None);
        assert_eq!(expression("- : ) ( \" * -- ; '"), None);
        assert_eq!(
            expression("NOT - NEAR( foo:"),
            Some("\"NOT\"* AND \"NEAR(\"* AND \"foo:\"*".to_owned())
        );
        // A NUL would end the expression early in the C string FTS5 reads.
        assert_eq!(
            expression("foo\0bar"),
            Some("\"foo\"* AND \"bar\"*".to_owned())
        );
    }
}
