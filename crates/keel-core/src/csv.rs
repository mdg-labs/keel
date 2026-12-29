//! The CSV export: a project's live items as a table for spreadsheets, as
//! `docs/export-format.md` documents it.
//!
//! [`Core::export_csv`] is built from the answers of [`Core::query`], so what it holds is what
//! the queries show: the rows in the order of [`SortKey::Tree`], an item's shown status, a live
//! item under its nearest live ancestor. It writes nothing, so it works on a read-only
//! workspace. The columns and the text of the cells are a format: the import
//! (`import` module) reads them back, with the column names, the separator and the `'` rule of
//! this module.

use std::borrow::Cow;
use std::collections::BTreeMap;

use ::csv::{Terminator, WriterBuilder};
use keel_domain::{
    Direction, FieldDef, FieldRead, FieldValue, Filter, ItemQuery, NodeId, NodeKind, Page,
    Predicate, Priority, SortKey, SortSpec, Timestamp, read_value,
};
use serde_json::Value;

use crate::core::Core;
use crate::error::{KeelError, ValidationError};
use crate::query::{ItemDetail, ItemPage, Query, QueryResult};
use crate::readable::{ItemView, view_item_page};

/// The byte order mark, without which Excel on Windows reads UTF-8 as the local code page.
const BOM: &str = "\u{feff}";

/// The column of the priority. Exports written before there was one are still read by position.
pub(crate) const PRIORITY: &str = "priority";

/// The columns before those of the custom fields, and after them.
pub(crate) const BEFORE_FIELDS: [&str; 9] = [
    "key",
    "title",
    "type",
    "parent",
    "status",
    PRIORITY,
    "assignees",
    "start",
    "due",
];
pub(crate) const AFTER_FIELDS: [&str; 3] = ["description", "created_at", "updated_at"];

/// What several values of one cell are joined with.
pub(crate) const SEPARATOR: &str = "; ";

/// What a spreadsheet takes a cell that begins with it to be a formula.
const FORMULA_STARTS: [char; 6] = ['=', '+', '-', '@', '\t', '\r'];

impl Core {
    /// The live items of `project` as CSV: a header row and one row per item, in the order of the
    /// outline, quoted as RFC 4180 has it, with CRLF line ends. The text begins with a byte order
    /// mark, which a caller that does not want one strips. A read: nothing is written.
    ///
    /// A cell that a spreadsheet would run as a formula has a `'` before it, and so has one that
    /// has apostrophes before such a character, so that taking one `'` away restores both.
    ///
    /// # Errors
    ///
    /// [`KeelError::NotFound`] when the workspace has no project `project`,
    /// [`ValidationError::EntityDeleted`] when it is deleted, and [`KeelError::Storage`] when the
    /// core is closed or the document cannot be read.
    pub fn export_csv(&self, project: NodeId) -> Result<String, KeelError> {
        check_live_project(self, project)?;
        let answer = self.query(&Query::ListFields {
            project: Some(project),
            include_deleted: false,
        })?;
        let QueryResult::Fields(fields) = answer else {
            return Err(unexpected(&answer));
        };
        let items = items_in_tree_order(self, project)?;
        let views = view_item_page(self, &items)?.rows;
        let keys: BTreeMap<NodeId, &str> = views
            .iter()
            .map(|item| (item.id, item.key.as_str()))
            .collect();

        let mut writer = WriterBuilder::new()
            .terminator(Terminator::CRLF)
            .from_writer(BOM.as_bytes().to_vec());
        let header = BEFORE_FIELDS
            .into_iter()
            .chain(fields.iter().map(|field| field.name.as_str()))
            .chain(AFTER_FIELDS);
        writer
            .write_record(header.map(|name| guarded(name).into_owned()))
            .map_err(|err| unwritable(&err))?;

        for (row, item) in items.rows.iter().zip(&views) {
            let detail = detail_of(self, item.id)?;
            // The parent of an item directly under the project is no item, so it has no key here.
            let parent = row.shown_parent.and_then(|id| keys.get(&id).copied());
            let mut cells = vec![
                item.key.clone(),
                item.title.clone(),
                kind_text(item.kind).to_owned(),
                parent.unwrap_or_default().to_owned(),
                item.status.as_ref().map_or_else(String::new, |status| {
                    named(status.name.as_deref(), &status.id)
                }),
                item.priority.map_or("", priority_text).to_owned(),
                joined(
                    item.assignees
                        .iter()
                        .map(|person| named(person.name.as_deref(), &person.id)),
                ),
                item.start_date
                    .map_or_else(String::new, |date| date.to_string()),
                item.due_date
                    .map_or_else(String::new, |date| date.to_string()),
            ];
            cells.extend(
                fields
                    .iter()
                    .map(|field| field_cell(field, row.node.field_values.get(&field.id), item)),
            );
            cells.push(detail.description);
            cells.push(instant(row.node.audit.created_at));
            cells.push(instant(row.node.audit.updated_at));
            writer
                .write_record(cells.iter().map(|cell| guarded(cell).into_owned()))
                .map_err(|err| unwritable(&err))?;
        }

        let bytes = writer.into_inner().map_err(|err| unwritable(&err))?;
        String::from_utf8(bytes).map_err(|err| unwritable(&err))
    }
}

