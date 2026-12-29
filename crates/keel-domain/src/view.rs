//! Saved views: a named, stored way of looking at the items of a workspace or of one project.
//!
//! A view keeps what a client needs to show a list again: which kind of view it is, which
//! [`Filter`] and sort select and order the items, what the board groups by and which columns
//! the list shows. It is a document entity like a person or a field (ADR-0005): it has an ID, a
//! rank for its place in a list of views, an audit and a tombstone.
//!
//! # References are not checked when a view is read
//!
//! A filter, a sort, a grouping or a column may name a field, status, person or project that was
//! deleted or never existed here. Deleting those does not touch the views that name them, and
//! reading a view never repairs or rewrites it: the reference is returned as it is stored, and
//! the item query a client builds from the view reads it by the rules of [`Filter`] (a deleted
//! field has no value on any node, a status that no longer exists matches nothing).
//!
//! # Limits
//!
//! [`SavedView::validate`] refuses a blank name, a filter beyond the limits of
//! [`ItemQuery`](crate::ItemQuery), a sort of more than [`MAX_SORT_KEYS`] keys and a sort by
//! [`SortKey::DeletedAt`] or [`SortKey::Tree`]: a view never lists deleted items, so the time
//! of deletion orders nothing in it, the list offers no order by the place in the tree, and a
//! row that names either key could not be read by a build without it. It is a rule for writing:
//! a view read from the document is returned as stored even when it breaks one (it was written
//! under other limits, or a merge produced it).
//!
//! # Merging
//!
//! Each property of a view is stored under a key of its own, so two replicas that change
//! different properties of one view both keep their change. The filter, the sort, the columns
//! and the scope are each one stored value: two replicas that change the same one keep the
//! later write as a whole, and a filter changed on one replica and a sort on another keep both.

use serde::{Deserialize, Serialize};

use crate::audit::{Audit, Tombstone};
use crate::filter::{Filter, FilterError, ItemQuery, SortKey, SortSpec};
use crate::ids::{FieldId, NodeId, ViewId};
use crate::rank::Rank;

/// How a view shows its items.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "snake_case")]
pub enum ViewKind {
    List,
    Board,
    Gantt,
    Calendar,
}

/// What a view belongs to: the whole workspace, or one project.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ViewScope {
    Workspace,
    Project { project: NodeId },
}

/// What a board splits its items into columns by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum GroupKey {
    Status,
    Assignee,
    Priority,
    Kind,
    Parent,
    Custom { field: FieldId },
}

/// A column of a list view: a built-in field of a node, or a custom field.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ColumnKey {
    Title,
    Key,
    Kind,
    Status,
    Assignees,
    Priority,
    StartDate,
    DueDate,
    CreatedAt,
    UpdatedAt,
    Custom { field: FieldId },
}

/// Why a view is not valid.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ViewError {
    #[error("the name is empty")]
    EmptyName,
    #[error("the view's filter or sort is beyond the limits: {0}")]
    Filter(#[from] FilterError),
    #[error(
        "a saved view cannot sort by the time of deletion, because it never lists deleted items"
    )]
    SortByDeletion,
    #[error(
        "a saved view cannot sort by the place in the tree, because the list offers no such order"
    )]
    SortByTree,
}

/// An entry of the document's `views` map. A tombstoned view stays in the document.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct SavedView {
    pub id: ViewId,
    pub name: String,
    pub kind: ViewKind,
    pub scope: ViewScope,
    pub filter: Filter,
    /// The order of the items, before the tie-breakers an item query always appends.
    pub sort: Vec<SortSpec>,
    /// What a board groups by; `None` for a view that does not group.
    pub group_by: Option<GroupKey>,
    /// The columns of a list, in display order; empty when the client picks its own.
    pub columns: Vec<ColumnKey>,
    /// The view's place among the views of a list: ascending, ties by ID.
    pub rank: Rank,
    pub audit: Audit,
    pub tombstone: Option<Tombstone>,
}

impl SavedView {
    /// Checks the view against the domain rules and returns the first one it breaks.
    ///
    /// # Errors
    ///
    /// [`ViewError::EmptyName`] for a blank name, [`ViewError::Filter`] when the filter nests
    /// deeper or holds more parts or values than an item query allows, or the sort has more than
    /// [`MAX_SORT_KEYS`](crate::MAX_SORT_KEYS) keys, [`ViewError::SortByDeletion`] when a key
    /// of the sort is [`SortKey::DeletedAt`], and [`ViewError::SortByTree`] when one is
    /// [`SortKey::Tree`].
    pub fn validate(&self) -> Result<(), ViewError> {
        if self.name.trim().is_empty() {
            return Err(ViewError::EmptyName);
        }
        ItemQuery {
            filter: self.filter.clone(),
            sort: self.sort.clone(),
            ..ItemQuery::default()
        }
        .validate()?;
        if self.sort.iter().any(|spec| spec.key == SortKey::DeletedAt) {
            return Err(ViewError::SortByDeletion);
        }
        if self.sort.iter().any(|spec| spec.key == SortKey::Tree) {
            return Err(ViewError::SortByTree);
        }
        Ok(())
    }

    /// Whether the view has not been soft-deleted.
    #[must_use]
    pub const fn is_live(&self) -> bool {
        self.tombstone.is_none()
    }
}

