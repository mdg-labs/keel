//! The writes of the core: typed values a client builds, how they are checked and how they
//! change the document.
//!
//! A command runs in two phases (ADR-0004). [`plan`] checks the whole command against the
//! document and the domain rules and writes nothing. [`apply`] then writes the planned steps in
//! order, inside the one commit [`Core::execute`](crate::Core::execute) makes. The library has
//! no rollback, so everything that can be refused is refused in `plan`, and what can still fail
//! in `apply` is the library refusing a write; the core then reloads the document from disk.
//!
//! A batch is planned as a whole and applied as one commit: all of it or none of it. Each of its
//! commands is checked against the document as the commands before it in the batch would leave
//! it (a [`Draft`]), so a batch cannot create two projects with one key prefix, or delete one
//! project twice. The steps carry the rows they write; a step decides at apply time, against what
//! the steps before it wrote, whether it changes anything, so a step that sets what the document
//! already holds writes nothing.
//!
//! # What changes nothing, and what is refused
//!
//! Setting what the document already holds is not an error and writes nothing: renaming the
//! workspace or a project to the name it has, updating a person to the values it has. Asking for
//! a state change that cannot apply is refused, because the caller's view of the document is out
//! of date: deleting what is deleted, restoring what is not deleted, and editing or renaming
//! what is deleted.
//!
//! Deleting and restoring set and clear the tombstone and leave the audit fields alone, so a
//! restored entity is the row it was before it was deleted; the commit's metadata says who
//! deleted or restored it and when.
//!
//! The item commands (`item`) follow the same split. Deleting an item marks every descendant it
//! has that is live, in the same commit, and restoring it clears the marks it made; a node that
//! is live below a deleted one (it got there by a concurrent change) is shown under its nearest
//! live ancestor and is edited like any other, and the item commands refuse a node that is
//! shown nowhere ([`ValidationError::AncestorDeleted`]).
//!
//! Planning a command also yields the command that undoes it ([`Inverse`]), read from the draft
//! the command saw, so that a command in a batch is inverted against the commands before it.
//! Every family computes its own, and its module docs say which command undoes which and which
//! states have none. The kinds [`Command::without_inverse`] names (a workflow creation, adding or
//! deleting a status, switching a project's workflow, changing a project's key prefix, changing a
//! field's type, deleting a field option) have none whatever they change. A batch is undone by a batch of its inverses in the
//! opposite order, and has none when the inverse of one of its commands is not known (a command
//! that changes nothing needs none).
//!
//! Where a list is ordered by rank (statuses, field options, views), moving an entry back needs
//! its old place named exactly: [`reorder_inverse`] names the live neighbours it had, and only
//! when no other entry of the list, deleted ones included, has a rank from theirs to theirs, so
//! that a rank between them puts the entry in the same place whatever rank values the entries
//! hold when the inverse runs (the inverses of a batch run in the opposite order, and give
//! entries other values in the same order).
//!
//! The workflow commands (`workflow`) edit a workflow's statuses and switch a project to another
//! workflow. A status command names the status and finds the workflow that holds it; deleting a
//! status and switching a project's workflow move the items that hold the old statuses in the
//! same plan, so the one commit never leaves an item on a status its workflow no longer has.
//!
//! The field commands (`field`) edit custom field definitions, enable them per project, change a
//! field's type and set or clear the value an item holds. A type change converts or drops, in the
//! same plan, the value of every item that holds one written as the old type, so the one commit
//! leaves no item holding a value written as the old type.
//!
//! `SetProjectKeyPrefix` (`project`) rewrites the key of every item of the project in the same
//! plan, and keeps the old key as an alias, so the one commit leaves no item under the old
//! prefix. An item another replica creates under the old prefix meanwhile is rewritten by merge
//! normalization (`normalize`).
//!
//! The view commands (`view`) create, rename, update, reorder, delete and restore saved views.
//! A view is one row, so each command plans one write of it; a view a batch has planned is read
//! from the batch's draft, not the document.
//!
//! The attachment commands (`attachment`) write and take away the reference a project or item
//! keeps to a file in the attachment store; the content itself is stored before the command,
//! outside the document.
//!
//! The dependency commands (`dependency`) add a finish-to-start dependency between two items of
//! a project and remove it again. Each is the other's inverse, so undoing needs no restore
//! command; a removed row stays in the document as a tombstone.

mod attachment;
mod dependency;
mod field;
mod item;
mod person;
mod project;
mod view;
mod workflow;
mod workspace;

use std::collections::{BTreeMap, BTreeSet, HashSet};

use keel_domain::{
    Audit, ColumnKey, Dependency, DependencyId, FieldDef, FieldId, FieldLookup, FieldType, Filter,
    GroupKey, LocalDate, Node, NodeId, NodeKey, NodeKind, NodeLookup, OptionId, Person, PersonId,
    PersonKind, PlaceView, Priority, Rank, SavedView, Sha256Hex, SortSpec, Status, StatusCategory,
    StatusId, Timestamp, TreeView, ViewId, ViewKind, ViewScope, Workflow, WorkflowId, Workspace,
    WorkspaceId, WorkspaceRead,
};
use keel_store::{CURRENT_SCHEMA_VERSION, Position, StoreError, WorkspaceDoc};
use serde::{Deserialize, Serialize};

use crate::config::SharedIds;
use crate::error::{KeelError, ValidationError};
use crate::event::{ChangedEntity, DroppedValue};

pub use attachment::{MAX_ATTACHMENT_BYTES, StoredBlob, resolve_attachment};
pub(crate) use attachment::{check_file_name, media_type};
pub(crate) use item::{child_page, get_item, list_children};
pub(crate) use project::{project_nodes, rekeyed};
pub use workflow::NewStatus;
pub(crate) use workspace::plan_create;
pub use workspace::{
    NewPerson, RestoreOptions, RestoreReport, WorkspaceSummary, choose_workspace, default_data_dir,
    default_data_dir_with, list_workspaces, restore, restore_hooked,
};

/// Where an item goes among its new siblings, deleted ones included: first, last, or right after
/// one of them. The sibling `After` names must be a child of the parent the item goes under, and
/// not the item itself.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(
    tag = "type",
    content = "value",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum Place {
    /// Before every other child.
    First,
    /// After every other child.
    #[default]
    Last,
    /// Right after this child.
    After(NodeId),
}

impl Place {
    /// The place `Position` names in `keel-store`.
    fn position(self) -> Position {
        match self {
            Self::First => Position::First,
            Self::Last => Position::Last,
            Self::After(anchor) => Position::After(anchor),
        }
    }

    /// The index at which an item goes among `others`, the children of its parent without the
    /// item itself, in sibling order. An anchor that is not among them places it last.
    pub(crate) fn index_among(self, others: &[NodeId]) -> usize {
        match self {
            Self::First => 0,
            Self::Last => others.len(),
            Self::After(anchor) => others
                .iter()
                .position(|child| *child == anchor)
                .map_or(others.len(), |at| at + 1),
        }
    }

    /// The sibling this place names, if it names one.
    pub(crate) fn anchor(self) -> Option<NodeId> {
        match self {
            Self::After(anchor) => Some(anchor),
            Self::First | Self::Last => None,
        }
    }
}

/// What an update does to a field that may be empty: leaves it, sets it or clears it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(
    tag = "type",
    content = "value",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum Patch<T> {
    #[default]
    Keep,
    Set(T),
    Clear,
}

impl<T> Patch<T> {
    /// What the field holds after the update, given what it holds now.
    fn apply(self, current: Option<T>) -> Option<T> {
        match self {
            Self::Keep => current,
            Self::Set(value) => Some(value),
            Self::Clear => None,
        }
    }
}

