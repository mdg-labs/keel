//! The full rebuild: the whole content of the index, from a read of the whole document.

use std::collections::HashMap;

use keel_domain::fields::{FieldRead, FieldValue, read_value};
use keel_domain::{
    FieldDef, FieldId, FieldType, NodeEntry, NodeId, NodeKind, Person, PersonKind, Priority,
    StatusCategory, Workflow, WorkflowId, WorkspaceRead,
};
use rusqlite::{Transaction, TransactionBehavior, params};

use crate::error::IndexError;
use crate::history::write_history;
use crate::open::Index;
use crate::schema::TABLES;

/// What a rebuild requires of the version the file records when it writes.
#[derive(Clone, Copy)]
pub(crate) enum Expect<'a> {
    /// Nothing: the file is replaced whatever it records.
    Anything,
    /// This record (`None`: no completed rebuild), or nothing is written.
    Recorded(Option<&'a [u8]>),
}

/// Everything a rebuild writes, read from the document before the first write, so a document
/// that cannot be read leaves the index as it was.
struct Snapshot {
    people: Vec<keel_domain::Person>,
    workflows: Vec<Workflow>,
    fields: Vec<FieldDef>,
    nodes: Vec<NodeEntry>,
    descriptions: Vec<String>,
}

impl Snapshot {
    fn read(doc: &dyn WorkspaceRead) -> Result<Self, IndexError> {
        let nodes = doc.nodes()?;
        let descriptions = nodes
            .iter()
            .map(|entry| Ok(doc.description(entry.node.id)?.unwrap_or_default()))
            .collect::<Result<Vec<_>, IndexError>>()?;
        Ok(Self {
            people: doc.people()?,
            workflows: doc.workflows()?,
            fields: doc.fields()?,
            nodes,
            descriptions,
        })
    }
}

impl Index {
    /// Replaces the whole content of the index with the document `doc`, and records
    /// `doc_version` as the version it reflects.
    ///
    /// The entities are read from the document first, then everything is written in one
    /// transaction that records `doc_version` last; the history rows are derived from the change
    /// log while they are written, one change at a time. Whatever fails, a history that cannot be
    /// derived included, leaves the previous content, and the version recorded with it, in place.
    ///
    /// The index stores what the document says and applies no read-time interpretation, except
    /// for custom field values: a value is stored only when it reads as a value of its field's
    /// current definition ([`read_value`]). A value of another type than the field's now, a
    /// malformed one, one for a field the document does not define, or a multi select without
    /// options has no row; the document keeps it.
    ///
    /// # Errors
    ///
    /// [`IndexError::Read`] when the document cannot be read, [`IndexError::Sqlite`] when a
    /// write fails.
    pub fn rebuild_from(
        &mut self,
        doc: &dyn WorkspaceRead,
        doc_version: &[u8],
    ) -> Result<(), IndexError> {
        self.rebuild(doc, doc_version, true, Expect::Anything)
            .map(|_| ())
    }

    /// [`rebuild_from`](Self::rebuild_from), written only when the file still records `expected`
    /// (`None`: no completed rebuild), checked inside the write transaction. Returns whether it
    /// wrote; `Ok(false)` means another process changed the record since the caller read it, and
    /// the index is unchanged. The index does not interpret the bytes: the caller decided on
    /// what it read, and this makes that decision hold when the write happens.
    ///
    /// # Errors
    ///
    /// As [`rebuild_from`](Self::rebuild_from).
    pub fn rebuild_from_if_recorded(
        &mut self,
        doc: &dyn WorkspaceRead,
        doc_version: &[u8],
        expected: Option<&[u8]>,
    ) -> Result<bool, IndexError> {
        self.rebuild(doc, doc_version, true, Expect::Recorded(expected))
    }

    /// [`rebuild_from`](Self::rebuild_from), with the history rows only when `with_history`: the
    /// index an item query is answered from in memory has no use for them, and deriving them
    /// walks the whole change log. With `expected`, the write happens only when the recorded
    /// version is what it names, and the result says whether it did.
    pub(crate) fn rebuild(
        &mut self,
        doc: &dyn WorkspaceRead,
        doc_version: &[u8],
        with_history: bool,
        expected: Expect<'_>,
    ) -> Result<bool, IndexError> {
        let snapshot = Snapshot::read(doc)?;
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        if let Expect::Recorded(expected) = expected {
            let recorded: Option<Vec<u8>> = tx.query_row(
                "SELECT doc_version FROM index_meta WHERE id = 1",
                [],
                |row| row.get(0),
            )?;
            if recorded.as_deref() != expected {
                return Ok(false);
            }
        }
        for table in TABLES {
            tx.execute(&format!("DELETE FROM {table}"), [])?;
        }
        write_people(&tx, &snapshot)?;
        write_workflows(&tx, &snapshot)?;
        write_fields(&tx, &snapshot)?;
        write_nodes(&tx, &snapshot)?;
        if with_history {
            write_history(&tx, doc)?;
        }
        tx.execute(
            "UPDATE index_meta SET doc_version = ?1 WHERE id = 1",
            [doc_version],
        )?;
        tx.commit()?;
        Ok(true)
    }
}