/// A view the document holds that could not be read, and why. Its ID is the key of its row.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct UnreadableView {
    pub id: ViewId,
    pub reason: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::filter::{Direction, MAX_FILTER_DEPTH, MAX_FILTER_NODES, MAX_SORT_KEYS};
    use crate::ids::{IdSourceExt, SeededIdSource};
    use crate::time::Timestamp;

    fn view() -> SavedView {
        let ids = SeededIdSource::new(3);
        SavedView {
            id: ids.next_id(),
            name: "Open work".to_owned(),
            kind: ViewKind::Board,
            scope: ViewScope::Workspace,
            filter: Filter::default(),
            sort: vec![SortSpec {
                key: SortKey::DueDate,
                direction: Direction::Ascending,
            }],
            group_by: Some(GroupKey::Status),
            columns: vec![ColumnKey::Title, ColumnKey::Status],
            rank: Rank::first(),
            audit: Audit::created(Timestamp::from_millis(5), ids.next_id()),
            tombstone: None,
        }
    }

    fn nested(depth: usize) -> Filter {
        (1..depth).fold(Filter::default(), |inner, _| Filter::Not(Box::new(inner)))
    }

    #[test]
    fn a_complete_view_validates() {
        assert_eq!(view().validate(), Ok(()));
    }

    #[test]
    fn a_blank_name_is_refused() {
        for name in ["", " ", "\t\n"] {
            let blank = SavedView {
                name: name.to_owned(),
                ..view()
            };
            assert_eq!(blank.validate(), Err(ViewError::EmptyName), "{name:?}");
        }
    }

    #[test]
    fn a_filter_beyond_the_limits_is_refused() {
        let too_deep = SavedView {
            filter: nested(MAX_FILTER_DEPTH + 1),
            ..view()
        };
        assert_eq!(
            too_deep.validate(),
            Err(ViewError::Filter(FilterError::TooDeep))
        );
        let too_large = SavedView {
            filter: Filter::And(vec![Filter::default(); MAX_FILTER_NODES]),
            ..view()
        };
        assert_eq!(
            too_large.validate(),
            Err(ViewError::Filter(FilterError::TooLarge))
        );
        let at_the_limit = SavedView {
            filter: nested(MAX_FILTER_DEPTH),
            ..view()
        };
        assert_eq!(at_the_limit.validate(), Ok(()));
    }

    #[test]
    fn too_many_sort_keys_are_refused() {
        let key = SortSpec {
            key: SortKey::Title,
            direction: Direction::Descending,
        };
        let at_the_limit = SavedView {
            sort: vec![key; MAX_SORT_KEYS],
            ..view()
        };
        assert_eq!(at_the_limit.validate(), Ok(()));
        let over = SavedView {
            sort: vec![key; MAX_SORT_KEYS + 1],
            ..view()
        };
        assert_eq!(
            over.validate(),
            Err(ViewError::Filter(FilterError::TooManySortKeys))
        );
    }

    #[test]
    fn a_sort_by_the_time_of_deletion_is_refused() {
        let by_deletion = |key| SavedView {
            sort: vec![
                SortSpec {
                    key: SortKey::Title,
                    direction: Direction::Ascending,
                },
                SortSpec {
                    key,
                    direction: Direction::Descending,
                },
            ],
            ..view()
        };
        assert_eq!(by_deletion(SortKey::UpdatedAt).validate(), Ok(()));
        let refused = by_deletion(SortKey::DeletedAt).validate();
        assert_eq!(refused, Err(ViewError::SortByDeletion));
        assert_eq!(
            refused.unwrap_err().to_string(),
            "a saved view cannot sort by the time of deletion, because it never lists deleted items"
        );
        // The limits of the query come first, as they do for any sort.
        let over = SavedView {
            sort: vec![
                SortSpec {
                    key: SortKey::DeletedAt,
                    direction: Direction::Ascending,
                };
                MAX_SORT_KEYS + 1
            ],
            ..view()
        };
        assert_eq!(
            over.validate(),
            Err(ViewError::Filter(FilterError::TooManySortKeys))
        );
    }

    #[test]
    fn a_sort_by_the_place_in_the_tree_is_refused() {
        let by_tree = SavedView {
            sort: vec![
                SortSpec {
                    key: SortKey::Title,
                    direction: Direction::Ascending,
                },
                SortSpec {
                    key: SortKey::Tree,
                    direction: Direction::Ascending,
                },
            ],
            ..view()
        };
        let refused = by_tree.validate();
        assert_eq!(refused, Err(ViewError::SortByTree));
        assert_eq!(
            refused.unwrap_err().to_string(),
            "a saved view cannot sort by the place in the tree, because the list offers no such order"
        );
    }

    #[test]
    fn the_name_is_checked_before_the_limits() {
        let both = SavedView {
            name: String::new(),
            filter: nested(MAX_FILTER_DEPTH + 1),
            ..view()
        };
        assert_eq!(both.validate(), Err(ViewError::EmptyName));
    }

    #[test]
    fn a_view_survives_a_json_round_trip() {
        let ids = SeededIdSource::new(9);
        let full = SavedView {
            scope: ViewScope::Project {
                project: ids.next_id(),
            },
            group_by: Some(GroupKey::Custom {
                field: ids.next_id(),
            }),
            columns: vec![
                ColumnKey::Key,
                ColumnKey::Custom {
                    field: ids.next_id(),
                },
            ],
            ..view()
        };
        let text = serde_json::to_string(&full).unwrap();
        assert_eq!(serde_json::from_str::<SavedView>(&text).unwrap(), full);
    }

    #[test]
    fn the_stored_forms_are_tagged_so_they_can_grow() {
        assert_eq!(
            serde_json::to_value(GroupKey::Parent).unwrap(),
            serde_json::json!({ "type": "parent" })
        );
        assert_eq!(
            serde_json::to_value(ViewScope::Workspace).unwrap(),
            serde_json::json!({ "type": "workspace" })
        );
        assert_eq!(
            serde_json::to_value(ColumnKey::DueDate).unwrap(),
            serde_json::json!({ "type": "due_date" })
        );
        assert_eq!(
            serde_json::to_value(ViewKind::Calendar).unwrap(),
            serde_json::json!("calendar")
        );
    }
}
