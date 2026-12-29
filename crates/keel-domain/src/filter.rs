//! The filter AST and the rest of an item query: sorting and paging.
//!
//! A [`Filter`] is a tree of `And`, `Or` and `Not` over [`Predicate`]s on the built-in fields of
//! a node and on its custom field values. It is plain data, serializable so that a saved view
//! can store it, and carries no behaviour beyond [`ItemQuery::validate`]: `keel-index` compiles
//! it to SQL and evaluates it against the index.
//!
//! # Meaning
//!
//! * **Two-valued logic.** Every predicate is true or false for every node; a node that has no
//!   value for what the predicate looks at (no due date, no value for a field) makes it false,
//!   never "unknown". `Not` is plain negation, so `Not(DueDate Before d)` is true for a node
//!   without a due date. `And` of nothing is true and `Or` of nothing is false.
//! * **Lists** (`kinds`, `statuses`, `people`, ...) mean "any of"; an empty list matches nothing.
//! * **Text** compares and searches case-insensitively for the ASCII letters only; every other
//!   character, a non-ASCII letter included, compares exactly (`É` and `é` differ). There is no
//!   pattern syntax: `%`, `_` and quotes in a value are ordinary characters.
//! * **Status** predicates see the status an item is *shown* with, as
//!   [`fallback_status_among`](crate::fallback_status_among) resolves it against the workflow of
//!   the item's project (its full rule is stated there): a live status of that workflow is shown
//!   as itself; one that was deleted, or that belongs to another workflow (the project's
//!   earlier one), is shown as the workflow's first live status of the category the status has
//!   where it lives; one whose category has no live status left, or that no workflow holds, as
//!   the workflow's first live `todo` status. A filter on that status or its category therefore
//!   returns the item. An item whose project has no workflow keeps its stored status, which has
//!   no category.
//! * **Custom fields** are read against the field's current definition (`read_value`, which
//!   [`crate::read_value`] documents): a value of another type than the field's now reads as empty. A field
//!   that does not exist or is deleted has no value on any node. An operator that does not fit
//!   the field's type (a number comparison on a text field) matches no node, except
//!   [`CustomOp::IsEmpty`], which fits every type; a saved filter therefore never fails after a
//!   field's type changed, it matches differently.
//! * **Dates** are compared as calendar dates; `Between` includes both ends and matches nothing
//!   when `from` is after `to`.
//!
//! # Sorting
//!
//! A sort is a list of keys with a direction. The compiler always appends `rank` and then the
//! node ID, ascending, so equal keys (and equal ranks, which a merged document can hold) still
//! give one total order and paging never repeats or skips a node. A node without a value for a
//! key sorts after every node with one, in both directions. Text sorts with the ASCII letters
//! folded to lower case first and the exact text second, byte by byte after that.
//!
//! # Limits
//!
//! The limits below bound what a query can cost; [`ItemQuery::validate`] returns a
//! [`FilterError`] for a query beyond them and nothing is read.

use serde::{Deserialize, Serialize};

use crate::fields::FieldType;
use crate::ids::{FieldId, NodeId, OptionId, PersonId, StatusId};
use crate::node::{NodeKind, Priority};
use crate::time::LocalDate;
use crate::workflow::StatusCategory;

/// The deepest nesting of `And`, `Or` and `Not` (the root is depth 1).
pub const MAX_FILTER_DEPTH: usize = 16;
/// The most filter nodes (`And`, `Or`, `Not` and predicates together) in one filter.
pub const MAX_FILTER_NODES: usize = 256;
/// The most values in one list of a predicate.
pub const MAX_LIST_VALUES: usize = 100;
/// The most keys in one sort, before the tie-breakers.
pub const MAX_SORT_KEYS: usize = 8;
/// The most rows one page holds.
pub const MAX_PAGE_LIMIT: u32 = 1_000;
/// The page size of a query that names none.
pub const DEFAULT_PAGE_LIMIT: u32 = 100;
/// The most characters (Unicode scalar values, not bytes) in the text of a search.
pub const MAX_SEARCH_TEXT_CHARS: usize = 256;
/// The most terms in the text of a search (see [`search_terms`]).
pub const MAX_SEARCH_TERMS: usize = 16;

