//! The CSV import: tasks of one project from a table such as [`Core::export_csv`] writes, as
//! `docs/export-format.md` documents the reading of it.
//!
//! It has two steps. [`Core::plan_csv_import`] reads the file and says, row by row, what would be
//! created and every problem there is; it writes nothing, so it works on a read-only workspace.
//! [`Core::apply_csv_import`] runs a plan without problems as one batch, through the path every
//! command takes: one commit of the caller, checked by the rules of `CreateItem` and
//! `SetDescription`, with their history, undo and change event. It creates items only; no person,
//! status, field or option.
//!
//! The items name each other (a row's parent is often another row), and the ID of an item is
//! drawn while its creation is planned, so the batch is planned one command at a time instead of
//! being built as a [`Command::Batch`] up front.
//!
//! A plan belongs to the document version it was made against. An apply first takes in what other
//! processes wrote and refuses the plan when the document is at another version, so nothing is
//! written that was checked against a state the workspace has left.
//!
//! The file is untrusted. It is read once, up to [`MAX_IMPORT_BYTES`], [`MAX_IMPORT_ROWS`] and
//! [`MAX_IMPORT_COLUMNS`], and nothing in it names another file.

use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::{self, BufRead, BufReader, Cursor, Read};

use ::csv::{ByteRecord, ReaderBuilder};
use keel_domain::node::TITLE_MAX_CHARS;
use keel_domain::{
    AuthorContext, FieldDef, FieldId, FieldLookup, FieldType, LocalDate, NodeError, NodeId,
    NodeKey, NodeKind, PersonId, Priority, StatusId, Write, allowed_parent, check_required,
    validate_raw,
};
use keel_store::WorkspaceDoc;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::commands::{BatchPlanner, Command, Env, LastRanks, Place, Plan};
use crate::core::{Core, Executed};
use crate::csv::{
    AFTER_FIELDS, BEFORE_FIELDS, PRIORITY, SEPARATOR, check_live_project, kind_text, priority_text,
    unguarded,
};
use crate::error::{KeelError, ValidationError};
use crate::event::Version;
use crate::query::{Query, QueryResult};
use crate::resolve::{resolve_option, resolve_person, resolve_status};

/// The most rows an import takes, the header and rows without any text not counted.
pub const MAX_IMPORT_ROWS: usize = 5_000;
/// The largest file an import reads, in bytes.
pub const MAX_IMPORT_BYTES: u64 = 32 * 1024 * 1024;
/// The most cells a row of an imported file may have.
pub const MAX_IMPORT_COLUMNS: usize = 200;

/// The longest header line, in bytes.
const MAX_HEADER_BYTES: usize = 64 * 1024;
/// The longest name of a column, in characters, which every problem of the column repeats.
const MAX_COLUMN_NAME_CHARS: usize = 200;
/// How much of a cell or a name a problem repeats.
const MAX_SHOWN_CHARS: usize = 80;
/// How many rows of a cycle a problem lists.
const MAX_SHOWN_ROWS: usize = 10;

const BOM: &[u8] = b"\xEF\xBB\xBF";

/// What separates the cells of a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub enum CsvDelimiter {
    #[serde(rename = ",")]
    Comma,
    #[serde(rename = ";")]
    Semicolon,
}

impl CsvDelimiter {
    const fn byte(self) -> u8 {
        match self {
            Self::Comma => b',',
            Self::Semicolon => b';',
        }
    }
}

/// Which column of a file is read as what.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(deny_unknown_fields)]
pub struct CsvColumnMapping {
    /// The name of the column in the header row, compared ignoring case.
    pub column: String,
    /// `key`, `title`, `type`, `parent`, `status`, `priority`, `assignees`, `start`, `due`,
    /// `description`, or a field of the project by name or ID; `field:<name or ID>` is a field
    /// whose name is one of those words. Empty, or only white space, means the column is not
    /// read: no field can have such a name.
    pub target: String,
}

/// Which column of a file is read as what, the column given by its place in the header, which
/// tells apart two columns of one name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(deny_unknown_fields)]
pub struct CsvPositionMapping {
    /// The place of the column in the header row, counted from 0: its index in
    /// [`CsvImportPlan::columns`].
    pub position: u32,
    /// The name of the column at that place, compared as [`CsvColumnMapping::column`] is. A
    /// mapping made for another header is a problem instead of reading another column.
    pub column: String,
    /// As [`CsvColumnMapping::target`].
    pub target: String,
}

/// How a file is read.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(deny_unknown_fields)]
pub struct CsvImportOptions {
    /// The columns that are not to be read by their names.
    pub map: Vec<CsvColumnMapping>,
    /// The same for columns given by their place, which reaches each of two columns of one name.
    pub map_at: Vec<CsvPositionMapping>,
    /// `None` reads it from the header line.
    pub delimiter: Option<CsvDelimiter>,
}

/// One thing that keeps a file from being imported.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct CsvProblem {
    /// The row, the header being row 1. A row with line breaks inside quotes is one row, and an
    /// empty line is none. It crosses to TypeScript as a `number`, exact because a file of
    /// [`MAX_IMPORT_BYTES`] has fewer rows than 2^53.
    #[cfg_attr(feature = "specta", specta(type = keel_domain::wire::FiniteNumber))]
    pub row: u64,
    /// The column as the header names it, or `None` for a problem of the row as a whole.
    pub column: Option<String>,
    /// What is wrong, in words every client can show: it names no client's way of putting it
    /// right.
    pub reason: String,
    /// `None` for a problem no client has its own remedy for.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fault: Option<CsvFault>,
}

/// The problems whose remedy each client words its own way, such as with its control for the
/// columns or its syntax for a mapping. A client tells them apart by this and not by the text of
/// [`CsvProblem::reason`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "snake_case")]
pub enum CsvFault {
    /// No column is read as the title.
    NoTitle,
    /// A column named as the title is left out, and no other column is read as the title.
    TitleIgnored,
    /// The target of a mapping is the name of more than one field.
    AmbiguousField,
    /// The column of a mapping by name is the name of more than one column.
    AmbiguousColumn,
}

/// How a column of a file is read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "snake_case")]
pub enum CsvColumnKind {
    /// As a column of the export.
    Fixed,
    /// As a custom field.
    Field,
    /// Not at all, as a mapping says.
    Ignored,
    /// Not at all, though no mapping leaves it out: its name is none the import reads, another
    /// column has its target, or a problem of the plan keeps it from one.
    Unmapped,
}

/// One column of the file and how it is read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct CsvImportColumn {
    /// The name of the column in the header row.
    pub column: String,
    pub kind: CsvColumnKind,
    /// The column name of the export, or the name of the field; `None` for a column that is not
    /// read.
    pub target: Option<String>,
    /// The ID of the field, for a column of [`CsvColumnKind::Field`].
    pub field: Option<FieldId>,
}

/// What an item of the file goes under, when that is not the project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum CsvImportParent {
    /// The item another row creates.
    Row {
        #[cfg_attr(feature = "specta", specta(type = keel_domain::wire::FiniteNumber))]
        row: u64,
    },
    /// An item the project has.
    Item { key: String, id: NodeId },
}

