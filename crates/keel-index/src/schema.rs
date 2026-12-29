//! The index schema (ARCHITECTURE.md section 4).
//!
//! No table declares a foreign key or a uniqueness rule beyond a row's own identity: the index
//! mirrors the document as it is, and a merged document can hold states a command would refuse
//! (a duplicate display key, an assignee that is not a person, ...).

/// The version of the schema below. Changing any table, column or index here bumps it; each
/// version has an index file of its own, built from the document, never migrated.
pub const INDEX_SCHEMA_VERSION: u32 = 6;

/// Every table the index owns, in the order a rebuild empties them.
pub(crate) const TABLES: [&str; 12] = [
    "nodes_fts",
    "search_rows",
    "field_values",
    "key_aliases",
    "assignees",
    "nodes",
    "field_options",
    "fields",
    "statuses",
    "workflows",
    "people",
    "history",
];

/// Creates every table and the single `index_meta` row, with no document version yet.
pub(crate) const CREATE: &str = "
CREATE TABLE index_meta (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    index_schema_version INTEGER NOT NULL,
    doc_version BLOB
);

CREATE TABLE people (
    id TEXT PRIMARY KEY,
    kind TEXT NOT NULL,
    display_name TEXT NOT NULL,
    email TEXT,
    deleted INTEGER NOT NULL
) WITHOUT ROWID;

CREATE TABLE workflows (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    deleted INTEGER NOT NULL
) WITHOUT ROWID;

CREATE TABLE statuses (
    workflow_id TEXT NOT NULL,
    id TEXT NOT NULL,
    name TEXT NOT NULL,
    category TEXT NOT NULL,
    rank TEXT NOT NULL,
    position INTEGER NOT NULL,
    deleted INTEGER NOT NULL,
    PRIMARY KEY (workflow_id, id)
) WITHOUT ROWID;
CREATE INDEX statuses_by_id ON statuses (id);

CREATE TABLE fields (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    field_type TEXT NOT NULL,
    required INTEGER NOT NULL,
    deleted INTEGER NOT NULL
) WITHOUT ROWID;

CREATE TABLE field_options (
    field_id TEXT NOT NULL,
    id TEXT NOT NULL,
    name TEXT NOT NULL,
    rank TEXT NOT NULL,
    position INTEGER NOT NULL,
    deleted INTEGER NOT NULL,
    PRIMARY KEY (field_id, id)
) WITHOUT ROWID;

CREATE TABLE nodes (
    id TEXT PRIMARY KEY,
    kind TEXT NOT NULL,
    key TEXT NOT NULL,
    title TEXT NOT NULL,
    parent_id TEXT,
    project_id TEXT,
    position INTEGER NOT NULL,
    workflow_id TEXT,
    status_id TEXT,
    status_category TEXT,
    start_date TEXT,
    due_date TEXT,
    priority TEXT,
    rank TEXT NOT NULL,
    deleted INTEGER NOT NULL,
    deleted_at INTEGER,
    deleted_by TEXT,
    created_at INTEGER NOT NULL,
    created_by TEXT NOT NULL,
    updated_at INTEGER NOT NULL,
    updated_by TEXT NOT NULL,
    cascaded_from TEXT
) WITHOUT ROWID;
CREATE INDEX nodes_by_parent ON nodes (parent_id, position);
-- The nodes whose tombstone is the one of an ancestor's deletion read it from that node's row:
-- they are what an update of that row has to write again.
CREATE INDEX nodes_by_cascade ON nodes (cascaded_from) WHERE cascaded_from IS NOT NULL;
CREATE INDEX nodes_by_project ON nodes (project_id, rank);
CREATE INDEX nodes_by_status ON nodes (status_id);
CREATE INDEX nodes_by_key ON nodes (key);
CREATE INDEX nodes_by_kind ON nodes (kind);

-- The rowid each node's search entry is stored under: the entry is found, replaced and deleted by
-- rowid, where a lookup by its `node_id` column would scan the whole FTS table. Only the node ID is
-- stored; the rowid is an implementation detail and no two indexes of one document need to agree
-- on it.
CREATE TABLE search_rows (
    node_id TEXT NOT NULL UNIQUE
);

CREATE TABLE key_aliases (
    node_id TEXT NOT NULL,
    ordinal INTEGER NOT NULL,
    alias TEXT NOT NULL,
    PRIMARY KEY (node_id, ordinal)
) WITHOUT ROWID;
CREATE INDEX key_aliases_by_alias ON key_aliases (alias);

CREATE TABLE assignees (
    node_id TEXT NOT NULL,
    person_id TEXT NOT NULL,
    PRIMARY KEY (node_id, person_id)
) WITHOUT ROWID;
CREATE INDEX assignees_by_person ON assignees (person_id);

-- One row per value of a field that reads as a value of the field's current type. A multi select
-- has one row per chosen option (ordinal = position in the stored list); every other type has
-- exactly one row (ordinal 0) with one of the typed columns set.
CREATE TABLE field_values (
    node_id TEXT NOT NULL,
    field_id TEXT NOT NULL,
    ordinal INTEGER NOT NULL,
    field_type TEXT NOT NULL,
    value_text TEXT,
    value_number REAL,
    value_date TEXT,
    value_bool INTEGER,
    value_option TEXT,
    value_person TEXT,
    PRIMARY KEY (node_id, field_id, ordinal)
) WITHOUT ROWID;
CREATE INDEX field_values_by_field ON field_values (field_id, value_option);

-- One row per entity a commit changed, derived from the document's change log. The author's
-- kind is not stored: it is read from `people` when history is read. `changes` is the JSON of
-- the commit's field changes. A commit is named by its peer and the counter of its first
-- operation (the peer is text: a 64-bit ID does not fit SQLite's integer).
CREATE TABLE history (
    change_peer TEXT NOT NULL,
    change_counter INTEGER NOT NULL,
    lamport INTEGER NOT NULL,
    command_id TEXT NOT NULL,
    at INTEGER NOT NULL,
    author_id TEXT NOT NULL,
    client TEXT NOT NULL,
    attribution TEXT NOT NULL,
    command TEXT NOT NULL,
    entity_kind TEXT NOT NULL,
    entity_id TEXT NOT NULL,
    changes TEXT NOT NULL,
    PRIMARY KEY (change_peer, change_counter, entity_kind, entity_id)
) WITHOUT ROWID;
-- Both indexes end in the order history is read in: newest first, then by change and entity.
CREATE INDEX history_by_entity ON history (
    entity_kind, entity_id, at DESC, lamport DESC, change_peer DESC, change_counter DESC
);
CREATE INDEX history_by_time ON history (
    at DESC, lamport DESC, change_peer DESC, change_counter DESC, entity_kind, entity_id
);
-- The rows of commits without readable metadata, whose author is read from the document's `peers`
-- map: the few rows an update of that map can change. A partial index, so that asking whether
-- there are any costs a lookup.
CREATE INDEX history_unattributed ON history (attribution) WHERE attribution <> 'commit';
";
