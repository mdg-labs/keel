//! Why a command, query or import failed.

use keel_domain::{
    AuthorContext, Client, CommandId, DependencyError, FieldError, FieldId, FieldType, FilterError,
    KeyError, NodeError, NodeId, NodeKind, OptionId, PersonError, PersonId, ProjectKey, RankError,
    ReadError, Sha256Hex, StatusId, ViewError, ViewId, WorkflowError, WorkflowId, WorkspaceError,
};
use keel_store::StoreError;
use serde::{Serialize, Serializer};
use std::fmt;

use crate::core::Executed;
use crate::event::{ChangedEntity, Version};

/// Why a command or an import is not valid. Nothing was written.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum ValidationError {
    #[error(transparent)]
    Workspace(#[from] WorkspaceError),
    #[error(transparent)]
    Person(#[from] PersonError),
    #[error(transparent)]
    Node(#[from] NodeError),
    #[error(transparent)]
    Key(#[from] KeyError),
    #[error(transparent)]
    Workflow(#[from] WorkflowError),
    #[error(transparent)]
    Field(#[from] FieldError),
    #[error(transparent)]
    Rank(#[from] RankError),
    #[error(transparent)]
    View(#[from] ViewError),
    /// The ends of a dependency break a rule of `keel_domain::check_ends`.
    #[error(transparent)]
    Dependency(#[from] DependencyError),
    /// A live dependency from `from` to `to` is there already.
    #[error("{from} already has a dependency to {to}")]
    DependencyExists { from: NodeId, to: NodeId },
    /// The dependency would close a cycle: `to` already waits, directly or through other items,
    /// for `from`.
    #[error("a dependency from {from} to {to} would close a cycle: {to} already leads to {from}")]
    DependencyCycle { from: NodeId, to: NodeId },
    /// An item query beyond the limits of the filter.
    #[error(transparent)]
    Filter(#[from] FilterError),
    /// The command runs as an author this handle does not write as. A peer belongs to one person
    /// and one client for its whole life, so another author needs a core opened as that author.
    #[error("the command runs as {given:?}, but this core writes as {expected:?}")]
    ForeignAuthor {
        expected: AuthorContext,
        given: AuthorContext,
    },
    /// `SYSTEM_PERSON` owns changes the system makes and is not managed by commands.
    #[error("the system person cannot be changed")]
    SystemPerson,
    /// An agent identity is a person of the `cli` or the `mcp` client.
    #[error("an agent identity runs as the cli or the mcp client, not {0:?}")]
    AgentClient(Client),
    /// The person of the agent identity this core runs as is deleted, so every command it runs
    /// is refused until the person is restored. Reads still work.
    #[error(
        "the agent identity {name:?} (person {person}) is deleted; restore the person to run commands as it again"
    )]
    AgentPersonDeleted { person: PersonId, name: String },
    /// The data folder holds no workspace.
    #[error("there is no workspace in {data_dir}")]
    NoWorkspace { data_dir: String },
    /// The data folder holds several workspaces and no text named one.
    #[error("the data folder holds several workspaces; name one by its ID or its name{candidates}")]
    WorkspaceNotChosen { candidates: Candidates },
    /// A text names no workspace while a workspace is read from an older snapshot, so it may be
    /// that one's name, given in what the older state lacks. `candidates` are the workspaces of
    /// the data folder, those first, each with what was passed over.
    #[error(
        "no workspace can be told to be {text:?}: a workspace that is read from an older snapshot may have been given that name in what is missing; name it by its ID{candidates}"
    )]
    WorkspaceNameUnknown {
        text: String,
        candidates: Candidates,
    },
    /// The folders hold one workspace more than once (a workspace folder that was copied), so
    /// none of them is chosen, whether by the workspace's ID, by a name or without a text.
    #[error(
        "workspace {workspace} is in more than one folder: {}; none of them is chosen, so move or remove the copies until one folder holds it",
        .folders.join(", ")
    )]
    WorkspaceCopied {
        workspace: String,
        folders: Vec<String>,
    },
    /// The chosen workspace cannot be read as one, so it is not opened. `available` are the
    /// workspaces of the data folder.
    #[error("workspace {workspace} cannot be opened: {problem}{available}")]
    WorkspaceUnreadable {
        workspace: String,
        problem: String,
        available: Candidates,
    },
    #[error("the key prefix {0} is already used by a project")]
    KeyPrefixTaken(ProjectKey),
    #[error("workflow {0} does not exist or is deleted")]
    UnknownWorkflow(WorkflowId),
    #[error("the workspace has no live workflow to give the project")]
    NoDefaultWorkflow,
    /// An edit of something that is deleted; it has to be restored first.
    #[error("{entity} {id} is deleted")]
    EntityDeleted { entity: &'static str, id: String },
    #[error("{entity} {id} is already deleted")]
    AlreadyDeleted { entity: &'static str, id: String },
    #[error("{entity} {id} is not deleted")]
    NotDeleted { entity: &'static str, id: String },
    /// An edit of an item whose ancestor is deleted: the item is hidden with it, and the
    /// ancestor has to be restored first.
    #[error("{id} is hidden: its ancestor {ancestor} is deleted")]
    AncestorDeleted { id: String, ancestor: NodeId },
    #[error("a {kind:?} cannot be placed under a {parent:?}")]
    ParentKind { kind: NodeKind, parent: NodeKind },
    #[error("moving {id} under {parent} would put it inside its own subtree")]
    MoveIntoOwnSubtree { id: NodeId, parent: NodeId },
    /// Items stay in the project they were created in: their key and status belong to it.
    #[error("{node} is not in the same project as {other}")]
    OtherProject { node: NodeId, other: NodeId },
    /// The sibling a position is relative to is not a child of the parent.
    #[error("{anchor} is not a child of {parent}")]
    NotASibling { anchor: NodeId, parent: NodeId },
    /// A reorder is relative to other items of the item's own project.
    #[error("{0} is not another item of the same project")]
    NotANeighbour(NodeId),
    #[error("field {0} is not enabled for the project")]
    FieldNotEnabled(FieldId),
    #[error("a {0:?} field has no options")]
    FieldHasNoOptions(FieldType),
    #[error("an option name is empty")]
    EmptyOptionName,
    /// A reorder is relative to other live options of the option's own field.
    #[error("{0} is not another live option of the same field")]
    OptionNotANeighbour(OptionId),
    /// A status that is deleted cannot take over the items of the status being deleted.
    #[error("the items of status {0} cannot move to the status being deleted")]
    MoveToDeletedStatus(StatusId),
    /// A view reorder is relative to other live views of the view's own scope.
    #[error("{0} is not another live view of the same scope")]
    ViewNotANeighbour(ViewId),
    /// A status reorder is relative to other live statuses of the status's own workflow.
    #[error("{0} is not another live status of the same workflow")]
    StatusNotANeighbour(StatusId),
    #[error("project {0} has no workflow")]
    ProjectWithoutWorkflow(NodeId),
    #[error("the project has used up its item numbers")]
    ItemNumbersExhausted,
    #[error("a batch holds no command")]
    EmptyBatch,
    #[error("a batch holds another batch")]
    NestedBatch,
    /// A text names no entity of the kind (see [`ResolveKind`]). `candidates` are the entities
    /// the text could have named in the place it was looked up in, none for an item.
    #[error("no {kind} matches {text:?}{candidates}")]
    NoMatch {
        kind: ResolveKind,
        text: String,
        candidates: Candidates,
    },
    /// A text names more than one entity of the kind, and none is picked. `candidates` are the
    /// entities it names.
    #[error("{kind} {text:?} is ambiguous{candidates}")]
    Ambiguous {
        kind: ResolveKind,
        text: String,
        candidates: Candidates,
    },
    /// Two keys of a map of custom values name one field, so one of the values would be dropped.
    #[error("the keys {first:?} and {second:?} both name field {field}")]
    RepeatedField {
        field: FieldId,
        first: String,
        second: String,
    },
    /// A backup is not written to the destination named: something is there that it was not
    /// told to replace, or the destination is inside the workspace folder.
    #[error("{0}")]
    BackupDestination(String),
    /// A file other than a backup is not written into the workspace folder, where it could
    /// replace one of the workspace's own (see `lies_in_workspace`). `written` is what was to
    /// be written.
    #[error("{destination} is inside the workspace folder; {written} is written outside it")]
    InsideWorkspace {
        destination: String,
        written: &'static str,
    },
    /// A file to restore is not a whole backup: it is damaged, was cut off, or is something
    /// else.
    #[error("{path} is not a backup Keel can use: {reason}")]
    BadBackup { path: String, reason: String },
    /// A file to restore was written by a newer Keel in a newer backup format.
    #[error("the backup has format version {found}; this Keel reads up to {supported}")]
    NewerBackup { found: u32, supported: u32 },
    /// A restore found the backup's workspace in the data folder already, in `folders`, and
    /// was not asked to set it aside.
    #[error("{}", keel_store::workspace_exists_message(.workspace, .name.as_deref(), .folders))]
    WorkspaceExists {
        workspace: String,
        name: Option<String>,
        folders: Vec<String>,
    },
    /// A restore was to set aside a workspace folder that a process has open, or that it
    /// cannot tell of whether one has.
    #[error("{folder} is not set aside: {reason}")]
    WorkspaceInUse { folder: String, reason: String },
    /// The name of an attachment is a file name: it is shown to people and offered when the
    /// content is saved.
    #[error("{0:?} is not an attachment's file name: it is empty or holds a path separator")]
    AttachmentName(String),
    /// A reference is only written to content the attachment store holds.
    #[error("the attachment store holds no content {0}")]
    BlobNotStored(Sha256Hex),
    #[error("the file is larger than the {limit} bytes an attachment can have")]
    AttachmentTooLarge { limit: u64 },
    /// A file to import cannot be read as a table at all: it is too large, has too many rows or
    /// columns, its header is not UTF-8, its quotes do not balance.
    #[error("the file cannot be imported: {0}")]
    ImportFile(String),
    /// An import plan that has problems was to be applied.
    #[error("the import has {0} problem(s), so nothing is imported")]
    ImportProblems(usize),
    /// The bytes handed to `import_updates` are damaged, are not an update or belong to another
    /// workspace.
    #[error("not an update of this workspace: {0}")]
    InvalidUpdates(String),
}

/// What kind of entity a text was resolved to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ResolveKind {
    Project,
    Item,
    Status,
    Workflow,
    Person,
    Field,
    Option,
    View,
    Workspace,
    Attachment,
}

impl fmt::Display for ResolveKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Project => "project",
            Self::Item => "item",
            Self::Status => "status",
            Self::Workflow => "workflow",
            Self::Person => "person",
            Self::Field => "field",
            Self::Option => "option",
            Self::View => "view",
            Self::Workspace => "workspace",
            Self::Attachment => "attachment",
        })
    }
}

/// The most candidates a [`ValidationError::NoMatch`] or [`ValidationError::Ambiguous`] lists.
pub const MAX_CANDIDATES: usize = 20;

/// An entity a text could have named: its ID and the name it is shown by.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub id: String,
    pub name: String,
}

