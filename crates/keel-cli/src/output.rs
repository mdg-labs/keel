//! What a command prints: one JSON value, text for people, or the CSV of `keel export csv`.
//!
//! The JSON of a read is the core's own view types, serialized as they are (`task show` adds the
//! task's dependencies, `dependencies::TaskShown`); a write prints what `write::Written`
//! holds. The text is made here, and every piece of data in it (a title, a name, a description,
//! a value) goes through [`clean`]: the data was written by someone else, and a line break in a
//! title must not forge a line, nor an escape sequence drive the terminal.
//!
//! Two answers are handed on as they were written elsewhere and do not go through [`clean`].
//! [`Answer::Json`] is JSON with or without `--json`, with only JSON's own escaping, so direction
//! marks stay as stored. [`Answer::Csv`] is CSV with or without `--json`, a file's content: it
//! holds stored text as it is, apart from the `'` before a cell a spreadsheet would run as a
//! formula.

use std::fmt::{Display, Write as _};

use keel_core::{
    AuditView, AuthorRef, BackupReport, ChangeView, CsvColumnKind, CsvFault, CsvImportParent,
    CsvImportPlan, CsvImportRow, CsvProblem, FieldDef, FieldRef, FieldValueView, HistoryEntryView,
    HistoryPageView, ItemPageView, ItemView, ParentRef, Person, PersonRef, ProjectView,
    RestoreReport, SavedView, Status, StatusRef, ViewList, ViewScope, Workflow, WorkspaceSummary,
};
use serde::Serialize;
use serde_json::Value;

use crate::dependencies::{Related, TaskShown};
use crate::read::AttachmentShown;
use crate::when;
use crate::write::{Imported, Written};

/// What a command found or did.
pub enum Answer {
    Workspaces(Vec<WorkspaceSummary>),
    Projects(Vec<ProjectView>),
    Project(Box<ProjectView>),
    /// A page of items, and the offset it was asked at.
    Items(ItemPageView, u32),
    Item(Box<TaskShown>),
    /// The workflows, and whether deleted statuses are shown in the text.
    Workflows(Vec<Workflow>, bool),
    /// The fields, and whether deleted options are shown in the text.
    Fields(Vec<FieldDef>, bool),
    People(Vec<Person>),
    Views(ViewList),
    /// A page of history entries, and the offset it was asked at.
    History(HistoryPageView, u32),
    /// What a write did.
    Written(Box<Written>),
    /// What `import csv --dry-run` would do.
    ImportPlan(Box<CsvImportPlan>),
    /// What `import csv` created.
    Imported(Box<Imported>),
    /// The attachments of a task.
    Attachments(Vec<AttachmentShown>),
    /// The one JSON value a core query or command answered, already written: `keel query` and
    /// `keel exec` print JSON whether or not `--json` is given.
    Json(String),
    /// The CSV of `keel export csv`, printed byte for byte whether or not `--json` is given.
    Csv(String),
    /// What the command found went into the file it names: nothing is printed.
    InFile,
    /// The backup file that was written.
    Backup(Box<BackupReport>),
    /// The workspace that was restored from a backup.
    Restored(Box<RestoreReport>),
    /// The names of the core's commands, one per line as text and an array as JSON.
    Names(&'static [&'static str]),
}

impl Answer {
    /// The answer as the one JSON value the command prints.
    ///
    /// # Errors
    ///
    /// The serializer's error, for a value JSON cannot hold (a folder name that is not Unicode).
    pub fn json(&self) -> Result<String, serde_json::Error> {
        fn to<T: Serialize + ?Sized>(value: &T) -> Result<String, serde_json::Error> {
            serde_json::to_string(value)
        }
        match self {
            Self::Workspaces(value) => to(value),
            Self::Projects(value) => to(value),
            Self::Project(value) => to(value),
            Self::Items(value, _) => to(value),
            Self::Item(value) => to(value),
            Self::Workflows(value, _) => to(value),
            Self::Fields(value, _) => to(value),
            Self::People(value) => to(value),
            Self::Views(value) => to(value),
            Self::History(value, _) => to(value),
            Self::Written(value) => to(value),
            Self::ImportPlan(value) => to(value),
            Self::Imported(value) => to(value),
            Self::Attachments(value) => to(value),
            Self::Json(value) => Ok(value.clone()),
            Self::InFile => Ok(String::new()),
            Self::Backup(value) => to(value),
            Self::Restored(value) => to(value),
            Self::Names(value) => to(value),
            Self::Csv(value) => to(value),
        }
    }

