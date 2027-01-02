//! The reads of the core: typed values a client builds, and what they return.

use std::collections::{BTreeSet, HashMap};

use keel_domain::{
    Dependency, DependencyState, FieldDef, FieldId, HistoryEntity, HistoryPage, ItemKey, ItemQuery,
    Marker, Node, NodeId, NodeKey, NodeKind, Page, PeerInfo, Person, SavedView, SearchQuery,
    StatusId, Timestamp, UnreadableDependency, UnreadableView, ViewId, ViewScope, Workflow,
    Workspace, WorkspaceRead, check_page, search_terms,
};
use keel_index::{
    Found, HistoryList, HistoryScope, Index, IndexError, ItemList, ItemRows, KeyLookup, Listing,
    MatchRange, history_in_document, query_items_in_document, search_items_in_document,
};
use keel_store::{StoreError, WorkspaceDoc};
use serde::{Deserialize, Serialize};

use crate::commands::{child_page, get_item, list_children, project_nodes, read_strictly};
use crate::error::{KeelError, ValidationError};
use crate::pipeline::DocSource;

/// A read. Every query family adds the variants it needs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(
    tag = "type",
    rename_all = "snake_case",
    deny_unknown_fields,
    remote = "Self"
)]
#[non_exhaustive]
pub enum Query {
    /// The workspace row.
    Workspace,
    /// The peers that wrote to the workspace, and the person and client behind each.
    Peers,
    /// The people of the workspace, in ID order; deleted ones only with `include_deleted` (an
    /// assignee that was deleted is resolved through it). ID order is not creation order: the
    /// person of an agent identity has a derived ID, which sorts before every generated one.
    ListPeople {
        #[serde(default)]
        include_deleted: bool,
    },
    /// The projects, in list order; deleted ones only with `include_deleted`.
    ListProjects {
        #[serde(default)]
        include_deleted: bool,
    },
    /// The workflows, oldest first (by creation time, then ID); deleted ones only with
    /// `include_deleted`. Each carries every status it ever had: the live ones in display order
    /// are `Workflow::live_statuses`.
    ListWorkflows {
        #[serde(default)]
        include_deleted: bool,
    },
    /// The custom fields; deleted ones only with `include_deleted`. Without `project`, every
    /// field, oldest first (by creation time, then ID). With `project`, only the fields enabled
    /// for that project, in the project's order: a deleted field is left out of them unless
    /// `include_deleted`, and a restored one is back in the same place. `GetProject` does not
    /// filter: its `enabled_fields` still lists a deleted field.
    ListFields {
        #[serde(default)]
        project: Option<NodeId>,
        #[serde(default)]
        include_deleted: bool,
    },
    /// One project, live or deleted: its key prefix and item counter stay readable after a
    /// delete.
    GetProject { id: NodeId },
    /// One epic, task or subtask with its description. A deleted item, and one that is shown
    /// nowhere (below a deleted project), is absent unless `include_deleted`; a project is
    /// never an item. `parent` is the node the item is shown under: its parent in the tree, or
    /// the nearest live ancestor when that parent is deleted; with `include_deleted` it is the
    /// parent in the tree. `unreadable_fields` names the fields whose stored value the core does
    /// not read for the field's current type.
    GetItem {
        id: NodeId,
        #[serde(default)]
        include_deleted: bool,
    },
    /// The item whose key, or one of whose earlier keys (`key_aliases`, kept when a merge made
    /// the keys of two items collide and the later one was renumbered, and when the prefix of the
    /// item's project changed), is `key`; the answer is
    /// [`QueryResult::Item`], with the detail `GetItem` gives.
    ///
    /// The text is read as an item key after its ASCII letters are upper-cased, so `keel-7` is
    /// `KEEL-7`; whatever else is not an item key (other characters, whitespace around it, a
    /// number with a sign, leading zeros or beyond `u32`, no number, a project prefix alone) is
    /// `None`, not an error. A project is never found.
    ///
    /// The candidates are chosen first: without `include_deleted`, only live items that are shown
    /// somewhere (the rule of `GetItem`), so a deleted item, or one below a deleted project, never
    /// hides a live item that has the key as an alias. Among the candidates, an item whose
    /// current key it is comes before one that has it as an alias, and ties (a key two items
    /// share, after a merge and before the repair, or an alias two items hold) go to the earlier
    /// by creation time, then ID. After a repair that renumbered an item, its old key is the
    /// keeper's current key and its own alias, so it resolves to the keeper, and to the
    /// renumbered item only when the keeper is not a candidate (deleted, without
    /// `include_deleted`). Answered from the index when it is current and from the document
    /// otherwise, with the same result.
    ItemByKey {
        key: String,
        #[serde(default)]
        include_deleted: bool,
    },
    /// The children of a project or item. With `include_deleted` they are the tree's children in
    /// sibling order, deleted ones included. Without it a project or item that is deleted or
    /// shown nowhere has none, and every other has the live nodes shown under it: its live
    /// children in sibling order, then the live nodes below its deleted children, whatever their
    /// kind (a task that was moved under an epic deleted at the same time is listed under the
    /// project, and a subtask below a deleted task under the epic), by rank and then ID. The
    /// answer is [`QueryResult::Items`] with every child on one page, `total` their number, and
    /// `parent` as the `shown_parent` of every row.
    ListChildren {
        parent: NodeId,
        #[serde(default)]
        include_deleted: bool,
    },
    /// One page of the nodes (projects, epics, tasks and subtasks) that match a filter, in the
    /// order the query's sort gives, followed by `rank` and ID so that the order is total. The
    /// filter, the sort and the paging are documented on [`ItemQuery`]; the answer is
    /// [`QueryResult::Items`], an [`ItemPage`] whose rows carry what they are shown by and whose
    /// `total` counts every match, the other pages included (a page past the last is empty with
    /// the same total). A query beyond the limits there is refused with
    /// [`ValidationError::Filter`].
    ///
    /// Deleted nodes are not candidates unless `include_deleted`, and neither are the nodes
    /// below a deleted project. A live node below a deleted node stays a candidate whatever its
    /// kind and is the child of its nearest live ancestor for [`Predicate::Parent`], wherever the
    /// tree keeps it: a task moved under an epic that was deleted concurrently is listed under
    /// the project, a subtask below a deleted task under the epic (as a misplaced node, see
    /// `Query::Markers`), and restoring the deleted node puts them under it again
    /// (ARCHITECTURE.md section 4.1). `ListChildren`, `GetItem`, `Search` and the
    /// commands follow the same rule, so no query lists a node that another refuses.
    ///
    /// Every page is its own query against the document as it is then: pages of a query are
    /// consistent with each other only while the document does not change, and a change in
    /// between can move a node to the other side of a page boundary (shown twice or not at
    /// all).
    Items(ItemQuery),
    /// One page of the history of one entity (a workspace, person, workflow, custom field,
    /// project or item), newest first: what each commit that changed it did, by whom, through
    /// which client and command, field by field with old and new values. The order is the
    /// commit time the writer recorded (`ts`), then the commit's Lamport time, then its peer and
    /// counter, then the entity, so it is total and the same on every replica. A page size of 0
    /// or above [`MAX_PAGE_LIMIT`](keel_domain::MAX_PAGE_LIMIT) is refused with
    /// [`ValidationError::Filter`]. An entity the workspace has no history of (one that never
    /// existed included) has an empty page with a total of 0. The answer is
    /// [`QueryResult::History`]. Every page is its own query: a command in between can move
    /// an entry across a page boundary.
    History {
        entity: HistoryEntity,
        #[serde(default)]
        page: Page,
    },
    /// One page of the history of the whole workspace, newest first, in the order of
    /// [`Query::History`]. With `since`, only the entries whose `ts` is at or after it
    /// (inclusive); `ts` is the clock of the machine that wrote the commit, which another
    /// replica's clock can disagree with, so the cut is by each writer's own clock. Refusals and
    /// the answer are those of [`Query::History`].
    Activity {
        #[serde(default)]
        since: Option<Timestamp>,
        #[serde(default)]
        page: Page,
    },
    /// One page of the nodes (projects, epics, tasks and subtasks) whose title or description
    /// holds the words of a search text, best match first, then by `rank`, then by ID. How the
    /// text is read (every term must be found, a term matches the start of a word, case and
    /// the accents of Latin letters do not matter, nothing in it is a query syntax), the filter
    /// and the limits are
    /// documented on [`SearchQuery`]; the answer is [`QueryResult::Items`], each row with
    /// [`ItemRow::search`] saying where the text matched it. A text with no term
    /// has an empty page. A text or a query beyond the limits is refused with
    /// [`ValidationError::Filter`].
    ///
    /// Deleted nodes, and nodes below a deleted one, are not candidates unless
    /// `include_deleted`, as for [`Query::Items`], and the filter's read-time rules (the status
    /// an item is shown with, custom values of an outdated type reading as empty) apply to the
    /// matches as they do there. A `Deleted` predicate in the filter only picks among the
    /// candidates: it does not make deleted nodes candidates. Every page is its own query
    /// against the document as it is then: pages are consistent with each other only while the
    /// document does not change, and a change in between can move a node to the other side of
    /// a page boundary (shown twice or not at all), or change the scores that order the nodes.
    Search(SearchQuery),
    /// The saved views of one scope, ordered by `rank` and then by ID; deleted ones only with
    /// `include_deleted`. Without `scope` they are the views of the whole workspace
    /// ([`ViewScope::Workspace`]); with `scope` set to a project, the views of that project only
    /// (the workspace's views are not among them, and neither is a view of another project). The
    /// project is not looked up: a project that does not exist, or was deleted, has the views
    /// that name it. A view that cannot be read is not in `views` but in `unreadable`, in every
    /// answer, whatever the scope and `include_deleted` (its scope is not known); one stored
    /// under a key that is not a view ID is in neither, only in `Core::unreadable_rows`. The
    /// views are read from the document and returned as stored: a view whose filter, sort,
    /// grouping or columns name a deleted or missing field, status, person or project is listed
    /// unchanged, and a read writes nothing. The answer is [`QueryResult::Views`].
    ListViews {
        #[serde(default)]
        scope: Option<NodeId>,
        #[serde(default)]
        include_deleted: bool,
    },
    /// One saved view, live or deleted, as stored (see [`Query::ListViews`]); the answer is
    /// [`QueryResult::View`], `None` for an ID no view has. A view that exists but cannot be read
    /// is an error, not `None`.
    GetView { id: ViewId },
    /// The finish-to-start dependencies of one project, oldest first (by creation time, then
    /// ID), each with its two ends and the [`DependencyState`] their dates give it. The answer
    /// is [`QueryResult::Dependencies`]. Read from the document, never from the index, and a
    /// read writes nothing. The rules are those of reading, applied to what is stored:
    ///
    /// - A dependency belongs to the project its ends are in, and is listed for no other. A row
    ///   whose ends are in two projects (an item was moved after it was written) belongs to
    ///   neither.
    /// - A deleted dependency is left out unless `include_deleted`.
    /// - A dependency with an end that is deleted, shown nowhere (below a deleted project) or
    ///   not an item (a project, or a node the document does not hold) is left out unless
    ///   `include_deleted`: it is hidden and not removed, so restoring the item brings the
    ///   dependency back with no write. With `include_deleted` the end that is not an item has
    ///   no node on its row, and the state is [`Unscheduled`](DependencyState::Unscheduled).
    /// - Of two live rows for one pair of ends (two replicas added the dependency concurrently),
    ///   the earlier by `(created_at, id)` is listed and the other is not, whatever
    ///   `include_deleted` says. A deleted row for the pair does not hide a live one.
    /// - A row that cannot be read is not in `dependencies` but in `unreadable`, in every
    ///   answer, whatever the project and `include_deleted` (its ends are not known); one stored
    ///   under a key that is not a dependency ID is in neither, only in `Core::unreadable_rows`.
    ListDependencies {
        project: NodeId,
        #[serde(default)]
        include_deleted: bool,
    },
    /// The markers of the states merge normalization tolerates (see the
    /// [`normalize`](crate::normalize) module): a node whose kind does not fit the node it is
    /// shown under (its parent, or the nearest live ancestor when the parent is deleted), a
    /// project whose key prefix an earlier live project has, an item without a value for a
    /// required field, a status or a field whose name an earlier live one has, a workflow
    /// without a live `todo` or `done` status, and a dependency that lies on a cycle. With
    /// `nodes` they are those of the nodes named, in that order (the nodes of the page of items
    /// a client shows): that reads each node, its ancestors up to its project, every field
    /// definition and, when a project is named, the root nodes of the tree, and no other node
    /// and no workflow, so the cost follows the list, its nodes' depth and the number of
    /// projects, not the size of the workspace. The markers on statuses, fields, workflows and
    /// dependencies belong to no node, so they are in the answer only without `nodes`, which
    /// reads the whole document. At most [`MAX_PAGE_LIMIT`](keel_domain::MAX_PAGE_LIMIT) nodes
    /// can be named; more are refused with [`ValidationError::Filter`]. The markers are read
    /// from the document on every call, never from the index, so they are the same with and
    /// without a usable index. The answer is [`QueryResult::Markers`].
    Markers {
        #[serde(default)]
        nodes: Option<Vec<NodeId>>,
    },
}