/// One custom value of a row.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct CsvImportField {
    pub field: FieldId,
    /// The name of the field, which another field can have too.
    pub name: String,
    /// The value as the file has it.
    pub value: String,
}

/// What one row would create.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct CsvImportRow {
    #[cfg_attr(feature = "specta", specta(type = keel_domain::wire::FiniteNumber))]
    pub row: u64,
    #[serde(rename = "type")]
    pub kind: NodeKind,
    pub title: String,
    /// `None` for an item directly under the project.
    pub parent: Option<CsvImportParent>,
    /// The name of the status, or `None` for the workflow's initial one.
    pub status: Option<String>,
    pub assignees: Vec<String>,
    pub start_date: Option<LocalDate>,
    pub due_date: Option<LocalDate>,
    /// Every custom value the row writes, in the order of the project's fields.
    pub fields: Vec<CsvImportField>,
    pub description: String,
    #[serde(skip)]
    values: RowValues,
}

/// The same row as the commands take it.
#[derive(Debug, Clone, PartialEq, Default)]
struct RowValues {
    under: Under,
    status: Option<StatusId>,
    priority: Option<Priority>,
    assignees: BTreeSet<PersonId>,
    fields: BTreeMap<FieldId, Value>,
}

/// Where a row's item goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Under {
    #[default]
    Project,
    /// The item of the row at this place in the plan's rows.
    Row(usize),
    Item(NodeId, NodeKind),
    /// The parent cell names nothing; the row has a problem.
    Unknown,
}

/// What an import of a file would do.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct CsvImportPlan {
    pub project: NodeId,
    pub delimiter: CsvDelimiter,
    /// Every column of the file, in the order of the header: the index of one is its
    /// [`CsvPositionMapping::position`].
    pub columns: Vec<CsvImportColumn>,
    /// The names of the [`CsvColumnKind::Unmapped`] columns, in the order of the header.
    pub ignored_columns: Vec<String>,
    /// What the rows would create, in the order of the file.
    pub rows: Vec<CsvImportRow>,
    /// Every problem, by row. A plan with one is not applied.
    pub problems: Vec<CsvProblem>,
    /// The document version the plan was checked against.
    #[serde(skip)]
    version: Version,
    /// The rows in the order their items are created: a parent before its children, siblings in
    /// the order of their rows.
    #[serde(skip)]
    order: Vec<usize>,
}

/// One item an import created.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct CsvImportedItem {
    /// The row of the file it was created from.
    #[cfg_attr(feature = "specta", specta(type = keel_domain::wire::FiniteNumber))]
    pub row: u64,
    pub id: NodeId,
    /// The key Keel gave it.
    pub key: String,
}

/// What [`Core::apply_csv_import`] did.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct CsvImported {
    /// The items, in the order they were created.
    pub items: Vec<CsvImportedItem>,
    /// The batch as every command reports it; its `change` is `None` for a file without rows.
    pub executed: Executed,
}

impl Core {
    /// Reads a CSV file into a plan of the items it would create in `project`, with every
    /// problem of the file. Nothing is written.
    ///
    /// # Errors
    ///
    /// [`KeelError::NotFound`] when the workspace has no project `project`,
    /// [`ValidationError::EntityDeleted`] when it is deleted, [`ValidationError::ImportFile`]
    /// for a source that cannot be read as a table (it is read no further then), and
    /// [`KeelError::Storage`] when the core is closed or the document cannot be read.
    pub fn plan_csv_import(
        &self,
        project: NodeId,
        source: impl Read,
        options: &CsvImportOptions,
    ) -> Result<CsvImportPlan, KeelError> {
        check_live_project(self, project)?;
        let version = self.version()?;
        let table = read_table(source, options.delimiter)?;
        let fields = fields_of(self, project)?;
        let columns = map_columns(&table.header, &fields, options);
        let listed = columns.listed();
        let mut reading = Reading {
            core: self,
            project,
            fields: &fields,
            people: people_of(self)?,
            header: &table.header,
            targets: &columns.targets,
            problems: columns.problems,
            statuses: HashMap::new(),
            persons: HashMap::new(),
        };
        let mut rows = Vec::with_capacity(table.rows.len());
        let mut links = Vec::with_capacity(table.rows.len());
        for record in &table.rows {
            let (row, link) = reading.row(record)?;
            rows.push(row);
            links.push(link);
        }
        reading.parents(&mut rows, &links)?;
        let mut problems = reading.problems;
        problems.sort_by_key(|problem| problem.row);
        let order = creation_order(&rows);
        let mut plan = CsvImportPlan {
            project,
            delimiter: table.delimiter,
            ignored_columns: listed
                .iter()
                .filter(|column| column.kind == CsvColumnKind::Unmapped)
                .map(|column| column.column.clone())
                .collect(),
            columns: listed,
            rows,
            problems,
            version,
            order,
        };
        if plan.problems.is_empty() {
            // The commands themselves have the last word, so that a plan without problems is
            // one the apply is not refused for.
            let checked = self.plan_without_writing(|doc, env, ranks| {
                plan_rows(&plan, doc, env, ranks).map(drop)
            })?;
            match checked {
                Ok(()) => {}
                Err((row, KeelError::Validation(error))) => plan.problems.push(CsvProblem {
                    row,
                    column: None,
                    reason: error.to_string(),
                    fault: None,
                }),
                Err((_, error)) => return Err(error),
            }
        }
        Ok(plan)
    }

    /// Creates the items of `plan` as one batch of `author`, after taking in what other
    /// processes wrote. See [`execute`](Self::execute) for what running a command means.
    ///
    /// # Errors
    ///
    /// [`ValidationError::ImportProblems`] for a plan with problems, [`KeelError::Conflict`]
    /// when the document is not at the version the plan was made against (plan it again), and
    /// those of [`execute`](Self::execute), [`KeelError::ReadOnly`] and
    /// [`KeelError::OlderWriter`] among them. Nothing is imported after any of them, except as
    /// [`KeelError::Recovered`] and [`KeelError::OutcomeUnknown`] say.
    pub fn apply_csv_import(
        &mut self,
        author: &AuthorContext,
        plan: &CsvImportPlan,
    ) -> Result<CsvImported, KeelError> {
        if !plan.problems.is_empty() {
            return Err(ValidationError::ImportProblems(plan.problems.len()).into());
        }
        self.take_in_keeping_damage()?;
        let mut items = Vec::new();
        let executed = self.execute_planned(author, |doc, env, ranks| {
            if doc.version()? != plan.version.0 {
                return Err(KeelError::Conflict(
                    "the workspace changed since the import was planned, so nothing is \
                     imported; plan it again"
                        .to_owned(),
                ));
            }
            let (planned, ranks, created) =
                plan_rows(plan, doc, env, ranks).map_err(|(_, error)| error)?;
            items = created;
            Ok((planned, ranks))
        })?;
        Ok(CsvImported { items, executed })
    }
}

type PlannedRows = (Plan, Option<LastRanks>, Vec<CsvImportedItem>);

