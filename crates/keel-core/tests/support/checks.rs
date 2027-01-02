//! The four checks of ADR-0006, rule 4, each a function of its own so that a failure names the
//! property that broke: `documents`, `queries`, `invariants` and `index`. Each returns the
//! reason as text, which starts with the property's name in brackets.
//!
//! The fixed list of queries the `queries` check puts to every replica is [`probes`].
#![allow(dead_code, clippy::too_many_lines)]

use std::collections::BTreeSet;

use keel_core::{
    AuthorContext, AuthorKind, Command, Compare, Core, CustomOp, Direction, FieldType, Filter,
    HistoryEntity, ItemQuery, KeelError, Node, NodeKey, NodeKind, Page, PersonId, PersonKind,
    Predicate, Query, QueryResult, SearchQuery, SortKey, SortSpec, StatusCategory, TextOp,
};
use keel_domain::{Handling, MAX_PAGE_LIMIT};

use crate::support::generator::world;

// ---- documents ---------------------------------------------------------------------------

/// All replicas hold the same document: the same version and the same canonical export, which
/// has every table, the `peers` table included.
pub fn documents(cores: &[&Core]) -> Result<(), String> {
    let first = cores[0];
    let export = first.canonical_export().map_err(|e| format!("{e:?}"))?;
    let version = first.version().map_err(|e| format!("{e:?}"))?;
    for (at, other) in cores.iter().enumerate().skip(1) {
        let theirs = other.canonical_export().map_err(|e| format!("{e:?}"))?;
        if theirs != export {
            let tables: Vec<&String> = export
                .as_object()
                .into_iter()
                .flat_map(|root| root.keys())
                .filter(|key| export.get(key.as_str()) != theirs.get(key.as_str()))
                .collect();
            return Err(format!(
                "[documents] replica {at} holds another document than replica 0; the tables \
                 that differ: {tables:?}"
            ));
        }
        if other.version().map_err(|e| format!("{e:?}"))? != version {
            return Err(format!(
                "[documents] replica {at} holds the same document as replica 0 under another \
                 version"
            ));
        }
    }
    Ok(())
}

// ---- repairs -----------------------------------------------------------------------------

/// The document without the `peers` table, which records who wrote and so differs between
/// replicas that wrote different commits, repair commits included.
fn without_peers(mut export: serde_json::Value) -> serde_json::Value {
    if let Some(root) = export.as_object_mut() {
        root.remove("peers");
    }
    export
}

/// Two replicas that took in each other's changes at the same moment, so that each normalized
/// the same merged document on its own, wrote equal repairs: their documents hold the same
/// values everywhere but in the `peers` table. Merge normalization is a function of the
/// document (ADR-0006, consequences); a repair that depends on the replica (its client, peer,
/// clock or the order it took changes in) shows here, before the replicas have seen each other's
/// repair commits. Only to be asked of two replicas that each took in everything the other
/// held, with an import that changed the document (normalization runs after those).
pub fn repairs(a: &Core, b: &Core, who: &str) -> Result<(), String> {
    let first = without_peers(a.canonical_export().map_err(|e| format!("{e:?}"))?);
    let second = without_peers(b.canonical_export().map_err(|e| format!("{e:?}"))?);
    if first == second {
        return Ok(());
    }
    let tables: Vec<&String> = first
        .as_object()
        .into_iter()
        .flat_map(|root| root.keys())
        .filter(|key| first.get(key.as_str()) != second.get(key.as_str()))
        .collect();
    Err(format!(
        "[repairs] {who} normalized the same merged document and wrote different values; the \
         tables that differ: {tables:?}"
    ))
}

// ---- queries -----------------------------------------------------------------------------

/// One query of the fixed list.
pub struct Probe {
    pub label: String,
    pub query: Query,
    /// Whether the fallback check asks it again with the index unavailable. A listing from the
    /// document builds a temporary index every time, so only the queries that carry the
    /// read-time rules are asked again, and only ones a rename of the workspace does not
    /// change.
    pub fallback: bool,
}

const WIDE: Page = Page {
    limit: 1000,
    offset: 0,
};

fn probe(label: impl Into<String>, query: Query) -> Probe {
    Probe {
        label: label.into(),
        query,
        fallback: false,
    }
}

/// A probe the fallback check asks again.
fn also_without_index(label: impl Into<String>, query: Query) -> Probe {
    Probe {
        fallback: true,
        ..probe(label, query)
    }
}