pub(crate) const fn kind_tag(kind: NodeKind) -> &'static str {
    match kind {
        NodeKind::Project => "project",
        NodeKind::Epic => "epic",
        NodeKind::Task => "task",
        NodeKind::Subtask => "subtask",
    }
}

pub(crate) const fn priority_tag(priority: Priority) -> &'static str {
    match priority {
        Priority::Low => "low",
        Priority::Medium => "medium",
        Priority::High => "high",
        Priority::Urgent => "urgent",
    }
}

pub(crate) const fn category_tag(category: StatusCategory) -> &'static str {
    match category {
        StatusCategory::Todo => "todo",
        StatusCategory::InProgress => "in_progress",
        StatusCategory::Done => "done",
    }
}

const fn person_kind_tag(kind: PersonKind) -> &'static str {
    match kind {
        PersonKind::Human => "human",
        PersonKind::Agent => "agent",
    }
}

pub(crate) const fn field_type_tag(field_type: FieldType) -> &'static str {
    match field_type {
        FieldType::Text => "text",
        FieldType::Number => "number",
        FieldType::Date => "date",
        FieldType::SingleSelect => "single_select",
        FieldType::MultiSelect => "multi_select",
        FieldType::Person => "person",
        FieldType::Checkbox => "checkbox",
        FieldType::Url => "url",
    }
}

fn write_people(tx: &Transaction<'_>, snapshot: &Snapshot) -> Result<(), IndexError> {
    for person in &snapshot.people {
        insert_person(tx, person)?;
    }
    Ok(())
}

pub(crate) fn insert_person(tx: &Transaction<'_>, person: &Person) -> Result<(), IndexError> {
    tx.prepare_cached(
        "INSERT INTO people (id, kind, display_name, email, deleted) VALUES (?1, ?2, ?3, ?4, ?5)",
    )?
    .execute(params![
        person.id.to_string(),
        person_kind_tag(person.kind),
        person.display_name,
        person.email,
        !person.is_live(),
    ])?;
    Ok(())
}

fn write_workflows(tx: &Transaction<'_>, snapshot: &Snapshot) -> Result<(), IndexError> {
    for flow in &snapshot.workflows {
        insert_workflow(tx, flow)?;
    }
    Ok(())
}

/// Inserts a workflow and its statuses, each with its place in the workflow's list.
pub(crate) fn insert_workflow(tx: &Transaction<'_>, flow: &Workflow) -> Result<(), IndexError> {
    let mut workflow =
        tx.prepare_cached("INSERT INTO workflows (id, name, deleted) VALUES (?1, ?2, ?3)")?;
    let mut status = tx.prepare_cached(
        "INSERT INTO statuses (workflow_id, id, name, category, rank, position, deleted) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
    )?;
    let flow_id = flow.id.to_string();
    workflow.execute(params![flow_id, flow.name, !flow.is_live()])?;
    for (position, item) in flow.statuses.iter().enumerate() {
        status.execute(params![
            flow_id,
            item.id.to_string(),
            item.name,
            category_tag(item.category),
            item.rank.as_str(),
            sql_int(position),
            !item.is_live(),
        ])?;
    }
    Ok(())
}

fn write_fields(tx: &Transaction<'_>, snapshot: &Snapshot) -> Result<(), IndexError> {
    for def in &snapshot.fields {
        insert_field(tx, def)?;
    }
    Ok(())
}

/// Inserts a field definition and its options, each with its place in the field's list.
pub(crate) fn insert_field(tx: &Transaction<'_>, def: &FieldDef) -> Result<(), IndexError> {
    let mut field = tx.prepare_cached(
        "INSERT INTO fields (id, name, field_type, required, deleted) VALUES (?1, ?2, ?3, ?4, ?5)",
    )?;
    let mut option = tx.prepare_cached(
        "INSERT INTO field_options (field_id, id, name, rank, position, deleted) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
    )?;
    let field_id = def.id.to_string();
    field.execute(params![
        field_id,
        def.name,
        field_type_tag(def.field_type),
        def.required,
        !def.is_live(),
    ])?;
    for (position, item) in def.options.iter().enumerate() {
        option.execute(params![
            field_id,
            item.id.to_string(),
            item.name,
            item.rank.as_str(),
            sql_int(position),
            !item.is_live(),
        ])?;
    }
    Ok(())
}