// The derive generates inherent `serialize` and `deserialize` functions (`remote = "Self"`); the
// trait impls below add the check of `read_strictly` (an unknown field at any depth, and in the
// unit variants `Workspace` and `Peers`) to the second.
impl Serialize for Query {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        Self::serialize(self, serializer)
    }
}

impl<'de> Deserialize<'de> for Query {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        read_strictly(deserializer, |value| Self::deserialize(value))
    }
}

/// An item with the parts that are not on its node row. Two details are equal when they show the
/// same item: `version` names the state a read was made at, not the item, and is left out.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct ItemDetail {
    /// The node as stored: `node.status` is the status the document holds, which may be one that
    /// was deleted or belongs to another workflow.
    pub node: Node,
    /// The node the item is shown under (see [`Query::GetItem`]): its parent in the tree, or the
    /// nearest live ancestor when that parent is deleted, and with `include_deleted` its parent
    /// in the tree.
    pub parent: NodeId,
    /// The status the item is shown with, as on [`ItemRow::shown_status`].
    pub shown_status: Option<StatusId>,
    /// The project the item is in.
    pub project: NodeId,
    /// The Markdown description, empty when none was written.
    pub description: String,
    /// The fields the item holds a stored value for that the core does not read for the field's
    /// current type (`read_value` is `Invalid`: written as another type, not well formed, a URL
    /// that is not absolute `http` or `https`, an option the field never had), in field ID order.
    /// Such a value reads as empty and stays in the document. A field with no stored value, or
    /// `null`, is not listed, and neither is a stored value of a field the document has no
    /// definition for.
    pub unreadable_fields: Vec<FieldId>,
    /// The document version this answer was read at, in the form `Executed::version` and the
    /// version of a change event are sent in. A client compares it for equality with those to
    /// tell whether the answer is the state a change left behind; it does not read it. It names
    /// the whole document, so another item's change moves it too.
    pub version: String,
}

