//! The view commands: saved views, the named and stored ways of looking at the items of the
//! workspace or of one project (`keel_domain::view`, ARCHITECTURE.md section 4).
//!
//! # What a command writes
//!
//! Each command is one commit and writes one view row through `put_view`, which stores a key
//! only when its value changed. `CreateView` writes the whole row, with the next rank of its
//! scope. `RenameView` writes `name`, `UpdateView` the parts it sets, `ReorderView` `rank`,
//! `DeleteView` and `RestoreView` the tombstone. A change other than a deletion or a restoration
//! also touches the audit fields (`updated_at`, `updated_by`) of the view.
//!
//! # What changes nothing, and what is refused
//!
//! Setting what the document holds writes nothing and makes no commit: a rename to the name the
//! view has, an `UpdateView` whose parts are all `Keep` or equal to the stored ones, a reorder of
//! a view whose rank is already between its neighbours. Editing, renaming or reordering a view
//! that is deleted is refused ([`ValidationError::EntityDeleted`]), as is deleting a deleted one
//! ([`ValidationError::AlreadyDeleted`]) and restoring one that is not deleted
//! ([`ValidationError::NotDeleted`]). A view the command names that does not exist is
//! [`KeelError::NotFound`]; one that exists and cannot be read as a view (a row a newer client
//! wrote, or a merge left half written) is [`KeelError::Storage`], the same error `GetView`
//! answers with, and nothing is written.
//!
//! A new view's scope must be the workspace or a live project: a project that does not exist, or
//! a node that is not a project, is [`KeelError::NotFound`], and a deleted project is
//! [`ValidationError::EntityDeleted`]. Deleting a project afterwards does not touch its views,
//! and restoring a view whose project is deleted is allowed: the row comes back as it was.
//!
//! The name is stored as given; it must not be blank. Two live views with the same name in one
//! scope are allowed, and nothing marks them (the views are told apart by their ID and rank).
//! References in a filter, a sort, a grouping or the columns are not checked against the
//! workspace, here or when a view is read.
//!
//! The rules of `SavedView::validate` apply to the view a command leaves: a blank name, a filter
//! or a sort beyond the limits, a sort by the time of deletion (a view never lists deleted
//! items, so the key orders nothing in it) and a sort by the place in the tree (the list offers
//! no such order) are refused with [`ValidationError::View`]. A stored view that breaks one is
//! still read as it is; an `UpdateView` that replaces the part that breaks it is accepted, and
//! one that changes another part and leaves it in place is refused.
//!
//! # Inverses
//!
//! | Command | Inverse |
//! |---|---|
//! | `CreateView` | `DeleteView` of the new view (its redo is `RestoreView`) |
//! | `RenameView` | `RenameView` with the old name |
//! | `UpdateView` | `UpdateView` that sets each part that changed to what it held (a grouping that was none is cleared) |
//! | `ReorderView` | `ReorderView` between the live views of the scope that were right below and above it |
//! | `DeleteView` | `RestoreView` |
//! | `RestoreView` | `DeleteView` |
//!
//! A command that changes nothing has none. The inverse of an update leaves a part the update did
//! not change alone, so it does not overwrite a later edit of it. An `UpdateView` of a view that
//! breaks a rule of `SavedView::validate` as stored (a merge or a client with other limits wrote
//! it) has none either: the update that fixes it is the only way out, and an update that put the
//! stored view back would be refused. `ReorderView` of a view that has
//! no place a rank between two live neighbours gives back whatever rank values they have when
//! the inverse runs has none (a batch undoes its commands in the opposite order, which gives
//! views other rank values in the same order): another view of the scope, live or deleted, has a
//! rank from that of the live view right below it to that of the one right above it (the ends
//! of the list are no bound), those two excepted, which is a deleted view in the gap or beyond
//! the end the view sat at, or a view that shares a rank with it or with a neighbour. A reorder
//! made while the document holds a row that cannot be read as a view (which may belong to the
//! scope) has none either. Names are not unique, so no inverse is refused for the name it
//! restores.
//!
//! # Merging
//!
//! Every property of a view is a key of its own, so two replicas that change different
//! properties of one view both keep their change, and a rename and a deletion of one view
//! leave it deleted with the new name: restoring it shows that name. Two replicas that change
//! the same stored value (the filter, the sort, the columns, the grouping, the name or the rank)
//! keep the later write whole.
//!
//! # Order
//!
//! Views of a scope are read by rank, ties by ID, and nothing repairs equal ranks: two replicas
//! that move views into one gap can give them one rank, and the views then stay in ID order
//! among themselves, as the statuses of a workflow and the options of a field do. A reorder
//! between two neighbours with one rank is refused ([`ValidationError::Rank`]).