fn item_query(filter: Filter, sort: Vec<SortSpec>, include_deleted: bool) -> Query {
    Query::Items(ItemQuery {
        filter,
        sort,
        page: WIDE,
        include_deleted,
    })
}

fn sorted(key: SortKey, direction: Direction) -> SortSpec {
    SortSpec { key, direction }
}

fn on(predicate: Predicate) -> Filter {
    Filter::Predicate(predicate)
}

fn search(text: &str, filter: Filter, include_deleted: bool) -> Query {
    Query::Search(SearchQuery {
        text: text.to_owned(),
        filter,
        page: WIDE,
        include_deleted,
    })
}

/// The fixed list of queries every replica answers, built from the ids the (converged) document
/// holds. It exercises the read-time rules of ARCHITECTURE.md section 4.1:
///
/// * item listings: every node, with and without deleted ones; in tree order, with and without
///   them; sorted by priority, due date and title, by status and start date, and by each of the first three custom fields; filtered by
///   the first two statuses of each of the first three workflows, by each status category and
///   by not being in a todo status, by a custom field's emptiness (and by a checked box or a
///   number above 100 where the field has that type), by assignee, by being unassigned, by
///   kind, by project, by title, by `Deleted`, by having no parent, and by the `Parent` of each
///   of the first 44 nodes (the projects first);
/// * searches for words the generator writes into titles and descriptions, with and without
///   deleted nodes and with a status filter;
/// * `Markers`, for all nodes and for the first 20;
/// * `ListProjects`, `ListPeople`, `ListWorkflows`, `ListFields` (also per project), each with
///   and without deleted ones, `GetProject` of each project, and `ListChildren` of the first 44
///   nodes and `GetItem` of the first 40 items, with and without deleted ones;
/// * `ListViews` of the workspace and of each project, with and without deleted ones, and `GetView`
///   and the history of the first five views; no replica may have a view it cannot read;
/// * `ListDependencies` of each project, with and without deleted ones, and the history of the
///   first five dependencies;
/// * the history of the first 44 nodes, the first three people, the first workflow and field,
///   the entries no entity holds, the workspace, and the activity feed;
/// * the workspace row and the peers.
pub fn probes(core: &Core) -> Vec<Probe> {
    let world = world(core);
    let mut found = Vec::new();
    let nodes: Vec<&Node> = world.nodes.iter().map(|(node, _)| node).take(40).collect();
    let everything: Vec<&Node> = world.everything().into_iter().take(44).collect();

    found.push(also_without_index(
        "items: every live node, default order",
        item_query(Filter::default(), Vec::new(), false),
    ));
    found.push(also_without_index(
        "items: every node, deleted ones too",
        item_query(Filter::default(), Vec::new(), true),
    ));
    found.push(also_without_index(
        "items: by priority (descending), due date, title",
        item_query(
            Filter::default(),
            vec![
                sorted(SortKey::Priority, Direction::Descending),
                sorted(SortKey::DueDate, Direction::Ascending),
                sorted(SortKey::Title, Direction::Ascending),
            ],
            false,
        ),
    ));
    found.push(also_without_index(
        "items: by status, start date (descending)",
        item_query(
            Filter::default(),
            vec![
                sorted(SortKey::Status, Direction::Ascending),
                sorted(SortKey::StartDate, Direction::Descending),
            ],
            false,
        ),
    ));
    for include_deleted in [false, true] {
        found.push(also_without_index(
            format!("items: in tree order, deleted ones {include_deleted}"),
            item_query(
                Filter::default(),
                vec![sorted(SortKey::Tree, Direction::Ascending)],
                include_deleted,
            ),
        ));
    }
    for category in [
        StatusCategory::Todo,
        StatusCategory::InProgress,
        StatusCategory::Done,
    ] {
        found.push(probe(
            format!("items: status category {category:?}"),
            item_query(
                on(Predicate::StatusCategory {
                    categories: vec![category],
                }),
                Vec::new(),
                false,
            ),
        ));
    }
    found.push(also_without_index(
        "items: not in a todo status",
        item_query(
            Filter::Not(Box::new(on(Predicate::StatusCategory {
                categories: vec![StatusCategory::Todo],
            }))),
            Vec::new(),
            false,
        ),
    ));
    for (at, workflow) in world.workflows.iter().take(3).enumerate() {
        let statuses: Vec<_> = workflow.statuses.iter().take(2).map(|s| s.id).collect();
        found.push(probe(
            format!("items: status of workflow {at}, its first two statuses"),
            item_query(on(Predicate::Status { statuses }), Vec::new(), false),
        ));
    }
    for (at, field) in world.fields.iter().take(3).enumerate() {
        let ask = if at == 0 { also_without_index } else { probe };
        found.push(ask(
            format!("items: field {} is not empty", field.name),
            item_query(
                Filter::Not(Box::new(on(Predicate::Custom {
                    field: field.id,
                    op: CustomOp::IsEmpty,
                }))),
                Vec::new(),
                false,
            ),
        ));
        found.push(ask(
            format!("items: sorted by field {}", field.name),
            item_query(
                Filter::default(),
                vec![sorted(
                    SortKey::Custom { field: field.id },
                    Direction::Ascending,
                )],
                false,
            ),
        ));
        match field.field_type {
            FieldType::Checkbox => found.push(probe(
                format!("items: box {} checked", field.name),
                item_query(
                    on(Predicate::Custom {
                        field: field.id,
                        op: CustomOp::Checkbox { value: true },
                    }),
                    Vec::new(),
                    false,
                ),
            )),
            FieldType::Number => found.push(probe(
                format!("items: number {} above 100", field.name),
                item_query(
                    on(Predicate::Custom {
                        field: field.id,
                        op: CustomOp::Number {
                            op: Compare::Greater,
                            value: 100.0,
                        },
                    }),
                    Vec::new(),
                    false,
                ),
            )),
            _ => {}
        }
    }
    if let Some(person) = world.people.first() {
        found.push(probe(
            "items: assigned to the first person",
            item_query(
                on(Predicate::Assignee {
                    people: vec![person.id],
                }),
                Vec::new(),
                false,
            ),
        ));
    }
    found.push(probe(
        "items: unassigned",
        item_query(on(Predicate::Unassigned), Vec::new(), false),
    ));
    found.push(also_without_index(
        "items: deleted ones only",
        item_query(on(Predicate::Deleted { deleted: true }), Vec::new(), true),
    ));
    found.push(probe(
        "items: subtasks",
        item_query(
            on(Predicate::Kind {
                kinds: vec![NodeKind::Subtask],
            }),
            Vec::new(),
            false,
        ),
    ));
    found.push(also_without_index(
        "items: title contains \"item\"",
        item_query(
            on(Predicate::Title {
                op: TextOp::Contains,
                value: "item".to_owned(),
            }),
            vec![sorted(SortKey::Title, Direction::Ascending)],
            false,
        ),
    ));
    found.push(also_without_index(
        "items: the roots",
        item_query(on(Predicate::Parent { parent: None }), Vec::new(), false),
    ));
    for project in &world.projects {
        found.push(probe(
            format!("items: in project {}", project.key),
            item_query(
                on(Predicate::Project {
                    projects: vec![project.id],
                }),
                Vec::new(),
                false,
            ),
        ));
    }
    for node in &everything {
        let ask = if node.kind == NodeKind::Project {
            also_without_index
        } else {
            probe
        };
        found.push(ask(
            format!("items: parent {}", node.key),
            item_query(
                on(Predicate::Parent {
                    parent: Some(node.id),
                }),
                Vec::new(),
                false,
            ),
        ));
        found.push(probe(
            format!("children of {}", node.key),
            Query::ListChildren {
                parent: node.id,
                include_deleted: false,
            },
        ));
        found.push(probe(
            format!("children of {}, deleted ones too", node.key),
            Query::ListChildren {
                parent: node.id,
                include_deleted: true,
            },
        ));
    }
    for node in &nodes {
        for include_deleted in [false, true] {
            found.push(probe(
                format!("item {} (deleted ones too: {include_deleted})", node.key),
                Query::GetItem {
                    id: node.id,
                    include_deleted,
                },
            ));
        }
    }
    for node in &nodes {
        let keys = std::iter::once(node.key.to_string())
            .chain(node.key_aliases.iter().map(ToString::to_string));
        for key in keys {
            for include_deleted in [false, true] {
                found.push(also_without_index(
                    format!("item by key {key} (deleted ones too: {include_deleted})"),
                    Query::ItemByKey {
                        key: key.to_lowercase(),
                        include_deleted,
                    },
                ));
            }
        }
    }
    for project in &world.projects {
        found.push(probe(
            format!("project {}", project.key),
            Query::GetProject { id: project.id },
        ));
    }

    for text in ["item", "retitled", "description", "words", "renamed"] {
        found.push(probe(
            format!("search \"{text}\""),
            search(text, Filter::default(), false),
        ));
    }
    found.push(also_without_index(
        "search \"item\", deleted ones too",
        search("item", Filter::default(), true),
    ));
    found.push(also_without_index(
        "search \"item\" among the done",
        search(
            "item",
            on(Predicate::StatusCategory {
                categories: vec![StatusCategory::Done],
            }),
            false,
        ),
    ));

    found.push(also_without_index(
        "markers",
        Query::Markers { nodes: None },
    ));
    found.push(probe(
        "markers of the first nodes",
        Query::Markers {
            nodes: Some(everything.iter().take(20).map(|node| node.id).collect()),
        },
    ));
    for include_deleted in [false, true] {
        found.push(probe(
            format!("projects (deleted ones too: {include_deleted})"),
            Query::ListProjects { include_deleted },
        ));
        found.push(probe(
            format!("people (deleted ones too: {include_deleted})"),
            Query::ListPeople { include_deleted },
        ));
        found.push(probe(
            format!("workflows (deleted ones too: {include_deleted})"),
            Query::ListWorkflows { include_deleted },
        ));
        found.push(probe(
            format!("fields (deleted ones too: {include_deleted})"),
            Query::ListFields {
                project: None,
                include_deleted,
            },
        ));
        found.push(probe(
            format!("views of the workspace (deleted ones too: {include_deleted})"),
            Query::ListViews {
                scope: None,
                include_deleted,
            },
        ));
        for project in &world.projects {
            found.push(probe(
                format!(
                    "dependencies of {} (deleted ones too: {include_deleted})",
                    project.key
                ),
                Query::ListDependencies {
                    project: project.id,
                    include_deleted,
                },
            ));
            found.push(probe(
                format!(
                    "views of {} (deleted ones too: {include_deleted})",
                    project.key
                ),
                Query::ListViews {
                    scope: Some(project.id),
                    include_deleted,
                },
            ));
            found.push(probe(
                format!(
                    "fields of {} (deleted ones too: {include_deleted})",
                    project.key
                ),
                Query::ListFields {
                    project: Some(project.id),
                    include_deleted,
                },
            ));
        }
    }

    for node in &everything {
        found.push(probe(
            format!("history of {}", node.key),
            Query::History {
                entity: HistoryEntity::Node(node.id),
                page: WIDE,
            },
        ));
    }
    for person in world.people.iter().take(3) {
        found.push(probe(
            format!("history of person {}", person.display_name),
            Query::History {
                entity: HistoryEntity::Person(person.id),
                page: WIDE,
            },
        ));
    }
    if let Some(workflow) = world.workflows.first() {
        found.push(probe(
            "history of the first workflow",
            Query::History {
                entity: HistoryEntity::Workflow(workflow.id),
                page: WIDE,
            },
        ));
    }
    if let Some(field) = world.fields.first() {
        found.push(probe(
            "history of the first field",
            Query::History {
                entity: HistoryEntity::Field(field.id),
                page: WIDE,
            },
        ));
    }
    for view in world.views.iter().take(5) {
        found.push(probe(
            format!("history of view {}", view.name),
            Query::History {
                entity: HistoryEntity::View(view.id),
                page: WIDE,
            },
        ));
        found.push(probe(
            format!("view {}", view.name),
            Query::GetView { id: view.id },
        ));
    }
    for row in world.dependencies.iter().take(5) {
        found.push(probe(
            format!("history of dependency {}", row.dependency.id),
            Query::History {
                entity: HistoryEntity::Dependency(row.dependency.id),
                page: WIDE,
            },
        ));
    }
    found.push(probe(
        "history of what no entity holds",
        Query::History {
            entity: HistoryEntity::Unplaced,
            page: WIDE,
        },
    ));
    if let Ok(QueryResult::Workspace(Some(workspace))) = core.query(&Query::Workspace) {
        found.push(probe(
            "history of the workspace",
            Query::History {
                entity: HistoryEntity::Workspace(workspace.id),
                page: WIDE,
            },
        ));
    }
    found.push(probe(
        "activity",
        Query::Activity {
            since: None,
            page: WIDE,
        },
    ));
    found.push(probe("workspace", Query::Workspace));
    found.push(probe("peers", Query::Peers));
    found
}