/// The candidates of a resolution that found no single entity: the first [`MAX_CANDIDATES`] of
/// them, in the order the entities are listed in, and how many there are in all.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidates {
    pub shown: Vec<Candidate>,
    pub total: usize,
}

impl fmt::Display for Candidates {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.total == 0 {
            return Ok(());
        }
        write!(f, "; candidates ({} in all): ", self.total)?;
        for (at, candidate) in self.shown.iter().enumerate() {
            if at > 0 {
                f.write_str(", ")?;
            }
            write!(f, "{} {:?}", candidate.id, candidate.name)?;
        }
        if self.total > self.shown.len() {
            write!(f, ", and {} more", self.total - self.shown.len())?;
        }
        Ok(())
    }
}

/// Why a command, query or import failed.
///
/// A client receives it as `{ "kind": ..., "message": ... }`, with the fields of the kind that a
/// screen can act on (see `KeelErrorWire`): the error types of the domain nested in it are not
/// part of the wire form. Its TypeScript type is that wire form, exported under the name
/// `KeelError`.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
#[non_exhaustive]
pub enum KeelError {
    /// The command or input breaks a rule. The document and the logs are as they were.
    #[error("invalid: {0}")]
    Validation(#[from] ValidationError),
    #[error("{entity} {id} does not exist")]
    NotFound { entity: &'static str, id: String },
    /// The workspace was written by a newer Keel: it can be read, and nothing is written.
    #[error(
        "the document has schema version {doc_version}; this Keel supports up to {supported} and opens it read-only"
    )]
    ReadOnly { doc_version: u32, supported: u32 },
    /// An older build had the workspace open for writing when this one opened it with
    /// migrations pending: it can be read, and nothing is written. A client receives it as
    /// `read_only`, with a message that names the older process.
    #[error("{}", keel_store::older_writer_message(*.writer, *.supported))]
    OlderWriter {
        writer: Client,
        doc_version: u32,
        supported: u32,
    },
    /// The newest snapshot is damaged or of another workspace and the workspace was opened from an
    /// older one, so changes may be missing: it can be read, and nothing is written. The message
    /// names the files. Also for a running core whose folder no longer gives back the document
    /// it holds; the message then says why and how to save it. A client receives it as
    /// `read_only`.
    #[error("{message}")]
    DamagedSnapshot {
        message: String,
        doc_version: u32,
        supported: u32,
    },
    /// The workspace was to be migrated and the backup that comes first could not be written:
    /// nothing was migrated, and it was not opened. A client receives it as `storage`.
    #[error("{}", keel_store::migration_backup_message(*.from, .reason))]
    MigrationBackup { from: u32, reason: String },
    /// The command's input no longer fits the document, for example after a merge.
    #[error("conflict: {0}")]
    Conflict(String),
    /// Reading or writing the workspace failed. For a command, the workspace was read again and
    /// holds nothing of it: the failure came before the command's record reached the log, or the
    /// reopened document shows that it did not.
    #[error("storage: {0}")]
    Storage(String),
    /// A command failed after its commit was made, and the workspace read again holds that
    /// commit: the command was written, though the write did not report success (its flush may
    /// not have completed). `executed` is what the command did, as a successful call reports
    /// it, except that `change` names the commit by its first operation.
    #[error(
        "storage: {message}; the command {} was written to the log all the same, so do not repeat it: read the workspace to see its result",
        .executed.command_id
    )]
    Recovered {
        message: String,
        executed: Box<Executed>,
    },
    /// A command failed after its commit was made, and the core cannot say whether the log holds
    /// it: the workspace could not be read again (the core is closed then), or it holds changes
    /// that do not settle it either way. Whoever sees it reads the workspace before repeating the
    /// command.
    #[error(
        "storage: {0}; it is not known whether the command was written: read the workspace before repeating it (open it again first when it is closed)"
    )]
    OutcomeUnknown(String),
}