/// Why an item query is refused. Nothing was read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum FilterError {
    #[error("the filter nests deeper than {MAX_FILTER_DEPTH} levels")]
    TooDeep,
    #[error("the filter has more than {MAX_FILTER_NODES} parts")]
    TooLarge,
    #[error("a list in the filter holds more than {MAX_LIST_VALUES} values")]
    ListTooLong,
    #[error("a number in the filter is not finite")]
    NonFiniteNumber,
    #[error("the sort has more than {MAX_SORT_KEYS} keys")]
    TooManySortKeys,
    #[error("the page size must be from 1 to {MAX_PAGE_LIMIT}")]
    PageLimit,
    #[error("the search text is longer than {MAX_SEARCH_TEXT_CHARS} characters")]
    SearchTextTooLong,
    #[error("the search text has more than {MAX_SEARCH_TERMS} terms")]
    TooManySearchTerms,
    #[error("a list of nodes holds more than {MAX_PAGE_LIMIT} IDs")]
    TooManyNodes,
}

/// A condition on a node: a tree over [`Predicate`]s.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(tag = "type", content = "value", rename_all = "snake_case")]
pub enum Filter {
    /// All of them; true for none.
    And(Vec<Filter>),
    /// At least one of them; false for none.
    Or(Vec<Filter>),
    Not(Box<Filter>),
    Predicate(Predicate),
}

impl Default for Filter {
    /// The filter that matches every node.
    fn default() -> Self {
        Self::And(Vec::new())
    }
}

/// How text is compared (ASCII-case-insensitively, see the module docs).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "snake_case")]
pub enum TextOp {
    /// The whole text equals the value.
    Equals,
    /// The text contains the value; the empty value is contained in every text.
    Contains,
}

/// A comparison of numbers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "snake_case")]
pub enum Compare {
    Equals,
    Greater,
    GreaterOrEqual,
    Less,
    LessOrEqual,
}

/// A condition on a date; no date never satisfies a condition but [`DateFilter::Empty`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum DateFilter {
    /// Strictly before `date`.
    Before {
        date: LocalDate,
    },
    /// Strictly after `date`.
    After {
        date: LocalDate,
    },
    /// From `from` to `to`, both included.
    Between {
        from: LocalDate,
        to: LocalDate,
    },
    Empty,
}

/// A condition on the value of one custom field, by the field's type.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum CustomOp {
    /// No value: never set, cleared, of another type than the field's now, or an empty multi
    /// select. A text value, even an empty one, is a value. Fits every type.
    IsEmpty,
    /// Text and URL fields.
    Text { op: TextOp, value: String },
    /// Number fields.
    Number { op: Compare, value: f64 },
    /// Date fields; [`DateFilter::Empty`] is the same as [`CustomOp::IsEmpty`] here.
    Date { date: DateFilter },
    /// Single select fields (the chosen option is one of them) and multi select fields (at
    /// least one chosen option is one of them). A deleted option still matches.
    Options { options: Vec<OptionId> },
    /// Person fields: the chosen person is one of them.
    People { people: Vec<PersonId> },
    /// Checkbox fields; an unchecked box is the value `false`, not empty.
    Checkbox { value: bool },
}

/// A condition on one built-in or custom field of a node. Every node kind is a candidate,
/// projects included; a node without the field (a project has no status) has no value for it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Predicate {
    /// The node's title.
    Title {
        op: TextOp,
        value: String,
    },
    Kind {
        kinds: Vec<NodeKind>,
    },
    /// The node is the project, or is in the tree of the project.
    Project {
        projects: Vec<NodeId>,
    },
    /// The node's direct parent; `None` is the roots. Without `include_deleted`, a node whose
    /// tree parent is deleted is the child of its nearest live ancestor instead (see
    /// [`ItemQuery`]).
    Parent {
        parent: Option<NodeId>,
    },
    /// The status the item is shown with (see the module docs).
    Status {
        statuses: Vec<StatusId>,
    },
    /// The category of that status.
    StatusCategory {
        categories: Vec<StatusCategory>,
    },
    /// At least one of the people is an assignee.
    Assignee {
        people: Vec<PersonId>,
    },
    Unassigned,
    Priority {
        priorities: Vec<Priority>,
    },
    NoPriority,
    StartDate {
        date: DateFilter,
    },
    DueDate {
        date: DateFilter,
    },
    /// The node's own tombstone. A query lists deleted nodes only with `include_deleted`.
    Deleted {
        deleted: bool,
    },
    Custom {
        field: FieldId,
        op: CustomOp,
    },
}