/// How the tree places each node, resolved once for the whole document.
struct Tree<'a> {
    by_id: HashMap<NodeId, &'a NodeEntry>,
}

impl<'a> Tree<'a> {
    fn new(nodes: &'a [NodeEntry]) -> Self {
        Self {
            by_id: nodes.iter().map(|entry| (entry.node.id, entry)).collect(),
        }
    }

    /// The project at the root of the tree `entry` is in, or `None` when that root is not a
    /// project. A parent the document does not hold ends the walk, as does a parent loop, which
    /// the tree never produces.
    fn project_of(&self, entry: &NodeEntry) -> Option<NodeId> {
        let mut current = entry;
        for _ in 0..self.by_id.len() {
            let Some(parent) = current.parent.and_then(|id| self.by_id.get(&id)) else {
                return (current.node.kind == NodeKind::Project).then_some(current.node.id);
            };
            current = parent;
        }
        None
    }
}

fn write_nodes(tx: &Transaction<'_>, snapshot: &Snapshot) -> Result<(), IndexError> {
    let tree = Tree::new(&snapshot.nodes);
    let workflows: HashMap<WorkflowId, &Workflow> = snapshot
        .workflows
        .iter()
        .map(|flow| (flow.id, flow))
        .collect();
    let fields: HashMap<FieldId, FieldDef> = snapshot
        .fields
        .iter()
        .map(|def| (def.id, def.clone()))
        .collect();
    let mut writer = NodeWriter::new(tx)?;
    for (entry, description) in snapshot.nodes.iter().zip(&snapshot.descriptions) {
        let project = tree.project_of(entry);
        let category = entry.node.status.and_then(|status| {
            let own = project
                .and_then(|project| tree.by_id.get(&project))
                .and_then(|project| project.node.workflow)
                .and_then(|flow| workflows.get(&flow))
                .and_then(|flow| flow.status(status));
            own.or_else(|| {
                snapshot
                    .workflows
                    .iter()
                    .find_map(|flow| flow.status(status))
            })
            .map(|found| category_tag(found.category))
        });
        writer.write(entry, description, project, category, &fields)?;
    }
    Ok(())
}

/// The statements that write the rows one node owns: its row, aliases, assignees, field values
/// and search entry.
pub(crate) struct NodeWriter<'t> {
    node: rusqlite::CachedStatement<'t>,
    alias: rusqlite::CachedStatement<'t>,
    assignee: rusqlite::CachedStatement<'t>,
    value_row: rusqlite::CachedStatement<'t>,
    search_row: rusqlite::CachedStatement<'t>,
    search: rusqlite::CachedStatement<'t>,
}