impl PartialEq for ItemDetail {
    fn eq(&self, other: &Self) -> bool {
        let Self {
            node,
            parent,
            shown_status,
            project,
            description,
            unreadable_fields,
            version: _,
        } = self;
        *node == other.node
            && *parent == other.parent
            && *shown_status == other.shown_status
            && *project == other.project
            && *description == other.description
            && *unreadable_fields == other.unreadable_fields
    }
}

/// A node of a listing with the facts a client shows it by, so that it applies no rule of its
/// own.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct ItemRow {
    /// The node as stored: `node.status` is the status the document holds, which may be one that
    /// was deleted or belongs to another workflow.
    pub node: Node,
    /// The status the node is shown with, and the one a filter on a status selects it by: its
    /// stored status when that is a live status of its project's workflow (or the document holds
    /// no workflow for the project); otherwise the workflow's first live status of the category the stored one has
    /// where it lives, else the workflow's first live `todo` status
    /// ([`fallback_status_among`](keel_domain::fallback_status_among)). `None` for a node with no
    /// stored status (a project) and when the workflow has no live `todo` status to fall back to,
    /// which workflow validation refuses.
    pub shown_status: Option<StatusId>,
    /// The node the row is shown under: its parent in the tree, or the nearest live ancestor
    /// when that parent is deleted (ARCHITECTURE.md section 4.1), and with `include_deleted` its
    /// parent in the tree. `None` for a project.
    pub shown_parent: Option<NodeId>,
    /// The project at the root of the node's tree; a project's own ID for a project.
    pub project: NodeId,
    /// Where a [`Query::Search`] matched the node; absent on the rows of every other query.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub search: Option<SearchMatch>,
}