impl From<StoreError> for KeelError {
    fn from(err: StoreError) -> Self {
        match err {
            StoreError::ReadOnly {
                doc_version,
                supported,
            } => Self::ReadOnly {
                doc_version,
                supported,
            },
            StoreError::OlderWriter {
                writer,
                doc_version,
                supported,
            } => Self::OlderWriter {
                writer,
                doc_version,
                supported,
            },
            StoreError::DamagedSnapshot {
                message,
                doc_version,
                supported,
            } => Self::DamagedSnapshot {
                message,
                doc_version,
                supported,
            },
            StoreError::MigrationBackup { from, reason } => Self::MigrationBackup { from, reason },
            StoreError::BackupExists(_) | StoreError::BackupInsideWorkspace(_) => {
                ValidationError::BackupDestination(err.to_string()).into()
            }
            StoreError::BadBackup { path, reason } => {
                ValidationError::BadBackup { path, reason }.into()
            }
            StoreError::NewerBackup { found, supported } => {
                ValidationError::NewerBackup { found, supported }.into()
            }
            StoreError::WorkspaceExists {
                workspace,
                name,
                folders,
            } => ValidationError::WorkspaceExists {
                workspace,
                name,
                folders,
            }
            .into(),
            StoreError::WorkspaceInUse { folder, reason } => {
                ValidationError::WorkspaceInUse { folder, reason }.into()
            }
            StoreError::InvalidBlob(reason) | StoreError::ImportRejected(reason) => {
                ValidationError::InvalidUpdates(reason).into()
            }
            other => Self::Storage(other.to_string()),
        }
    }
}