use keel_domain::{
    Audit, ColumnKey, Filter, GroupKey, IdSourceExt, Rank, SavedView, SortSpec, Tombstone,
    ViewError, ViewId, ViewKind, ViewScope,
};

use super::{Command, Draft, Env, Inverse, Patch, Ranked, Step, reorder_inverse};
use crate::error::{KeelError, ValidationError};

/// What `CreateView` makes a view of.
pub(super) struct NewView {
    pub name: String,
    pub kind: ViewKind,
    pub scope: ViewScope,
    pub filter: Filter,
    pub sort: Vec<SortSpec>,
    pub group_by: Option<GroupKey>,
    pub columns: Vec<ColumnKey>,
}

/// What `UpdateView` does to the parts of a view.
pub(super) struct Edit {
    pub filter: Patch<Filter>,
    pub sort: Patch<Vec<SortSpec>>,
    pub group_by: Patch<GroupKey>,
    pub columns: Patch<Vec<ColumnKey>>,
}

fn invalid(err: impl Into<ValidationError>) -> KeelError {
    KeelError::Validation(err.into())
}

fn put(draft: &mut Draft, view: SavedView, steps: &mut Vec<Step>) {
    draft.set_view(view.clone());
    steps.push(Step::PutView(view));
}

/// The view with this ID, live or deleted.
fn existing(draft: &Draft, id: ViewId) -> Result<SavedView, KeelError> {
    draft.view(id)?.ok_or_else(|| KeelError::NotFound {
        entity: "view",
        id: id.to_string(),
    })
}

/// The live view with this ID.
fn editable(draft: &Draft, id: ViewId) -> Result<SavedView, KeelError> {
    let view = existing(draft, id)?;
    if view.is_live() {
        Ok(view)
    } else {
        Err(invalid(ValidationError::EntityDeleted {
            entity: "view",
            id: id.to_string(),
        }))
    }
}

/// The workspace or a live project.
fn check_scope(draft: &Draft, scope: ViewScope) -> Result<(), KeelError> {
    let ViewScope::Project { project } = scope else {
        return Ok(());
    };
    let found = draft.project(project)?.ok_or_else(|| KeelError::NotFound {
        entity: "project",
        id: project.to_string(),
    })?;
    if found.is_live() {
        Ok(())
    } else {
        Err(invalid(ValidationError::EntityDeleted {
            entity: "project",
            id: project.to_string(),
        }))
    }
}

pub(super) fn create(
    draft: &mut Draft,
    env: &Env,
    new: NewView,
    steps: &mut Vec<Step>,
) -> Result<Inverse, KeelError> {
    // After every view of the scope, deleted ones included: a restored view never shares a rank.
    let rank = draft
        .views()?
        .iter()
        .filter(|view| view.scope == new.scope)
        .map(|view| &view.rank)
        .max()
        .map_or_else(Rank::first, Rank::after);
    let view = SavedView {
        id: env.ids.next_id(),
        name: new.name,
        kind: new.kind,
        scope: new.scope,
        filter: new.filter,
        sort: new.sort,
        group_by: new.group_by,
        columns: new.columns,
        rank,
        audit: Audit::created(env.at, env.by),
        tombstone: None,
    };
    view.validate().map_err(invalid)?;
    check_scope(draft, new.scope)?;
    let id = view.id;
    put(draft, view, steps);
    Ok(Inverse::Command(Command::DeleteView { id }))
}

pub(super) fn rename(
    draft: &mut Draft,
    env: &Env,
    id: ViewId,
    name: String,
    steps: &mut Vec<Step>,
) -> Result<Inverse, KeelError> {
    let current = editable(draft, id)?;
    if name.trim().is_empty() {
        return Err(invalid(ViewError::EmptyName));
    }
    if current.name == name {
        return Ok(Inverse::Nothing);
    }
    let audit = current.audit.touched(env.at, env.by);
    let old = current.name.clone();
    put(
        draft,
        SavedView {
            name,
            audit,
            ..current
        },
        steps,
    );
    Ok(Inverse::Command(Command::RenameView { id, name: old }))
}