    /// The answer as text for a person, ending in a line break.
    #[must_use]
    pub fn text(&self) -> String {
        match self {
            Self::Workspaces(workspaces) => workspaces_text(workspaces),
            Self::Projects(projects) => projects_text(projects),
            Self::Project(project) => project_text(project),
            Self::Items(page, offset) => items_text(page, *offset),
            Self::Item(item) => item_text(item),
            Self::Workflows(workflows, deleted) => workflows_text(workflows, *deleted),
            Self::Fields(fields, deleted) => fields_text(fields, *deleted),
            Self::People(people) => people_text(people),
            Self::Views(views) => views_text(views),
            Self::History(page, offset) => history_text(page, *offset),
            Self::Written(written) => written.text(),
            Self::ImportPlan(plan) => import_plan_text(plan),
            Self::Imported(imported) => imported_text(imported),
            Self::Attachments(attachments) => attachments_text(attachments),
            Self::Json(value) => format!("{value}\n"),
            Self::Csv(value) => value.clone(),
            Self::InFile => String::new(),
            Self::Backup(report) => backup_text(report),
            Self::Restored(report) => restored_text(report),
            Self::Names(names) => names.join("\n") + "\n",
        }
    }
}

fn attachments_text(attachments: &[AttachmentShown]) -> String {
    if attachments.is_empty() {
        return "No attachments.\n".to_owned();
    }
    let mut out = String::new();
    for shown in attachments {
        let held = &shown.attachment;
        let _ = write!(
            out,
            "{}  {} bytes  {}  sha256 {}",
            clean(&held.file_name),
            held.size,
            clean(&held.media_type),
            held.sha256
        );
        if !shown.stored {
            out.push_str("  (content missing)");
        }
        out.push('\n');
    }
    out
}

/// What a fault of an import means for `--map`, as it follows the reason.
fn map_remedy(fault: CsvFault) -> &'static str {
    match fault {
        CsvFault::NoTitle => "; name one with --map \"<column>=title\"",
        CsvFault::TitleIgnored => "; read it, or name another with --map \"<column>=title\"",
        CsvFault::AmbiguousField => "; name one with field:<ID> in --map",
        CsvFault::AmbiguousColumn => ", so --map cannot tell them apart",
    }
}

/// One problem of an import as a line.
#[must_use]
pub fn problem_line(problem: &CsvProblem) -> String {
    let column = problem.column.as_ref().map_or_else(String::new, |column| {
        format!(", column \"{}\"", clean(column))
    });
    let remedy = problem.fault.map_or("", map_remedy);
    format!(
        "row {}{column}: {}{remedy}",
        problem.row,
        clean(&problem.reason)
    )
}

fn import_plan_text(plan: &CsvImportPlan) -> String {
    let mut out = if plan.problems.is_empty() {
        format!(
            "Dry run: {} would be created; nothing is written.\n",
            items(plan.rows.len())
        )
    } else {
        format!(
            "Dry run: the import has {} problem(s) and would be refused; nothing is written.\n",
            plan.problems.len()
        )
    };
    let columns: Vec<String> = plan
        .columns
        .iter()
        .filter_map(|column| {
            let target = column.target.as_ref()?;
            Some(if column.column.eq_ignore_ascii_case(target) {
                clean(&column.column)
            } else {
                format!("{} as {}", clean(&column.column), clean(target))
            })
        })
        .collect();
    let _ = writeln!(out, "Columns read: {}", columns.join(", "));
    let left_out: Vec<String> = plan
        .columns
        .iter()
        .filter(|column| column.kind == CsvColumnKind::Ignored)
        .map(|column| clean(&column.column))
        .collect();
    if !left_out.is_empty() {
        let _ = writeln!(out, "Columns left out by --map: {}", left_out.join(", "));
    }
    ignored_line(&mut out, &plan.ignored_columns);
    for row in &plan.rows {
        import_row_line(&mut out, row);
    }
    for problem in &plan.problems {
        let _ = writeln!(out, "{}", problem_line(problem));
    }
    out
}