/// A stretch of a text, `start` inclusive and `end` exclusive, in UTF-16 code units of that text:
/// the unit a JavaScript string is indexed by, so `text.slice(start, end)` is the stretch. It is
/// neither a byte offset nor a count of characters: a character outside the Basic Multilingual
/// Plane (most emoji) counts as two.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct TextRange {
    pub start: u32,
    pub end: u32,
}

/// Where a [`Query::Search`] matched a node, as the full-text index matched it: the words of the
/// title and of the description it found, by the rules of the search (case and the accents of
/// Latin letters folded, `foo-bar` found as the two words it is, and a word that the last word of
/// the text is the start of marked whole). Read from the index when the search runs; nothing of
/// it is stored.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct SearchMatch {
    /// The stretches of `node.title` the search matched, in order and apart from each other;
    /// empty when the match is in the description only.
    pub title: Vec<TextRange>,
    /// The description around its first match, `None` when the search did not match it.
    pub excerpt: Option<SearchExcerpt>,
}

/// A part of a description around the first stretch a search matched there.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct SearchExcerpt {
    /// The part of the description as it is stored, line breaks included, at most about 140
    /// UTF-16 code units unless the first match is longer.
    pub text: String,
    /// The stretches of `text` the search matched, in order and apart from each other.
    pub ranges: Vec<TextRange>,
    /// Whether the description goes on before `text`.
    pub cut_before: bool,
    /// Whether the description goes on after `text`.
    pub cut_after: bool,
}

impl From<MatchRange> for TextRange {
    fn from(range: MatchRange) -> Self {
        Self {
            start: range.start,
            end: range.end,
        }
    }
}

impl From<&Found> for SearchMatch {
    fn from(found: &Found) -> Self {
        let ranges = |ranges: &[MatchRange]| ranges.iter().map(|r| TextRange::from(*r)).collect();
        Self {
            title: ranges(&found.title),
            excerpt: found.excerpt.as_ref().map(|excerpt| SearchExcerpt {
                text: excerpt.text.clone(),
                ranges: ranges(&excerpt.ranges),
                cut_before: excerpt.cut_before,
                cut_after: excerpt.cut_after,
            }),
        }
    }
}