/// A write. Every command family adds the variants it needs. Executing one returns the command
/// that undoes it in `Executed::inverse`; the docs of a variant that never does say so, with the
/// reason.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(
    tag = "type",
    rename_all = "snake_case",
    deny_unknown_fields,
    remote = "Self"
)]
#[non_exhaustive]
pub enum Command {
    /// Gives the workspace its name; the first one also writes the workspace row.
    RenameWorkspace { name: String },
    /// Adds a person, human or agent identity, with a new ID.
    CreatePerson {
        kind: PersonKind,
        display_name: String,
        email: Option<String>,
    },
    /// Sets the display name and email of a live person. The kind of a person never changes.
    /// `SYSTEM_PERSON` cannot be edited.
    UpdatePerson {
        id: PersonId,
        display_name: String,
        email: Option<String>,
    },
    /// Deletes a person (a tombstone). Assignments to the person stay and read as a deleted
    /// person. `SYSTEM_PERSON` cannot be deleted; deleting a deleted person is refused.
    DeletePerson { id: PersonId },
    /// Brings a deleted person back; restoring a person that is not deleted is refused.
    RestorePerson { id: PersonId },
    /// Adds a project at the end of the project list. `key_prefix` is read case-insensitively
    /// and stored in capitals; it must not be the prefix of any project, live or deleted. A
    /// project with no `workflow` gets the workspace's default one.
    CreateProject {
        name: String,
        key_prefix: String,
        workflow: Option<WorkflowId>,
    },
    /// Renames a live project. Its key prefix does not change.
    RenameProject { id: NodeId, name: String },
    /// Deletes a project (a tombstone): the project keeps its node, key prefix and item
    /// counter. Deleting a deleted project is refused.
    DeleteProject { id: NodeId },
    /// Brings a deleted project back as it was; restoring a project that is not deleted is
    /// refused.
    RestoreProject { id: NodeId },
    /// Changes the key prefix of a live project, read case-insensitively and stored in capitals.
    /// The prefix must not be the prefix of another project, live or deleted; the project's own
    /// prefix changes nothing. In the same commit the key of every item of the project, deleted
    /// and hidden ones included, gets the new prefix with the same number, and the key it had is
    /// added to the item's `key_aliases`, so that it still resolves, together with the key it
    /// gets, which keeps a key that a concurrent change of the prefix overwrites resolving. The
    /// item counter does not change. Returns no inverse: it rewrites the key of every item of
    /// the project and adds aliases that no command removes.
    SetProjectKeyPrefix { project: NodeId, key_prefix: String },
    /// Adds an epic, task or subtask under `parent`, which must be live and shown somewhere (not
    /// below a deleted project), and of a kind the hierarchy allows (an epic or task under a project,
    /// a task also under an epic, a subtask under a task). The item takes the project's next
    /// display key, goes to `place` among the children of `parent` (first, last, or right after
    /// one of them; last by default), and takes the project's last rank. `status` defaults to
    /// the workflow's initial status and otherwise must be a live status of the project's
    /// workflow. `fields` holds the custom field values as JSON, keyed by field; every field
    /// must be enabled for the project, and every live enabled field that is required needs a
    /// value.
    CreateItem {
        kind: NodeKind,
        parent: NodeId,
        title: String,
        #[serde(default)]
        place: Place,
        status: Option<StatusId>,
        #[serde(default)]
        assignees: BTreeSet<PersonId>,
        start_date: Option<LocalDate>,
        due_date: Option<LocalDate>,
        priority: Option<Priority>,
        #[serde(default)]
        #[cfg_attr(
            feature = "specta",
            specta(type = BTreeMap<FieldId, keel_domain::wire::JsonValue>)
        )]
        fields: BTreeMap<FieldId, serde_json::Value>,
    },
    /// Changes the title, dates and priority of a live item; what is `Keep` stays. Setting what
    /// the item already holds changes nothing.
    UpdateItem {
        id: NodeId,
        title: Option<String>,
        #[serde(default)]
        start_date: Patch<LocalDate>,
        #[serde(default)]
        due_date: Patch<LocalDate>,
        #[serde(default)]
        priority: Patch<Priority>,
    },
    /// Makes the Markdown description of a live item `text`, writing only the difference to the
    /// text it has, so edits of different parts merge.
    SetDescription { id: NodeId, text: String },
    /// Moves a live item to a live status of its project's workflow, if the workflow allows the
    /// move from its current status. Setting the status the item has changes nothing.
    SetStatus { id: NodeId, status: StatusId },
    /// Makes `persons` the assignees of a live item. Each must be a live person unless the item
    /// already has them.
    SetAssignees {
        id: NodeId,
        persons: BTreeSet<PersonId>,
    },
    /// Moves a live item under `new_parent`, a live node of the same project that the hierarchy
    /// allows and that is not the item or inside its subtree, to `place` among the children of
    /// `new_parent` (first, last, or right after one of them; last by default). Putting an item
    /// where it already is changes nothing. The item keeps its key, status and rank.
    MoveItem {
        id: NodeId,
        new_parent: NodeId,
        #[serde(default)]
        place: Place,
    },
    /// Gives a live item a rank between the ranks of two other items of its project (`None` is
    /// the start or the end of the list), for flat views and board columns. The tree's order
    /// does not change. An item whose rank is already between them is left as it is. When the
    /// two neighbours have one rank (a merge, or two reorders into one gap that named the same
    /// neighbours, gave them it) there is no room between them: the items that share that rank
    /// are given new ranks by the rule normalization uses (the highest ID keeps the rank, the
    /// others go between the next smaller rank and it), in the same commit, and the item goes
    /// between the neighbours as they are then. Doing so reads the items of the project. The
    /// same ranks given to items elsewhere in the project are left to normalization.
    ReorderItem {
        id: NodeId,
        between: (Option<NodeId>, Option<NodeId>),
    },
    /// Deletes an item (a tombstone on it) and marks every descendant it has that is not deleted
    /// already as deleted with it, in the same commit: they are listed nowhere and refuse every
    /// command, and a descendant that was deleted on its own keeps its own deletion. A node that
    /// another replica moved under the item, or created there, before it saw the deletion is not
    /// marked: it stays live and is shown under its nearest live ancestor. A node marked by two
    /// deletions holds the mark that was written last. Deleting a deleted item is refused, and
    /// so is deleting one that is shown nowhere.
    DeleteItem { id: NodeId },
    /// Brings a deleted item back as it was, and with it every node its deletion marked,
    /// wherever in the project that node is now (reading the nodes of the project); a
    /// descendant that was deleted on its own stays deleted. Restoring an item that is not
    /// deleted is refused, and so is restoring one that would be shown nowhere (below a deleted
    /// project). An item restored while the node above it is still deleted is live and shown
    /// under its nearest live ancestor.
    RestoreItem { id: NodeId },
    /// Adds a workflow with these statuses, in this order, and no allow-list of transitions. It
    /// needs at least one `todo` and one `done` status, and no two names that are the same
    /// ignoring case and surrounding spaces. Returns no inverse: no command deletes a workflow.
    CreateWorkflow {
        name: String,
        statuses: Vec<NewStatus>,
    },
    /// Renames a live workflow.
    RenameWorkflow { id: WorkflowId, name: String },
    /// Adds a status to a live workflow, right after the live status `after` (last when `None`).
    /// Returns no inverse: the command that takes a status away, `DeleteStatus`, needs a status to
    /// move its items to, and no command brings a deleted status back.
    AddStatus {
        workflow: WorkflowId,
        name: String,
        category: StatusCategory,
        color: String,
        after: Option<StatusId>,
    },
    /// Renames a live status.
    RenameStatus { status: StatusId, name: String },
    /// Gives a live status a rank between the ranks of two other live statuses of its workflow
    /// (`None` is the start or the end of the list). A status whose rank is already between them
    /// is left as it is. Returns no inverse when another status, live or deleted, has a rank
    /// from that of the live status right below it to that of the one right above it (those two
    /// excepted; an end of the list is no bound): a deleted status in the gap or beyond the end
    /// the status sat at, or a status sharing a rank with it or with one of them.
    ReorderStatus {
        status: StatusId,
        between: (Option<StatusId>, Option<StatusId>),
    },
    /// Puts a live status in another category. The workflow keeps a live `todo` and a live `done`
    /// status.
    SetStatusCategory {
        status: StatusId,
        category: StatusCategory,
    },
    /// Replaces the allow-list of a live workflow: `None` allows every move between live
    /// statuses, `Some` exactly the listed `(from, to)` pairs, whose ends must be live statuses
    /// of the workflow.
    SetTransitions {
        workflow: WorkflowId,
        transitions: Option<Vec<(StatusId, StatusId)>>,
    },
    /// Deletes a live status (a tombstone) of a live workflow, which keeps a live `todo` and a
    /// live `done` status, and moves every item that holds it, in every project that follows the
    /// workflow, to `move_items_to`: a live status of the same workflow other than the one
    /// deleted. Deleted items and items hidden under a deleted ancestor move too, so restoring
    /// one never brings back an item on a deleted status. The allow-list does not apply to this
    /// move. Returns no inverse: it moves every item that holds the status to another one, which
    /// no single command moves back, and no command brings a deleted status back.
    DeleteStatus {
        status: StatusId,
        move_items_to: StatusId,
    },
    /// Makes a live project follow another live workflow and moves every item of the project,
    /// deleted and hidden ones included, to `mapping[status it is shown with]`. The mapping must
    /// name a live status of the new workflow for every status the items are shown with (a
    /// status that was deleted from the old workflow, or belongs to a workflow the project
    /// followed before, resolves as `fallback_status_among` says). The project already
    /// following the workflow is refused. The new workflow's allow-list does not apply to this
    /// move. Returns no inverse: it moves every item of the project to the status its mapping
    /// names, and the old statuses are not a mapping from the new ones.
    SetProjectWorkflow {
        project: NodeId,
        workflow: WorkflowId,
        mapping: BTreeMap<StatusId, StatusId>,
    },
    /// Adds a custom field, with `options` (names, in this order) for a select type. Its name
    /// must not be the name of another live field, ignoring case and surrounding spaces. The
    /// field is not enabled for any project, and not required.
    CreateField {
        name: String,
        field_type: FieldType,
        #[serde(default)]
        options: Vec<String>,
    },
    /// Renames a live field.
    RenameField { field: FieldId, name: String },
    /// Makes a live field required or optional. No item is written: an item without a value for
    /// a field that became required reads as incomplete.
    SetFieldRequired { field: FieldId, required: bool },
    /// Adds an option to a live select field, right after the live option `after` (last when
    /// `None`). Its inverse is `DeleteFieldOption` of the new option, a deletion like any other:
    /// an item that chose the option before the undo keeps it, and it reads as a deleted option.
    /// That undo returns no inverse, so it cannot be redone.
    AddFieldOption {
        field: FieldId,
        name: String,
        after: Option<OptionId>,
    },
    /// Renames a live option of a live field.
    RenameFieldOption {
        field: FieldId,
        option: OptionId,
        name: String,
    },
    /// Gives a live option a rank between the ranks of two other live options of its field
    /// (`None` is the start or the end of the list). An option whose rank is already between
    /// them is left as it is. Returns no inverse when another option, live or deleted, has a
    /// rank from that of the live option right below it to that of the one right above it (those
    /// two excepted; an end of the list is no bound): a deleted option in the gap or beyond the
    /// end the option sat at, or an option sharing a rank with it or with one of them.
    ReorderFieldOption {
        field: FieldId,
        option: OptionId,
        between: (Option<OptionId>, Option<OptionId>),
    },
    /// Deletes a live option (a tombstone). Items that hold it keep it; it reads as a deleted
    /// option, and no new value can choose it. Returns no inverse: no command brings a deleted
    /// option back.
    DeleteFieldOption { field: FieldId, option: OptionId },
    /// Gives a live field another type and converts the value of every item that holds one
    /// written as the old type (deleted and hidden items included) with the domain's conversion
    /// table; a value with no counterpart in the new type is cleared and reported in the result
    /// as a `ChangedEntity::DroppedValue`. A value written as any other type, a leftover of a
    /// concurrent type change, is left as it is: it reads as invalid, and reads as a valid value
    /// again if the field later takes the type it was written as. Asking for the type the field
    /// has changes nothing. Returns no inverse: it converts or clears the value of every item that
    /// holds one, and a cleared value is stored nowhere.
    ChangeFieldType { field: FieldId, new_type: FieldType },
    /// Deletes a live field (a tombstone). The stored rows are not touched: projects keep it in
    /// their enabled fields (`GetProject` still lists it) and items keep their values (`GetItem`
    /// still returns them), so restoring the field brings back exactly what was there. Only
    /// `Query::ListFields` leaves a deleted field out (unless `include_deleted`), and the
    /// commands refuse to set, clear, enable, disable or edit it; a client that lists a
    /// project's fields asks `ListFields`.
    DeleteField { field: FieldId },
    /// Brings a deleted field back as it was. Refused while another live field has its name.
    RestoreField { field: FieldId },
    /// Enables a live field for a live project, at the end of the project's list of fields.
    /// Enabling a field the project has changes nothing.
    EnableFieldForProject { field: FieldId, project: NodeId },
    /// Takes a live field out of the enabled fields of a live project. The items keep their
    /// values, which show again when the field is enabled again. Disabling a field the project
    /// does not have changes nothing. Returns no inverse for a field that is not the last one of
    /// the project's list, since enabling adds a field at the end.
    DisableFieldForProject { field: FieldId, project: NodeId },
    /// Sets the value a live item holds for a field enabled for its project, or clears it with
    /// `None` (or JSON `null`). `value` is the plain JSON value of `CreateItem.fields`, read as
    /// the field's type and validated like it, so a client sends one form for both. Clearing the
    /// value of a required field that has one is refused. Setting what the item holds, or
    /// clearing what it does not hold, changes nothing.
    SetFieldValue {
        item: NodeId,
        field: FieldId,
        #[cfg_attr(feature = "specta", specta(type = Option<keel_domain::wire::JsonValue>))]
        value: Option<serde_json::Value>,
    },
    /// Adds a saved view of `scope`, the workspace or a live project, at the end of the views of
    /// that scope (deleted ones included). The name must not be blank and is stored as given;
    /// the filter and the sort are checked against the limits of an item query. The filter, the
    /// sort and the columns are stored as given and their references (fields, statuses, people,
    /// projects) are not looked up, now or when the view is read. Two live views with the same
    /// name in one scope are allowed, and nothing marks them.
    CreateView {
        name: String,
        kind: ViewKind,
        scope: ViewScope,
        #[serde(default)]
        filter: Filter,
        #[serde(default)]
        sort: Vec<SortSpec>,
        #[serde(default)]
        group_by: Option<GroupKey>,
        #[serde(default)]
        columns: Vec<ColumnKey>,
    },
    /// Renames a live view. A blank name is refused; setting the name the view has changes
    /// nothing. The name may be one another view of the scope has.
    RenameView { id: ViewId, name: String },
    /// Changes the parts of a live view that are `Set` or `Clear`; a part that is `Keep` is not
    /// written, so replicas that change different parts both keep their change. `Clear` gives a
    /// part its empty value: the filter that matches every node, no sort keys, no columns, no
    /// grouping. The view as it would be left is checked like a new one. When no part changes
    /// the stored value, nothing is written and no commit is made. The name, kind and scope of
    /// a view do not change here.
    UpdateView {
        id: ViewId,
        #[serde(default)]
        filter: Patch<Filter>,
        #[serde(default)]
        sort: Patch<Vec<SortSpec>>,
        #[serde(default)]
        group_by: Patch<GroupKey>,
        #[serde(default)]
        columns: Patch<Vec<ColumnKey>>,
    },
    /// Gives a live view a rank between the ranks of two other live views of its scope (`None`
    /// is the start or the end of the list). A view whose rank is already between them is left
    /// as it is. Views are read by rank and then by ID, and equal ranks are not repaired: two
    /// neighbours with one rank leave no room between them, and the reorder is refused. Returns
    /// no inverse when another view of the scope, live or deleted, has a rank from that of the
    /// live view right below it to that of the one right above it (those two excepted; an end of
    /// the list is no bound): a deleted view in the gap or beyond the end the view sat at, or a
    /// view sharing a rank with it or with one of them; nor while the document holds a row that
    /// cannot be read as a view.
    ReorderView {
        id: ViewId,
        between: (Option<ViewId>, Option<ViewId>),
    },
    /// Deletes a live view (a tombstone); the row stays as it is, so restoring it brings back
    /// exactly what was there. Deleting a deleted view is refused.
    DeleteView { id: ViewId },
    /// Brings a deleted view back as it was; restoring a view that is not deleted is refused.
    RestoreView { id: ViewId },
    /// Adds a finish-to-start dependency: the successor `to` starts after the predecessor `from`
    /// is due. Both must be live items (an epic, a task or a subtask, never a project) that are
    /// shown somewhere, two different ones, in one project. Refused when a live dependency of
    /// the pair is there, and when the new one would close a cycle among the live dependencies
    /// between shown items. Nothing about the dates is checked: a dependency whose dates
    /// disagree is added and read as violated. The inverse is `RemoveDependency` of the pair.
    AddDependency { from: NodeId, to: NodeId },
    /// Removes the dependency from `from` to `to`: every live row of the pair gets a tombstone
    /// in the one commit (two rows when two replicas added it concurrently). A pair with no live
    /// row changes nothing and makes no commit. The inverse is `AddDependency` of the pair, which
    /// writes a new row; there is none when that would be refused in the state the removal
    /// leaves (an end deleted since, or a cycle that the removal was the way out of).
    RemoveDependency { from: NodeId, to: NodeId },
    /// Attaches the content `sha256` names, which the attachment store holds (see
    /// [`Core::store_blob`](crate::Core::store_blob)), to a live project or item, under
    /// `file_name`, which must not be empty or hold a path separator. The reference records the
    /// size of the stored content, at most
    /// [`MAX_ATTACHMENT_BYTES`](crate::MAX_ATTACHMENT_BYTES), and the author and time of the
    /// command. Content the node has already changes nothing, whatever the name. The inverse is
    /// `RemoveAttachment` of the content.
    AddAttachment {
        node: NodeId,
        sha256: Sha256Hex,
        file_name: String,
        media_type: String,
    },
    /// Takes the reference to `sha256` off a live project or item; the content stays in the
    /// store. Content the node does not have changes nothing. The inverse is `AddAttachment`
    /// with the name and media type the node read; there is none when the store does not hold
    /// the content or the name is not one that command accepts.
    RemoveAttachment { node: NodeId, sha256: Sha256Hex },
    /// Several commands as one: validated as a whole, one commit, all or nothing. A batch holds
    /// at least one command and no other batch.
    Batch { commands: Vec<Command> },
}