/// The batch that creates the rows of `plan`, or the row that is refused and why.
fn plan_rows(
    plan: &CsvImportPlan,
    doc: &WorkspaceDoc,
    env: &Env,
    ranks: Option<LastRanks>,
) -> Result<PlannedRows, (u64, KeelError)> {
    let mut batch = BatchPlanner::new(doc, ranks);
    let mut ids: Vec<Option<NodeId>> = vec![None; plan.rows.len()];
    let mut items = Vec::with_capacity(plan.rows.len());
    for &at in &plan.order {
        let row = &plan.rows[at];
        let refused = |error| (row.row, error);
        let unplaced = || {
            refused(KeelError::Conflict(format!(
                "row {} has no item to go under",
                row.row
            )))
        };
        let parent = match row.values.under {
            Under::Project => plan.project,
            Under::Row(parent) => ids[parent].ok_or_else(unplaced)?,
            Under::Item(id, _) => id,
            Under::Unknown => return Err(unplaced()),
        };
        let created = batch
            .push(
                Command::CreateItem {
                    kind: row.kind,
                    parent,
                    title: row.title.clone(),
                    place: Place::Last,
                    status: row.values.status,
                    assignees: row.values.assignees.clone(),
                    start_date: row.start_date,
                    due_date: row.due_date,
                    priority: row.values.priority,
                    fields: row.values.fields.clone(),
                },
                env,
            )
            .map_err(refused)?;
        let Some((id, NodeKey::Item(key))) = created else {
            return Err(refused(KeelError::Conflict(format!(
                "row {} planned no item",
                row.row
            ))));
        };
        if !row.description.is_empty() {
            batch
                .push(
                    Command::SetDescription {
                        id,
                        text: row.description.clone(),
                    },
                    env,
                )
                .map_err(refused)?;
        }
        ids[at] = Some(id);
        items.push(CsvImportedItem {
            row: row.row,
            id,
            key: key.to_string(),
        });
    }
    let (planned, ranks) = batch.finish().map_err(|error| (1, error))?;
    Ok((planned, ranks, items))
}

/// The rows depth-first: each before the rows under it, those under one parent and those under
/// no row in the order of the file. Rows on a cycle are in none.
fn creation_order(rows: &[CsvImportRow]) -> Vec<usize> {
    let mut children: Vec<Vec<usize>> = vec![Vec::new(); rows.len()];
    let mut next = Vec::new();
    for (at, row) in rows.iter().enumerate() {
        match row.values.under {
            Under::Row(parent) => children[parent].push(at),
            Under::Project | Under::Item(..) | Under::Unknown => next.push(at),
        }
    }
    next.reverse();
    let mut order = Vec::with_capacity(rows.len());
    while let Some(at) = next.pop() {
        order.push(at);
        next.extend(children[at].iter().rev());
    }
    order
}

fn refusal(reason: impl Into<String>) -> KeelError {
    ValidationError::ImportFile(reason.into()).into()
}

fn unreadable(error: &dyn std::fmt::Display) -> KeelError {
    refusal(format!("it cannot be read: {error}"))
}

fn too_large() -> KeelError {
    refusal(format!(
        "it is larger than {MAX_IMPORT_BYTES} bytes; split it"
    ))
}

/// Where a CSV reader is between two quotes, as RFC 4180 has it: a `"` opens a quoted cell only
/// as its first byte, and inside one a `"` is written twice.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Quoting {
    CellStart,
    Unquoted,
    Quoted,
    QuoteInQuoted,
}

impl Quoting {
    /// The state after `byte`, or `None` when it follows the closing quote of a cell and is
    /// neither a delimiter nor a line end.
    fn after(self, byte: u8, is_delimiter: bool) -> Option<Self> {
        let ends_cell = is_delimiter || byte == b'\n' || byte == b'\r';
        let plain = if ends_cell {
            Self::CellStart
        } else {
            Self::Unquoted
        };
        match self {
            Self::CellStart | Self::QuoteInQuoted if byte == b'"' => Some(Self::Quoted),
            Self::CellStart | Self::Unquoted => Some(plain),
            Self::Quoted if byte == b'"' => Some(Self::QuoteInQuoted),
            Self::Quoted => Some(Self::Quoted),
            Self::QuoteInQuoted => ends_cell.then_some(Self::CellStart),
        }
    }
}

/// The source of the CSV reader, watching for what the reader itself takes in silence: a file or
/// a row without end, and quotes that do not balance, which would swallow rows into one cell.
struct Checked<R> {
    inner: R,
    delimiter: u8,
    quoting: Quoting,
    /// The line being read: a CR, an LF and a CR followed by an LF each end one.
    line: u64,
    /// Whether the last byte was a CR, so that an LF next to it ends no further line, also when
    /// the next read brings it.
    after_cr: bool,
    bytes: u64,
    /// The delimiters of the row being read.
    delimiters: usize,
    too_large: bool,
    too_wide: bool,
    /// The first line with text after the closing quote of a cell.
    stray_quote: Option<u64>,
}

impl<R: Read> Read for Checked<R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let count = self.inner.read(buffer)?;
        self.bytes += count as u64;
        if self.bytes > MAX_IMPORT_BYTES {
            self.too_large = true;
            return Err(io::Error::other("the file is too large"));
        }
        for &byte in &buffer[..count] {
            let is_delimiter = byte == self.delimiter;
            if let Some(next) = self.quoting.after(byte, is_delimiter) {
                self.quoting = next;
            } else {
                self.stray_quote.get_or_insert(self.line);
                self.quoting = Quoting::Unquoted;
            }
            if self.quoting == Quoting::CellStart {
                if is_delimiter {
                    self.delimiters += 1;
                    if self.delimiters >= MAX_IMPORT_COLUMNS {
                        self.too_wide = true;
                        return Err(io::Error::other("a row is too wide"));
                    }
                } else {
                    self.delimiters = 0;
                }
            }
            if byte == b'\r' || (byte == b'\n' && !self.after_cr) {
                self.line += 1;
            }
            self.after_cr = byte == b'\r';
        }
        Ok(count)
    }
}

/// Reads the header line, adding its bytes to `head`, refuses one that is too long, and says
/// what separates its cells: `given`, else `;` when more of them than of `,` are outside quotes
/// there, else `,`.
fn read_header_line(
    head: &mut Vec<u8>,
    source: &mut impl BufRead,
    given: Option<CsvDelimiter>,
) -> Result<CsvDelimiter, KeelError> {
    let mut quoting = Quoting::CellStart;
    let (mut commas, mut semicolons) = (0_usize, 0_usize);
    let mut begun = false;
    let mut at = 0;
    loop {
        if at == head.len() {
            let buffer = source.fill_buf().map_err(|error| unreadable(&error))?;
            let Some(&byte) = buffer.first() else {
                break;
            };
            source.consume(1);
            head.push(byte);
        }
        if head.len() > MAX_HEADER_BYTES {
            return Err(refusal(format!(
                "its header line is longer than {MAX_HEADER_BYTES} bytes"
            )));
        }
        let byte = head[at];
        at += 1;
        if quoting != Quoting::Quoted {
            match byte {
                b'\n' | b'\r' if begun => break,
                b',' => commas += 1,
                b';' => semicolons += 1,
                _ => {}
            }
        }
        begun |= byte != b'\n' && byte != b'\r';
        let is_delimiter = given.map_or(byte == b',' || byte == b';', |given| byte == given.byte());
        quoting = quoting
            .after(byte, is_delimiter)
            .unwrap_or(Quoting::Unquoted);
    }
    Ok(given.unwrap_or(if semicolons > commas {
        CsvDelimiter::Semicolon
    } else {
        CsvDelimiter::Comma
    }))
}