/// One page of a listing: the rows asked for, and how many nodes the listing holds in all.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct ItemPage {
    /// The rows of the page, in the order of the query.
    pub rows: Vec<ItemRow>,
    /// How many nodes the query matches, the other pages included: the same on every page of a
    /// query, and the rows of a page past the last are empty with this total.
    #[cfg_attr(
        feature = "specta",
        specta(type = keel_domain::wire::FiniteNumber)
    )]
    pub total: u64,
}

/// The saved views [`Query::ListViews`] answers with.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct ViewList {
    /// The views asked for, by `rank`, then ID.
    pub views: Vec<SavedView>,
    /// The views stored under a view ID that could not be read, by ID, whatever was asked for.
    pub unreadable: Vec<UnreadableView>,
}

/// One dependency of [`Query::ListDependencies`] with what is read of its ends.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct DependencyRow {
    pub dependency: Dependency,
    /// The item the dependency starts from (`dependency.from`) as stored; `None` when that is
    /// not an item the document holds (see [`Query::ListDependencies`]).
    pub predecessor: Option<Node>,
    /// The item that waits (`dependency.to`) as stored; `None` when it is not an item the
    /// document holds.
    pub successor: Option<Node>,
    /// Whether the dates of the two items keep the dependency.
    pub state: DependencyState,
}

/// The dependencies [`Query::ListDependencies`] answers with.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct DependencyList {
    /// The dependencies asked for, by creation time, then ID.
    pub dependencies: Vec<DependencyRow>,
    /// The dependencies stored under a dependency ID that could not be read, by ID, whatever
    /// was asked for.
    pub unreadable: Vec<UnreadableDependency>,
}

/// What a [`Query`] returns.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(tag = "type", content = "value", rename_all = "snake_case")]
#[non_exhaustive]
pub enum QueryResult {
    /// `None` before the workspace was named.
    Workspace(Option<Workspace>),
    Peers(Vec<PeerInfo>),
    People(Vec<Person>),
    Workflows(Vec<Workflow>),
    Fields(Vec<FieldDef>),
    Projects(Vec<Node>),
    /// `None` when there is no project with that ID.
    Project(Option<Box<Node>>),
    /// `None` when there is no such item, or it is hidden.
    Item(Option<Box<ItemDetail>>),
    /// The page [`Query::Items`], [`Query::Search`] and [`Query::ListChildren`] ask for.
    Items(ItemPage),
    /// The page [`Query::History`] and [`Query::Activity`] ask for.
    History(HistoryPage),
    /// The markers [`Query::Markers`] asks for, in a fixed order.
    Markers(Vec<Marker>),
    /// The views [`Query::ListViews`] asks for.
    Views(ViewList),
    /// `None` when there is no view with that ID.
    View(Option<Box<SavedView>>),
    /// The dependencies [`Query::ListDependencies`] asks for.
    Dependencies(DependencyList),
}

/// Answers `query` from the document, and from `index` for `Items`, `Search`, `ItemByKey`,
/// `ListProjects`, `ListChildren` without `include_deleted`, `History` and `Activity`. `index` is
/// the index with the document version it should record. When the index cannot answer for
/// exactly that version (another version in the file, a read that fails, a node the document
/// lacks, no index at all), `ListChildren`, `ListProjects` and `ItemByKey` are answered from the
/// document directly, `Items` and `Search` by the same query on a temporary index built from the
/// document in memory, and
/// `History` and `Activity` by the same read on a temporary index of its people and history. Every
/// other query, and `ListChildren` with `include_deleted`, reads the document.
pub(crate) fn run(
    doc: &WorkspaceDoc,
    index: Option<(&Index, &[u8])>,
    query: &Query,
) -> Result<QueryResult, KeelError> {
    Ok(match query {
        Query::Workspace => QueryResult::Workspace(doc.workspace()?),
        Query::Peers => QueryResult::Peers(doc.peers()?),
        Query::ListPeople { include_deleted } => QueryResult::People(
            doc.people()?
                .into_iter()
                .filter(|person| *include_deleted || person.is_live())
                .collect(),
        ),
        Query::ListWorkflows { include_deleted } => {
            let mut workflows: Vec<Workflow> = doc
                .workflows()?
                .into_iter()
                .filter(|workflow| *include_deleted || workflow.is_live())
                .collect();
            workflows.sort_by_key(|workflow| (workflow.audit.created_at, workflow.id));
            QueryResult::Workflows(workflows)
        }
        Query::ListFields {
            project,
            include_deleted,
        } => QueryResult::Fields(list_fields(doc, *project, *include_deleted)?),
        Query::ListProjects { include_deleted } => {
            let indexed = index.and_then(|(index, version)| {
                projects_from_index(doc, index, version, *include_deleted)
            });
            QueryResult::Projects(match indexed {
                Some(projects) => projects,
                None => project_nodes(doc)?
                    .into_iter()
                    .filter(|project| *include_deleted || project.is_live())
                    .collect(),
            })
        }
        Query::GetProject { id } => QueryResult::Project(
            doc.get_node(*id)?
                .filter(|node| node.kind == NodeKind::Project)
                .map(Box::new),
        ),
        Query::GetItem {
            id,
            include_deleted,
        } => QueryResult::Item(get_item(doc, *id, *include_deleted)?.map(Box::new)),
        Query::ItemByKey {
            key,
            include_deleted,
        } => QueryResult::Item(item_by_key(doc, index, key, *include_deleted)?.map(Box::new)),
        Query::ListChildren {
            parent,
            include_deleted,
        } => {
            let indexed = match index {
                Some((index, version)) if !*include_deleted => {
                    children_from_index(doc, index, version, *parent)
                }
                _ => None,
            };
            let children = match indexed {
                Some(children) => children,
                None => list_children(doc, *parent, *include_deleted)?,
            };
            QueryResult::Items(child_page(doc, *parent, children)?)
        }
        Query::Items(items) => QueryResult::Items(items_page(doc, index, items)?),
        Query::Search(search) => QueryResult::Items(search_page(doc, index, search)?),
        Query::ListViews {
            scope,
            include_deleted,
        } => QueryResult::Views(list_views(doc, *scope, *include_deleted)?),
        Query::GetView { id } => QueryResult::View(doc.get_view(*id)?.map(Box::new)),
        Query::ListDependencies {
            project,
            include_deleted,
        } => QueryResult::Dependencies(list_dependencies(doc, *project, *include_deleted)?),
        Query::Markers { nodes } => {
            QueryResult::Markers(crate::normalize::read_markers(doc, nodes.as_deref())?)
        }
        Query::History { entity, page } => QueryResult::History(history_page(
            doc,
            index,
            &HistoryScope::Entity(*entity),
            *page,
        )?),
        Query::Activity { since, page } => QueryResult::History(history_page(
            doc,
            index,
            &HistoryScope::Activity { since: *since },
            *page,
        )?),
    })
}