// The derive generates inherent `serialize` and `deserialize` functions (`remote = "Self"`); the
// trait impls below add the check of `read_strictly` to the second.
impl Serialize for Command {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        Self::serialize(self, serializer)
    }
}

impl<'de> Deserialize<'de> for Command {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        read_strictly(deserializer, |value| Self::deserialize(value))
    }
}

// A command and a query are read strictly: a field the type does not have is refused wherever it
// is, at any depth, instead of being dropped (a `pgae` next to `page` would run the query
// without the page). serde's `deny_unknown_fields` cannot do that alone: it does not apply to
// the unit variants of an internally tagged enum (`Unassigned` in `{"type":"unassigned","x":1}`
// is read with `x` dropped). The domain types a command carries (filters, sorts, grouping,
// columns) are also read from stored views, where a field this build does not know must keep
// being dropped, so they stay lenient and the check is made here, where a `Command` or a `Query`
// is read: the JSON given is compared with the JSON the value read from it serializes to, and an
// object key the latter lacks at the same place is refused. That covers every type a command or
// a query carries, and one added later.
//
// An object that repeats a key is refused too, wherever it is, free-form data included. That is
// seen only while the JSON is read as text; see [`Unrepeated`] for which readers do.
//
// The keys of free-form data (the `fields` map of `CreateItem`, the `mapping` of
// `SetProjectWorkflow`, the value of `SetFieldValue`) are in the serialized value too: an ID key
// is only read in its canonical form, and a JSON value serializes to itself. A field a client
// leaves out is not in the given JSON, and a `null` it gives for an optional field is in the
// serialized value, so neither is refused. No type a command or a query carries skips a field
// when it serializes; one that did would refuse an explicit `null` for it.

/// Where in `given` an object has a key the same object of `read` lacks: the path of the object
/// (keys and array positions from the top) and the key.
fn unknown_field(
    given: &serde_json::Value,
    read: &serde_json::Value,
    path: &mut String,
) -> Option<(String, String)> {
    use std::fmt::Write as _;

    use serde_json::Value;

    match (given, read) {
        (Value::Object(given), Value::Object(read)) => {
            for (key, inner) in given {
                let Some(read) = read.get(key) else {
                    return Some((path.clone(), key.clone()));
                };
                let length = path.len();
                if !path.is_empty() {
                    path.push('.');
                }
                path.push_str(key);
                let found = unknown_field(inner, read, path);
                path.truncate(length);
                if found.is_some() {
                    return found;
                }
            }
            None
        }
        (Value::Array(given), Value::Array(read)) => {
            for (at, (inner, read)) in given.iter().zip(read).enumerate() {
                let length = path.len();
                let _ = write!(path, "[{at}]");
                let found = unknown_field(inner, read, path);
                path.truncate(length);
                if found.is_some() {
                    return found;
                }
            }
            None
        }
        _ => None,
    }
}

/// A JSON value read from `deserializer` that refuses an object with a repeated key, at any
/// depth, as `serde`'s derived readers refuse a repeated field. [`serde_json::Value`] keeps one
/// entry per key, so reading through it would let the last value win.
///
/// The check sees the keys one by one, so it applies when the deserializer reads JSON text
/// (`serde_json::from_str`, `from_slice`, `from_reader`). A deserializer that walks a value
/// already parsed (`serde_json::from_value`, a Tauri IPC payload, an MCP tool's arguments) hands
/// over each key once, and nothing is refused there.
struct Unrepeated(serde_json::Value);

impl<'de> Deserialize<'de> for Unrepeated {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        use serde_json::{Map, Number, Value};

        struct Visitor;

        impl<'de> serde::de::Visitor<'de> for Visitor {
            type Value = Unrepeated;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("any valid JSON value")
            }

            fn visit_bool<E>(self, value: bool) -> Result<Unrepeated, E> {
                Ok(Unrepeated(Value::Bool(value)))
            }

            fn visit_i64<E>(self, value: i64) -> Result<Unrepeated, E> {
                Ok(Unrepeated(Value::Number(value.into())))
            }

            fn visit_u64<E>(self, value: u64) -> Result<Unrepeated, E> {
                Ok(Unrepeated(Value::Number(value.into())))
            }

            fn visit_f64<E>(self, value: f64) -> Result<Unrepeated, E> {
                Ok(Unrepeated(
                    Number::from_f64(value).map_or(Value::Null, Value::Number),
                ))
            }

            fn visit_str<E>(self, value: &str) -> Result<Unrepeated, E> {
                Ok(Unrepeated(Value::String(value.to_owned())))
            }

            fn visit_string<E>(self, value: String) -> Result<Unrepeated, E> {
                Ok(Unrepeated(Value::String(value)))
            }

