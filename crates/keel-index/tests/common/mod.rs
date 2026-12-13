//! Builders and helpers shared by the index tests: a generated workspace with every field type,
//! a canonical dump of an index file, temporary directories and a version token.
#![allow(dead_code, clippy::too_many_lines)]

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use keel_domain::{
    Audit, AuthorContext, Client, CommitMeta, FieldDef, FieldId, FieldOption, FieldType,
    FieldValue, FixedClock, LocalDate, Node, NodeId, NodeKind, OptionId, PeerId, Person, PersonId,
    PersonKind, Priority, Rank, SeededIdSource, Status, StatusCategory, Timestamp, Tombstone,
    Workflow,
};
use keel_store::{Position, WorkspaceDoc};
use rusqlite::Connection;

/// A well-formed `UUIDv7` whose low bits are `n`.
pub fn id<T: FromStr>(n: u32) -> T
where
    T::Err: std::fmt::Debug,
{
    format!("01900000-0000-7000-8000-{n:012x}").parse().unwrap()
}

pub fn audit() -> Audit {
    Audit::created(Timestamp::from_millis(1_000), id::<PersonId>(0x100))
}

fn tombstone() -> Tombstone {
    Tombstone::new(Timestamp::from_millis(2_000), id::<PersonId>(0x101))
}

pub fn commit(doc: &mut WorkspaceDoc, n: u32) {
    let meta = CommitMeta::new(
        id(0x10_0000 + n),
        AuthorContext::new(id::<PersonId>(0x100), Client::App),
        format!("command_{n}"),
        Timestamp::from_millis(1_760_000_000_000 + i64::from(n) * 1_500),
    );
    doc.commit(&meta).unwrap().expect("something was written");
}

/// The history records of the latest commit of `doc`: the change with the greatest Lamport time,
/// which follows every other change of a document written by one peer.
pub fn latest_commit_history(doc: &WorkspaceDoc) -> Vec<keel_domain::HistoryRecord> {
    let all: Vec<_> = doc
        .history_walk()
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    let latest = all
        .iter()
        .map(|record| record.change.lamport)
        .max()
        .unwrap();
    all.into_iter()
        .filter(|record| record.change.lamport == latest)
        .collect()
}