/// The views of one scope in the order [`Query::ListViews`] documents.
fn list_views(
    doc: &WorkspaceDoc,
    scope: Option<NodeId>,
    include_deleted: bool,
) -> Result<ViewList, KeelError> {
    let wanted = scope.map_or(ViewScope::Workspace, |project| ViewScope::Project {
        project,
    });
    let stored = doc.views()?;
    let mut views: Vec<SavedView> = stored
        .views
        .into_iter()
        .filter(|view| view.scope == wanted && (include_deleted || view.is_live()))
        .collect();
    views.sort_by(|a, b| a.rank.cmp(&b.rank).then_with(|| a.id.cmp(&b.id)));
    Ok(ViewList {
        views,
        unreadable: stored.unreadable,
    })
}

/// The dependencies of one project in the order and by the rules [`Query::ListDependencies`]
/// documents.
fn list_dependencies(
    doc: &WorkspaceDoc,
    project: NodeId,
    include_deleted: bool,
) -> Result<DependencyList, KeelError> {
    let stored = doc.dependencies()?;
    let mut rows = stored.dependencies;
    rows.sort_by_key(|row| (row.created_at, row.id));
    // The ends are read once each, as `GetItem` reads them, so that the rule for what is shown
    // is that query's.
    let mut ends: HashMap<NodeId, Option<ItemDetail>> = HashMap::new();
    let mut end_of = |id: NodeId| -> Result<Option<ItemDetail>, KeelError> {
        if let Some(known) = ends.get(&id) {
            return Ok(known.clone());
        }
        let found = get_item(doc, id, include_deleted)?;
        ends.insert(id, found.clone());
        Ok(found)
    };
    let mut listed_pairs = BTreeSet::new();
    let mut dependencies = Vec::new();
    for dependency in rows {
        if dependency.is_live() && !listed_pairs.insert((dependency.from, dependency.to)) {
            continue;
        }
        if !include_deleted && !dependency.is_live() {
            continue;
        }
        let predecessor = end_of(dependency.from)?;
        let successor = end_of(dependency.to)?;
        let in_projects: Vec<NodeId> = [&predecessor, &successor]
            .into_iter()
            .flatten()
            .map(|end| end.project)
            .collect();
        let hidden = !include_deleted && (predecessor.is_none() || successor.is_none());
        if hidden || in_projects.is_empty() || in_projects.iter().any(|end| *end != project) {
            continue;
        }
        let state = DependencyState::of(
            dependency.kind,
            predecessor.as_ref().and_then(|end| end.node.due_date),
            successor.as_ref().and_then(|end| end.node.start_date),
        );
        dependencies.push(DependencyRow {
            dependency,
            predecessor: predecessor.map(|end| end.node),
            successor: successor.map(|end| end.node),
            state,
        });
    }
    Ok(DependencyList {
        dependencies,
        unreadable: stored.unreadable,
    })
}