struct Table {
    delimiter: CsvDelimiter,
    /// The names of the columns, without the `'` of the formula guard.
    header: Vec<String>,
    rows: Vec<Record>,
}

struct Record {
    row: u64,
    /// `None` for a cell that is not UTF-8.
    cells: Vec<Option<String>>,
}

fn read_table(source: impl Read, delimiter: Option<CsvDelimiter>) -> Result<Table, KeelError> {
    let mut source = BufReader::new(source);
    let mut head = Vec::new();
    (&mut source)
        .take(BOM.len() as u64)
        .read_to_end(&mut head)
        .map_err(|error| unreadable(&error))?;
    if head == BOM {
        head.clear();
    }
    let delimiter = read_header_line(&mut head, &mut source, delimiter)?;
    let mut reader = ReaderBuilder::new()
        .has_headers(false)
        .flexible(true)
        .delimiter(delimiter.byte())
        .from_reader(Checked {
            inner: Cursor::new(head).chain(source),
            delimiter: delimiter.byte(),
            quoting: Quoting::CellStart,
            line: 1,
            after_cr: false,
            bytes: 0,
            delimiters: 0,
            too_large: false,
            too_wide: false,
            stray_quote: None,
        });

    let mut header: Option<Vec<String>> = None;
    let mut rows = Vec::new();
    let mut record = ByteRecord::new();
    let mut row = 0;
    loop {
        match reader.read_byte_record(&mut record) {
            Ok(true) => {}
            Ok(false) => break,
            Err(error) => {
                let checked = reader.get_ref();
                return Err(if checked.too_large {
                    too_large()
                } else if checked.too_wide {
                    refusal(format!("it has more than {MAX_IMPORT_COLUMNS} columns"))
                } else {
                    unreadable(&error)
                });
            }
        }
        row += 1;
        if header.is_none() {
            let names = record
                .iter()
                .map(|cell| std::str::from_utf8(cell).map(|name| unguarded(name).to_owned()))
                .collect::<Result<Vec<_>, _>>()
                .map_err(|_| refusal("its header row is not UTF-8 text; save it as CSV UTF-8"))?;
            if names
                .iter()
                .any(|name| name.chars().count() > MAX_COLUMN_NAME_CHARS)
            {
                return Err(refusal(format!(
                    "a column name is longer than {MAX_COLUMN_NAME_CHARS} characters"
                )));
            }
            header = Some(names);
            continue;
        }
        if record.iter().all(<[u8]>::is_empty) {
            continue;
        }
        if rows.len() == MAX_IMPORT_ROWS {
            return Err(refusal(format!(
                "it has more than {MAX_IMPORT_ROWS} rows; split it into files of at most \
                 {MAX_IMPORT_ROWS}"
            )));
        }
        rows.push(Record {
            row,
            cells: record
                .iter()
                .map(|cell| std::str::from_utf8(cell).ok().map(str::to_owned))
                .collect(),
        });
    }
    let checked = reader.get_ref();
    if let Some(line) = checked.stray_quote {
        return Err(refusal(format!(
            "line {line} has text after the closing quote of a cell; a quote inside a quoted \
             cell is written twice"
        )));
    }
    if checked.quoting == Quoting::Quoted {
        return Err(refusal("a quoted cell is not closed before the file ends"));
    }
    let header = header.ok_or_else(|| refusal("it has no header row"))?;
    Ok(Table {
        delimiter,
        header,
        rows,
    })
}

/// What a column is read as.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Target {
    Key,
    Title,
    Kind,
    Parent,
    Status,
    Priority,
    Assignees,
    Start,
    Due,
    Description,
    Field(FieldId),
}

/// The targets of [`BEFORE_FIELDS`], in that order.
const BEFORE_TARGETS: [Target; BEFORE_FIELDS.len()] = [
    Target::Key,
    Target::Title,
    Target::Kind,
    Target::Parent,
    Target::Status,
    Target::Priority,
    Target::Assignees,
    Target::Start,
    Target::Due,
];

impl Target {
    fn name(self, fields: &[FieldDef]) -> String {
        match self {
            Self::Description => AFTER_FIELDS[0].to_owned(),
            Self::Field(id) => fields
                .iter()
                .find(|field| field.id == id)
                .map_or_else(|| id.to_string(), |field| field.name.clone()),
            fixed => BEFORE_TARGETS
                .iter()
                .zip(BEFORE_FIELDS)
                .find(|(target, _)| **target == fixed)
                .map_or_else(String::new, |(_, name)| name.to_owned()),
        }
    }
}

/// A column of the export, as the import takes it.
enum Fixed {
    Read(Target),
    /// The import does not set what the column holds.
    NotSet,
}

/// The column of the export called `name`, `None` for a name that is none.
fn fixed_column(name: &str) -> Option<Fixed> {
    let wanted = fold(name);
    let [description, created, updated] = AFTER_FIELDS;
    BEFORE_FIELDS
        .iter()
        .zip(BEFORE_TARGETS)
        .find(|(fixed, _)| wanted == **fixed)
        .map(|(_, target)| Fixed::Read(target))
        .or_else(|| (wanted == description).then_some(Fixed::Read(Target::Description)))
        .or_else(|| (wanted == created || wanted == updated).then_some(Fixed::NotSet))
}

fn fold(text: &str) -> String {
    text.trim().to_lowercase()
}

/// `text` in quotes, cut when it is long.
fn shown(text: &str) -> String {
    match text.char_indices().nth(MAX_SHOWN_CHARS) {
        Some((end, _)) => format!("{:?}...", &text[..end]),
        None => format!("{text:?}"),
    }
}

/// The fields `text` names by ID or by name.
fn fields_named<'a>(fields: &'a [FieldDef], text: &str) -> Vec<&'a FieldDef> {
    let wanted = fold(text);
    fields
        .iter()
        .filter(|field| field.id.to_string() == wanted || fold(&field.name) == wanted)
        .collect()
}

/// Why a mapping's target is none.
type NoTarget = (String, Option<CsvFault>);

fn one_field(fields: &[FieldDef], text: &str, none: String) -> Result<Target, NoTarget> {
    match fields_named(fields, text)[..] {
        [] => Err((none, None)),
        [field] => Ok(Target::Field(field.id)),
        _ => Err((
            format!(
                "more than one field of the project is named {}",
                shown(text.trim())
            ),
            Some(CsvFault::AmbiguousField),
        )),
    }
}

/// The target a mapping names.
fn mapped_target(text: &str, fields: &[FieldDef]) -> Result<Target, NoTarget> {
    let text = text.trim();
    if let Some((prefix, field)) = text.split_once(':')
        && prefix.eq_ignore_ascii_case("field")
    {
        let none = format!("the project has no field {}", shown(field.trim()));
        return one_field(fields, field, none);
    }
    match fixed_column(text) {
        Some(Fixed::Read(target)) => Ok(target),
        Some(Fixed::NotSet) => Err((format!("the import does not set {}", fold(text)), None)),
        None => one_field(
            fields,
            text,
            format!(
                "{} is no column the import sets and no field of the project",
                shown(text)
            ),
        ),
    }
}