impl<'t> NodeWriter<'t> {
    pub(crate) fn new(tx: &'t Transaction<'_>) -> Result<Self, IndexError> {
        Ok(Self {
            node: tx.prepare_cached(
                "INSERT INTO nodes (id, kind, key, title, parent_id, project_id, position, \
                 workflow_id, status_id, status_category, start_date, due_date, priority, rank, \
                 deleted, deleted_at, deleted_by, created_at, created_by, updated_at, updated_by, \
                 cascaded_from) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, \
                 ?17, ?18, ?19, ?20, ?21, ?22)",
            )?,
            alias: tx.prepare_cached(
                "INSERT INTO key_aliases (node_id, ordinal, alias) VALUES (?1, ?2, ?3)",
            )?,
            assignee: tx
                .prepare_cached("INSERT INTO assignees (node_id, person_id) VALUES (?1, ?2)")?,
            value_row: tx.prepare_cached(
                "INSERT INTO field_values (node_id, field_id, ordinal, field_type, value_text, \
                 value_number, value_date, value_bool, value_option, value_person) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            )?,
            search_row: tx.prepare_cached("INSERT INTO search_rows (node_id) VALUES (?1)")?,
            search: tx.prepare_cached(
                "INSERT INTO nodes_fts (rowid, node_id, title, description) \
                 VALUES ((SELECT rowid FROM search_rows WHERE node_id = ?1), ?1, ?2, ?3)",
            )?,
        })
    }

    /// Writes the rows of one node. `project` is the project at the root of its tree and
    /// `category` the tag of the category of its status, as the caller resolved them; `fields`
    /// holds the definitions its values are read against (a value of a field it does not hold
    /// has no row).
    pub(crate) fn write(
        &mut self,
        entry: &NodeEntry,
        description: &str,
        project: Option<NodeId>,
        category: Option<&str>,
        fields: &HashMap<FieldId, FieldDef>,
    ) -> Result<(), IndexError> {
        let item = &entry.node;
        let id = item.id.to_string();
        self.node.execute(params![
            id,
            kind_tag(item.kind),
            item.key.to_string(),
            item.title,
            entry.parent.map(|parent| parent.to_string()),
            project.map(|project| project.to_string()),
            sql_int(entry.position),
            item.workflow.map(|flow| flow.to_string()),
            item.status.map(|status| status.to_string()),
            category,
            item.start_date.map(|date| date.to_string()),
            item.due_date.map(|date| date.to_string()),
            item.priority.map(priority_tag),
            item.rank.as_str(),
            !item.is_live(),
            item.tombstone.as_ref().map(|t| t.deleted_at.as_millis()),
            item.tombstone.as_ref().map(|t| t.deleted_by.to_string()),
            item.audit.created_at.as_millis(),
            item.audit.created_by.to_string(),
            item.audit.updated_at.as_millis(),
            item.audit.updated_by.to_string(),
            item.tombstone
                .as_ref()
                .and_then(|t| t.cascaded_from)
                .map(|root| root.to_string()),
        ])?;
        for (ordinal, key) in item.key_aliases.iter().enumerate() {
            self.alias
                .execute(params![id, sql_int(ordinal), key.to_string()])?;
        }
        for person in &item.assignees {
            self.assignee.execute(params![id, person.to_string()])?;
        }
        self.search_row.execute([&id])?;
        self.search.execute(params![id, item.title, description])?;
        for (field_id, raw) in &item.field_values {
            let Some(def) = fields.get(field_id) else {
                continue;
            };
            if let FieldRead::Value(value) = read_value(def, raw) {
                write_value(&mut self.value_row, &id, def, &value)?;
            }
        }
        Ok(())
    }
}

/// The typed columns of one `field_values` row; the ones the value's type does not use stay
/// `NULL`.
#[derive(Default)]
struct Columns {
    text: Option<String>,
    number: Option<f64>,
    date: Option<String>,
    flag: Option<bool>,
    option: Option<String>,
    person: Option<String>,
}

fn write_value(
    insert: &mut rusqlite::CachedStatement<'_>,
    node_id: &str,
    def: &FieldDef,
    value: &FieldValue,
) -> Result<(), IndexError> {
    let field_id = def.id.to_string();
    let tag = field_type_tag(def.field_type);
    let mut put = |ordinal: usize, columns: Columns| {
        insert.execute(params![
            node_id,
            field_id,
            sql_int(ordinal),
            tag,
            columns.text,
            columns.number,
            columns.date,
            columns.flag,
            columns.option,
            columns.person,
        ])
    };
    match value {
        FieldValue::Text(text) | FieldValue::Url(text) => put(
            0,
            Columns {
                text: Some(text.clone()),
                ..Columns::default()
            },
        )?,
        FieldValue::Number(number) => put(
            0,
            Columns {
                number: Some(*number),
                ..Columns::default()
            },
        )?,
        FieldValue::Date(date) => put(
            0,
            Columns {
                date: Some(date.to_string()),
                ..Columns::default()
            },
        )?,
        FieldValue::Checkbox(flag) => put(
            0,
            Columns {
                flag: Some(*flag),
                ..Columns::default()
            },
        )?,
        FieldValue::SingleSelect(option) => put(
            0,
            Columns {
                option: Some(option.to_string()),
                ..Columns::default()
            },
        )?,
        FieldValue::Person(person) => put(
            0,
            Columns {
                person: Some(person.to_string()),
                ..Columns::default()
            },
        )?,
        FieldValue::MultiSelect(options) => {
            for (ordinal, option) in options.iter().enumerate() {
                put(
                    ordinal,
                    Columns {
                        option: Some(option.to_string()),
                        ..Columns::default()
                    },
                )?;
            }
            0
        }
    };
    Ok(())
}

/// A position or ordinal as a `SQLite` integer. These counts come from in-memory lists, so the
/// conversion cannot overflow in practice.
pub(crate) fn sql_int(n: usize) -> i64 {
    i64::try_from(n).unwrap_or(i64::MAX)
}
