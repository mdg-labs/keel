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

use super::{Draft, Env, Patch, Step};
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
) -> Result<(), KeelError> {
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
    put(draft, view, steps);
    Ok(())
}

pub(super) fn rename(
    draft: &mut Draft,
    env: &Env,
    id: ViewId,
    name: String,
    steps: &mut Vec<Step>,
) -> Result<(), KeelError> {
    let current = editable(draft, id)?;
    if name.trim().is_empty() {
        return Err(invalid(ViewError::EmptyName));
    }
    if current.name == name {
        return Ok(());
    }
    let audit = current.audit.touched(env.at, env.by);
    put(
        draft,
        SavedView {
            name,
            audit,
            ..current
        },
        steps,
    );
    Ok(())
}

pub(super) fn update(
    draft: &mut Draft,
    env: &Env,
    id: ViewId,
    edit: Edit,
    steps: &mut Vec<Step>,
) -> Result<(), KeelError> {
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
        return Ok(());
    }
    updated.validate().map_err(invalid)?;
    let audit = current.audit.touched(env.at, env.by);
    put(draft, SavedView { audit, ..updated }, steps);
    Ok(())
}

pub(super) fn reorder(
    draft: &mut Draft,
    env: &Env,
    id: ViewId,
    between: (Option<ViewId>, Option<ViewId>),
    steps: &mut Vec<Step>,
) -> Result<(), KeelError> {
    let current = editable(draft, id)?;
    let lower = neighbour(draft, &current, between.0)?;
    let upper = neighbour(draft, &current, between.1)?;
    if lower.as_ref().is_none_or(|lower| *lower < current.rank)
        && upper.as_ref().is_none_or(|upper| current.rank < *upper)
    {
        return Ok(());
    }
    let rank = Rank::place(lower.as_ref(), upper.as_ref()).map_err(invalid)?;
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
    Ok(())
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
) -> Result<(), KeelError> {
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
    Ok(())
}

pub(super) fn restore(
    draft: &mut Draft,
    id: ViewId,
    steps: &mut Vec<Step>,
) -> Result<(), KeelError> {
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
    Ok(())
}