/// What each column of a header is read as, as far as it is settled.
struct Columns<'a> {
    header: &'a [String],
    fields: &'a [FieldDef],
    /// One for each column of the header.
    targets: Vec<Option<Target>>,
    /// The columns a mapping speaks of; their names say nothing more about them.
    mapped: Vec<bool>,
    /// The columns a mapping leaves out.
    ignored: Vec<bool>,
    /// The targets the mappings chose.
    asked: BTreeSet<Target>,
    problems: Vec<CsvProblem>,
}

impl Columns<'_> {
    fn problem(&mut self, column: Option<&str>, reason: String) {
        self.faulted(column, reason, None);
    }

    /// A problem of the header, with the fault a client words a remedy for.
    fn faulted(&mut self, column: Option<&str>, reason: String, fault: Option<CsvFault>) {
        self.problems.push(CsvProblem {
            row: 1,
            column: column.map(str::to_owned),
            reason,
            fault,
        });
    }

    fn map(&mut self, mapping: &CsvColumnMapping) {
        let header = self.header;
        let wanted = fold(&mapping.column);
        let found: Vec<usize> = (0..header.len())
            .filter(|at| fold(&header[*at]) == wanted)
            .collect();
        let [at] = found[..] else {
            let name = shown(&mapping.column);
            let (reason, fault) = if found.is_empty() {
                (format!("the file has no column {name}"), None)
            } else {
                (
                    format!("more than one column is named {name}"),
                    Some(CsvFault::AmbiguousColumn),
                )
            };
            self.faulted(Some(&mapping.column), reason, fault);
            return;
        };
        self.choose(at, &mapping.target);
    }

    fn map_at(&mut self, mapping: &CsvPositionMapping) {
        let header = self.header;
        let position = mapping.position;
        let found = usize::try_from(position)
            .ok()
            .and_then(|at| Some((at, header.get(at)?)));
        let reason = match found {
            Some((at, name)) if fold(name) == fold(&mapping.column) => {
                self.choose(at, &mapping.target);
                return;
            }
            Some((_, name)) => format!(
                "the column at position {position} is {}, not {}",
                shown(name),
                shown(&mapping.column)
            ),
            None => format!(
                "the file has no column at position {position}; its columns are at positions 0 \
                 to {}",
                header.len().saturating_sub(1)
            ),
        };
        self.problem(Some(&mapping.column), reason);
    }

    /// Reads the column at `at` as a mapping's `target` says.
    fn choose(&mut self, at: usize, target: &str) {
        let header = self.header;
        if self.mapped[at] {
            self.problem(Some(&header[at]), "the column is mapped twice".to_owned());
            return;
        }
        self.mapped[at] = true;
        if target.trim().is_empty() {
            self.ignored[at] = true;
            return;
        }
        match mapped_target(target, self.fields) {
            Ok(target) if self.asked.insert(target) => self.targets[at] = Some(target),
            Ok(target) => {
                let reason = format!("two columns are mapped to {}", target.name(self.fields));
                self.problem(Some(&header[at]), reason);
            }
            Err((reason, fault)) => self.faulted(Some(&header[at]), reason, fault),
        }
    }

    /// What the column at `at`, called `name`, is by its name. With `between`, it stands where
    /// the export writes the fields, so it is one of them whatever its name.
    fn by_name(&mut self, name: &str, between: bool) -> Option<Target> {
        match fixed_column(name).filter(|_| !between) {
            Some(Fixed::Read(target)) => Some(target),
            Some(Fixed::NotSet) => None,
            None => match fields_named(self.fields, name)[..] {
                [] => None,
                [field] => Some(Target::Field(field.id)),
                _ => {
                    let reason = format!(
                        "more than one field of the project is named {}; rename one",
                        shown(name)
                    );
                    self.problem(Some(name), reason);
                    None
                }
            },
        }
    }

    /// Whether the column at `at` stands where the export writes the fields.
    fn between(&self, at: usize) -> bool {
        exported_fields_start(self.header)
            .is_some_and(|start| at >= start && at < self.header.len() - AFTER_FIELDS.len())
    }

    /// Reads by their names the columns no mapping speaks of.
    fn read_names(&mut self) {
        let header = self.header;
        let mut named = BTreeSet::new();
        for (at, name) in header.iter().enumerate() {
            if self.mapped[at] {
                continue;
            }
            // A column a mapping chose for the target takes it; this one is then not read.
            let target = self.by_name(name, self.between(at));
            let Some(target) = target.filter(|target| !self.asked.contains(target)) else {
                continue;
            };
            if named.insert(target) {
                self.targets[at] = Some(target);
            } else {
                let reason = format!(
                    "more than one column is {}; rename or remove one",
                    target.name(self.fields)
                );
                self.problem(Some(name), reason);
            }
        }
    }

    /// The problem of a header of which no column is read as the title.
    fn no_title(&mut self) {
        let header = self.header;
        let left_out = (0..header.len()).find(|&at| {
            self.ignored[at]
                && !self.between(at)
                && matches!(fixed_column(&header[at]), Some(Fixed::Read(Target::Title)))
        });
        match left_out {
            Some(at) => self.faulted(
                Some(&header[at]),
                "the import needs a title and this column is ignored".to_owned(),
                Some(CsvFault::TitleIgnored),
            ),
            None => self.faulted(
                None,
                "no column is the title".to_owned(),
                Some(CsvFault::NoTitle),
            ),
        }
    }

    /// Every column of the header as the plan lists it.
    fn listed(&self) -> Vec<CsvImportColumn> {
        self.header
            .iter()
            .enumerate()
            .map(|(at, column)| {
                let target = self.targets[at];
                let (kind, field) = match target {
                    Some(Target::Field(id)) => (CsvColumnKind::Field, Some(id)),
                    Some(_) => (CsvColumnKind::Fixed, None),
                    None if self.ignored[at] => (CsvColumnKind::Ignored, None),
                    None => (CsvColumnKind::Unmapped, None),
                };
                CsvImportColumn {
                    column: column.clone(),
                    kind,
                    target: target.map(|target| target.name(self.fields)),
                    field,
                }
            })
            .collect()
    }
}

/// Where the fields start in a header that begins and ends with the fixed columns of the export,
/// with the priority column or, as exports were written before there was one, without it. The two
/// differ at the place of that column, so no header is both. `None` for any other header.
fn exported_fields_start(header: &[String]) -> Option<usize> {
    let ends = header
        .iter()
        .rev()
        .zip(AFTER_FIELDS.iter().rev())
        .all(|(name, fixed)| fold(name) == *fixed);
    [true, false].into_iter().find_map(|with_priority| {
        let before = || {
            BEFORE_FIELDS
                .into_iter()
                .filter(move |fixed| with_priority || *fixed != PRIORITY)
        };
        let start = before().count();
        (ends
            && header.len() >= start + AFTER_FIELDS.len()
            && header
                .iter()
                .zip(before())
                .all(|(name, fixed)| fold(name) == fixed))
        .then_some(start)
    })
}