pub(super) fn update(
    draft: &mut Draft,
    env: &Env,
    id: ViewId,
    edit: Edit,
    steps: &mut Vec<Step>,
) -> Result<Inverse, KeelError> {
    let current = editable(draft, id)?;
    // `Clear` is the empty value of a part: the filter that matches every node, no sort keys,
    // no columns, no grouping.
    let updated = SavedView {
        filter: edit
            .filter
            .apply(Some(current.filter.clone()))
            .unwrap_or_default(),
        sort: edit
            .sort
            .apply(Some(current.sort.clone()))
            .unwrap_or_default(),
        group_by: edit.group_by.apply(current.group_by),
        columns: edit
            .columns
            .apply(Some(current.columns.clone()))
            .unwrap_or_default(),
        ..current.clone()
    };
    if updated == current {
        return Ok(Inverse::Nothing);
    }
    updated.validate().map_err(invalid)?;
    // A stored view that breaks a rule (a merge or a client with other limits wrote it) cannot be
    // written back by an update, which checks the view it leaves.
    let restorable = current.validate().is_ok();
    // Each part that changes is set back to what it held; a part that does not is left out.
    let undo = Command::UpdateView {
        id,
        filter: undo_part(&current.filter, &updated.filter),
        sort: undo_part(&current.sort, &updated.sort),
        group_by: match (current.group_by, updated.group_by) {
            (old, new) if old == new => Patch::Keep,
            (Some(old), _) => Patch::Set(old),
            (None, _) => Patch::Clear,
        },
        columns: undo_part(&current.columns, &updated.columns),
    };
    let audit = current.audit.touched(env.at, env.by);
    put(draft, SavedView { audit, ..updated }, steps);
    if !restorable {
        return Ok(Inverse::Unavailable);
    }
    Ok(Inverse::Command(undo))
}

/// The patch that gives a part that held `old` and was set to `new` its value back.
fn undo_part<T: Clone + PartialEq>(old: &T, new: &T) -> Patch<T> {
    if old == new {
        Patch::Keep
    } else {
        Patch::Set(old.clone())
    }
}

pub(super) fn reorder(
    draft: &mut Draft,
    env: &Env,
    id: ViewId,
    between: (Option<ViewId>, Option<ViewId>),
    steps: &mut Vec<Step>,
) -> Result<Inverse, KeelError> {
    let current = editable(draft, id)?;
    let lower = neighbour(draft, &current, between.0)?;
    let upper = neighbour(draft, &current, between.1)?;
    if lower.as_ref().is_none_or(|lower| *lower < current.rank)
        && upper.as_ref().is_none_or(|upper| current.rank < *upper)
    {
        return Ok(Inverse::Nothing);
    }
    let rank = Rank::place(lower.as_ref(), upper.as_ref()).map_err(invalid)?;
    let (views, unreadable) = draft.views_and_unreadable()?;
    let inverse = if unreadable {
        None
    } else {
        let others: Vec<Ranked<ViewId>> = views
            .iter()
            .filter(|other| other.id != id && other.scope == current.scope)
            .map(|other| Ranked {
                id: other.id,
                rank: other.rank.clone(),
                live: other.is_live(),
            })
            .collect();
        reorder_inverse(&current.rank, &others)
    };
    let audit = current.audit.touched(env.at, env.by);
    put(
        draft,
        SavedView {
            rank,
            audit,
            ..current
        },
        steps,
    );
    Ok(inverse.map_or(Inverse::Unavailable, |between| {
        Inverse::Command(Command::ReorderView { id, between })
    }))
}

/// The rank of the live view a reorder is relative to: another view of the same scope.
fn neighbour(
    draft: &Draft,
    view: &SavedView,
    neighbour: Option<ViewId>,
) -> Result<Option<Rank>, KeelError> {
    let Some(other) = neighbour else {
        return Ok(None);
    };
    let found = editable(draft, other)?;
    if found.id == view.id || found.scope != view.scope {
        return Err(invalid(ValidationError::ViewNotANeighbour(other)));
    }
    Ok(Some(found.rank))
}

pub(super) fn delete(
    draft: &mut Draft,
    env: &Env,
    id: ViewId,
    steps: &mut Vec<Step>,
) -> Result<Inverse, KeelError> {
    let current = existing(draft, id)?;
    if !current.is_live() {
        return Err(invalid(ValidationError::AlreadyDeleted {
            entity: "view",
            id: id.to_string(),
        }));
    }
    put(
        draft,
        SavedView {
            tombstone: Some(Tombstone::new(env.at, env.by)),
            ..current
        },
        steps,
    );
    Ok(Inverse::Command(Command::RestoreView { id }))
}