fn unwritable(error: &dyn std::fmt::Display) -> KeelError {
    KeelError::Storage(format!("cannot write the CSV: {error}"))
}

fn unexpected(answer: &QueryResult) -> KeelError {
    KeelError::Storage(format!("unexpected answer to a query: {answer:?}"))
}

pub(crate) fn check_live_project(core: &Core, id: NodeId) -> Result<(), KeelError> {
    let answer = core.query(&Query::GetProject { id })?;
    let QueryResult::Project(found) = answer else {
        return Err(unexpected(&answer));
    };
    match found {
        None => Err(KeelError::NotFound {
            entity: "project",
            id: id.to_string(),
        }),
        Some(project) if !project.is_live() => Err(ValidationError::EntityDeleted {
            entity: "project",
            id: id.to_string(),
        }
        .into()),
        Some(_) => Ok(()),
    }
}

/// Every live item of the project, depth-first, read a page at a time.
fn items_in_tree_order(core: &Core, project: NodeId) -> Result<ItemPage, KeelError> {
    let limit = keel_domain::MAX_PAGE_LIMIT;
    let mut query = ItemQuery {
        filter: Filter::And(vec![
            Filter::Predicate(Predicate::Project {
                projects: vec![project],
            }),
            Filter::Predicate(Predicate::Kind {
                kinds: vec![NodeKind::Epic, NodeKind::Task, NodeKind::Subtask],
            }),
        ]),
        sort: vec![SortSpec {
            key: SortKey::Tree,
            direction: Direction::Ascending,
        }],
        page: Page { limit, offset: 0 },
        include_deleted: false,
    };
    let mut items = ItemPage {
        rows: Vec::new(),
        total: 0,
    };
    loop {
        let answer = core.query(&Query::Items(query.clone()))?;
        let QueryResult::Items(page) = answer else {
            return Err(unexpected(&answer));
        };
        let last = page.rows.len() < limit as usize;
        items.total = page.total;
        items.rows.extend(page.rows);
        if last {
            return Ok(items);
        }
        query.page.offset += limit;
    }
}

/// The item with its description, which no listing carries.
fn detail_of(core: &Core, id: NodeId) -> Result<ItemDetail, KeelError> {
    let answer = core.query(&Query::GetItem {
        id,
        include_deleted: false,
    })?;
    let QueryResult::Item(Some(detail)) = answer else {
        return Err(KeelError::Storage(format!(
            "item {id} is listed and cannot be read"
        )));
    };
    Ok(*detail)
}