/// What each column is read as: as the mappings of `options` say, and by its name where they say
/// nothing.
///
/// A header that begins and ends with the fixed columns of the export is read by position, as
/// the export writes it: the columns between are fields, also one named like a fixed column.
fn map_columns<'a>(
    header: &'a [String],
    fields: &'a [FieldDef],
    options: &CsvImportOptions,
) -> Columns<'a> {
    let mut columns = Columns {
        header,
        fields,
        targets: vec![None; header.len()],
        mapped: vec![false; header.len()],
        ignored: vec![false; header.len()],
        asked: BTreeSet::new(),
        problems: Vec::new(),
    };
    for mapping in &options.map {
        columns.map(mapping);
    }
    for mapping in &options.map_at {
        columns.map_at(mapping);
    }
    columns.read_names();
    if !columns.targets.contains(&Some(Target::Title)) {
        columns.no_title();
    }
    columns
}

fn unexpected(answer: &QueryResult) -> KeelError {
    KeelError::Storage(format!("unexpected answer to a query: {answer:?}"))
}

/// The live fields enabled for the project, in its order.
fn fields_of(core: &Core, project: NodeId) -> Result<Vec<FieldDef>, KeelError> {
    match core.query(&Query::ListFields {
        project: Some(project),
        include_deleted: false,
    })? {
        QueryResult::Fields(fields) => Ok(fields),
        other => Err(unexpected(&other)),
    }
}

/// The people: who is live, and every name, those of deleted people included.
struct People {
    ids: BTreeSet<PersonId>,
    names: Vec<String>,
}

impl FieldLookup for People {
    fn is_live_person(&self, person: PersonId) -> bool {
        self.ids.contains(&person)
    }
}

fn people_of(core: &Core) -> Result<People, KeelError> {
    match core.query(&Query::ListPeople {
        include_deleted: true,
    })? {
        QueryResult::People(people) => Ok(People {
            ids: people
                .iter()
                .filter(|person| person.is_live())
                .map(|person| person.id)
                .collect(),
            names: people
                .into_iter()
                .map(|person| person.display_name)
                .collect(),
        }),
        other => Err(unexpected(&other)),
    }
}

/// Why `text` is not one live `of`, from the refusal of its resolution. `deleted` resolves it
/// among the deleted ones too. An error that is no refusal of the text is passed on.
fn unresolved<T>(
    error: KeelError,
    text: &str,
    kind: &str,
    of: &str,
    deleted: impl FnOnce() -> Result<T, KeelError>,
) -> Result<String, KeelError> {
    let none = || format!("no {of} is named {}", shown(text));
    match error {
        KeelError::Validation(ValidationError::NoMatch { .. }) => match deleted() {
            Ok(_) | Err(KeelError::Validation(ValidationError::Ambiguous { .. })) => {
                Ok(format!("the {kind} {} is deleted", shown(text)))
            }
            Err(KeelError::Validation(ValidationError::NoMatch { .. })) => Ok(none()),
            Err(other) => Err(other),
        },
        KeelError::Validation(ValidationError::Ambiguous { .. }) => {
            Ok(format!("{} names more than one {of}", shown(text)))
        }
        other => Err(other),
    }
}

/// The values of a cell that holds several, or why they cannot be told apart: a name of `names`
/// that holds the separator reads like two.
fn several<'a, 'n>(
    cell: &'a str,
    mut names: impl Iterator<Item = &'n str>,
) -> Result<Vec<&'a str>, String> {
    let separator = SEPARATOR.trim();
    let folded = fold(cell);
    if names.any(|name| name.contains(separator) && folded.contains(&fold(name))) {
        return Err(format!(
            "a name that holds a {separator} cannot be told apart from two names"
        ));
    }
    Ok(cell
        .split(separator)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .collect())
}

/// What a resolved text stands for, or why it stands for nothing.
type Named<T> = Result<(T, String), String>;

/// What the rows name each other by.
struct Links {
    key: String,
    parent: String,
    /// Whether the type cell could be read.
    kind_known: bool,
}

/// The state of reading the rows of one file.
struct Reading<'a> {
    core: &'a Core,
    project: NodeId,
    fields: &'a [FieldDef],
    people: People,
    header: &'a [String],
    targets: &'a [Option<Target>],
    problems: Vec<CsvProblem>,
    statuses: HashMap<String, Named<StatusId>>,
    persons: HashMap<String, Named<PersonId>>,
}

impl<'a> Reading<'a> {
    fn column(&self, target: Target) -> Option<usize> {
        self.targets.iter().position(|held| *held == Some(target))
    }

    fn problem(&mut self, row: u64, column: Option<usize>, reason: impl Into<String>) {
        self.problems.push(CsvProblem {
            row,
            column: column.map(|at| self.header[at].clone()),
            reason: reason.into(),
            fault: None,
        });
    }