/// The item `text` names (see [`Query::ItemByKey`]). The index answers when it records exactly
/// `version`; otherwise (another version in the file, a read that fails, a node the document
/// lacks, no index at all) the document does, by a read of every node.
fn item_by_key(
    doc: &WorkspaceDoc,
    index: Option<(&Index, &[u8])>,
    text: &str,
    include_deleted: bool,
) -> Result<Option<ItemDetail>, KeelError> {
    let Ok(key) = text.to_ascii_uppercase().parse::<ItemKey>() else {
        return Ok(None);
    };
    if let Some((index, version)) = index
        && let Ok(lookup) = index.item_by_key(&key, include_deleted, version)
    {
        match lookup {
            KeyLookup::NotFound => return Ok(None),
            // The index and the document apply one rule, so `get_item` hides what the index
            // found only when the file is inconsistent with the document; the document then
            // ranks the candidates itself instead of taking the next one the index would give.
            KeyLookup::Found(id) => {
                if let Some(detail) = get_item(doc, id, include_deleted)? {
                    return Ok(Some(detail));
                }
            }
            KeyLookup::OtherVersion => {}
        }
    }
    item_by_key_in_document(doc, &key, include_deleted)
}

/// [`item_by_key`] from the nodes of the document alone, ranked as the index ranks them.
fn item_by_key_in_document(
    doc: &WorkspaceDoc,
    key: &ItemKey,
    include_deleted: bool,
) -> Result<Option<ItemDetail>, KeelError> {
    let current = NodeKey::Item(key.clone());
    let mut held = Vec::new();
    for entry in DocSource(doc).nodes()? {
        let node = entry.node;
        if node.kind == NodeKind::Project {
            continue;
        }
        let held_as = if node.key == current {
            0
        } else if node.key_aliases.contains(key) {
            1
        } else {
            continue;
        };
        held.push((held_as, node.audit.created_at, node.id));
    }
    held.sort();
    for (_, _, id) in held {
        if let Some(detail) = get_item(doc, id, include_deleted)? {
            return Ok(Some(detail));
        }
    }
    Ok(None)
}

/// The nodes with these IDs, read from the document; `None` when it lacks one of them.
fn nodes_by_id(doc: &WorkspaceDoc, ids: &[NodeId]) -> Result<Option<Vec<Node>>, StoreError> {
    ids.iter().map(|id| doc.get_node(*id)).collect()
}

/// The projects as the index has them at `version`, read from the document. `None` when the
/// index cannot say (another version in the file, a read that fails, a project the document
/// lacks), so that the document answers.
fn projects_from_index(
    doc: &WorkspaceDoc,
    index: &Index,
    version: &[u8],
    include_deleted: bool,
) -> Option<Vec<Node>> {
    let Ok(Listing::Children(ids)) = index.root_projects(include_deleted, version) else {
        return None;
    };
    nodes_by_id(doc, &ids).ok().flatten()
}

/// The page `items` asks for. The index answers when it records exactly `version`; otherwise
/// (another version in the file, a read that fails, a node the document lacks, no index at all)
/// the same query runs on an index built from the document in memory, so that the answer is the
/// document's in every case.
///
/// # Errors
///
/// [`ValidationError::Filter`] (inside [`KeelError::Validation`]) for a query beyond the limits
/// of the filter. [`KeelError::Storage`] when the document cannot be read, when the temporary
/// index fails (a SQLite error or a failed read of the document), or when the document lacks a
/// node that index lists.
fn items_page(
    doc: &WorkspaceDoc,
    index: Option<(&Index, &[u8])>,
    items: &ItemQuery,
) -> Result<ItemPage, KeelError> {
    items.validate().map_err(ValidationError::from)?;
    let indexed = index.and_then(|(index, version)| {
        let Ok(ItemList::Items(found)) = index.query_items(items, version) else {
            return None;
        };
        page_of(doc, &found).ok().flatten()
    });
    if let Some(page) = indexed {
        return Ok(page);
    }
    let found = query_items_in_document(&DocSource(doc), items).map_err(|err| match err {
        IndexError::Query(refused) => ValidationError::from(refused).into(),
        other => KeelError::Storage(other.to_string()),
    })?;
    own_page(doc, &found)
}

/// The rows the index found, with their nodes read from the document. `None` when the document
/// lacks one of the nodes.
fn page_of(doc: &WorkspaceDoc, found: &ItemRows) -> Result<Option<ItemPage>, StoreError> {
    let mut rows = Vec::with_capacity(found.rows.len());
    for facts in &found.rows {
        let Some(node) = doc.get_node(facts.id)? else {
            return Ok(None);
        };
        rows.push(ItemRow {
            node,
            shown_status: facts.shown_status,
            shown_parent: facts.shown_parent,
            project: facts.project,
            search: facts.found.as_ref().map(SearchMatch::from),
        });
    }
    Ok(Some(ItemPage {
        rows,
        total: found.total,
    }))
}