/// Which way a sort key runs.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    #[default]
    Ascending,
    Descending,
}

/// What a sort orders by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum SortKey {
    Title,
    /// The position of the status the item is shown with in its project's workflow.
    Status,
    /// Low, medium, high, urgent.
    Priority,
    StartDate,
    DueDate,
    CreatedAt,
    UpdatedAt,
    /// The time of the node's own tombstone. A node without one counts as having no value,
    /// so live nodes come after deleted ones in both directions and keep the order of the keys
    /// after this one. Only a query that lists deleted nodes has anything to order by it: a
    /// saved view never lists them, so a view whose sort names this key is refused.
    DeletedAt,
    Rank,
    /// The node's place in a depth-first walk of the tree: a node comes before what is shown
    /// under it, and the nodes shown under one node keep their sibling order, which a move
    /// changes and `rank` does not. The projects come in list order (`rank`, then ID). A query
    /// without `include_deleted` shows the live nodes below a deleted node under their nearest
    /// live ancestor, after its own children, by `rank` and then ID; with it, every node is
    /// walked where the tree keeps it. The walk is of the whole tree, so the nodes a filter
    /// leaves keep their order. No two nodes share a place, so keys after this one change
    /// nothing. A saved view whose sort names this key is refused: the list, the one view that
    /// applies a sort, offers no such order.
    Tree,
    /// A custom field's value by the field's current type: text and URL as text, numbers,
    /// dates, a checkbox (unchecked first), a single select by the option's place in the
    /// field's order. A multi select and a person field have no order; every node counts as
    /// without a value for them, as it does for a field that does not exist or is deleted.
    Custom {
        field: FieldId,
    },
}

/// One key of a sort.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct SortSpec {
    pub key: SortKey,
    #[serde(default)]
    pub direction: Direction,
}

/// A window of the sorted result. The next page of a query is the same query with `offset`
/// advanced by `limit`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct Page {
    /// 1 to [`MAX_PAGE_LIMIT`].
    #[serde(default = "default_limit")]
    pub limit: u32,
    #[serde(default)]
    pub offset: u32,
}

const fn default_limit() -> u32 {
    DEFAULT_PAGE_LIMIT
}

impl Default for Page {
    fn default() -> Self {
        Self {
            limit: DEFAULT_PAGE_LIMIT,
            offset: 0,
        }
    }
}

/// A query for nodes: a condition, an order and a page.
///
/// Deleted nodes are not candidates unless `include_deleted`; with it, [`Predicate::Deleted`]
/// picks them out. Nor are the nodes below a deleted project. A live node below a deleted node
/// stays a candidate whatever its kind and is the child of its nearest live ancestor, wherever
/// the tree keeps it: the epic that was deleted while a task was moved under it leaves the task
/// listed under the project, a subtask below a deleted task is listed under the epic, and
/// restoring the deleted node puts them under it again (ARCHITECTURE.md section 4.1).
/// `include_deleted` lists every node, each under its tree parent.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct ItemQuery {
    #[serde(default)]
    pub filter: Filter,
    #[serde(default)]
    pub sort: Vec<SortSpec>,
    #[serde(default)]
    pub page: Page,
    #[serde(default)]
    pub include_deleted: bool,
}

impl ItemQuery {
    /// Checks the query against the limits in this module.
    ///
    /// # Errors
    ///
    /// The [`FilterError`] of the first limit the query exceeds.
    pub fn validate(&self) -> Result<(), FilterError> {
        let mut nodes = 0;
        self.filter.check(1, &mut nodes)?;
        if self.sort.len() > MAX_SORT_KEYS {
            return Err(FilterError::TooManySortKeys);
        }
        if self.page.limit == 0 || self.page.limit > MAX_PAGE_LIMIT {
            return Err(FilterError::PageLimit);
        }
        Ok(())
    }
}

/// The terms of a search text: the pieces between whitespace and control characters (a NUL
/// included) that hold at least one letter or digit (`char::is_alphanumeric`). A piece without
/// one, such as `-`, `:`, `)` or `--`, is not a term and is dropped; it never narrows a search.
/// Everything else in a piece, quotes, `*`, `NEAR(` and `NOT` included, is ordinary text: how it
/// is read is the full-text index's tokenizer's business, never a query language's.
///
/// One exception: a piece whose only alphanumeric characters are ones that Unicode calls
/// alphabetic but the tokenizer does not treat as letters or digits (a circled letter such as
/// `Ⓐ`, a lone Indic vowel sign) is a term that matches nothing, so the search holding it finds
/// nothing.
pub fn search_terms(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| c.is_whitespace() || c.is_control())
        .filter(|piece| piece.chars().any(char::is_alphanumeric))
}