    /// The column of `target` and the value of its cell, `None` when no column is read as it or
    /// the cell is not UTF-8, which is a problem.
    fn cell<'r>(&mut self, record: &'r Record, target: Target) -> Option<(usize, &'r str)> {
        let at = self.column(target)?;
        match record.cells.get(at) {
            Some(Some(cell)) => Some((at, unguarded(cell))),
            Some(None) => {
                self.problem(
                    record.row,
                    Some(at),
                    "not UTF-8 text; save the file as CSV UTF-8",
                );
                None
            }
            None => Some((at, "")),
        }
    }

    fn status(&mut self, text: &str) -> Result<Named<StatusId>, KeelError> {
        if let Some(known) = self.statuses.get(text) {
            return Ok(known.clone());
        }
        let found = match resolve_status(self.core, self.project, text, false) {
            Ok(status) => Ok((status.id, status.name)),
            Err(error) => Err(unresolved(
                error,
                text,
                "status",
                "status of the project's workflow",
                || resolve_status(self.core, self.project, text, true),
            )?),
        };
        self.statuses.insert(text.to_owned(), found.clone());
        Ok(found)
    }

    fn person(&mut self, text: &str) -> Result<Named<PersonId>, KeelError> {
        if let Some(known) = self.persons.get(text) {
            return Ok(known.clone());
        }
        let found = match resolve_person(self.core, text, false) {
            Ok(person) => Ok((person.id, person.display_name)),
            Err(error) => Err(unresolved(error, text, "person", "person", || {
                resolve_person(self.core, text, true)
            })?),
        };
        self.persons.insert(text.to_owned(), found.clone());
        Ok(found)
    }

    /// One row as it would be created, but for its parent.
    fn row(&mut self, record: &Record) -> Result<(CsvImportRow, Links), KeelError> {
        let row = record.row;
        let before = self.problems.len();
        let mut values = RowValues::default();

        let key = self
            .cell(record, Target::Key)
            .map_or("", |(_, cell)| cell.trim());
        let parent = self
            .cell(record, Target::Parent)
            .map_or("", |(_, cell)| cell.trim());

        let title = match self.cell(record, Target::Title) {
            Some((at, cell)) => {
                let chars = cell.chars().count();
                if cell.trim().is_empty() {
                    self.problem(row, Some(at), NodeError::EmptyTitle.to_string());
                } else if chars > TITLE_MAX_CHARS {
                    self.problem(row, Some(at), NodeError::TitleTooLong { chars }.to_string());
                }
                cell.to_owned()
            }
            None => String::new(),
        };

        let (kind, kind_known) = match self.cell(record, Target::Kind) {
            Some((at, cell)) => match fold(cell).as_str() {
                "" | "task" => (NodeKind::Task, true),
                "epic" => (NodeKind::Epic, true),
                "subtask" => (NodeKind::Subtask, true),
                _ => {
                    let reason = format!("{} is not epic, task or subtask", shown(cell));
                    self.problem(row, Some(at), reason);
                    (NodeKind::Task, false)
                }
            },
            None => (NodeKind::Task, true),
        };

        let mut status = None;
        if let Some((at, cell)) = self.cell(record, Target::Status)
            && !cell.trim().is_empty()
        {
            match self.status(cell.trim())? {
                Ok((id, name)) => {
                    values.status = Some(id);
                    status = Some(name);
                }
                Err(reason) => self.problem(row, Some(at), reason),
            }
        }

        self.priority(record, &mut values);
        let assignees = self.assignees(record, &mut values)?;
        let start_date = self.date(record, Target::Start);
        let due_date = self.date(record, Target::Due);
        if let (Some(start), Some(due)) = (start_date, due_date)
            && due < start
        {
            let reason = NodeError::DueBeforeStart { start, due }.to_string();
            self.problem(row, self.column(Target::Due), reason);
        }
        let description = self
            .cell(record, Target::Description)
            .map_or_else(String::new, |(_, cell)| cell.to_owned());
        let fields = self.custom(record, &mut values)?;

        let mut links = Links {
            key: key.to_owned(),
            parent: parent.to_owned(),
            kind_known,
        };
        if record.cells.len() != self.header.len() {
            // The cells are not where the header says, so nothing else about them is told; the
            // key still names the row for the others.
            self.problems.truncate(before);
            let reason = format!(
                "the row has {} cells and the header has {}",
                record.cells.len(),
                self.header.len()
            );
            self.problem(row, None, reason);
            links.parent.clear();
            links.kind_known = false;
        }
        Ok((
            CsvImportRow {
                row,
                kind,
                title,
                parent: None,
                status,
                assignees,
                start_date,
                due_date,
                fields,
                description,
                values,
            },
            links,
        ))
    }

    fn priority(&mut self, record: &Record, values: &mut RowValues) {
        let Some((at, cell)) = self.cell(record, Target::Priority) else {
            return;
        };
        let wanted = fold(cell);
        if wanted.is_empty() {
            return;
        }
        values.priority = [
            Priority::Low,
            Priority::Medium,
            Priority::High,
            Priority::Urgent,
        ]
        .into_iter()
        .find(|priority| priority_text(*priority) == wanted);
        if values.priority.is_none() {
            let reason = format!("{} is not low, medium, high or urgent", shown(cell.trim()));
            self.problem(record.row, Some(at), reason);
        }
    }

    fn assignees(
        &mut self,
        record: &Record,
        values: &mut RowValues,
    ) -> Result<Vec<String>, KeelError> {
        let mut assignees = Vec::new();
        let Some((at, cell)) = self.cell(record, Target::Assignees) else {
            return Ok(assignees);
        };
        let wanted: Vec<&str> = match several(cell, self.people.names.iter().map(String::as_str)) {
            Ok(wanted) => wanted,
            Err(reason) => {
                self.problem(record.row, Some(at), reason);
                return Ok(assignees);
            }
        };
        // A name repeated in the cell is looked up once, and the first that names nobody ends
        // the cell, so that the work does not grow with the length of the cell.
        let mut seen = BTreeSet::new();
        for text in wanted {
            if !seen.insert(fold(text)) {
                continue;
            }
            match self.person(text)? {
                Ok((id, name)) => {
                    if values.assignees.insert(id) {
                        assignees.push(name);
                    }
                }
                Err(reason) => {
                    self.problem(record.row, Some(at), reason);
                    break;
                }
            }
        }
        Ok(assignees)
    }

    fn date(&mut self, record: &Record, target: Target) -> Option<LocalDate> {
        let (at, cell) = self.cell(record, target)?;
        let text = cell.trim();
        if text.is_empty() {
            return None;
        }
        let date = text.parse().ok();
        if date.is_none() {
            let reason = format!("{} is not a date YYYY-MM-DD", shown(text));
            self.problem(record.row, Some(at), reason);
        }
        date
    }

    /// The custom values of the row, and a problem for each that is refused or missing.
    fn custom(
        &mut self,
        record: &Record,
        values: &mut RowValues,
    ) -> Result<Vec<CsvImportField>, KeelError> {
        let mut cells = Vec::new();
        let fields: &'a [FieldDef] = self.fields;
        for field in fields {
            let at = self.column(Target::Field(field.id));
            let cell = self.cell(record, Target::Field(field.id));
            // A column whose cell could not be read has its problem already.
            if at.is_some() && cell.is_none() {
                continue;
            }
            let cell = cell.map_or("", |(_, cell)| cell);
            let value = match self.value(field, cell)? {
                Ok(value) => value,
                Err(reason) => {
                    self.problem(record.row, at, reason);
                    continue;
                }
            };
            let checked = match &value {
                Some(value) => match validate_raw(field, value, &self.people) {
                    Ok(checked) => Some(checked),
                    Err(error) => {
                        self.problem(record.row, at, error.to_string());
                        continue;
                    }
                },
                None => None,
            };
            if check_required(field, checked.as_ref(), Write::Create).is_err() {
                self.problems.push(CsvProblem {
                    row: record.row,
                    column: Some(
                        at.map_or_else(|| field.name.clone(), |at| self.header[at].clone()),
                    ),
                    reason: "the field is required and has no value".to_owned(),
                    fault: None,
                });
            }
            if let Some(value) = value {
                values.fields.insert(field.id, value);
                cells.push(CsvImportField {
                    field: field.id,
                    name: field.name.clone(),
                    value: cell.to_owned(),
                });
            }
        }
        Ok(cells)
    }

    /// The text of a cell as the JSON value `CreateItem` takes for `field`, `None` for an empty
    /// one, or why the text is none. Whether the value is accepted is the field's rules'.
    fn value(
        &mut self,
        field: &FieldDef,
        cell: &str,
    ) -> Result<Result<Option<Value>, String>, KeelError> {
        let text = match field.field_type {
            FieldType::Text | FieldType::Url => cell,
            _ => cell.trim(),
        };
        if text.is_empty() {
            return Ok(Ok(None));
        }
        Ok(match field.field_type {
            FieldType::Text | FieldType::Url | FieldType::Date => {
                if field.field_type == FieldType::Date && text.parse::<LocalDate>().is_err() {
                    Err(format!("{} is not a date YYYY-MM-DD", shown(text)))
                } else {
                    Ok(Some(Value::String(text.to_owned())))
                }
            }
            FieldType::Number => text
                .parse::<f64>()
                .ok()
                .and_then(serde_json::Number::from_f64)
                .map(|number| Some(Value::Number(number)))
                .ok_or_else(|| format!("{} is not a number with a decimal point", shown(text))),
            FieldType::Checkbox => match fold(text).as_str() {
                "true" => Ok(Some(Value::Bool(true))),
                "false" => Ok(Some(Value::Bool(false))),
                _ => Err(format!("{} is not true or false", shown(text))),
            },
            FieldType::SingleSelect => option_id(field, text)?.map(|id| Some(Value::String(id))),
            FieldType::MultiSelect => several_options(field, text)?,
            FieldType::Person => self
                .person(text)?
                .map(|(id, _)| Some(Value::String(id.to_string()))),
        })
    }

    /// Settles what each row goes under, and reports what cannot be: a parent that is not
    /// there, a cycle, a place the hierarchy does not allow.
    fn parents(&mut self, rows: &mut [CsvImportRow], links: &[Links]) -> Result<(), KeelError> {
        let parent_column = self.column(Target::Parent);
        let mut keys: HashMap<String, Vec<usize>> = HashMap::new();
        for (at, link) in links.iter().enumerate() {
            if !link.key.is_empty() {
                keys.entry(fold(&link.key)).or_default().push(at);
            }
        }
        let mut items: HashMap<&str, Result<(NodeId, NodeKind, String), String>> = HashMap::new();
        for (at, link) in links.iter().enumerate() {
            let text = link.parent.as_str();
            if text.is_empty() {
                continue;
            }
            // A key of the file names its row, also when an item has the same key.
            let reason = match keys.get(&fold(text)).map(Vec::as_slice) {
                Some(&[parent]) => {
                    rows[at].values.under = Under::Row(parent);
                    rows[at].parent = Some(CsvImportParent::Row {
                        row: rows[parent].row,
                    });
                    continue;
                }
                Some(_) => format!("more than one row has the key {}", shown(text)),
                None => {
                    let found = match items.entry(text) {
                        Entry::Occupied(known) => known.into_mut(),
                        Entry::Vacant(free) => free.insert(self.item(text)?),
                    };
                    match found {
                        Ok((id, kind, key)) => {
                            rows[at].values.under = Under::Item(*id, *kind);
                            rows[at].parent = Some(CsvImportParent::Item {
                                key: key.clone(),
                                id: *id,
                            });
                            continue;
                        }
                        Err(reason) => reason.clone(),
                    }
                }
            };
            rows[at].values.under = Under::Unknown;
            self.problem(rows[at].row, parent_column, reason);
        }

        let cycling = self.cycles(rows, parent_column);
        for (at, row) in rows.iter().enumerate() {
            if cycling.contains(&at) || !links[at].kind_known {
                continue;
            }
            let above = match row.values.under {
                Under::Project => NodeKind::Project,
                Under::Row(parent) if links[parent].kind_known => rows[parent].kind,
                Under::Item(_, kind) => kind,
                Under::Row(_) | Under::Unknown => continue,
            };
            if allowed_parent(row.kind, above) {
                continue;
            }
            let reason = if above == NodeKind::Project {
                format!("{} cannot be directly under the project", a(row.kind))
            } else {
                format!("{} cannot be under {}", a(row.kind), a(above))
            };
            self.problem(row.row, parent_column, reason);
        }
        Ok(())
    }

    /// The item of the project whose key is `text`.
    fn item(&self, text: &str) -> Result<Result<(NodeId, NodeKind, String), String>, KeelError> {
        let answer = self.core.query(&Query::ItemByKey {
            key: text.to_owned(),
            include_deleted: false,
        })?;
        let QueryResult::Item(found) = answer else {
            return Err(unexpected(&answer));
        };
        Ok(match found {
            Some(detail) if detail.project == self.project => Ok((
                detail.node.id,
                detail.node.kind,
                detail.node.key.to_string(),
            )),
            Some(_) => Err(format!("{} is an item of another project", shown(text))),
            None => Err(format!(
                "no row of the file and no item of the project has the key {}",
                shown(text)
            )),
        })
    }

    /// The rows that are their own ancestors, each reported.
    fn cycles(&mut self, rows: &[CsvImportRow], parent_column: Option<usize>) -> BTreeSet<usize> {
        let above = |at: usize| match rows[at].values.under {
            Under::Row(parent) => Some(parent),
            _ => None,
        };
        let mut cycling = BTreeSet::new();
        // Per row, the walk that first came by it; 0 for none yet.
        let mut walk = vec![0_usize; rows.len()];
        for from in 0..rows.len() {
            let mut path = Vec::new();
            let mut next = Some(from);
            while let Some(at) = next.filter(|at| walk[*at] == 0) {
                walk[at] = from + 1;
                path.push(at);
                next = above(at);
            }
            let Some(start) = next.filter(|at| walk[*at] == from + 1) else {
                continue;
            };
            let first = path.iter().position(|at| *at == start).unwrap_or(0);
            let mut members = path.split_off(first);
            members.sort_unstable();
            let reason = if members.len() == 1 {
                "the row names itself as its parent".to_owned()
            } else {
                let mut listed: Vec<String> = members
                    .iter()
                    .take(MAX_SHOWN_ROWS)
                    .map(|at| rows[*at].row.to_string())
                    .collect();
                if members.len() > MAX_SHOWN_ROWS {
                    listed.push("...".to_owned());
                }
                format!("the parents of rows {} form a cycle", listed.join(", "))
            };
            for at in members {
                self.problem(rows[at].row, parent_column, reason.clone());
                cycling.insert(at);
            }
        }
        cycling
    }
}