/// What a replica answers, as the reason text uses it: the nodes of a listing by key and rank
/// in the order given, anything else as its debug text, cut short.
fn show(answer: &Result<QueryResult, KeelError>) -> String {
    match answer {
        Ok(QueryResult::Items(page)) => page
            .rows
            .iter()
            .map(|row| format!("{}@{}", row.node.key, row.node.rank))
            .collect::<Vec<_>>()
            .join(", "),
        other => {
            let text = format!("{other:?}");
            if text.len() > 400 {
                format!("{}...", text.chars().take(400).collect::<String>())
            } else {
                text
            }
        }
    }
}

/// Whether both replicas answered and gave the same answer. A probe of the fixed list is a valid
/// query, so an error from both replicas is no agreement: [`answered`] names it.
pub fn same(left: &Result<QueryResult, KeelError>, right: &Result<QueryResult, KeelError>) -> bool {
    matches!((left, right), (Ok(left), Ok(right)) if left == right)
}

/// A probe of the fixed list is answered, not refused: an error says what the replica could not
/// read, whatever the others answer.
pub fn answered(
    check: &str,
    label: &str,
    replica: &str,
    answer: &Result<QueryResult, KeelError>,
) -> Result<(), String> {
    match answer {
        Err(error) => Err(format!(
            "[{check}] \"{label}\" on {replica} fails instead of answering: {error:?}"
        )),
        Ok(_) => Ok(()),
    }
}