            fn visit_none<E>(self) -> Result<Unrepeated, E> {
                Ok(Unrepeated(Value::Null))
            }

            fn visit_some<D: serde::Deserializer<'de>>(
                self,
                deserializer: D,
            ) -> Result<Unrepeated, D::Error> {
                Unrepeated::deserialize(deserializer)
            }

            fn visit_unit<E>(self) -> Result<Unrepeated, E> {
                Ok(Unrepeated(Value::Null))
            }

            fn visit_seq<A: serde::de::SeqAccess<'de>>(
                self,
                mut seq: A,
            ) -> Result<Unrepeated, A::Error> {
                let mut items = Vec::with_capacity(seq.size_hint().unwrap_or(0).min(4096));
                while let Some(Unrepeated(item)) = seq.next_element()? {
                    items.push(item);
                }
                Ok(Unrepeated(Value::Array(items)))
            }

            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                mut map: A,
            ) -> Result<Unrepeated, A::Error> {
                use serde::de::Error as _;

                let mut object = Map::new();
                while let Some(key) = map.next_key::<String>()? {
                    let Unrepeated(value) = map.next_value()?;
                    if object.contains_key(&key) {
                        return Err(A::Error::custom(format!("duplicate field `{key}`")));
                    }
                    object.insert(key, value);
                }
                Ok(Unrepeated(Value::Object(object)))
            }
        }

        deserializer.deserialize_any(Visitor)
    }
}

/// Reads a `T` with `read` from the JSON `deserializer` holds, and refuses the input when an
/// object repeats a key (see [`Unrepeated`]) or has a key that `T` serializes without.
pub(crate) fn read_strictly<'de, D, T>(
    deserializer: D,
    read: fn(&serde_json::Value) -> Result<T, serde_json::Error>,
) -> Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Serialize,
{
    use serde::de::Error;

    let Unrepeated(given) = Unrepeated::deserialize(deserializer)?;
    let value = read(&given).map_err(D::Error::custom)?;
    let read = serde_json::to_value(&value).map_err(D::Error::custom)?;
    match unknown_field(&given, &read, &mut String::new()) {
        Some((at, field)) if at.is_empty() => {
            Err(D::Error::custom(format!("unknown field `{field}`")))
        }
        Some((at, field)) => Err(D::Error::custom(format!(
            "unknown field `{field}` in `{at}`"
        ))),
        None => Ok(value),
    }
}

/// Lists every command once: its name, as its commit records it, and, for a command that
/// returns no inverse, the reason. Both [`Command::name`] and [`Command::without_inverse`] are
/// matches over this table that name every variant and have no other arm, so a command added to
/// [`Command`] without a row here does not compile, and [`Command::NAMES`] cannot leave one out.
macro_rules! command_table {
    ($($variant:ident => $name:literal, $reason:expr;)*) => {
        impl Command {
            /// The name of every command, in the order of [`Command`].
            pub const NAMES: &'static [&'static str] = &[$($name),*];

            /// The command's name, as its commit records it.
            #[must_use]
            pub const fn name(&self) -> &'static str {
                match self {
                    $(Self::$variant { .. } => $name,)*
                }
            }

            /// Why this kind of command never returns an inverse, or `None` for a kind that does.
            /// A kind that does can still return none for a change that no single command puts
            /// back (the docs of each command say which); the kinds named here return none
            /// whatever they change, and one that changes nothing needs none.
            ///
            /// This is the one list of the commands that cannot be undone: the planner takes its
            /// answer for a kind from here.
            #[must_use]
            pub const fn without_inverse(&self) -> Option<&'static str> {
                match self {
                    $(Self::$variant { .. } => $reason,)*
                }
            }
        }
    };
}

command_table! {
    RenameWorkspace => "rename_workspace", None;
    CreatePerson => "create_person", None;
    UpdatePerson => "update_person", None;
    DeletePerson => "delete_person", None;
    RestorePerson => "restore_person", None;
    CreateProject => "create_project", None;
    RenameProject => "rename_project", None;
    DeleteProject => "delete_project", None;
    RestoreProject => "restore_project", None;
    SetProjectKeyPrefix => "set_project_key_prefix", Some(
        "it rewrites the key of every item of the project and adds aliases that no command removes"
    );
    CreateItem => "create_item", None;
    UpdateItem => "update_item", None;
    SetDescription => "set_description", None;
    SetStatus => "set_status", None;
    SetAssignees => "set_assignees", None;
    MoveItem => "move_item", None;
    ReorderItem => "reorder_item", None;
    DeleteItem => "delete_item", None;
    RestoreItem => "restore_item", None;
    CreateWorkflow => "create_workflow", Some("no command deletes a workflow");
    RenameWorkflow => "rename_workflow", None;
    AddStatus => "add_status", Some(
        "the command that takes a status away, DeleteStatus, needs a status to move its items to \
         and no command brings a deleted status back"
    );
    RenameStatus => "rename_status", None;
    ReorderStatus => "reorder_status", None;
    SetStatusCategory => "set_status_category", None;
    SetTransitions => "set_transitions", None;
    DeleteStatus => "delete_status", Some(
        "it moves every item that holds the status to another one, which no single command \
         moves back, and no command brings a deleted status back"
    );
    SetProjectWorkflow => "set_project_workflow", Some(
        "it moves every item of the project to the status its mapping names, and the old statuses \
         are not a mapping from the new ones"
    );
    CreateField => "create_field", None;
    RenameField => "rename_field", None;
    SetFieldRequired => "set_field_required", None;
    AddFieldOption => "add_field_option", None;
    RenameFieldOption => "rename_field_option", None;
    ReorderFieldOption => "reorder_field_option", None;
    DeleteFieldOption => "delete_field_option", Some("no command brings a deleted option back");
    ChangeFieldType => "change_field_type", Some(
        "it converts or clears the value of every item that holds one, and a cleared value is \
         stored nowhere"
    );
    DeleteField => "delete_field", None;
    RestoreField => "restore_field", None;
    EnableFieldForProject => "enable_field_for_project", None;
    DisableFieldForProject => "disable_field_for_project", None;
    SetFieldValue => "set_field_value", None;
    CreateView => "create_view", None;
    RenameView => "rename_view", None;
    UpdateView => "update_view", None;
    ReorderView => "reorder_view", None;
    DeleteView => "delete_view", None;
    RestoreView => "restore_view", None;
    AddDependency => "add_dependency", None;
    RemoveDependency => "remove_dependency", None;
    AddAttachment => "add_attachment", None;
    RemoveAttachment => "remove_attachment", None;
    Batch => "batch", None;
}

/// What a command is planned with: the time and author it will be committed with, and where
/// new IDs come from.
pub(crate) struct Env<'a> {
    pub at: Timestamp,
    pub by: PersonId,
    pub ids: &'a SharedIds,
    /// The size of the content of this SHA-256 in the attachment store, `None` when the store
    /// does not hold it.
    pub blobs: &'a dyn Fn(&Sha256Hex) -> Result<Option<u64>, StoreError>,
}

/// A checked command: the commit's command name and the writes, in order, and the command that
/// undoes them.
#[derive(Debug)]
pub(crate) struct Plan {
    pub name: &'static str,
    steps: Vec<Step>,
    /// The command that brings back what the writes change, computed from the state the plan was
    /// made against; `None` when the plan changes nothing or no command of its family puts the
    /// change back (see [`Inverse`]).
    pub inverse: Option<Command>,
}

/// What undoes one planned command, computed from the state the command saw (for a command in a
/// batch, the draft the commands before it left).
///
/// Every command family returns one from its planning function, from the same checks that plan
/// the writes.
#[derive(Debug)]
pub(crate) enum Inverse {
    /// The command changes nothing, so there is nothing to undo.
    Nothing,
    /// Executing this command on the state the command leaves brings back what it changed. It
    /// is a [`Command::Batch`] when one command cannot do it.
    Command(Command),
    /// The command changes something no command puts back exactly: a kind that
    /// [`Command::without_inverse`] names, or a change of another kind whose family docs name
    /// the state it is made in.
    Unavailable,
}

#[derive(Debug)]
enum Step {
    RenameWorkspace {
        name: String,
    },
    PutPerson(Person),
    PutWorkflow(Workflow),
    PutField(FieldDef),
    PutProject(Node),
    PutView(SavedView),
    PutDependency(Dependency),
    /// A new item, placed under `parent` at `place`.
    CreateItem {
        node: Node,
        parent: NodeId,
        place: Place,
    },
    /// The fields of an existing item.
    PutItem(Node),
    /// The fields of an existing item whose value of a field a type change cleared; `dropped`
    /// is reported when the write changes the item.
    PutItemDropping {
        item: Node,
        dropped: Option<DroppedValue>,
    },
    MoveItem {
        id: NodeId,
        parent: NodeId,
        place: Place,
    },
    SetDescription {
        id: NodeId,
        text: String,
    },
    /// Marks a node as deleted by the deletion of its ancestor `root`.
    Mark {
        node: NodeId,
        root: NodeId,
    },
    /// Removes the mark of a node: any mark with `root` `None`, the mark `root` made otherwise.
    Unmark {
        node: NodeId,
        root: Option<NodeId>,
    },
    /// Writes nothing, and reports a node as changed: one whose tombstone is derived from the
    /// tombstone of another node the same command writes.
    Rederived {
        node: NodeId,
    },
}

impl Plan {
    /// A plan that writes `person`, which is the author of its own creation. The first command of an agent
    /// identity is preceded by it (see [`Core::execute`](crate::Core::execute)).
    pub(crate) fn create_person(person: Person) -> Self {
        Self {
            name: "create_person",
            steps: vec![Step::PutPerson(person)],
            inverse: None,
        }
    }