/// The ID of the live option of `field` that `text` names, or why it names none.
fn option_id(field: &FieldDef, text: &str) -> Result<Result<String, String>, KeelError> {
    Ok(match resolve_option(field, text, false) {
        Ok(option) => Ok(option.id.to_string()),
        Err(error) => Err(unresolved(
            error,
            text,
            "option",
            "option of the field",
            || resolve_option(field, text, true),
        )?),
    })
}

/// The options a multi select cell names, as the JSON array `CreateItem` takes. The first text
/// that names none, or names one named before, ends the cell, so that no more IDs are gathered
/// than the field has options.
fn several_options(
    field: &FieldDef,
    cell: &str,
) -> Result<Result<Option<Value>, String>, KeelError> {
    let names = field.options.iter().map(|option| option.name.as_str());
    let wanted = match several(cell, names) {
        Ok(wanted) => wanted,
        Err(reason) => return Ok(Err(reason)),
    };
    let mut chosen = BTreeSet::new();
    let mut ids = Vec::new();
    for text in wanted {
        match option_id(field, text)? {
            Ok(id) if chosen.insert(id.clone()) => ids.push(Value::String(id)),
            Ok(_) => return Ok(Err("the same option is chosen more than once".to_owned())),
            Err(reason) => return Ok(Err(reason)),
        }
    }
    Ok(Ok((!ids.is_empty()).then_some(Value::Array(ids))))
}

/// The kind with its article.
fn a(kind: NodeKind) -> String {
    let article = if kind == NodeKind::Epic { "an" } else { "a" };
    format!("{article} {}", kind_text(kind))
}