/// A list of views names no view that cannot be read: commands write whole views, so a merge of
/// their writes leaves none half written.
fn unreadable_views(
    label: &str,
    replica: usize,
    answer: &Result<QueryResult, KeelError>,
) -> Result<(), String> {
    match answer {
        Ok(QueryResult::Views(list)) if !list.unreadable.is_empty() => Err(format!(
            "[queries] \"{label}\" on replica {replica} lists views that cannot be read: {:?}",
            list.unreadable
        )),
        _ => Ok(()),
    }
}

/// Every replica gives the same answer to every query of [`probes`], through the index.
pub fn queries(cores: &[&Core]) -> Result<(), String> {
    let list = probes(cores[0]);
    if list.len() < 30 {
        return Err(format!(
            "[queries] the fixed list holds only {} queries",
            list.len()
        ));
    }
    for probe in &list {
        let first = cores[0].query(&probe.query);
        answered("queries", &probe.label, "replica 0", &first)?;
        unreadable_views(&probe.label, 0, &first)?;
        for (at, other) in cores.iter().enumerate().skip(1) {
            let theirs = other.query(&probe.query);
            answered("queries", &probe.label, &format!("replica {at}"), &theirs)?;
            unreadable_views(&probe.label, at, &theirs)?;
            if !same(&first, &theirs) {
                return Err(format!(
                    "[queries] \"{}\" is answered differently by replica 0 and replica {at}:\n  \
                     replica 0: {}\n  replica {at}: {}",
                    probe.label,
                    show(&first),
                    show(&theirs)
                ));
            }
        }
    }
    Ok(())
}