/// The value of `field` on the item as text, empty when the app shows none.
fn field_cell(field: &FieldDef, stored: Option<&Value>, item: &ItemView) -> String {
    let Some(FieldRead::Value(value)) = stored.map(|raw| read_value(field, raw)) else {
        return String::new();
    };
    let shown = item.fields.iter().find(|shown| shown.field.id == field.id);
    match value {
        FieldValue::Text(text) | FieldValue::Url(text) => text,
        FieldValue::Number(number) => number.to_string(),
        FieldValue::Date(date) => date.to_string(),
        FieldValue::Checkbox(checked) => checked.to_string(),
        FieldValue::SingleSelect(_) | FieldValue::MultiSelect(_) => {
            joined(shown.into_iter().flat_map(|shown| {
                shown
                    .options
                    .iter()
                    .map(|option| named(option.name.as_deref(), &option.id))
            }))
        }
        FieldValue::Person(id) => {
            let person = shown.and_then(|shown| shown.person.as_ref());
            named(person.and_then(|person| person.name.as_deref()), &id)
        }
    }
}

/// The name of what a cell refers to, or its ID when the workspace holds no name for it.
fn named(name: Option<&str>, id: &impl std::fmt::Display) -> String {
    name.map_or_else(|| id.to_string(), str::to_owned)
}

fn joined(values: impl Iterator<Item = String>) -> String {
    values.collect::<Vec<_>>().join(SEPARATOR)
}

pub(crate) const fn kind_text(kind: NodeKind) -> &'static str {
    match kind {
        NodeKind::Project => "project",
        NodeKind::Epic => "epic",
        NodeKind::Task => "task",
        NodeKind::Subtask => "subtask",
    }
}

/// The text of a priority in its column.
pub(crate) const fn priority_text(priority: Priority) -> &'static str {
    match priority {
        Priority::Low => "low",
        Priority::Medium => "medium",
        Priority::High => "high",
        Priority::Urgent => "urgent",
    }
}

/// Whether a cell is written with a `'` before it: it begins, after any apostrophes of its own,
/// with a character of [`FORMULA_STARTS`].
fn needs_guard(cell: &str) -> bool {
    cell.trim_start_matches('\'').starts_with(FORMULA_STARTS)
}

/// The text of a cell as it is written.
fn guarded(cell: &str) -> Cow<'_, str> {
    if needs_guard(cell) {
        Cow::Owned(format!("'{cell}"))
    } else {
        Cow::Borrowed(cell)
    }
}

/// The value of a cell that was read: without the one `'` [`guarded`] put before it, and as it is
/// when `guarded` would not have put one before the rest.
pub(crate) fn unguarded(cell: &str) -> &str {
    match cell.strip_prefix('\'') {
        Some(rest) if needs_guard(rest) => rest,
        _ => cell,
    }
}

/// An instant as ISO 8601 in UTC with milliseconds, `2026-12-17T09:30:00.000Z`.
fn instant(at: Timestamp) -> String {
    const MILLIS_PER_DAY: i64 = 86_400_000;
    let days = at.as_millis().div_euclid(MILLIS_PER_DAY);
    let of_day = at.as_millis().rem_euclid(MILLIS_PER_DAY);
    // Howard Hinnant's `civil_from_days`.
    let shifted = days + 719_468;
    let era = shifted.div_euclid(146_097);
    let day_of_era = shifted - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted_month = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * shifted_month + 2) / 5 + 1;
    let month = if shifted_month < 10 {
        shifted_month + 3
    } else {
        shifted_month - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{:03}Z",
        of_day / 3_600_000,
        of_day / 60_000 % 60,
        of_day / 1_000 % 60,
        of_day % 1_000
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_instant_is_written_as_iso_8601_in_utc() {
        for (millis, text) in [
            (0, "1970-01-01T00:00:00.000Z"),
            (-1, "1969-12-31T23:59:59.999Z"),
            (951_782_400_000, "2000-02-29T00:00:00.000Z"),
            (1_760_000_000_007, "2025-10-09T08:53:20.007Z"),
            (1_798_761_599_999, "2026-12-31T23:59:59.999Z"),
        ] {
            assert_eq!(instant(Timestamp::from_millis(millis)), text);
        }
    }
}