    /// Whether [`apply`] would write anything to `doc`, without writing. The steps are read in
    /// order up to the first that writes: the steps before it write nothing, so `doc` is what
    /// [`apply`] would find at that step, and the answer is the one [`apply`] gives.
    pub(crate) fn writes(
        &self,
        doc: &WorkspaceDoc,
        at: Timestamp,
        by: PersonId,
    ) -> Result<bool, StoreError> {
        for step in &self.steps {
            let writes = match step {
                Step::RenameWorkspace { name } => rename(doc, name, at, by)?.1,
                Step::PutPerson(person) => doc.get_person(person.id)?.as_ref() != Some(person),
                Step::PutWorkflow(workflow) => {
                    doc.get_workflow(workflow.id)?.as_ref() != Some(workflow)
                }
                Step::PutField(field) => doc.get_field(field.id)?.as_ref() != Some(field),
                Step::PutView(view) => doc.get_view(view.id)?.as_ref() != Some(view),
                Step::PutDependency(dependency) => {
                    doc.get_dependency(dependency.id)?.as_ref() != Some(dependency)
                }
                Step::PutProject(project) => doc
                    .get_node(project.id)?
                    .is_none_or(|current| current != *project),
                Step::CreateItem { .. } => true,
                Step::PutItem(item) | Step::PutItemDropping { item, .. } => {
                    let current = doc
                        .get_node(item.id)?
                        .ok_or(StoreError::UnknownNode(item.id))?;
                    current != *item
                }
                Step::MoveItem { id, parent, place } => {
                    !doc.is_placed(*id, Some(*parent), place.position())?
                }
                Step::SetDescription { id, text } => doc.description_text(*id)? != *text,
                Step::Mark { node, root } => doc.mark_of(*node)? != Some(*root),
                Step::Unmark { node, root } => doc
                    .mark_of(*node)?
                    .is_some_and(|held| root.is_none_or(|wanted| wanted == held)),
                Step::Rederived { .. } => false,
            };
            if writes {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

/// What [`apply`] wrote.
#[derive(Debug, Default)]
pub(crate) struct Applied {
    /// Every entity the steps changed, in the order they first did.
    pub entities: Vec<ChangedEntity>,
    /// The entities among them that did not exist before.
    pub created: Vec<ChangedEntity>,
    /// The members of `entities` and `created`, so that recording one is not a scan of a list
    /// that holds one entry per item of a batch or of a conversion.
    seen: HashSet<ChangedEntity>,
    seen_created: HashSet<ChangedEntity>,
}

impl Applied {
    fn record(&mut self, entity: ChangedEntity) {
        if self.seen.insert(entity) {
            self.entities.push(entity);
        }
    }

    fn record_created(&mut self, entity: ChangedEntity) {
        self.record(entity);
        if self.seen_created.insert(entity) {
            self.created.push(entity);
        }
    }
}

/// The highest rank of any item of each project, at any depth and deleted ones included. A
/// project without items has no entry.
pub(crate) type LastRanks = BTreeMap<NodeId, Rank>;

/// Reads [`LastRanks`] from every node of the document.
pub(crate) fn scan_last_ranks(doc: &WorkspaceDoc) -> Result<LastRanks, KeelError> {
    let mut last = LastRanks::new();
    let mut root = None;
    for entry in doc.nodes()? {
        if entry.parent.is_none() {
            root = Some(entry.node.id);
        } else if let Some(root) = root {
            last.entry(root)
                .and_modify(|rank| {
                    if entry.node.rank > *rank {
                        rank.clone_from(&entry.node.rank);
                    }
                })
                .or_insert(entry.node.rank);
        }
    }
    Ok(last)
}

/// The document as the commands planned so far would leave it: the rows they write, over what
/// the document holds.
pub(crate) struct Draft<'a> {
    pub doc: &'a WorkspaceDoc,
    people: BTreeMap<PersonId, Person>,
    workflows: BTreeMap<WorkflowId, Workflow>,
    fields: BTreeMap<FieldId, FieldDef>,
    views: BTreeMap<ViewId, SavedView>,
    dependencies: BTreeMap<DependencyId, Dependency>,
    projects: BTreeMap<NodeId, Node>,
    /// The name the last planned rename gave the workspace.
    renamed: Option<String>,
    /// The items the commands so far created or changed, and the parents of those they created
    /// or moved.
    items: BTreeMap<NodeId, Node>,
    parents: BTreeMap<NodeId, NodeId>,
    /// Every create and move the commands so far planned, in order: the item, its new parent and
    /// the place it goes to. Replayed over the document's order by
    /// [`siblings`](Self::siblings).
    placements: Vec<(NodeId, NodeId, Place)>,
    descriptions: BTreeMap<NodeId, String>,
    /// The marks (`deleted_with`) the commands so far set (`Some(root)`) or cleared (`None`),
    /// over those the document holds.
    marks: BTreeMap<NodeId, Option<NodeId>>,
    /// The highest rank of any item, deleted ones included, of each project in the document;
    /// read on first use unless the draft was given it.
    last_ranks: Option<LastRanks>,
    /// The highest rank the commands so far gave an item of each project.
    noted_ranks: BTreeMap<NodeId, Rank>,
}

impl<'a> Draft<'a> {
    /// A draft that takes `last_ranks`, when given, for the highest item rank of each project
    /// in `doc` instead of reading it from the document.
    pub(crate) fn with_last_ranks(doc: &'a WorkspaceDoc, last_ranks: Option<LastRanks>) -> Self {
        Self {
            doc,
            people: BTreeMap::new(),
            workflows: BTreeMap::new(),
            fields: BTreeMap::new(),
            views: BTreeMap::new(),
            dependencies: BTreeMap::new(),
            projects: BTreeMap::new(),
            renamed: None,
            items: BTreeMap::new(),
            parents: BTreeMap::new(),
            placements: Vec::new(),
            descriptions: BTreeMap::new(),
            marks: BTreeMap::new(),
            last_ranks,
            noted_ranks: BTreeMap::new(),
        }
    }

    /// The node with this ID, a project or an item, live or deleted.
    fn node(&self, id: NodeId) -> Result<Option<Node>, KeelError> {
        if let Some(node) = self.items.get(&id).or_else(|| self.projects.get(&id)) {
            return Ok(Some(node.clone()));
        }
        Ok(self.doc.get_node(id)?)
    }

    fn set_item(&mut self, item: Node) {
        self.items.insert(item.id, item);
    }

    /// The children of `parent` in the tree as the commands planned so far leave them, in no
    /// particular order: the document's, without those a command moved elsewhere, and those a
    /// command created or moved under it.
    pub(crate) fn children(&self, parent: NodeId) -> Result<Vec<NodeId>, KeelError> {
        let mut found: Vec<NodeId> = match self.doc.children(Some(parent)) {
            Ok(held) => held
                .into_iter()
                .filter(|child| self.parents.get(child).is_none_or(|moved| *moved == parent))
                .collect(),
            Err(StoreError::UnknownNode(_)) => Vec::new(),
            Err(err) => return Err(err.into()),
        };
        for (child, placed) in &self.parents {
            if *placed == parent && !found.contains(child) {
                found.push(*child);
            }
        }
        Ok(found)
    }

    /// Puts `id` under `parent` at `place`, in the tree as the commands planned so far leave it.
    fn place(&mut self, id: NodeId, parent: NodeId, place: Place) {
        self.parents.insert(id, parent);
        self.placements.push((id, parent, place));
    }

    /// The children of `parent`, deleted ones included, in sibling order, in the tree as the
    /// commands planned so far leave it: the document's order with each planned create and move
    /// applied the way the store applies it.
    pub(crate) fn siblings(&self, parent: NodeId) -> Result<Vec<NodeId>, KeelError> {
        let mut found = match self.doc.children(Some(parent)) {
            Ok(held) => held,
            Err(StoreError::UnknownNode(_)) => Vec::new(),
            Err(err) => return Err(err.into()),
        };
        for (id, to, place) in &self.placements {
            found.retain(|child| child != id);
            if *to == parent {
                found.insert(place.index_among(&found), *id);
            }
        }
        Ok(found)
    }

    /// The Markdown description of `id`: the last text a command planned, else the document's,
    /// else empty for an item the document does not hold yet.
    fn description_text(&self, id: NodeId) -> Result<String, KeelError> {
        if let Some(held) = self.descriptions.get(&id) {
            return Ok(held.clone());
        }
        match self.doc.description_text(id) {
            Ok(text) => Ok(text),
            Err(StoreError::UnknownNode(_)) => Ok(String::new()),
            Err(err) => Err(err.into()),
        }
    }

    /// The node whose deletion marked `node`, in the tree as the commands planned so far leave
    /// it. A node the document does not hold yet holds the mark a command gave it, if any.
    fn mark_of(&self, node: NodeId) -> Result<Option<NodeId>, KeelError> {
        if let Some(mark) = self.marks.get(&node) {
            return Ok(*mark);
        }
        match self.doc.mark_of(node) {
            Ok(mark) => Ok(mark),
            Err(StoreError::UnknownNode(_)) => Ok(None),
            Err(err) => Err(err.into()),
        }
    }

    fn set_mark(&mut self, node: NodeId, root: NodeId) {
        self.marks.insert(node, Some(root));
    }

    fn clear_mark(&mut self, node: NodeId) {
        self.marks.insert(node, None);
    }

    /// The rank after every item of `project`, deleted ones included.
    fn rank_after_last(&mut self, project: NodeId) -> Result<Rank, KeelError> {
        if self.last_ranks.is_none() {
            self.last_ranks = Some(scan_last_ranks(self.doc)?);
        }
        let in_document = self
            .last_ranks
            .as_ref()
            .and_then(|ranks| ranks.get(&project));
        let last = [in_document, self.noted_ranks.get(&project)]
            .into_iter()
            .flatten()
            .max();
        Ok(last.map_or_else(Rank::first, Rank::after))
    }

    /// The highest rank of any item of each project once the commands planned so far are
    /// written, or `None` when it is not known without reading the document again: the draft
    /// never needed the ranks of the document, it writes a different rank for an item the
    /// document already holds (which can lower the highest rank of a project), or it gives
    /// such an item another parent. The parent check is a precaution: `MoveItem` keeps an item
    /// in its project and writes no rank today, so a move changes neither, but the ranks are
    /// not trusted across a change of parent. A move to the parent the item already has keeps
    /// them.
    fn last_ranks_after(&self) -> Result<Option<LastRanks>, KeelError> {
        let Some(held) = &self.last_ranks else {
            return Ok(None);
        };
        for (id, parent) in &self.parents {
            if self.doc.parent(*id).is_some_and(|held| held != *parent) {
                return Ok(None);
            }
        }
        let mut after = held.clone();
        for (id, item) in &self.items {
            if self.doc.parent(*id).is_some() {
                match self.doc.get_node(*id)? {
                    Some(held) if held.rank == item.rank => {}
                    _ => return Ok(None),
                }
            } else {
                let project = item::project_of(self, *id)?;
                match after.get_mut(&project) {
                    Some(last) if *last >= item.rank => {}
                    Some(last) => last.clone_from(&item.rank),
                    None => {
                        after.insert(project, item.rank.clone());
                    }
                }
            }
        }
        Ok(Some(after))
    }

    /// Notes that an item of `project` holds `rank`.
    fn note_rank(&mut self, project: NodeId, rank: &Rank) {
        match self.noted_ranks.get_mut(&project) {
            Some(last) if *last >= *rank => {}
            Some(last) => last.clone_from(rank),
            None => {
                self.noted_ranks.insert(project, rank.clone());
            }
        }
    }

    /// The person with this ID, live or deleted.
    fn person(&self, id: PersonId) -> Result<Option<Person>, KeelError> {
        match self.people.get(&id) {
            Some(person) => Ok(Some(person.clone())),
            None => Ok(self.doc.get_person(id)?),
        }
    }

    /// The workflow with this ID, live or deleted.
    fn workflow(&self, id: WorkflowId) -> Result<Option<Workflow>, KeelError> {
        match self.workflows.get(&id) {
            Some(workflow) => Ok(Some(workflow.clone())),
            None => Ok(self.doc.get_workflow(id)?),
        }
    }

    /// Every workflow, live and deleted.
    fn workflows(&self) -> Result<Vec<Workflow>, KeelError> {
        let mut found: BTreeMap<WorkflowId, Workflow> = self
            .doc
            .workflows()?
            .into_iter()
            .map(|workflow| (workflow.id, workflow))
            .collect();
        found.extend(self.workflows.clone());
        Ok(found.into_values().collect())
    }

    /// The field with this ID, live or deleted.
    fn field(&self, id: FieldId) -> Result<Option<FieldDef>, KeelError> {
        match self.fields.get(&id) {
            Some(field) => Ok(Some(field.clone())),
            None => Ok(self.doc.get_field(id)?),
        }
    }

    /// Every field, live and deleted.
    fn fields(&self) -> Result<Vec<FieldDef>, KeelError> {
        let mut found: BTreeMap<FieldId, FieldDef> = self
            .doc
            .fields()?
            .into_iter()
            .map(|field| (field.id, field))
            .collect();
        found.extend(self.fields.clone());
        Ok(found.into_values().collect())
    }

    /// The view with this ID, live or deleted: the draft's, else the document's.
    ///
    /// # Errors
    ///
    /// A row the document holds that cannot be read as a view is an error, not `None`.
    fn view(&self, id: ViewId) -> Result<Option<SavedView>, KeelError> {
        match self.views.get(&id) {
            Some(view) => Ok(Some(view.clone())),
            None => Ok(self.doc.get_view(id)?),
        }
    }

    /// Every readable view, live and deleted. A row the document cannot read as a view is left
    /// out.
    fn views(&self) -> Result<Vec<SavedView>, KeelError> {
        let mut found: BTreeMap<ViewId, SavedView> = self
            .doc
            .views()?
            .views
            .into_iter()
            .map(|view| (view.id, view))
            .collect();
        found.extend(self.views.clone());
        Ok(found.into_values().collect())
    }

    /// Every readable view as [`views`](Self::views) has it, and whether the document holds a
    /// row that cannot be read as a view, which may be a view of any scope.
    fn views_and_unreadable(&self) -> Result<(Vec<SavedView>, bool), KeelError> {
        let stored = self.doc.views()?;
        let unreadable = !stored.unreadable.is_empty();
        let mut found: BTreeMap<ViewId, SavedView> = stored
            .views
            .into_iter()
            .map(|view| (view.id, view))
            .collect();
        found.extend(self.views.clone());
        Ok((found.into_values().collect(), unreadable))
    }

    /// Every readable dependency, live and deleted, as the commands planned so far leave them. A
    /// row the document cannot read as a dependency is left out.
    fn dependencies(&self) -> Result<Vec<Dependency>, KeelError> {
        let mut found: BTreeMap<DependencyId, Dependency> = self
            .doc
            .dependencies()?
            .dependencies
            .into_iter()
            .map(|dependency| (dependency.id, dependency))
            .collect();
        found.extend(self.dependencies.clone());
        Ok(found.into_values().collect())
    }

    /// The name of the workspace as the commands planned so far leave it; `None` while the
    /// document holds no workspace row.
    fn workspace_name(&self) -> Result<Option<String>, KeelError> {
        if let Some(name) = &self.renamed {
            return Ok(Some(name.clone()));
        }
        let row = self.doc.workspace().map_err(|err| unreadable(&err))?;
        Ok(row.map(|workspace| workspace.name))
    }

    /// The project with this ID, live or deleted.
    fn project(&self, id: NodeId) -> Result<Option<Node>, KeelError> {
        match self.projects.get(&id) {
            Some(project) => Ok(Some(project.clone())),
            None => Ok(self
                .doc
                .get_node(id)?
                .filter(|node| node.kind == NodeKind::Project)),
        }
    }

    /// Every project, live and deleted.
    fn projects(&self) -> Result<Vec<Node>, KeelError> {
        let mut found: BTreeMap<NodeId, Node> = project_nodes(self.doc)?
            .into_iter()
            .map(|node| (node.id, node))
            .collect();
        found.extend(self.projects.clone());
        Ok(found.into_values().collect())
    }

    fn set_person(&mut self, person: Person) {
        self.people.insert(person.id, person);
    }

    fn set_project(&mut self, project: Node) {
        self.projects.insert(project.id, project);
    }

    fn set_workflow(&mut self, workflow: Workflow) {
        self.workflows.insert(workflow.id, workflow);
    }

    fn set_field(&mut self, field: FieldDef) {
        self.fields.insert(field.id, field);
    }

    fn set_view(&mut self, view: SavedView) {
        self.views.insert(view.id, view);
    }

    fn set_dependency(&mut self, dependency: Dependency) {
        self.dependencies.insert(dependency.id, dependency);
    }
}

impl TreeView for Draft<'_> {
    fn parent(&self, node: NodeId) -> Option<NodeId> {
        self.parents
            .get(&node)
            .copied()
            .or_else(|| self.doc.parent(node))
    }
}

impl PlaceView for Draft<'_> {
    fn kind(&self, node: NodeId) -> Option<NodeKind> {
        // A document that cannot be read holds no node.
        self.node(node).ok().flatten().map(|found| found.kind)
    }

    fn is_live(&self, node: NodeId) -> bool {
        self.node(node)
            .ok()
            .flatten()
            .is_some_and(|found| found.is_live())
    }
}

impl FieldLookup for Draft<'_> {
    fn is_live_person(&self, person: PersonId) -> bool {
        NodeLookup::is_live_person(self, person)
    }
}