fn import_row_line(out: &mut String, row: &CsvImportRow) {
    let kind = format!("{:?}", row.kind).to_lowercase();
    let _ = write!(out, "  row {}  {kind}  {}", row.row, clean(&row.title));
    match &row.parent {
        Some(CsvImportParent::Row { row }) => {
            let _ = write!(out, "  under row {row}");
        }
        Some(CsvImportParent::Item { key, .. }) => {
            let _ = write!(out, "  under {key}");
        }
        None => {}
    }
    if let Some(status) = &row.status {
        let _ = write!(out, "  status {}", clean(status));
    }
    if let Some(priority) = &row.priority {
        let _ = write!(out, "  priority {}", tag(priority));
    }
    if !row.assignees.is_empty() {
        let names: Vec<String> = row.assignees.iter().map(|name| clean(name)).collect();
        let _ = write!(out, "  assignees {}", names.join("; "));
    }
    if let Some(start) = row.start_date {
        let _ = write!(out, "  start {start}");
    }
    if let Some(due) = row.due_date {
        let _ = write!(out, "  due {due}");
    }
    for field in &row.fields {
        let _ = write!(out, "  {}={}", clean(&field.name), clean(&field.value));
    }
    if !row.description.is_empty() {
        let _ = write!(
            out,
            "  description of {} characters",
            row.description.chars().count()
        );
    }
    out.push('\n');
}

fn imported_text(imported: &Imported) -> String {
    let project = clean(&imported.project);
    let mut out = match (imported.items.first(), imported.items.last()) {
        (Some(first), Some(last)) => {
            let keys = if first.id == last.id {
                first.key.clone()
            } else {
                format!("{} to {}", first.key, last.key)
            };
            format!(
                "Imported {} into {project} ({keys}).\n",
                items(imported.items.len())
            )
        }
        _ => "No change: the file has no rows to import.\n".to_owned(),
    };
    ignored_line(&mut out, &imported.ignored_columns);
    out
}

fn items(count: usize) -> String {
    if count == 1 {
        "1 item".to_owned()
    } else {
        format!("{count} items")
    }
}

fn ignored_line(out: &mut String, ignored: &[String]) {
    if !ignored.is_empty() {
        let names: Vec<String> = ignored.iter().map(|name| clean(name)).collect();
        let _ = writeln!(out, "Ignored columns: {}", names.join(", "));
    }
}