/// The answers of a replica do not change when its index is unavailable and it answers from the
/// document: one command whose index update fails makes the index stale, and the stable queries
/// are asked again. Changes the replica, so it runs after every other check.
pub fn queries_without_index(core: &mut Core, author: &AuthorContext) -> Result<(), String> {
    let list = probes(core);
    // Only the probes that are asked again need the answer through the index.
    let with: Vec<_> = list
        .iter()
        .map(|probe| probe.fallback.then(|| core.query(&probe.query)))
        .collect();
    core.fail_next_index_update();
    core.execute(
        author,
        Command::RenameWorkspace {
            name: "Without the index".to_owned(),
        },
    )
    .map_err(|e| format!("[queries without the index] the command failed: {e:?}"))?;
    if core.index_is_current() {
        return Err("[queries without the index] the index is still current".to_owned());
    }
    for (probe, before) in list.iter().zip(&with) {
        let Some(before) = before else {
            continue;
        };
        let without = core.query(&probe.query);
        answered(
            "queries without the index",
            &probe.label,
            "the index",
            before,
        )?;
        answered(
            "queries without the index",
            &probe.label,
            "the document",
            &without,
        )?;
        if !same(before, &without) {
            return Err(format!(
                "[queries without the index] \"{}\" is answered differently from the document \
                 than through the index:\n  index: {}\n  document: {}",
                probe.label,
                show(before),
                show(&without)
            ));
        }
    }
    Ok(())
}