/// A deterministic token for the document's current state: what a caller would pass as the
/// document version. The index treats it as opaque bytes.
pub fn token(doc: &WorkspaceDoc) -> Vec<u8> {
    let text = doc.canonical_export().to_string();
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in text.bytes() {
        hash = (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
    }
    hash.to_be_bytes().to_vec()
}

pub struct TempDir(PathBuf);

impl TempDir {
    pub fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "keel-index-{}-{}-{nanos}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        // The directory was made by `new` and is this test's own.
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// A small deterministic random source (xorshift64*).
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Self(seed.max(1))
    }

    pub fn next_u64(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    pub fn below(&mut self, bound: usize) -> usize {
        usize::try_from(self.next_u64() % bound as u64).unwrap()
    }
}

/// The workflow, field and person IDs of a generated workspace.
pub mod ids {
    pub const WORKFLOW: u32 = 0x200;
    pub const OTHER_WORKFLOW: u32 = 0x201;
    pub const TODO: u32 = 0x301;
    pub const IN_PROGRESS: u32 = 0x302;
    pub const DONE: u32 = 0x303;
    pub const DELETED_STATUS: u32 = 0x304;
    pub const OTHER_STATUS: u32 = 0x311;
    pub const UNKNOWN_STATUS: u32 = 0x3ff;
    pub const TEXT: u32 = 0x401;
    pub const NUMBER: u32 = 0x402;
    pub const DATE: u32 = 0x403;
    pub const SINGLE: u32 = 0x404;
    pub const MULTI: u32 = 0x405;
    pub const PERSON: u32 = 0x406;
    pub const CHECKBOX: u32 = 0x407;
    pub const URL: u32 = 0x408;
    pub const LEGACY: u32 = 0x409;
    pub const UNDEFINED: u32 = 0x4ff;
    /// Options 0x501..=0x504 of the single select, 0x511..=0x514 of the multi select; the
    /// fourth of each is deleted.
    pub const SINGLE_OPTION: u32 = 0x500;
    pub const MULTI_OPTION: u32 = 0x510;
    pub const NODE: u32 = 0x1_0000;
}

fn rank(slot: usize) -> Rank {
    let mut rank = Rank::first();
    for _ in 0..slot {
        rank = Rank::after(&rank);
    }
    rank
}

fn status(n: u32, name: &str, category: StatusCategory, slot: usize, deleted: bool) -> Status {
    Status {
        id: id(n),
        name: name.to_owned(),
        category,
        color: "#000000".to_owned(),
        rank: rank(slot),
        tombstone: deleted.then(tombstone),
    }
}

fn workflow(n: u32, name: &str, statuses: Vec<Status>) -> Workflow {
    Workflow {
        id: id(n),
        name: name.to_owned(),
        statuses,
        transitions: None,
        audit: audit(),
        tombstone: None,
    }
}

fn options(base: u32) -> Vec<FieldOption> {
    (1..=4)
        .map(|n| FieldOption {
            id: id(base + n),
            name: format!("Option {n}"),
            rank: rank(n as usize),
            tombstone: (n == 4).then(tombstone),
        })
        .collect()
}

fn field(n: u32, name: &str, field_type: FieldType, options: Vec<FieldOption>) -> FieldDef {
    FieldDef {
        id: id(n),
        name: name.to_owned(),
        field_type,
        options,
        required: false,
        audit: audit(),
        tombstone: (n == ids::LEGACY).then(tombstone),
    }
}

fn person(n: u32, name: &str, kind: PersonKind, deleted: bool) -> Person {
    Person {
        id: id(n),
        kind,
        display_name: name.to_owned(),
        email: (kind == PersonKind::Human).then(|| format!("{}@example.test", name.to_lowercase())),
        audit: audit(),
        tombstone: deleted.then(tombstone),
    }
}

/// A generated workspace and what the generator knows about it independently of the index.
pub struct Generated {
    pub doc: WorkspaceDoc,
    /// One entry per field value that is valid for its field, in the form [`value_rows`] reads
    /// back from the index.
    pub valid_values: BTreeSet<String>,
    /// How many field values the document holds that must have no row.
    pub ignored_values: usize,
    pub items: usize,
}

fn date(offset: usize) -> LocalDate {
    LocalDate::new(
        2026,
        1 + u8::try_from(offset / 28 % 12).unwrap(),
        1 + u8::try_from(offset % 28).unwrap(),
    )
    .unwrap()
}

/// A workspace of 3 projects and `items` items below them: epics, tasks and subtasks, with every
/// field type in use, some deleted nodes, descriptions, assignees, valid and invalid values.
pub fn generate(items: usize) -> Generated {
    let clock = FixedClock::new(Timestamp::from_millis(1_760_000_000_000));
    let mut doc = WorkspaceDoc::new(id(1), &SeededIdSource::new(7), &clock).unwrap();
    doc.set_peer_id(PeerId::new(1)).unwrap();

    for person in [
        person(0x100, "Ada", PersonKind::Human, false),
        person(0x101, "Bob", PersonKind::Human, false),
        person(0x102, "Agent", PersonKind::Agent, false),
        person(0x103, "Gone", PersonKind::Human, true),
    ] {
        doc.put_person(&person).unwrap();
    }
    doc.put_workflow(&workflow(
        ids::WORKFLOW,
        "Standard",
        vec![
            status(ids::TODO, "To do", StatusCategory::Todo, 1, false),
            status(
                ids::IN_PROGRESS,
                "In progress",
                StatusCategory::InProgress,
                2,
                false,
            ),
            status(ids::DONE, "Done", StatusCategory::Done, 3, false),
            status(
                ids::DELETED_STATUS,
                "Review",
                StatusCategory::InProgress,
                4,
                true,
            ),
        ],
    ))
    .unwrap();
    doc.put_workflow(&workflow(
        ids::OTHER_WORKFLOW,
        "Other",
        vec![status(
            ids::OTHER_STATUS,
            "Parked",
            StatusCategory::Done,
            1,
            false,
        )],
    ))
    .unwrap();
    for def in [
        field(ids::TEXT, "Text", FieldType::Text, Vec::new()),
        field(ids::NUMBER, "Number", FieldType::Number, Vec::new()),
        field(ids::DATE, "Date", FieldType::Date, Vec::new()),
        field(
            ids::SINGLE,
            "Single",
            FieldType::SingleSelect,
            options(ids::SINGLE_OPTION),
        ),
        field(
            ids::MULTI,
            "Multi",
            FieldType::MultiSelect,
            options(ids::MULTI_OPTION),
        ),
        field(ids::PERSON, "Person", FieldType::Person, Vec::new()),
        field(ids::CHECKBOX, "Checkbox", FieldType::Checkbox, Vec::new()),
        field(ids::URL, "Url", FieldType::Url, Vec::new()),
        field(ids::LEGACY, "Legacy", FieldType::Text, Vec::new()),
    ] {
        doc.put_field(&def).unwrap();
    }

    let mut rng = Rng::new(0x4B45_454C);
    let mut valid_values = BTreeSet::new();
    let mut ignored_values = 0;
    let enabled: Vec<FieldId> = (ids::TEXT..=ids::LEGACY).map(id).collect();
    let prefixes = ["AAA", "BBB", "CCC"];
    for (n, prefix) in prefixes.iter().enumerate() {
        let mut project = Node {
            id: id(ids::NODE + u32::try_from(n).unwrap()),
            kind: NodeKind::Project,
            title: format!("Project {prefix}"),
            key: prefix.parse().unwrap(),
            key_aliases: Vec::new(),
            status: None,
            workflow: Some(id(ids::WORKFLOW)),
            enabled_fields: enabled.clone(),
            next_item_number: Some(1),
            assignees: BTreeSet::new(),
            start_date: None,
            due_date: None,
            priority: None,
            rank: Rank::first(),
            field_values: BTreeMap::new(),
            attachments: Vec::new(),
            audit: audit(),
            tombstone: None,
        };
        if n == 2 {
            project.workflow = Some(id(ids::OTHER_WORKFLOW));
        }
        doc.create_node(&project, None, Position::Last).unwrap();
    }

    let mut last_epic: [Option<NodeId>; 3] = [None; 3];
    let mut last_task: [Option<NodeId>; 3] = [None; 3];
    let mut last_rank: [Rank; 3] = [Rank::first(), Rank::first(), Rank::first()];
    let mut descriptions = Vec::new();
    for i in 0..items {
        let p = i % 3;
        let j = i / 3;
        let node_id: NodeId = id(ids::NODE + 3 + u32::try_from(i).unwrap());
        let project: NodeId = id(ids::NODE + u32::try_from(p).unwrap());
        let (kind, parent) = match j % 10 {
            0 => (NodeKind::Epic, project),
            1..=3 => (NodeKind::Task, last_epic[p].unwrap_or(project)),
            4 => (NodeKind::Task, project),
            _ => (
                NodeKind::Subtask,
                last_task[p].expect("a task precedes a subtask"),
            ),
        };
        let status_n = match rng.below(12) {
            0 => ids::UNKNOWN_STATUS,
            1 => ids::OTHER_STATUS,
            2 => ids::DELETED_STATUS,
            3..=5 => ids::TODO,
            6 | 7 => ids::IN_PROGRESS,
            _ => ids::DONE,
        };
        last_rank[p] = Rank::after(&last_rank[p]);
        let mut node = Node {
            id: node_id,
            kind,
            title: format!("Item {i} of {}", prefixes[p]),
            key: format!("{}-{}", prefixes[p], j + 1).parse().unwrap(),
            key_aliases: if i % 50 == 7 {
                vec![format!("{}-{}", prefixes[p], 900 + j).parse().unwrap()]
            } else {
                Vec::new()
            },
            status: Some(id(status_n)),
            workflow: None,
            enabled_fields: Vec::new(),
            next_item_number: None,
            assignees: BTreeSet::new(),
            start_date: (i % 3 == 0).then(|| date(i)),
            due_date: (i % 3 == 0).then(|| date(i + 5)),
            priority: [
                None,
                Some(Priority::Low),
                Some(Priority::Medium),
                Some(Priority::High),
                Some(Priority::Urgent),
            ][rng.below(5)],
            rank: last_rank[p].clone(),
            field_values: BTreeMap::new(),
            attachments: Vec::new(),
            audit: audit(),
            tombstone: (i % 17 == 5).then(tombstone),
        };
        for who in [0x100, 0x101, 0x102, 0x103] {
            if rng.below(4) == 0 {
                node.assignees.insert(id::<PersonId>(who));
            }
        }
        fill_values(
            &mut node,
            i,
            &mut rng,
            &mut valid_values,
            &mut ignored_values,
        );
        doc.create_node(&node, Some(parent), Position::Last)
            .unwrap();
        match kind {
            NodeKind::Epic => last_epic[p] = Some(node_id),
            NodeKind::Task => last_task[p] = Some(node_id),
            _ => {}
        }
        if i % 4 == 1 {
            descriptions.push((
                node_id,
                format!("Description of item {i}: Größe & Überblick"),
            ));
        }
    }
    for (node, text) in descriptions {
        doc.splice_description(node, 0, 0, &text).unwrap();
    }
    commit(&mut doc, 1);
    Generated {
        doc,
        valid_values,
        ignored_values,
        items,
    }
}

fn expect_row(set: &mut BTreeSet<String>, node: NodeId, field: u32, ordinal: usize, repr: &str) {
    set.insert(format!("{node}|{}|{ordinal}|{repr}", id::<FieldId>(field)));
}

fn fill_values(
    node: &mut Node,
    i: usize,
    rng: &mut Rng,
    valid: &mut BTreeSet<String>,
    ignored: &mut usize,
) {
    let node_id = node.id;
    let put = |node: &mut Node, field: u32, value: &FieldValue| {
        node.field_values.insert(id(field), value.to_json());
    };
    if rng.below(3) != 0 {
        let text = format!("note {i}");
        put(node, ids::TEXT, &FieldValue::Text(text.clone()));
        expect_row(valid, node_id, ids::TEXT, 0, &format!("text:text={text}"));
    }
    if rng.below(3) != 0 {
        let number = f64::from(u32::try_from(i).unwrap()) / 4.0;
        put(node, ids::NUMBER, &FieldValue::Number(number));
        expect_row(
            valid,
            node_id,
            ids::NUMBER,
            0,
            &format!("number:number={number}"),
        );
    } else if i.is_multiple_of(7) {
        // Written as another type than the field's: kept in the document, no row.
        put(
            node,
            ids::NUMBER,
            &FieldValue::Text("not a number".to_owned()),
        );
        *ignored += 1;
    }
    if rng.below(3) != 0 {
        let day = date(i + 40);
        put(node, ids::DATE, &FieldValue::Date(day));
        expect_row(valid, node_id, ids::DATE, 0, &format!("date:date={day}"));
    }
    match rng.below(4) {
        0 => {
            let option: OptionId =
                id(ids::SINGLE_OPTION + 1 + u32::try_from(rng.below(4)).unwrap());
            put(node, ids::SINGLE, &FieldValue::SingleSelect(option));
            expect_row(
                valid,
                node_id,
                ids::SINGLE,
                0,
                &format!("single_select:option={option}"),
            );
        }
        1 => {
            // An option the field never had.
            put(
                node,
                ids::SINGLE,
                &FieldValue::SingleSelect(id(ids::SINGLE_OPTION + 9)),
            );
            *ignored += 1;
        }
        _ => {}
    }
    match rng.below(4) {
        0 => {
            let first = 1 + u32::try_from(rng.below(2)).unwrap();
            let chosen: Vec<OptionId> = [first, first + 2]
                .iter()
                .map(|n| id(ids::MULTI_OPTION + n))
                .collect();
            put(node, ids::MULTI, &FieldValue::MultiSelect(chosen.clone()));
            for (ordinal, option) in chosen.iter().enumerate() {
                expect_row(
                    valid,
                    node_id,
                    ids::MULTI,
                    ordinal,
                    &format!("multi_select:option={option}"),
                );
            }
        }
        1 => {
            // No options chosen: nothing to index, nothing invalid either.
            put(node, ids::MULTI, &FieldValue::MultiSelect(Vec::new()));
        }
        _ => {}
    }
    if rng.below(3) == 0 {
        let who: PersonId = id(0x100 + u32::try_from(rng.below(3)).unwrap());
        put(node, ids::PERSON, &FieldValue::Person(who));
        expect_row(
            valid,
            node_id,
            ids::PERSON,
            0,
            &format!("person:person={who}"),
        );
    }
    if rng.below(2) == 0 {
        let flag = rng.below(2) == 0;
        put(node, ids::CHECKBOX, &FieldValue::Checkbox(flag));
        expect_row(
            valid,
            node_id,
            ids::CHECKBOX,
            0,
            &format!("checkbox:bool={}", i32::from(flag)),
        );
    }
    if rng.below(3) == 0 {
        let url = format!("https://example.test/{i}");
        put(node, ids::URL, &FieldValue::Url(url.clone()));
        expect_row(valid, node_id, ids::URL, 0, &format!("url:text={url}"));
    } else if i.is_multiple_of(11) {
        put(
            node,
            ids::URL,
            &FieldValue::Url("ftp://example.test".to_owned()),
        );
        *ignored += 1;
    }
    if i.is_multiple_of(5) {
        // A deleted field's value stays in the document and in the index.
        put(node, ids::LEGACY, &FieldValue::Text("old".to_owned()));
        expect_row(valid, node_id, ids::LEGACY, 0, "text:text=old");
    }
    if i.is_multiple_of(13) {
        // A field the document does not define.
        put(node, ids::UNDEFINED, &FieldValue::Text("orphan".to_owned()));
        *ignored += 1;
    }
}

/// The `field_values` rows of an index file in the form the generator's ledger uses.
pub fn value_rows(conn: &Connection) -> Vec<String> {
    let mut stmt = conn
        .prepare(
            "SELECT node_id, field_id, ordinal, field_type, value_text, value_number, value_date, \
             value_bool, value_option, value_person FROM field_values",
        )
        .unwrap();
    let rows = stmt
        .query_map([], |row| {
            let columns: [(&str, Option<String>); 6] = [
                ("text", row.get::<_, Option<String>>(4)?),
                (
                    "number",
                    row.get::<_, Option<f64>>(5)?.map(|n| n.to_string()),
                ),
                ("date", row.get::<_, Option<String>>(6)?),
                ("bool", row.get::<_, Option<i64>>(7)?.map(|n| n.to_string())),
                ("option", row.get::<_, Option<String>>(8)?),
                ("person", row.get::<_, Option<String>>(9)?),
            ];
            let set: Vec<String> = columns
                .iter()
                .filter_map(|(name, value)| value.as_ref().map(|v| format!("{name}={v}")))
                .collect();
            assert_eq!(set.len(), 1, "exactly one typed column is set: {set:?}");
            Ok(format!(
                "{}|{}|{}|{}:{}",
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, i64>(2)?,
                row.get::<_, String>(3)?,
                set[0],
            ))
        })
        .unwrap();
    rows.map(Result::unwrap).collect()
}

/// Every table of the index file, rows rendered and sorted: two indexes of the same document
/// give equal dumps. The FTS shadow tables are left out; the `nodes_fts` table itself is in. A
/// text that holds a NUL byte is written as `T` and the hex of its bytes, because `quote()` ends
/// it at the first NUL.
pub fn canonical_dump(path: &Path) -> BTreeMap<String, Vec<String>> {
    let conn = Connection::open(path).unwrap();
    let tables: Vec<String> = conn
        .prepare(
            "SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite\\_%' \
             ESCAPE '\\' AND name NOT LIKE 'nodes\\_fts\\_%' ESCAPE '\\' ORDER BY name",
        )
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    let mut dump = BTreeMap::new();
    for table in tables {
        let columns: Vec<String> = conn
            .prepare(&format!("SELECT name FROM pragma_table_info('{table}')"))
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        let rendered = columns
            .iter()
            .map(|c| {
                format!(
                    "CASE WHEN typeof({c}) = 'text' AND instr(CAST({c} AS BLOB), x'00') > 0 \
                     THEN 'T' || hex({c}) ELSE quote({c}) END"
                )
            })
            .collect::<Vec<_>>()
            .join(" || '|' || ");
        let mut rows: Vec<String> = conn
            .prepare(&format!("SELECT {rendered} FROM {table}"))
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        rows.sort();
        dump.insert(table, rows);
    }
    dump
}