/// `text` with every control character, line break and direction mark written as an escape, so
/// that it stays on its line and says nothing to the terminal.
#[must_use]
pub fn clean(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() || is_direction_mark(c) => {
                let _ = write!(out, "\\u{{{:x}}}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out
}

/// The marks that reorder how text is drawn, and the line and paragraph separators.
const fn is_direction_mark(c: char) -> bool {
    matches!(
        c,
        '\u{61c}' | '\u{200e}' | '\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}'
    )
}

/// The name of an enum as the JSON of the core writes it (`in_progress`, `human`).
fn tag(value: &impl Serialize) -> String {
    match serde_json::to_value(value) {
        Ok(Value::String(name)) => name,
        Ok(other) => other.to_string(),
        Err(_) => "?".to_owned(),
    }
}

/// Rows of cells as lines, every column but the last padded to its widest cell.
fn table(rows: &[Vec<String>]) -> String {
    let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
    let widths: Vec<usize> = (0..columns.saturating_sub(1))
        .map(|at| {
            rows.iter()
                .filter_map(|row| row.get(at))
                .map(|cell| cell.chars().count())
                .max()
                .unwrap_or(0)
        })
        .collect();
    let mut out = String::new();
    for row in rows {
        let mut line = String::new();
        for (at, cell) in row.iter().enumerate() {
            if at > 0 {
                line.push_str("  ");
            }
            line.push_str(cell);
            if let Some(width) = widths.get(at).filter(|_| at + 1 < row.len()) {
                line.extend(std::iter::repeat_n(' ', width - cell.chars().count()));
            }
        }
        out.push_str(line.trim_end());
        out.push('\n');
    }
    out
}

fn empty(what: &str) -> String {
    format!("No {what}.\n")
}

/// `name`, or the ID of what has none, and `(deleted)` for what is deleted.
fn named(name: Option<&str>, id: &impl Display, deleted: bool) -> String {
    let mut shown = name.map_or_else(|| id.to_string(), clean);
    if deleted {
        shown.push_str(" (deleted)");
    }
    shown
}

fn person(person: &PersonRef) -> String {
    named(person.name.as_deref(), &person.id, person.deleted)
}

fn author(author: &AuthorRef) -> String {
    named(author.name.as_deref(), &author.id, author.deleted)
}

fn status(status: &StatusRef) -> String {
    named(status.name.as_deref(), &status.id, status.deleted)
}

fn field(field: &FieldRef) -> String {
    named(field.name.as_deref(), &field.id, field.deleted)
}

fn parent(parent: &ParentRef) -> String {
    let key = parent
        .key
        .as_deref()
        .map_or_else(|| parent.id.to_string(), clean);
    let title = parent
        .title
        .as_deref()
        .map_or_else(String::new, |title| format!(" {}", clean(title)));
    format!(
        "{key}{title}{}",
        if parent.deleted { " (deleted)" } else { "" }
    )
}

fn audit(label: &str, at: keel_core::Timestamp, by: &PersonRef) -> String {
    format!("{label} {} by {}", when::show(at), person(by))
}

fn count(n: usize) -> u64 {
    u64::try_from(n).unwrap_or(u64::MAX)
}

/// What a page that is not complete says: where it is among how many.
fn footer(what: &str, rows: usize, total: u64, offset: u32) -> String {
    let rows = count(rows);
    if rows == total {
        return String::new();
    }
    let first = u64::from(offset) + 1;
    if rows == 0 {
        return format!("No {what} at offset {offset}; there are {total} in all.\n");
    }
    let last = u64::from(offset) + rows;
    if last < total {
        format!("Showing {first}-{last} of {total} {what}; --offset {last} shows the next page.\n")
    } else {
        format!("Showing {first}-{last} of {total} {what}.\n")
    }
}

/// Where the backup is, and a line for each thing about it that the person has to know.
fn backup_text(report: &BackupReport) -> String {
    let mut out = format!(
        "Backed up to {}: {} files, {} bytes.\n",
        clean(&report.path.display().to_string()),
        report.entries.len(),
        report.size
    );
    for path in &report.mismatched_attachments {
        let _ = writeln!(
            out,
            "Warning: {} does not have the content its name says; it is in the backup as it is.",
            clean(path)
        );
    }
    for damage in &report.left_out {
        let _ = writeln!(
            out,
            "Warning: the log of peer {}, segment {}, could not be read from byte {}, so what only \
             it holds is not in the backup: {}",
            damage.peer,
            damage.segment,
            damage.offset,
            clean(&damage.detail)
        );
    }
    out
}

/// Where the workspace is now, what the backup did not hold, and where a replaced folder went.
fn restored_text(report: &RestoreReport) -> String {
    let shown = |path: &std::path::Path| clean(&path.display().to_string());
    let name = report
        .name
        .as_deref()
        .map_or_else(|| "(no name)".to_owned(), clean);
    let mut out = format!(
        "Restored {name} ({}) to {}.\n",
        report.workspace_id,
        shown(&report.dir)
    );
    if report.attachments_in_backup {
        let _ = writeln!(out, "Attachment files: {}.", report.attachments);
    } else {
        out.push_str(
            "The backup holds the document only: the restored workspace has no attachment \
             files.\n",
        );
    }
    for folder in &report.set_aside {
        let _ = writeln!(
            out,
            "The folder that held the workspace is now {}; nothing in it was deleted.",
            shown(folder)
        );
    }
    if !report.attachments_in_backup && !report.set_aside.is_empty() {
        out.push_str("Any attachment files of it stay there and were not copied.\n");
    }
    if report.read_only {
        out.push_str("It was written by a newer Keel and opens read-only.\n");
    }
    out
}

fn workspaces_text(workspaces: &[WorkspaceSummary]) -> String {
    if workspaces.is_empty() {
        return empty("workspaces");
    }
    let rows: Vec<Vec<String>> = workspaces
        .iter()
        .map(|workspace| {
            let mut notes = Vec::new();
            if let Some(notice) = &workspace.damaged_snapshot {
                notes.push(format!("read-only: {}", clean(notice)));
            } else if workspace.read_only {
                notes.push("read-only (written by a newer Keel)".to_owned());
            }
            if let Some(problem) = &workspace.problem {
                notes.push(format!("cannot be opened: {}", clean(problem)));
            }
            vec![
                workspace
                    .id
                    .map_or_else(|| "?".to_owned(), |id| id.to_string()),
                workspace
                    .name
                    .as_deref()
                    .map_or_else(|| "(no name)".to_owned(), clean),
                clean(&workspace.dir.display().to_string()),
                notes.join("; "),
            ]
        })
        .collect();
    table(&rows)
}

fn projects_text(projects: &[ProjectView]) -> String {
    if projects.is_empty() {
        return empty("projects");
    }
    let rows: Vec<Vec<String>> = projects
        .iter()
        .map(|project| {
            vec![
                clean(&project.key),
                named(Some(&project.name), &project.id, project.deleted),
                project
                    .workflow
                    .as_ref()
                    .map_or_else(String::new, |workflow| {
                        format!(
                            "workflow {}",
                            named(workflow.name.as_deref(), &workflow.id, workflow.deleted)
                        )
                    }),
            ]
        })
        .collect();
    table(&rows)
}

fn project_text(project: &ProjectView) -> String {
    let mut rows = vec![
        vec![
            "Project:".to_owned(),
            format!(
                "{}  {}",
                clean(&project.key),
                named(Some(&project.name), &project.id, project.deleted)
            ),
        ],
        vec!["ID:".to_owned(), project.id.to_string()],
    ];
    if let Some(workflow) = &project.workflow {
        rows.push(vec![
            "Workflow:".to_owned(),
            named(workflow.name.as_deref(), &workflow.id, workflow.deleted),
        ]);
    }
    if !project.enabled_fields.is_empty() {
        let fields: Vec<String> = project.enabled_fields.iter().map(field).collect();
        rows.push(vec!["Fields:".to_owned(), fields.join(", ")]);
    }
    if let Some(next) = project.next_item_number {
        rows.push(vec!["Next number:".to_owned(), next.to_string()]);
    }
    rows.extend(audit_rows(&project.audit));
    table(&rows)
}

fn audit_rows(view: &AuditView) -> Vec<Vec<String>> {
    let mut rows = vec![
        vec![
            "Created:".to_owned(),
            audit("", view.created_at, &view.created_by)
                .trim_start()
                .to_owned(),
        ],
        vec![
            "Updated:".to_owned(),
            audit("", view.updated_at, &view.updated_by)
                .trim_start()
                .to_owned(),
        ],
    ];
    if let Some(deleted) = &view.deleted {
        rows.push(vec![
            "Deleted:".to_owned(),
            audit("", deleted.at, &deleted.by).trim_start().to_owned(),
        ]);
    }
    rows
}

fn item_row(item: &ItemView) -> Vec<String> {
    let mut extras = Vec::new();
    let kind = tag(&item.kind);
    if kind != "task" {
        extras.push(kind);
    }
    if let Some(priority) = &item.priority {
        extras.push(format!("!{}", tag(priority)));
    }
    if let Some(due) = &item.due_date {
        extras.push(format!("due {due}"));
    }
    for assignee in &item.assignees {
        extras.push(format!("@{}", person(assignee)));
    }
    if item.deleted {
        extras.push("(deleted)".to_owned());
    }
    let mut title = clean(&item.title);
    if !extras.is_empty() {
        let _ = write!(title, "  [{}]", extras.join(", "));
    }
    vec![
        clean(&item.key),
        item.status.as_ref().map_or_else(String::new, status),
        title,
    ]
}

fn items_text(page: &ItemPageView, offset: u32) -> String {
    if page.rows.is_empty() {
        return match footer("tasks", 0, page.total, offset) {
            note if note.is_empty() => empty("tasks"),
            note => note,
        };
    }
    let mut out = String::new();
    let rows: Vec<Vec<String>> = page.rows.iter().map(item_row).collect();
    // A search match is shown under its row, so the table is built row by row.
    let rendered = table(&rows);
    for (line, item) in rendered.lines().zip(&page.rows) {
        out.push_str(line);
        out.push('\n');
        if let Some(excerpt) = item
            .search
            .as_ref()
            .and_then(|found| found.excerpt.as_ref())
        {
            let _ = writeln!(
                out,
                "    {}{}{}",
                if excerpt.cut_before { "... " } else { "" },
                clean(&excerpt.text),
                if excerpt.cut_after { " ..." } else { "" }
            );
        }
    }
    out.push_str(&footer("tasks", page.rows.len(), page.total, offset));
    out
}

fn value_text(value: &FieldValueView) -> String {
    if !value.readable {
        return "(not readable as the field's current type)".to_owned();
    }
    if !value.options.is_empty() {
        let names: Vec<String> = value
            .options
            .iter()
            .map(|option| named(option.name.as_deref(), &option.id, option.deleted))
            .collect();
        return names.join(", ");
    }
    if let Some(chosen) = &value.person {
        return person(chosen);
    }
    match value.value.get("value") {
        Some(Value::String(text)) => clean(text),
        Some(Value::Null) | None => String::new(),
        Some(other) => clean(&other.to_string()),
    }
}

fn item_text(shown: &TaskShown) -> String {
    let detail = &shown.task;
    let item = &detail.item;
    let mut rows = vec![vec![
        "Task:".to_owned(),
        format!("{}  {}", clean(&item.key), clean(&item.title)),
    ]];
    rows.push(vec!["Kind:".to_owned(), tag(&item.kind)]);
    rows.push(vec![
        "Project:".to_owned(),
        named(
            item.project.name.as_deref(),
            &item.project.id,
            item.project.deleted,
        ) + &item
            .project
            .key
            .as_deref()
            .map_or_else(String::new, |key| format!(" ({})", clean(key))),
    ]);
    if let Some(shown_under) = &item.parent {
        rows.push(vec!["Under:".to_owned(), parent(shown_under)]);
    }
    if let Some(shown) = &item.status {
        rows.push(vec!["Status:".to_owned(), status(shown)]);
    }
    if let Some(priority) = &item.priority {
        rows.push(vec!["Priority:".to_owned(), tag(priority)]);
    }
    if let Some(start) = &item.start_date {
        rows.push(vec!["Start:".to_owned(), start.to_string()]);
    }
    if let Some(due) = &item.due_date {
        rows.push(vec!["Due:".to_owned(), due.to_string()]);
    }
    if !item.assignees.is_empty() {
        let names: Vec<String> = item.assignees.iter().map(person).collect();
        rows.push(vec!["Assignees:".to_owned(), names.join(", ")]);
    }
    for value in &item.fields {
        rows.push(vec![format!("{}:", field(&value.field)), value_text(value)]);
    }
    if !detail.unreadable_fields.is_empty() {
        let names: Vec<String> = detail.unreadable_fields.iter().map(field).collect();
        rows.push(vec!["Unreadable:".to_owned(), names.join(", ")]);
    }
    rows.push(vec!["ID:".to_owned(), item.id.to_string()]);
    rows.extend(audit_rows(&detail.audit));
    let mut out = table(&rows);
    related_text(&mut out, "Depends on:", &shown.depends_on);
    related_text(&mut out, "Blocks:", &shown.blocks);
    if !detail.description.is_empty() {
        out.push_str("\nDescription:\n");
        for line in detail.description.lines() {
            let _ = writeln!(out, "    {}", clean(line));
        }
    }
    out
}

/// A section of the tasks at the other end of a task's dependencies, left out when there are none.
fn related_text(out: &mut String, heading: &str, tasks: &[Related]) {
    if tasks.is_empty() {
        return;
    }
    let rows: Vec<Vec<String>> = tasks
        .iter()
        .map(|task| {
            let mut title = clean(&task.title);
            if task.deleted {
                title.push_str(" (deleted)");
            }
            vec![clean(&task.key), title, format!("({})", tag(&task.state))]
        })
        .collect();
    let _ = writeln!(out, "\n{heading}");
    for line in table(&rows).lines() {
        let _ = writeln!(out, "    {line}");
    }
}

fn workflows_text(workflows: &[Workflow], show_deleted: bool) -> String {
    if workflows.is_empty() {
        return empty("workflows");
    }
    let mut out = String::new();
    for workflow in workflows {
        let _ = writeln!(
            out,
            "{} ({}){}",
            clean(&workflow.name),
            workflow.id,
            if workflow.is_live() { "" } else { " (deleted)" }
        );
        let mut statuses = workflow.live_statuses();
        if show_deleted {
            let mut deleted: Vec<&Status> = workflow
                .statuses
                .iter()
                .filter(|status| !status.is_live())
                .collect();
            deleted.sort_by(|a, b| a.rank.cmp(&b.rank).then_with(|| a.id.cmp(&b.id)));
            statuses.extend(deleted);
        }
        let rows: Vec<Vec<String>> = statuses
            .into_iter()
            .map(|status| {
                vec![
                    String::new(),
                    named(Some(&status.name), &status.id, !status.is_live()),
                    tag(&status.category),
                ]
            })
            .collect();
        for line in table(&rows).lines() {
            let _ = writeln!(out, "  {}", line.trim_start());
        }
    }
    out
}

fn fields_text(fields: &[FieldDef], show_deleted: bool) -> String {
    if fields.is_empty() {
        return empty("custom fields");
    }
    let rows: Vec<Vec<String>> = fields
        .iter()
        .map(|def| {
            let mut notes = Vec::new();
            if def.required {
                notes.push("required".to_owned());
            }
            let options: Vec<String> = def
                .options
                .iter()
                .filter(|option| show_deleted || option.tombstone.is_none())
                .map(|option| named(Some(&option.name), &option.id, option.tombstone.is_some()))
                .collect();
            if !options.is_empty() {
                notes.push(format!("options: {}", options.join(", ")));
            }
            if def.tombstone.is_some() {
                notes.push("(deleted)".to_owned());
            }
            vec![clean(&def.name), tag(&def.field_type), notes.join("; ")]
        })
        .collect();
    table(&rows)
}

fn people_text(people: &[Person]) -> String {
    if people.is_empty() {
        return empty("people");
    }
    let rows: Vec<Vec<String>> = people
        .iter()
        .map(|who| {
            vec![
                named(Some(&who.display_name), &who.id, who.tombstone.is_some()),
                tag(&who.kind),
                who.email.as_deref().map_or_else(String::new, clean),
                who.id.to_string(),
            ]
        })
        .collect();
    table(&rows)
}

fn view_row(view: &SavedView) -> Vec<String> {
    vec![
        named(Some(&view.name), &view.id, view.tombstone.is_some()),
        tag(&view.kind),
        match view.scope {
            ViewScope::Workspace => "workspace".to_owned(),
            ViewScope::Project { project } => format!("project {project}"),
        },
        view.id.to_string(),
    ]
}

fn views_text(list: &ViewList) -> String {
    let mut out = if list.views.is_empty() {
        empty("saved views")
    } else {
        table(&list.views.iter().map(view_row).collect::<Vec<_>>())
    };
    if !list.unreadable.is_empty() {
        let _ = writeln!(
            out,
            "{} saved view(s) cannot be read and are left out; --json lists them.",
            list.unreadable.len()
        );
    }
    out
}

/// A JSON value on one line, cut at `LIMIT` characters.
fn short(value: &Value) -> String {
    const LIMIT: usize = 80;
    let text = value.to_string();
    if text.chars().count() <= LIMIT {
        return clean(&text);
    }
    let mut cut: String = text.chars().take(LIMIT).collect();
    cut.push_str("...");
    clean(&cut)
}

fn entry_text(entry: &HistoryEntryView) -> String {
    let entity = &entry.entity;
    let name = entity
        .key
        .as_deref()
        .or(entity.id.as_deref())
        .map_or_else(String::new, clean);
    let title = entity
        .title
        .as_deref()
        .map_or_else(String::new, |title| format!(" {}", clean(title)));
    let mut out = format!(
        "{}  {} ({}, {})  {}  {} {name}{title}\n",
        when::show(entry.time),
        author(&entry.author),
        tag(&entry.author.kind),
        tag(&entry.client),
        clean(&entry.command),
        clean(entity.kind),
    );
    for change in &entry.changes {
        let _ = writeln!(out, "    {}: {}", clean(&change.field), change_text(change));
    }
    out
}

/// What a field's change shows: its old and new value, or for a text or a list that the history
/// keeps by size only, how many characters or entries it gained and lost.
fn change_text(change: &ChangeView) -> String {
    match &change.delta {
        Some(delta) => format!("changed (+{} -{})", delta.added, delta.removed),
        None => format!("{} -> {}", short(&change.old), short(&change.new)),
    }
}

fn history_text(page: &HistoryPageView, offset: u32) -> String {
    if page.entries.is_empty() {
        return match footer("entries", 0, page.total, offset) {
            note if note.is_empty() => empty("history entries"),
            note => note,
        };
    }
    let mut out: String = page.entries.iter().map(entry_text).collect();
    out.push_str(&footer("entries", page.entries.len(), page.total, offset));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn control_characters_and_direction_marks_are_written_as_escapes() {
        assert_eq!(clean("a\nb\r\nc\td"), "a\\nb\\r\\nc\\td");
        assert_eq!(clean("\u{1b}[31mred\u{1b}[0m"), "\\u{1b}[31mred\\u{1b}[0m");
        assert_eq!(clean("\u{9b}\u{7f}\u{0}"), "\\u{9b}\\u{7f}\\u{0}");
        assert_eq!(
            clean("a\u{202e}b\u{2028}c\u{2066}d"),
            "a\\u{202e}b\\u{2028}c\\u{2066}d"
        );
        assert_eq!(clean("Größe \u{1f600} 日本"), "Größe \u{1f600} 日本");
    }

    #[test]
    fn a_page_that_is_not_complete_says_how_many_there_are() {
        assert_eq!(footer("tasks", 3, 3, 0), "");
        assert_eq!(
            footer("tasks", 2, 5, 0),
            "Showing 1-2 of 5 tasks; --offset 2 shows the next page.\n"
        );
        assert_eq!(footer("tasks", 2, 4, 2), "Showing 3-4 of 4 tasks.\n");
        assert_eq!(
            footer("tasks", 0, 4, 9),
            "No tasks at offset 9; there are 4 in all.\n"
        );
    }

    #[test]
    fn a_table_aligns_every_column_but_the_last() {
        let rows = vec![
            vec!["a".to_owned(), "bb".to_owned(), "x".to_owned()],
            vec!["ccc".to_owned(), "d".to_owned(), String::new()],
        ];
        assert_eq!(table(&rows), "a    bb  x\nccc  d\n");
    }
}