/// [`page_of`] for rows an index built from the document itself found: a node the document lacks
/// is an error.
fn own_page(doc: &WorkspaceDoc, found: &ItemRows) -> Result<ItemPage, KeelError> {
    page_of(doc, found)?.ok_or_else(|| {
        KeelError::Storage("the document lacks a node its own index lists".to_owned())
    })
}

/// The page `search` asks for. The index answers when it records exactly `version`; otherwise
/// (another version in the file, a read that fails, a node the document lacks, no index at all)
/// the same search runs on an index built from the document in memory, which reads the whole
/// document and tokenizes every title and description, so that the answer is the document's in
/// every case. A text with no term is answered with an empty page (and a total of 0) without
/// either.
///
/// # Errors
///
/// [`ValidationError::Filter`] (inside [`KeelError::Validation`]) for a text or a query beyond
/// the limits. [`KeelError::Storage`] when the document cannot be read, when the temporary index
/// fails (a SQLite error or a failed read of the document), or when the document lacks a node
/// that index lists. A search of the index file that fails is not an error by itself: the
/// temporary index answers instead, and its failure, if it fails too, is the error.
fn search_page(
    doc: &WorkspaceDoc,
    index: Option<(&Index, &[u8])>,
    search: &SearchQuery,
) -> Result<ItemPage, KeelError> {
    search.validate().map_err(ValidationError::from)?;
    if search_terms(&search.text).next().is_none() {
        return Ok(ItemPage {
            rows: Vec::new(),
            total: 0,
        });
    }
    let indexed = index.and_then(|(index, version)| {
        let Ok(ItemList::Items(found)) = index.search_items(search, version) else {
            return None;
        };
        page_of(doc, &found).ok().flatten()
    });
    if let Some(page) = indexed {
        return Ok(page);
    }
    let found = search_items_in_document(&DocSource(doc), search).map_err(|err| match err {
        IndexError::Query(refused) => ValidationError::from(refused).into(),
        other => KeelError::Storage(other.to_string()),
    })?;
    own_page(doc, &found)
}

/// The page of history `scope` selects. The index answers when it records exactly `version`;
/// otherwise (another version in the file, a read that fails, no index at all) the same read runs
/// on an index of the document's people and history built in memory, which walks the whole
/// change log, so that the answer is the document's in every case.
///
/// # Errors
///
/// [`ValidationError::Filter`] (inside [`KeelError::Validation`]) for a page size of 0 or above
/// the limit, [`KeelError::Storage`] when the temporary index fails (SQLite) or the document cannot
/// be read at all (writes pending, no workspace ID). A change log that cannot be described is not
/// an error: it shows as `HistoryEntity::Unplaced` entries.
fn history_page(
    doc: &WorkspaceDoc,
    index: Option<(&Index, &[u8])>,
    scope: &HistoryScope,
    page: Page,
) -> Result<HistoryPage, KeelError> {
    check_page(&page).map_err(ValidationError::from)?;
    if let Some((index, version)) = index
        && let Ok(HistoryList::Page(found)) = index.query_history(scope, page, version)
    {
        return Ok(found);
    }
    history_in_document(&DocSource(doc), scope, page).map_err(|err| match err {
        IndexError::Query(refused) => ValidationError::from(refused).into(),
        other => KeelError::Storage(other.to_string()),
    })
}

/// The default listing of the children of `parent` as the index has it at `version`: which nodes
/// are shown, and in which order, comes from the index; the nodes themselves are read from the
/// document. `None` when the index cannot say, so that the document answers (and gives the
/// not-found error for a node that does not exist): the file records another version, it does
/// not hold `parent`, its read failed, or it lists a node the document lacks.
fn children_from_index(
    doc: &WorkspaceDoc,
    index: &Index,
    version: &[u8],
    parent: NodeId,
) -> Option<Vec<Node>> {
    let Ok(Listing::Children(ids)) = index.visible_children(parent, version) else {
        return None;
    };
    ids.into_iter()
        .map(|id| doc.get_node(id).ok().flatten())
        .collect()
}

fn list_fields(
    doc: &WorkspaceDoc,
    project: Option<NodeId>,
    include_deleted: bool,
) -> Result<Vec<FieldDef>, KeelError> {
    let all = doc.fields()?;
    let mut fields: Vec<FieldDef> = match project {
        None => all,
        Some(id) => {
            let project = doc
                .get_node(id)?
                .filter(|node| node.kind == NodeKind::Project)
                .ok_or_else(|| KeelError::NotFound {
                    entity: "project",
                    id: id.to_string(),
                })?;
            project
                .enabled_fields
                .iter()
                .filter_map(|enabled| all.iter().find(|field| field.id == *enabled).cloned())
                .collect()
        }
    };
    fields.retain(|field| include_deleted || field.is_live());
    if project.is_none() {
        fields.sort_by_key(|field| (field.audit.created_at, field.id));
    }
    Ok(fields)
}