// ---- invariants --------------------------------------------------------------------------

/// What `Handling::Repaired` and `Handling::Unhandled` violations remain, and whether the
/// tolerated ones are the same on every replica. After the final exchange no violation that
/// normalization repairs may remain on any replica, none that it does not know may exist, and
/// every replica reports the same tolerated ones (they are a function of the document). Every
/// item, deleted and hidden ones included, also holds a key under the prefix of its project:
/// normalization repairs an item a merge left under a prefix its project left, which
/// `check_invariants` does not report.
pub fn invariants(cores: &[&Core]) -> Result<(), String> {
    let mut tolerated: Option<BTreeSet<String>> = None;
    for (at, core) in cores.iter().enumerate() {
        let held = world(core);
        for (node, _) in &held.nodes {
            let (NodeKey::Item(key), Some(project)) = (&node.key, held.project_of(node.id)) else {
                continue;
            };
            if let NodeKey::Project(prefix) = &project.key
                && key.project() != prefix
            {
                return Err(format!(
                    "[invariants] replica {at} holds the key {key} of item {} in project {prefix}",
                    node.id
                ));
            }
        }
        let skipped = core
            .unreadable_rows()
            .map_err(|e| format!("[invariants] replica {at}: {e:?}"))?;
        if !skipped.is_empty() {
            return Err(format!(
                "[invariants] replica {at} leaves out what Keel's own commands wrote: {skipped:?}"
            ));
        }
        let found = core
            .check_invariants()
            .map_err(|e| format!("[invariants] replica {at}: {e:?}"))?;
        let mut tolerated_here = BTreeSet::new();
        for violation in found {
            match violation.handling() {
                Handling::Repaired => {
                    return Err(format!(
                        "[invariants] replica {at} still holds a violation normalization \
                         repairs: {violation:?} (last normalization: {:?})",
                        core.normalization()
                    ));
                }
                Handling::Unhandled => {
                    return Err(format!(
                        "[invariants] replica {at} holds a violation no rule covers: \
                         {violation:?}"
                    ));
                }
                Handling::Tolerated => {
                    tolerated_here.insert(format!("{violation:?}"));
                }
            }
        }
        match &tolerated {
            None => tolerated = Some(tolerated_here),
            Some(first) if *first != tolerated_here => {
                return Err(format!(
                    "[invariants] replica {at} tolerates other violations than replica 0: \
                     {tolerated_here:?} against {first:?}"
                ));
            }
            Some(_) => {}
        }
    }
    Ok(())
}

// ---- index -------------------------------------------------------------------------------

/// Whether two dumps of the index hold the same tables with the same rows.
pub fn compare_dumps(held: &keel_index::Dump, fresh: &keel_index::Dump) -> Result<(), String> {
    for (table, rows) in fresh {
        if held.get(table) != Some(rows) {
            let held_rows = held.get(table).map_or(&[][..], Vec::as_slice);
            let first = |from: &[String], other: &[String]| {
                from.iter()
                    .find(|row| !other.contains(row))
                    .map_or_else(|| "none".to_owned(), Clone::clone)
            };
            return Err(format!(
                "table {table} holds {} rows where a rebuild holds {}; first row it holds that a \
                 rebuild does not: {}; first row a rebuild holds that it does not: {}",
                held_rows.len(),
                rows.len(),
                first(held_rows, rows),
                first(rows, held_rows),
            ));
        }
    }
    if held.keys().ne(fresh.keys()) {
        return Err("the tables differ".to_owned());
    }
    Ok(())
}

/// The index of `core` is current and holds what a rebuild from its document holds. `context`
/// says when the index was last brought up to date.
pub fn index_of(core: &Core, who: &str, context: &str) -> Result<(), String> {
    if !core.index_is_current() {
        return Err(format!("[index] {who}: the index is stale {context}"));
    }
    let held = core
        .index_dump()
        .map_err(|e| format!("[index] {who}: {e:?}"))?
        .ok_or_else(|| format!("[index] {who}: no index {context}"))?;
    let fresh = core
        .rebuilt_index_dump()
        .map_err(|e| format!("[index] {who}: {e:?}"))?;
    compare_dumps(&held, &fresh).map_err(|e| {
        format!(
            "[index] {who}: the incrementally updated index differs from a rebuild {context}: {e}"
        )
    })
}