impl From<ReadError> for KeelError {
    fn from(err: ReadError) -> Self {
        Self::Storage(err.to_string())
    }
}

/// A core error as a client receives it (the `KeelError` type of the bindings): its kind, the
/// message to show and the values a screen can act on.
#[derive(Serialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(tag = "kind", rename = "KeelError", rename_all = "snake_case")]
enum KeelErrorWire {
    /// The command or input breaks a rule. Nothing was written.
    Validation { message: String },
    /// The command names something that does not exist.
    NotFound {
        entity: String,
        id: String,
        message: String,
    },
    /// The workspace was written by a newer Keel, an older one has it open while it is still to
    /// be migrated, or its newest snapshot is damaged or of another workspace: it can be read and
    /// not changed. The message says which.
    ReadOnly {
        doc_version: u32,
        supported: u32,
        message: String,
    },
    /// The command no longer fits the document.
    Conflict { message: String },
    /// Reading or writing the workspace failed.
    Storage { message: String },
    /// A command failed after its commit was made, and the workspace read again holds it: the
    /// command was written, and `changed` is `true`. `command_id`, `version` and `created` are
    /// what a successful call would have reported.
    Recovered {
        message: String,
        changed: bool,
        command_id: CommandId,
        version: Version,
        created: Vec<ChangedEntity>,
    },
    /// A command failed after its commit was made, and it is not known whether the log holds it:
    /// read the workspace before repeating the command.
    OutcomeUnknown { message: String },
}