impl NodeLookup for Draft<'_> {
    fn is_live_person(&self, person: PersonId) -> bool {
        // A document that cannot be read has no live person.
        self.person(person)
            .ok()
            .flatten()
            .is_some_and(|found| found.is_live())
    }

    fn is_live_status(&self, status: keel_domain::StatusId) -> bool {
        self.workflows().is_ok_and(|workflows| {
            workflows.iter().any(|workflow| {
                workflow.is_live() && workflow.status(status).is_some_and(Status::is_live)
            })
        })
    }
}

/// A plan that rewrites nodes the document already holds, the projects first: the repairs of
/// merge normalization. It is not a [`Command`]: nothing a client sends reaches it, and the
/// nodes are not checked against the command rules, because they repair states those rules
/// refuse. A node whose stored fields already equal the given ones writes nothing.
pub(crate) fn rewrite_nodes(name: &'static str, projects: Vec<Node>, items: Vec<Node>) -> Plan {
    let steps = projects
        .into_iter()
        .map(Step::PutProject)
        .chain(items.into_iter().map(Step::PutItem))
        .collect();
    Plan {
        name,
        steps,
        inverse: None,
    }
}

/// Checks that `name` is a valid name for the workspace `id` before the workspace is created.
pub(crate) fn check_name(
    id: WorkspaceId,
    name: &str,
    at: Timestamp,
    by: PersonId,
) -> Result<(), KeelError> {
    Workspace {
        id,
        name: name.to_owned(),
        schema_version: CURRENT_SCHEMA_VERSION,
        audit: Audit::created(at, by),
    }
    .validate()
    .map_err(|err| ValidationError::from(err).into())
}

/// Checks `command` against `doc` and the domain rules. Writes nothing.
///
/// `last_ranks` is [`LastRanks`] of `doc` when the caller holds them for exactly this document
/// state; creating an item then does not read the document for them. Next to the plan comes
/// the [`LastRanks`] of the document once the plan is written, when the planning knows them
/// (see `Draft::last_ranks_after`).
pub(crate) fn plan(
    command: Command,
    doc: &WorkspaceDoc,
    env: &Env,
    last_ranks: Option<LastRanks>,
) -> Result<(Plan, Option<LastRanks>), KeelError> {
    let name = command.name();
    match command {
        Command::Batch { commands } => {
            if commands.is_empty() {
                return Err(ValidationError::EmptyBatch.into());
            }
            let mut batch = BatchPlanner::new(doc, last_ranks);
            for inner in commands {
                batch.push(inner, env)?;
            }
            batch.finish()
        }
        single => {
            let mut draft = Draft::with_last_ranks(doc, last_ranks);
            let mut steps = Vec::new();
            let inverse = match plan_one(single, &mut draft, env, &mut steps)? {
                Inverse::Command(undo) => Some(undo),
                Inverse::Nothing | Inverse::Unavailable => None,
            };
            let after = draft.last_ranks_after()?;
            Ok((
                Plan {
                    name,
                    steps,
                    inverse,
                },
                after,
            ))
        }
    }
}

/// A [`Command::Batch`] as it is planned, one command at a time, each against the document as the
/// ones before it leave it. For a caller that builds a command from what an earlier one of the
/// batch creates, whose ID only the planning knows.
pub(crate) struct BatchPlanner<'a> {
    draft: Draft<'a>,
    steps: Vec<Step>,
    /// Each command's inverse, read from the draft the commands before it left. The batch is
    /// undone by the inverses in the opposite order, each of them in its own.
    inverses: Vec<Vec<Command>>,
    available: bool,
}

impl<'a> BatchPlanner<'a> {
    pub(crate) fn new(doc: &'a WorkspaceDoc, last_ranks: Option<LastRanks>) -> Self {
        Self {
            draft: Draft::with_last_ranks(doc, last_ranks),
            steps: Vec::new(),
            inverses: Vec::new(),
            available: true,
        }
    }