/// A full-text search over the titles and descriptions of nodes: the words typed, a filter that
/// narrows the matches and a page of the ranked result.
///
/// # Meaning
///
/// * **Terms.** The text is split into [`search_terms`]. A node matches when every term is found
///   in its title or its description (the terms may be found in different ones). A term is found
///   when the tokens it is made of (the tokenizer splits `foo-bar` into `foo` and `bar`) follow
///   one another in the title or in the description and the last of them begins a token
///   there: `grö` finds `Größe`, `foo-ba` finds `foo-bar`. Terms are not ordered with
///   respect to each other. A text with no term, empty or only punctuation, matches nothing and
///   its page is empty.
/// * **Case and diacritics.** Letters match whatever their case, and the accents of Latin
///   letters are ignored (`uber` finds `Über`, composed or decomposed), as the tokenizer folds
///   them. That is the tokenizer's rule and no more: `ß` is a letter of its own and is not read
///   as `ss`, and text in a script without spaces (Chinese, Japanese) is not split into words.
/// * **Order.** Best match first (the FTS5 `bm25` score), then the node's `rank`, then its ID,
///   so the order is total.
/// * **Candidates.** The filter and `include_deleted` are those of [`ItemQuery`]: a node that
///   is deleted, or is shown nowhere (see [`ItemQuery`]), is a candidate only with
///   `include_deleted`, a live node below a deleted one is a candidate and is the child of its
///   nearest live ancestor for the `Parent` predicate, and the filter's read-time rules apply to
///   the matches.
///
/// # Limits
///
/// At most [`MAX_SEARCH_TEXT_CHARS`] characters and [`MAX_SEARCH_TERMS`] terms, besides the
/// limits of the filter and the page. [`SearchQuery::validate`] refuses a query beyond them.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct SearchQuery {
    pub text: String,
    #[serde(default)]
    pub filter: Filter,
    #[serde(default)]
    pub page: Page,
    #[serde(default)]
    pub include_deleted: bool,
}

impl SearchQuery {
    /// Checks the query against the limits in this module.
    ///
    /// # Errors
    ///
    /// The [`FilterError`] of the first limit the query exceeds: the text's length and term
    /// count first, then those of the filter, then the page.
    pub fn validate(&self) -> Result<(), FilterError> {
        if self.text.chars().take(MAX_SEARCH_TEXT_CHARS + 1).count() > MAX_SEARCH_TEXT_CHARS {
            return Err(FilterError::SearchTextTooLong);
        }
        if search_terms(&self.text).take(MAX_SEARCH_TERMS + 1).count() > MAX_SEARCH_TERMS {
            return Err(FilterError::TooManySearchTerms);
        }
        let mut nodes = 0;
        self.filter.check(1, &mut nodes)?;
        if self.page.limit == 0 || self.page.limit > MAX_PAGE_LIMIT {
            return Err(FilterError::PageLimit);
        }
        Ok(())
    }
}

impl Filter {
    /// `depth` is this node's level; the walk stops at the first limit it exceeds, so it
    /// recurses at most [`MAX_FILTER_DEPTH`] levels however deep the filter is.
    fn check(&self, depth: usize, nodes: &mut usize) -> Result<(), FilterError> {
        if depth > MAX_FILTER_DEPTH {
            return Err(FilterError::TooDeep);
        }
        *nodes += 1;
        if *nodes > MAX_FILTER_NODES {
            return Err(FilterError::TooLarge);
        }
        match self {
            Self::And(filters) | Self::Or(filters) => filters
                .iter()
                .try_for_each(|filter| filter.check(depth + 1, nodes)),
            Self::Not(filter) => filter.check(depth + 1, nodes),
            Self::Predicate(predicate) => predicate.check(),
        }
    }
}

const fn list_fits(len: usize) -> Result<(), FilterError> {
    if len > MAX_LIST_VALUES {
        Err(FilterError::ListTooLong)
    } else {
        Ok(())
    }
}