/// The index of every replica equals a rebuild.
pub fn index(cores: &[&Core], context: &str) -> Result<(), String> {
    for (at, core) in cores.iter().enumerate() {
        index_of(core, &format!("replica {at}"), context)?;
    }
    Ok(())
}

/// Whether the document of `core` marks a dependency that lies on a cycle.
pub fn has_dependency_cycle(core: &Core) -> bool {
    matches!(
        core.query(&Query::Markers { nodes: None }),
        Ok(QueryResult::Markers(found))
            if found.iter().any(|marker| matches!(marker, keel_core::Marker::DependencyCycle { .. }))
    )
}

/// Every node reads each content once (ARCHITECTURE.md section 4.1). Returns whether the document
/// of `core` stores one content twice on some node.
pub fn attachments(core: &Core) -> Result<bool, String> {
    for node in world(core).everything() {
        let mut seen = BTreeSet::new();
        if !node
            .attachments
            .iter()
            .all(|held| seen.insert(&held.sha256))
        {
            return Err(format!(
                "[attachments] {} reads one content twice: {:?}",
                node.key, node.attachments
            ));
        }
    }
    let export = core.canonical_export().map_err(|e| format!("{e:?}"))?;
    Ok(stores_a_content_twice(&export))
}

fn stores_a_content_twice(value: &serde_json::Value) -> bool {
    match value {
        serde_json::Value::Object(map) => map.iter().any(|(key, inner)| {
            let repeated = key == "attachments"
                && inner.as_array().is_some_and(|list| {
                    let mut seen = BTreeSet::new();
                    !list.iter().all(|held| seen.insert(held["sha256"].as_str()))
                });
            repeated || stores_a_content_twice(inner)
        }),
        serde_json::Value::Array(list) => list.iter().any(stores_a_content_twice),
        _ => false,
    }
}

/// What a state of the document that only a merge makes looks like to the readers: whether
/// replica 0 shows a marker or tolerates a violation, and whether a live node is below a deleted
/// one.
pub fn merge_states(core: &Core) -> (bool, bool, bool) {
    let markers = matches!(
        core.query(&Query::Markers { nodes: None }),
        Ok(QueryResult::Markers(found)) if !found.is_empty()
    );
    let tolerated = core.check_invariants().is_ok_and(|found| {
        found
            .iter()
            .any(|violation| violation.handling() == Handling::Tolerated)
    });
    let world = world(core);
    let deleted_with_live_below = world.nodes.iter().any(|(node, parent)| {
        node.is_live()
            && world
                .nodes
                .iter()
                .any(|(up, _)| up.id == *parent && !up.is_live())
    });
    (markers, tolerated, deleted_with_live_below)
}

/// The person of an agent identity that ran a command on one replica is in the converged
/// document as a person of kind agent, and history has the commit that wrote it, authored by
/// itself: the first command of the identity wrote it, whatever the other replicas did meanwhile.
/// (Its name and whether it is deleted are the other replicas' to change.)
pub fn agent_person(core: &Core, person: PersonId) -> Result<(), String> {
    let found = match core.query(&Query::ListPeople {
        include_deleted: true,
    }) {
        Ok(QueryResult::People(people)) => people.into_iter().find(|found| found.id == person),
        other => return Err(format!("[agent] the people could not be read: {other:?}")),
    };
    match found {
        Some(found) if found.kind == PersonKind::Agent => {}
        other => {
            return Err(format!(
                "[agent] the person {person} of the agent replica is not an agent in the \
                 converged document: {other:?}"
            ));
        }
    }
    let page = Page {
        limit: MAX_PAGE_LIMIT,
        offset: 0,
    };
    let created = match core.query(&Query::History {
        entity: HistoryEntity::Person(person),
        page,
    }) {
        Ok(QueryResult::History(page)) => page.entries.iter().any(|entry| {
            entry.command == "create_person"
                && entry.author == person
                && entry.author_kind == AuthorKind::Agent
        }),
        other => return Err(format!("[agent] the history could not be read: {other:?}")),
    };
    if created {
        Ok(())
    } else {
        Err(format!(
            "[agent] no create_person commit of {person} by itself in the history of the converged \
             document"
        ))
    }
}