    /// Checks `command` and adds its writes. Returns the ID and key of the item it creates, if
    /// it creates one. After an error the batch is not to be finished.
    pub(crate) fn push(
        &mut self,
        command: Command,
        env: &Env,
    ) -> Result<Option<(NodeId, NodeKey)>, KeelError> {
        let before = self.steps.len();
        match plan_one(command, &mut self.draft, env, &mut self.steps)? {
            Inverse::Nothing => {}
            Inverse::Command(Command::Batch { commands }) => self.inverses.push(commands),
            Inverse::Command(undo) => self.inverses.push(vec![undo]),
            Inverse::Unavailable => self.available = false,
        }
        Ok(self.steps[before..].iter().find_map(|step| match step {
            Step::CreateItem { node, .. } => Some((node.id, node.key.clone())),
            _ => None,
        }))
    }

    pub(crate) fn finish(self) -> Result<(Plan, Option<LastRanks>), KeelError> {
        let after = self.draft.last_ranks_after()?;
        let undo: Vec<Command> = self.inverses.into_iter().rev().flatten().collect();
        let inverse =
            (self.available && !undo.is_empty()).then_some(Command::Batch { commands: undo });
        Ok((
            Plan {
                name: "batch",
                steps: self.steps,
                inverse,
            },
            after,
        ))
    }
}

/// Plans one command into `draft` and `steps`, and says what undoes it. A kind that
/// [`Command::without_inverse`] names answers [`Inverse::Unavailable`] when it changes something,
/// whatever its planning says.
fn plan_one(
    command: Command,
    draft: &mut Draft,
    env: &Env,
    steps: &mut Vec<Step>,
) -> Result<Inverse, KeelError> {
    let listed = command.without_inverse().is_some();
    Ok(match plan_command(command, draft, env, steps)? {
        Inverse::Command(_) if listed => Inverse::Unavailable,
        other => other,
    })
}

#[allow(clippy::too_many_lines)] // one arm per command
fn plan_command(
    command: Command,
    draft: &mut Draft,
    env: &Env,
    steps: &mut Vec<Step>,
) -> Result<Inverse, KeelError> {
    match command {
        Command::CreateItem {
            kind,
            parent,
            title,
            place,
            status,
            assignees,
            start_date,
            due_date,
            priority,
            fields,
        } => item::create(
            draft,
            env,
            item::NewItem {
                kind,
                parent,
                title,
                place,
                status,
                assignees,
                start_date,
                due_date,
                priority,
                fields,
            },
            steps,
        ),
        Command::UpdateItem {
            id,
            title,
            start_date,
            due_date,
            priority,
        } => item::update(
            draft,
            env,
            id,
            item::Edit {
                title,
                start_date,
                due_date,
                priority,
            },
            steps,
        ),
        Command::SetDescription { id, text } => item::set_description(draft, env, id, text, steps),
        Command::SetStatus { id, status } => item::set_status(draft, env, id, status, steps),
        Command::SetAssignees { id, persons } => {
            item::set_assignees(draft, env, id, persons, steps)
        }
        Command::MoveItem {
            id,
            new_parent,
            place,
        } => item::move_item(draft, id, new_parent, place, steps),
        Command::ReorderItem { id, between } => item::reorder(draft, id, between, steps),
        Command::DeleteItem { id } => item::delete(draft, env, id, steps),
        Command::RestoreItem { id } => item::restore(draft, id, steps),
        Command::SetFieldValue { item, field, value } => {
            field::set_value(draft, env, item, field, value, steps)
        }
        Command::RenameWorkspace { name } => rename_workspace(draft, env, name, steps),
        Command::CreatePerson {
            kind,
            display_name,
            email,
        } => person::create(draft, env, kind, display_name, email, steps),
        Command::UpdatePerson {
            id,
            display_name,
            email,
        } => person::update(draft, env, id, display_name, email, steps),
        Command::DeletePerson { id } => person::delete(draft, env, id, steps),
        Command::RestorePerson { id } => person::restore(draft, id, steps),
        Command::CreateProject {
            name,
            key_prefix,
            workflow,
        } => project::create(draft, env, name, &key_prefix, workflow, steps),
        Command::RenameProject { id, name } => project::rename(draft, env, id, name, steps),
        Command::DeleteProject { id } => project::delete(draft, env, id, steps),
        Command::RestoreProject { id } => project::restore(draft, id, steps),
        Command::SetProjectKeyPrefix {
            project,
            key_prefix,
        } => project::set_key_prefix(draft, env, project, &key_prefix, steps),
        Command::CreateWorkflow { name, statuses } => {
            no_inverse(workflow::create(draft, env, name, statuses, steps))
        }
        Command::RenameWorkflow { id, name } => workflow::rename(draft, env, id, name, steps),
        Command::AddStatus {
            workflow,
            name,
            category,
            color,
            after,
        } => no_inverse(workflow::add_status(
            draft,
            env,
            workflow,
            NewStatus {
                name,
                category,
                color,
            },
            after,
            steps,
        )),
        Command::RenameStatus { status, name } => {
            workflow::rename_status(draft, env, status, name, steps)
        }
        Command::ReorderStatus { status, between } => {
            workflow::reorder_status(draft, env, status, between, steps)
        }
        Command::SetStatusCategory { status, category } => {
            workflow::set_category(draft, env, status, category, steps)
        }
        Command::SetTransitions {
            workflow,
            transitions,
        } => workflow::set_transitions(draft, env, workflow, transitions, steps),
        Command::DeleteStatus {
            status,
            move_items_to,
        } => no_inverse(workflow::delete_status(
            draft,
            env,
            status,
            move_items_to,
            steps,
        )),
        Command::SetProjectWorkflow {
            project,
            workflow,
            mapping,
        } => no_inverse(workflow::set_project_workflow(
            draft, env, project, workflow, &mapping, steps,
        )),
        Command::CreateField {
            name,
            field_type,
            options,
        } => field::create(draft, env, &name, field_type, &options, steps),
        Command::RenameField { field, name } => field::rename(draft, env, field, &name, steps),
        Command::SetFieldRequired { field, required } => {
            field::set_required(draft, env, field, required, steps)
        }
        Command::AddFieldOption { field, name, after } => {
            field::add_option(draft, env, field, &name, after, steps)
        }
        Command::RenameFieldOption {
            field,
            option,
            name,
        } => field::rename_option(draft, env, field, option, &name, steps),
        Command::ReorderFieldOption {
            field,
            option,
            between,
        } => field::reorder_option(draft, env, field, option, between, steps),
        Command::DeleteFieldOption { field, option } => {
            no_inverse(field::delete_option(draft, env, field, option, steps))
        }
        Command::ChangeFieldType { field, new_type } => {
            field::change_type(draft, env, field, new_type, steps)
        }
        Command::DeleteField { field } => field::delete(draft, env, field, steps),
        Command::RestoreField { field } => field::restore(draft, field, steps),
        Command::EnableFieldForProject { field, project } => {
            field::enable_for_project(draft, env, field, project, steps)
        }
        Command::DisableFieldForProject { field, project } => {
            field::disable_for_project(draft, env, field, project, steps)
        }
        Command::CreateView {
            name,
            kind,
            scope,
            filter,
            sort,
            group_by,
            columns,
        } => view::create(
            draft,
            env,
            view::NewView {
                name,
                kind,
                scope,
                filter,
                sort,
                group_by,
                columns,
            },
            steps,
        ),
        Command::RenameView { id, name } => view::rename(draft, env, id, name, steps),
        Command::UpdateView {
            id,
            filter,
            sort,
            group_by,
            columns,
        } => view::update(
            draft,
            env,
            id,
            view::Edit {
                filter,
                sort,
                group_by,
                columns,
            },
            steps,
        ),
        Command::ReorderView { id, between } => view::reorder(draft, env, id, between, steps),
        Command::DeleteView { id } => view::delete(draft, env, id, steps),
        Command::RestoreView { id } => view::restore(draft, id, steps),
        Command::AddDependency { from, to } => dependency::add(draft, env, from, to, steps),
        Command::RemoveDependency { from, to } => dependency::remove(draft, env, from, to, steps),
        Command::AddAttachment {
            node,
            sha256,
            file_name,
            media_type,
        } => attachment::add(draft, env, node, sha256, file_name, media_type, steps),
        Command::RemoveAttachment { node, sha256 } => {
            attachment::remove(draft, env, node, sha256, steps)
        }
        Command::Batch { .. } => Err(ValidationError::NestedBatch.into()),
    }
}

/// The inverse of a command of a kind [`Command::without_inverse`] names: none, whatever it wrote.
fn no_inverse(planned: Result<(), KeelError>) -> Result<Inverse, KeelError> {
    planned.map(|()| Inverse::Unavailable)
}

/// Plans the rename of the workspace. The inverse is a rename to the name the workspace had, which
/// is none while the document holds no workspace row: the first rename writes the row, and no
/// command removes it.
fn rename_workspace(
    draft: &mut Draft,
    env: &Env,
    name: String,
    steps: &mut Vec<Step>,
) -> Result<Inverse, KeelError> {
    let (renamed, _) = rename(draft.doc, &name, env.at, env.by)?;
    renamed.validate().map_err(ValidationError::from)?;
    let inverse = match draft.workspace_name()? {
        None => Inverse::Unavailable,
        Some(held) if held == name => Inverse::Nothing,
        Some(held) => Inverse::Command(Command::RenameWorkspace { name: held }),
    };
    draft.renamed = Some(name.clone());
    steps.push(Step::RenameWorkspace { name });
    Ok(inverse)
}

/// One entry of an ordered list as [`reorder_inverse`] reads it.
pub(crate) struct Ranked<I> {
    pub id: I,
    pub rank: Rank,
    /// Whether a reorder can name the entry as a neighbour.
    pub live: bool,
}