pub(super) fn restore(
    draft: &mut Draft,
    id: ViewId,
    steps: &mut Vec<Step>,
) -> Result<Inverse, KeelError> {
    let current = existing(draft, id)?;
    if current.is_live() {
        return Err(invalid(ValidationError::NotDeleted {
            entity: "view",
            id: id.to_string(),
        }));
    }
    put(
        draft,
        SavedView {
            tombstone: None,
            ..current
        },
        steps,
    );
    Ok(Inverse::Command(Command::DeleteView { id }))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use keel_domain::{
        Direction, MAX_SORT_KEYS, PersonId, SeededIdSource, SortKey, SteppingClock, Timestamp,
        WorkspaceId,
    };
    use keel_store::WorkspaceDoc;

    use super::*;
    use crate::commands::Draft;
    use crate::config::SharedIds;

    fn sorted_by(keys: usize) -> Vec<SortSpec> {
        vec![
            SortSpec {
                key: SortKey::Title,
                direction: Direction::Ascending,
            };
            keys
        ]
    }

    /// What `edit` does to a stored view with the sort `stored`.
    fn update_of_a_stored_view(stored: Vec<SortSpec>, edit: Edit) -> Result<Inverse, KeelError> {
        let ids = Arc::new(SeededIdSource::new(5));
        let shared = SharedIds(ids.clone());
        let workspace: WorkspaceId = ids.next_id();
        let by: PersonId = ids.next_id();
        let mut doc = WorkspaceDoc::new(
            workspace,
            &shared,
            &SteppingClock::new(Timestamp::from_millis(1_000), 1),
        )
        .unwrap();
        let view = SavedView {
            id: ids.next_id(),
            name: "View".to_owned(),
            kind: ViewKind::Board,
            scope: ViewScope::Workspace,
            filter: Filter::default(),
            sort: stored,
            group_by: None,
            columns: Vec::new(),
            rank: Rank::first(),
            audit: Audit::created(Timestamp::from_millis(1_000), by),
            tombstone: None,
        };
        // The store takes the row as it is; the command layer is what validates.
        doc.put_view(&view).unwrap();
        let mut draft = Draft::with_last_ranks(&doc, None);
        let env = Env {
            at: Timestamp::from_millis(2_000),
            by,
            ids: &shared,
            blobs: &|_| Ok(None),
        };
        update(&mut draft, &env, view.id, edit, &mut Vec::new())
    }

    /// The inverse of the update that sets the sort of a stored view with the sort `stored` to
    /// the title alone.
    fn inverse_of_a_sort_update(stored: Vec<SortSpec>) -> Inverse {
        update_of_a_stored_view(
            stored,
            Edit {
                filter: Patch::Keep,
                sort: Patch::Set(sorted_by(1)),
                group_by: Patch::Keep,
                columns: Patch::Keep,
            },
        )
        .unwrap()
    }

    #[test]
    fn the_update_of_a_stored_view_that_breaks_a_rule_has_no_inverse() {
        let inverse = inverse_of_a_sort_update(sorted_by(MAX_SORT_KEYS + 1));
        assert!(matches!(inverse, Inverse::Unavailable), "{inverse:?}");
    }

    #[test]
    fn the_update_of_a_stored_view_that_sorts_by_deletion_replaces_the_sort_and_has_no_inverse() {
        let stored = vec![SortSpec {
            key: SortKey::DeletedAt,
            direction: Direction::Descending,
        }];
        let inverse = inverse_of_a_sort_update(stored.clone());
        assert!(matches!(inverse, Inverse::Unavailable), "{inverse:?}");

        // An update that leaves the sort in place writes a view that breaks the rule as well.
        let refused = update_of_a_stored_view(
            stored,
            Edit {
                filter: Patch::Keep,
                sort: Patch::Keep,
                group_by: Patch::Keep,
                columns: Patch::Set(vec![ColumnKey::Key]),
            },
        );
        assert!(
            matches!(
                refused,
                Err(KeelError::Validation(ValidationError::View(
                    ViewError::SortByDeletion
                )))
            ),
            "{refused:?}"
        );
    }

    #[test]
    fn the_update_of_a_valid_stored_view_keeps_its_inverse() {
        let inverse = inverse_of_a_sort_update(sorted_by(MAX_SORT_KEYS));
        assert!(
            matches!(&inverse, Inverse::Command(Command::UpdateView { .. })),
            "{inverse:?}"
        );
    }
}