impl Serialize for KeelError {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let message = self.to_string();
        match self {
            Self::Validation(_) => KeelErrorWire::Validation { message },
            Self::NotFound { entity, id } => KeelErrorWire::NotFound {
                entity: (*entity).to_owned(),
                id: id.clone(),
                message,
            },
            Self::ReadOnly {
                doc_version,
                supported,
            }
            | Self::OlderWriter {
                doc_version,
                supported,
                ..
            }
            | Self::DamagedSnapshot {
                doc_version,
                supported,
                ..
            } => KeelErrorWire::ReadOnly {
                doc_version: *doc_version,
                supported: *supported,
                message,
            },
            Self::Conflict(_) => KeelErrorWire::Conflict { message },
            Self::Storage(_) | Self::MigrationBackup { .. } => KeelErrorWire::Storage { message },
            Self::Recovered { executed, .. } => KeelErrorWire::Recovered {
                message,
                changed: true,
                command_id: executed.command_id,
                version: executed.version.clone(),
                created: executed.created.clone(),
            },
            Self::OutcomeUnknown(_) => KeelErrorWire::OutcomeUnknown { message },
        }
        .serialize(serializer)
    }
}

#[cfg(feature = "specta")]
impl specta::Type for KeelError {
    fn definition(types: &mut specta::Types) -> specta::datatype::DataType {
        KeelErrorWire::definition(types)
    }
}