/// The neighbours a reorder names to move an entry back to the place it had, when it held the
/// rank `old`, among `others`: every other entry of the list, deleted ones included. The
/// entries are read by `(rank, id)`.
///
/// The neighbours are the live entries right below and right above `old` (`None` at an end of
/// the list). The reorder gives the entry a rank between their ranks as they are when it runs,
/// and a batch of inverses runs the later commands' inverses first, which give entries other
/// rank values in the same order. So the place the reorder gives is right only when it does not
/// depend on rank values: when no other entry, live or deleted, has a rank from that of the
/// lower neighbour to that of the upper one (an end of the list being no bound), neighbours
/// excepted. `None` when one has, which is when:
///
/// * another entry holds `old` (a rank put between two neighbours does not reproduce a tie);
/// * a deleted entry sits between the neighbours, or beyond the end of the list the entry was
///   at (it would sort on either side of the entry, as the rank values fall);
/// * another entry shares a rank with a neighbour.
pub(crate) fn reorder_inverse<I: Copy + Ord>(
    old: &Rank,
    others: &[Ranked<I>],
) -> Option<(Option<I>, Option<I>)> {
    if others.iter().any(|other| other.rank == *old) {
        return None;
    }
    let lower = others
        .iter()
        .filter(|other| other.live && other.rank < *old)
        .max_by(|a, b| a.rank.cmp(&b.rank).then_with(|| a.id.cmp(&b.id)));
    let upper = others
        .iter()
        .filter(|other| other.live && other.rank > *old)
        .min_by(|a, b| a.rank.cmp(&b.rank).then_with(|| a.id.cmp(&b.id)));
    let neighbour = |other: &Ranked<I>| {
        lower.is_some_and(|lower| lower.id == other.id)
            || upper.is_some_and(|upper| upper.id == other.id)
    };
    let in_the_gap = others.iter().any(|other| {
        !neighbour(other)
            && lower.is_none_or(|lower| other.rank >= lower.rank)
            && upper.is_none_or(|upper| other.rank <= upper.rank)
    });
    (!in_the_gap).then_some((lower.map(|n| n.id), upper.map(|n| n.id)))
}

/// The workspace row after naming it `name`, and whether that differs from the document.
fn rename(
    doc: &WorkspaceDoc,
    name: &str,
    at: Timestamp,
    by: PersonId,
) -> Result<(Workspace, bool), StoreError> {
    let current = doc.workspace().map_err(|err| unreadable(&err))?;
    Ok(match current {
        Some(row) => {
            let changes = row.name != name;
            let audit = if changes {
                row.audit.touched(at, by)
            } else {
                row.audit
            };
            (
                Workspace {
                    name: name.to_owned(),
                    audit,
                    ..row
                },
                changes,
            )
        }
        None => (
            Workspace {
                id: doc.workspace_id()?,
                name: name.to_owned(),
                schema_version: doc.schema_version()?,
                audit: Audit::created(at, by),
            },
            true,
        ),
    })
}

fn unreadable(err: &keel_domain::ReadError) -> StoreError {
    StoreError::Malformed {
        entity: "workspace",
        id: "meta".to_owned(),
        reason: err.to_string(),
    }
}

/// Writes the steps of `plan` into `doc`, uncommitted. With `fail_after`, fails once that many
/// steps have been written, which leaves them pending (a test hook).
#[allow(clippy::too_many_lines)] // one arm per step
pub(crate) fn apply(
    doc: &mut WorkspaceDoc,
    plan: &Plan,
    at: Timestamp,
    by: PersonId,
    fail_after: Option<usize>,
) -> Result<Applied, StoreError> {
    let mut applied = Applied::default();
    for (written, step) in plan.steps.iter().enumerate() {
        match step {
            Step::RenameWorkspace { name } => {
                let existed = doc.workspace().map_err(|err| unreadable(&err))?.is_some();
                let (row, changes) = rename(doc, name, at, by)?;
                if changes {
                    doc.put_workspace(&row)?;
                    let entity = ChangedEntity::Workspace(row.id);
                    if existed {
                        applied.record(entity);
                    } else {
                        applied.record_created(entity);
                    }
                }
            }
            Step::PutPerson(person) => {
                let current = doc.get_person(person.id)?;
                if current.as_ref() != Some(person) {
                    doc.put_person(person)?;
                    let entity = ChangedEntity::Person(person.id);
                    if current.is_some() {
                        applied.record(entity);
                    } else {
                        applied.record_created(entity);
                    }
                }
            }
            Step::PutWorkflow(workflow) => {
                let current = doc.get_workflow(workflow.id)?;
                if current.as_ref() != Some(workflow) {
                    doc.put_workflow(workflow)?;
                    let entity = ChangedEntity::Workflow(workflow.id);
                    if current.is_some() {
                        applied.record(entity);
                    } else {
                        applied.record_created(entity);
                    }
                    for status in &workflow.statuses {
                        let entity = ChangedEntity::Status(status.id);
                        match current.as_ref().and_then(|held| held.status(status.id)) {
                            None => applied.record_created(entity),
                            Some(held) if held != status => applied.record(entity),
                            Some(_) => {}
                        }
                    }
                }
            }
            Step::PutField(field) => {
                let current = doc.get_field(field.id)?;
                if current.as_ref() != Some(field) {
                    doc.put_field(field)?;
                    let entity = ChangedEntity::Field(field.id);
                    if current.is_some() {
                        applied.record(entity);
                    } else {
                        applied.record_created(entity);
                    }
                    for option in &field.options {
                        let entity = ChangedEntity::FieldOption(option.id);
                        match current.as_ref().and_then(|held| held.option(option.id)) {
                            None => applied.record_created(entity),
                            Some(held) if held != option => applied.record(entity),
                            Some(_) => {}
                        }
                    }
                }
            }
            Step::PutView(view) => {
                let current = doc.get_view(view.id)?;
                if current.as_ref() != Some(view) {
                    doc.put_view(view)?;
                    let entity = ChangedEntity::View(view.id);
                    if current.is_some() {
                        applied.record(entity);
                    } else {
                        applied.record_created(entity);
                    }
                }
            }
            Step::PutDependency(dependency) => {
                let current = doc.get_dependency(dependency.id)?;
                if current.as_ref() != Some(dependency) {
                    doc.put_dependency(dependency)?;
                    let entity = ChangedEntity::Dependency(dependency.id);
                    if current.is_some() {
                        applied.record(entity);
                    } else {
                        applied.record_created(entity);
                    }
                }
            }
            Step::PutProject(project) => match put_project(doc, project)? {
                Written::Created => applied.record_created(ChangedEntity::Project(project.id)),
                Written::Changed => applied.record(ChangedEntity::Project(project.id)),
                Written::Unchanged => {}
            },
            Step::CreateItem {
                node,
                parent,
                place,
            } => {
                doc.create_node(node, Some(*parent), place.position())?;
                applied.record_created(ChangedEntity::Item(node.id));
            }
            Step::PutItem(item) => {
                if write_node(doc, item)? {
                    applied.record(ChangedEntity::Item(item.id));
                }
            }
            Step::PutItemDropping { item, dropped } => {
                if write_node(doc, item)? {
                    applied.record(ChangedEntity::Item(item.id));
                    if let Some(dropped) = dropped {
                        applied.record(ChangedEntity::DroppedValue(*dropped));
                    }
                }
            }
            Step::MoveItem { id, parent, place } => {
                let position = place.position();
                if !doc.is_placed(*id, Some(*parent), position)? {
                    doc.move_node(*id, Some(*parent), position)?;
                    applied.record(ChangedEntity::Item(*id));
                }
            }
            Step::SetDescription { id, text } => {
                if doc.set_description(*id, text)? {
                    applied.record(ChangedEntity::Item(*id));
                }
            }
            Step::Mark { node, root } => {
                if doc.mark_of(*node)? != Some(*root) {
                    doc.set_mark(*node, *root)?;
                    applied.record(ChangedEntity::Item(*node));
                }
            }
            Step::Unmark { node, root } => {
                if let Some(held) = doc.mark_of(*node)?
                    && root.is_none_or(|wanted| wanted == held)
                {
                    doc.clear_mark(*node)?;
                    applied.record(ChangedEntity::Item(*node));
                }
            }
            Step::Rederived { node } => applied.record(ChangedEntity::Item(*node)),
        }
        if fail_after == Some(written + 1) {
            return Err(StoreError::Crdt("a step failed after writing".to_owned()));
        }
    }
    Ok(applied)
}

/// What writing a node did to the document.
enum Written {
    Created,
    Changed,
    Unchanged,
}

/// Makes the document hold `wanted` as a root node. A new project goes last among the roots.
fn put_project(doc: &mut WorkspaceDoc, wanted: &Node) -> Result<Written, StoreError> {
    if doc.get_node(wanted.id)?.is_none() {
        doc.create_node(wanted, None, Position::Last)?;
        return Ok(Written::Created);
    }
    Ok(if write_node(doc, wanted)? {
        Written::Changed
    } else {
        Written::Unchanged
    })
}

/// Makes the document hold the fields and the tombstone of `wanted`, which must exist, and says
/// whether that wrote anything. The node's place in the tree is not touched.
fn write_node(doc: &mut WorkspaceDoc, wanted: &Node) -> Result<bool, StoreError> {
    let current = doc
        .get_node(wanted.id)?
        .ok_or(StoreError::UnknownNode(wanted.id))?;
    if current == *wanted {
        return Ok(false);
    }
    let mut same_fields = current.clone();
    same_fields.tombstone = wanted.tombstone;
    if same_fields != *wanted {
        doc.put_node_fields(wanted)?;
    }
    if current.tombstone != wanted.tombstone {
        match &wanted.tombstone {
            Some(tombstone) => doc.set_tombstone(wanted.id, tombstone)?,
            None => doc.clear_tombstone(wanted.id)?,
        }
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use keel_domain::{NodeId, ViewId};

    use super::*;

    fn item(n: u8) -> ChangedEntity {
        let id: NodeId = format!("01900000-0000-7000-8000-0000000000{n:02x}")
            .parse()
            .unwrap();
        ChangedEntity::Item(id)
    }

    #[test]
    fn a_repeated_entity_is_recorded_once_in_the_order_it_first_changed() {
        let view: ViewId = "01900000-0000-7000-8000-0000000000a0".parse().unwrap();
        let mut applied = Applied::default();
        applied.record(item(2));
        applied.record(item(1));
        applied.record(item(2));
        applied.record_created(item(3));
        applied.record_created(item(3));
        applied.record(item(3));
        applied.record(ChangedEntity::View(view));
        applied.record_created(item(1));
        applied.record_created(item(4));

        assert_eq!(
            applied.entities,
            [
                item(2),
                item(1),
                item(3),
                ChangedEntity::View(view),
                item(4)
            ]
        );
        assert_eq!(applied.created, [item(3), item(1), item(4)]);
    }
}