impl Predicate {
    fn check(&self) -> Result<(), FilterError> {
        match self {
            Self::Kind { kinds } => list_fits(kinds.len()),
            Self::Project { projects } => list_fits(projects.len()),
            Self::Status { statuses } => list_fits(statuses.len()),
            Self::StatusCategory { categories } => list_fits(categories.len()),
            Self::Assignee { people } => list_fits(people.len()),
            Self::Priority { priorities } => list_fits(priorities.len()),
            Self::Custom { op, .. } => match op {
                CustomOp::Options { options } => list_fits(options.len()),
                CustomOp::People { people } => list_fits(people.len()),
                CustomOp::Number { value, .. } if !value.is_finite() => {
                    Err(FilterError::NonFiniteNumber)
                }
                _ => Ok(()),
            },
            Self::Title { .. }
            | Self::Parent { .. }
            | Self::Unassigned
            | Self::NoPriority
            | Self::StartDate { .. }
            | Self::DueDate { .. }
            | Self::Deleted { .. } => Ok(()),
        }
    }
}

impl CustomOp {
    /// Whether the operator can match a value of a field of `field_type`. [`CustomOp::IsEmpty`]
    /// fits every type.
    #[must_use]
    pub const fn fits(&self, field_type: FieldType) -> bool {
        match self {
            Self::IsEmpty => true,
            Self::Text { .. } => matches!(field_type, FieldType::Text | FieldType::Url),
            Self::Number { .. } => matches!(field_type, FieldType::Number),
            Self::Date { .. } => matches!(field_type, FieldType::Date),
            Self::Options { .. } => {
                matches!(field_type, FieldType::SingleSelect | FieldType::MultiSelect)
            }
            Self::People { .. } => matches!(field_type, FieldType::Person),
            Self::Checkbox { .. } => matches!(field_type, FieldType::Checkbox),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::IdSourceExt;

    fn leaf() -> Filter {
        Filter::Predicate(Predicate::Unassigned)
    }

    fn nested(levels: usize) -> Filter {
        (1..levels).fold(leaf(), |inner, _| Filter::Not(Box::new(inner)))
    }

    fn query(filter: Filter) -> ItemQuery {
        ItemQuery {
            filter,
            ..ItemQuery::default()
        }
    }

    mod limits {
        use super::*;

        #[test]
        fn the_default_query_is_valid_and_matches_everything() {
            assert_eq!(ItemQuery::default().validate(), Ok(()));
            assert_eq!(Filter::default(), Filter::And(Vec::new()));
            assert_eq!(Page::default().limit, DEFAULT_PAGE_LIMIT);
        }

        #[test]
        fn nesting_is_bounded_without_walking_past_the_bound() {
            assert_eq!(query(nested(MAX_FILTER_DEPTH)).validate(), Ok(()));
            assert_eq!(
                query(nested(MAX_FILTER_DEPTH + 1)).validate(),
                Err(FilterError::TooDeep)
            );
            // A far deeper filter is refused at the bound; building it is the caller's doing,
            // and so is dropping it, which is why it is only as deep as the stack allows here.
            assert_eq!(query(nested(2_000)).validate(), Err(FilterError::TooDeep));
        }

        #[test]
        fn the_number_of_parts_is_bounded() {
            let wide = |parts: usize| Filter::And(vec![leaf(); parts]);
            assert_eq!(query(wide(MAX_FILTER_NODES - 1)).validate(), Ok(()));
            assert_eq!(
                query(wide(MAX_FILTER_NODES)).validate(),
                Err(FilterError::TooLarge)
            );
        }

        #[test]
        fn lists_are_bounded_in_every_predicate_that_has_one() {
            let ids = |n: usize| -> Vec<PersonId> {
                let source = crate::SeededIdSource::new(3);
                (0..n).map(|_| source.next_id()).collect()
            };
            let at_limit = Predicate::Assignee {
                people: ids(MAX_LIST_VALUES),
            };
            let over = Predicate::Assignee {
                people: ids(MAX_LIST_VALUES + 1),
            };
            assert_eq!(query(Filter::Predicate(at_limit)).validate(), Ok(()));
            assert_eq!(
                query(Filter::Predicate(over)).validate(),
                Err(FilterError::ListTooLong)
            );
            let options: Vec<OptionId> = {
                let source = crate::SeededIdSource::new(4);
                (0..=MAX_LIST_VALUES).map(|_| source.next_id()).collect()
            };
            let custom = Predicate::Custom {
                field: crate::SeededIdSource::new(5).next_id(),
                op: CustomOp::Options { options },
            };
            assert_eq!(
                query(Filter::Predicate(custom)).validate(),
                Err(FilterError::ListTooLong)
            );
        }

        #[test]
        fn a_number_must_be_finite() {
            for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
                let predicate = Predicate::Custom {
                    field: crate::SeededIdSource::new(5).next_id(),
                    op: CustomOp::Number {
                        op: Compare::Equals,
                        value,
                    },
                };
                assert_eq!(
                    query(Filter::Predicate(predicate)).validate(),
                    Err(FilterError::NonFiniteNumber)
                );
            }
        }

        #[test]
        fn sort_and_page_are_bounded() {
            let spec = SortSpec {
                key: SortKey::Title,
                direction: Direction::Descending,
            };
            let sorted = |keys: usize| ItemQuery {
                sort: vec![spec; keys],
                ..ItemQuery::default()
            };
            assert_eq!(sorted(MAX_SORT_KEYS).validate(), Ok(()));
            assert_eq!(
                sorted(MAX_SORT_KEYS + 1).validate(),
                Err(FilterError::TooManySortKeys)
            );
            let paged = |limit: u32| ItemQuery {
                page: Page { limit, offset: 0 },
                ..ItemQuery::default()
            };
            assert_eq!(paged(1).validate(), Ok(()));
            assert_eq!(paged(MAX_PAGE_LIMIT).validate(), Ok(()));
            assert_eq!(paged(0).validate(), Err(FilterError::PageLimit));
            assert_eq!(
                paged(MAX_PAGE_LIMIT + 1).validate(),
                Err(FilterError::PageLimit)
            );
        }
    }

    mod search {
        use super::*;

        fn terms(text: &str) -> Vec<&str> {
            search_terms(text).collect()
        }

        fn text(text: &str) -> SearchQuery {
            SearchQuery {
                text: text.to_owned(),
                ..SearchQuery::default()
            }
        }

        #[test]
        fn a_term_is_a_piece_between_separators_with_a_letter_or_a_digit() {
            assert_eq!(terms("  foo\tbar\u{a0}baz\n"), ["foo", "bar", "baz"]);
            assert_eq!(terms("foo-bar a:b"), ["foo-bar", "a:b"]);
            assert_eq!(terms("NOT NEAR( title:x"), ["NOT", "NEAR(", "title:x"]);
            assert_eq!(terms("Größe 42 ü"), ["Größe", "42", "ü"]);
            // A NUL separates, so that no term holds one.
            assert_eq!(terms("foo\0bar"), ["foo", "bar"]);
            // Pieces with no letter or digit are no terms.
            let none: [&str; 0] = [];
            for empty in [
                "", " ", "-", ":", ")", "--", "'", "\"", "*", ";", "- : ) *", "\0",
            ] {
                assert_eq!(terms(empty), none, "{empty:?}");
            }
            assert_eq!(terms("foo - bar"), ["foo", "bar"]);
        }

        #[test]
        fn the_text_and_its_terms_are_bounded() {
            assert_eq!(text("").validate(), Ok(()));
            let long = |chars: usize| text(&"é".repeat(chars));
            assert_eq!(long(MAX_SEARCH_TEXT_CHARS).validate(), Ok(()));
            assert_eq!(
                long(MAX_SEARCH_TEXT_CHARS + 1).validate(),
                Err(FilterError::SearchTextTooLong)
            );
            // The bound counts characters, not bytes: 256 two-byte letters are fine.
            assert!(long(MAX_SEARCH_TEXT_CHARS).text.len() > MAX_SEARCH_TEXT_CHARS);
            let many = |n: usize| text(&vec!["a"; n].join(" "));
            assert_eq!(many(MAX_SEARCH_TERMS).validate(), Ok(()));
            assert_eq!(
                many(MAX_SEARCH_TERMS + 1).validate(),
                Err(FilterError::TooManySearchTerms)
            );
            // Pieces that are no term are not counted.
            let dashes = format!("a {}", vec!["-"; MAX_SEARCH_TERMS * 2].join(" "));
            assert_eq!(text(&dashes).validate(), Ok(()));
        }

        #[test]
        fn the_filter_and_the_page_are_bounded_too() {
            let deep = SearchQuery {
                filter: nested(MAX_FILTER_DEPTH + 1),
                ..text("a")
            };
            assert_eq!(deep.validate(), Err(FilterError::TooDeep));
            for limit in [0, MAX_PAGE_LIMIT + 1] {
                let paged = SearchQuery {
                    page: Page { limit, offset: 0 },
                    ..text("a")
                };
                assert_eq!(paged.validate(), Err(FilterError::PageLimit));
            }
        }

        #[test]
        fn a_query_round_trips_and_missing_parts_take_their_defaults() {
            let query = SearchQuery {
                text: "foo bar".to_owned(),
                filter: leaf(),
                page: Page {
                    limit: 7,
                    offset: 14,
                },
                include_deleted: true,
            };
            let json = serde_json::to_value(&query).unwrap();
            assert_eq!(serde_json::from_value::<SearchQuery>(json).unwrap(), query);
            let bare: SearchQuery = serde_json::from_str(r#"{"text":"x"}"#).unwrap();
            assert_eq!(bare, text("x"));
        }
    }

    mod operators {
        use super::*;

        #[test]
        fn an_operator_fits_exactly_the_types_it_is_for() {
            let text = CustomOp::Text {
                op: TextOp::Contains,
                value: String::new(),
            };
            let number = CustomOp::Number {
                op: Compare::Less,
                value: 1.0,
            };
            let date = CustomOp::Date {
                date: DateFilter::Empty,
            };
            let options = CustomOp::Options {
                options: Vec::new(),
            };
            let people = CustomOp::People { people: Vec::new() };
            let checkbox = CustomOp::Checkbox { value: true };
            for field_type in FieldType::ALL {
                assert!(CustomOp::IsEmpty.fits(field_type));
                let fitting: Vec<&CustomOp> = [&text, &number, &date, &options, &people, &checkbox]
                    .into_iter()
                    .filter(|op| op.fits(field_type))
                    .collect();
                assert_eq!(fitting.len(), 1, "{field_type:?} fits one typed operator");
            }
            assert!(options.fits(FieldType::MultiSelect));
            assert!(text.fits(FieldType::Url));
        }
    }

    mod serde_form {
        use super::*;

        #[test]
        fn a_query_round_trips_and_missing_parts_take_their_defaults() {
            let source = crate::SeededIdSource::new(8);
            let query = ItemQuery {
                filter: Filter::And(vec![
                    Filter::Predicate(Predicate::Title {
                        op: TextOp::Contains,
                        value: "x".to_owned(),
                    }),
                    Filter::Not(Box::new(Filter::Predicate(Predicate::DueDate {
                        date: DateFilter::Between {
                            from: LocalDate::new(2026, 1, 1).unwrap(),
                            to: LocalDate::new(2026, 2, 1).unwrap(),
                        },
                    }))),
                    Filter::Or(vec![Filter::Predicate(Predicate::Custom {
                        field: source.next_id(),
                        op: CustomOp::Number {
                            op: Compare::GreaterOrEqual,
                            value: 2.5,
                        },
                    })]),
                ]),
                sort: vec![SortSpec {
                    key: SortKey::Custom {
                        field: source.next_id(),
                    },
                    direction: Direction::Descending,
                }],
                page: Page {
                    limit: 7,
                    offset: 14,
                },
                include_deleted: true,
            };
            let json = serde_json::to_value(&query).unwrap();
            assert_eq!(serde_json::from_value::<ItemQuery>(json).unwrap(), query);
            let bare: ItemQuery = serde_json::from_str("{}").unwrap();
            assert_eq!(bare, ItemQuery::default());
            let key: SortSpec = serde_json::from_str(r#"{"key":{"type":"title"}}"#).unwrap();
            assert_eq!(key.direction, Direction::Ascending);
            let page: Page = serde_json::from_str(r#"{"offset":3}"#).unwrap();
            assert_eq!((page.limit, page.offset), (DEFAULT_PAGE_LIMIT, 3));
        }

        #[test]
        fn a_filter_of_unknown_shape_is_refused() {
            assert!(serde_json::from_str::<Filter>(r#"{"type":"xor","value":[]}"#).is_err());
            assert!(
                serde_json::from_str::<Filter>(
                    r#"{"type":"predicate","value":{"type":"title_regex","value":"x"}}"#
                )
                .is_err()
            );
        }
    }
}
