//! The compiler from the filter AST to SQL text and bound parameters.
//!
//! Every function here returns SQL built from fixed fragments and numbered placeholders; the
//! values go to [`Compiler::params`] and nothing a caller supplies is ever spliced into the
//! text. Every leaf is wrapped so that it is 0 or 1, never `NULL`, which makes `NOT` the
//! two-valued negation the filter documents.

use std::collections::HashMap;

use keel_domain::{
    Compare, CustomOp, DateFilter, Direction, FieldId, FieldType, Filter, ItemQuery, Predicate,
    SearchQuery, SortKey, TextOp,
};
use rusqlite::{Connection, OptionalExtension, types::Value};

use crate::error::IndexError;
use crate::rebuild::{category_tag, field_type_tag, kind_tag, priority_tag};

/// The statements of one query and the values their placeholders are bound to, in order.
pub(crate) struct Compiled {
    /// The page: the IDs of the rows asked for, in order.
    pub(crate) sql: String,
    pub(crate) params: Vec<Value>,
    /// How many nodes the filter selects, whatever the page: the same candidates and the same
    /// conditions as `sql`, without the order and the page. It binds a prefix of `params`.
    pub(crate) count_sql: String,
    pub(crate) count_params: Vec<Value>,
}

/// What a default listing leaves out besides the deleted nodes themselves (`hidden`), and where
/// the nodes that stay are shown (`cut`).
///
/// * `cut(id, anchor)` holds the deleted nodes that hang below a live node (or below a chain of
///   deleted nodes that ends at one), each with that live node, its nearest live ancestor.
/// * A live node whose parent is in `cut` is shown under the anchor (ARCHITECTURE.md section
///   4.1, "moved under a node that was deleted concurrently"), whatever kind it is and whatever
///   kind the anchor is: a subtask below a deleted task is shown under the epic, as it is.
/// * Everything below a deleted root, a deleted project in practice, has no live ancestor and is
///   hidden, and so is everything below a hidden node: `hidden` is the closure over the
///   children.
///
/// `UNION`, not `UNION ALL`: a parent loop, which the tree never produces, ends the walk.
const HIDDEN: &str = "WITH RECURSIVE cut(id, anchor) AS (
    SELECT d.id, d.parent_id FROM nodes d JOIN nodes p ON p.id = d.parent_id
        WHERE d.deleted <> 0 AND p.deleted = 0
    UNION
    SELECT c.id, u.anchor FROM nodes c JOIN cut u ON c.parent_id = u.id WHERE c.deleted <> 0
), seed(id) AS (
    SELECT id FROM nodes WHERE parent_id IN
        (SELECT id FROM nodes WHERE parent_id IS NULL AND deleted <> 0)
), hidden(id) AS (
    SELECT id FROM seed
    UNION
    SELECT c.id FROM nodes c JOIN hidden h ON c.parent_id = h.id
) ";

/// `tree(id, path)`: every node a default listing shows, with a path that sorts in the order of
/// `SortKey::Tree`. A path is its parent's path followed by one segment for the node: a project
/// by `rank` and ID; a child of a live node by `0` and its sibling position; a node shown under
/// an ancestor of its deleted parent (`cut`) by `1`, `rank` and ID, so after that ancestor's
/// own children. `char(1)` sorts below every character of a segment and ends it, so a shorter
/// `rank` sorts before the longer ones it begins. Follows [`HIDDEN`], whose `cut` it reads.
const SHOWN_TREE: &str = "tree(id, path) AS MATERIALIZED (
    SELECT id, rank || char(1) || id || char(1) FROM nodes
        WHERE parent_id IS NULL AND deleted = 0
    UNION ALL
    SELECT c.id, t.path || '0' || printf('%010d', c.position) || char(1)
        FROM tree t CROSS JOIN nodes c ON c.parent_id = t.id WHERE c.deleted = 0
    UNION ALL
    SELECT c.id, t.path || '1' || c.rank || char(1) || c.id || char(1)
        FROM tree t CROSS JOIN cut u ON u.anchor = t.id CROSS JOIN nodes c ON c.parent_id = u.id
        WHERE c.deleted = 0
) ";

/// [`SHOWN_TREE`] for a query that includes deleted nodes: every node where the tree keeps it.
const WHOLE_TREE: &str = "tree(id, path) AS MATERIALIZED (
    SELECT id, rank || char(1) || id || char(1) FROM nodes WHERE parent_id IS NULL
    UNION ALL
    SELECT c.id, t.path || printf('%010d', c.position) || char(1)
        FROM tree t CROSS JOIN nodes c ON c.parent_id = t.id
) ";

/// `nodes` with the status each item is shown with (`eff_status`) and the workflow of its
/// project (`eff_workflow`), as `keel_domain::fallback_status_among` resolves them:
///
/// * A project without a workflow the index holds, or an item outside any project, keeps its
///   stored status and has no workflow.
/// * A live status of the project's workflow is shown as itself.
/// * Otherwise (deleted, or not in that workflow at all) the first live status of the
///   workflow, by rank and then ID, in the category the stored status has where it lives: in
///   the project's workflow when it holds the status, else in the workflow with the lowest ID
///   that does (a previous workflow of the project; status IDs are unique across workflows). A
///   status no workflow holds has no category, and the workflow's first live `todo` status is
///   shown, as it is when the category has no live status left (no status at all when there is
///   no live `todo` either, which a workflow refuses to be without).
pub(super) const SHOWN_STATUS: &str = "(SELECT b.*, p.workflow_id AS eff_workflow, CASE
    WHEN b.status_id IS NULL THEN NULL
    WHEN p.workflow_id IS NULL
        OR NOT EXISTS (SELECT 1 FROM workflows w WHERE w.id = p.workflow_id) THEN b.status_id
    WHEN EXISTS (SELECT 1 FROM statuses s
        WHERE s.workflow_id = p.workflow_id AND s.id = b.status_id AND s.deleted = 0)
        THEN b.status_id
    ELSE COALESCE(
        (SELECT f.id FROM statuses f
            WHERE f.workflow_id = p.workflow_id AND f.deleted = 0
            AND f.category = COALESCE(
                (SELECT k.category FROM statuses k
                    WHERE k.workflow_id = p.workflow_id AND k.id = b.status_id),
                (SELECT k.category FROM statuses k WHERE k.id = b.status_id
                    ORDER BY k.workflow_id LIMIT 1))
            ORDER BY f.rank, f.id LIMIT 1),
        (SELECT f.id FROM statuses f
            WHERE f.workflow_id = p.workflow_id AND f.deleted = 0 AND f.category = 'todo'
            ORDER BY f.rank, f.id LIMIT 1))
    END AS eff_status
    FROM nodes b LEFT JOIN nodes p ON p.id = b.project_id) n";

const PRIORITY_ORDER: &str = "CASE n.priority WHEN 'low' THEN 0 WHEN 'medium' THEN 1 \
     WHEN 'high' THEN 2 WHEN 'urgent' THEN 3 END";

/// How the values of a sort key compare.
#[derive(Clone, Copy)]
enum Collation {
    /// As they are: numbers, ISO dates, ranks.
    Plain,
    /// Text: the ASCII-lower-cased text first, the exact text second.
    Text,
}

/// One sort key as an expression over `n`.
struct SortExpr {
    sql: String,
    collation: Collation,
}

pub(crate) fn compile(conn: &Connection, query: &ItemQuery) -> Result<Compiled, IndexError> {
    let mut compiler = Compiler {
        conn,
        params: Vec::new(),
        fields: HashMap::new(),
        uses_shown_status: false,
        uses_tree: false,
        adopting: !query.include_deleted,
    };
    let condition = compiler.filter(&query.filter)?;
    let filter_params = compiler.params.len();
    let filter_uses_shown_status = compiler.uses_shown_status;

    let mut selected = vec!["n.id".to_owned()];
    let mut order = Vec::new();
    for (at, spec) in query.sort.iter().enumerate() {
        let Some(expr) = compiler.sort_expr(spec.key)? else {
            continue;
        };
        let direction = match spec.direction {
            Direction::Ascending => "ASC",
            Direction::Descending => "DESC",
        };
        let alias = format!("s{at}");
        selected.push(format!("({}) AS {alias}", expr.sql));
        order.push(format!("{alias} IS NULL"));
        if matches!(expr.collation, Collation::Text) {
            order.push(format!("lower({alias}) {direction}"));
        }
        order.push(format!("{alias} {direction}"));
    }
    // The tie-breakers: a total order even for equal keys and equal ranks.
    order.push("n.rank ASC".to_owned());
    order.push(id_tie_break(conn).to_owned());

    let mut with = "";
    let mut wanted = vec![condition];
    if !query.include_deleted {
        with = HIDDEN;
        wanted.push("n.deleted = 0".to_owned());
        wanted.push("n.id NOT IN (SELECT id FROM hidden)".to_owned());
    }
    let mut from = if compiler.uses_shown_status {
        SHOWN_STATUS
    } else {
        "nodes n"
    }
    .to_owned();
    let mut page_with = with.to_owned();
    if compiler.uses_tree {
        from.push_str(" LEFT JOIN tree t ON t.id = n.id");
        page_with = if query.include_deleted {
            format!("WITH RECURSIVE {WHOLE_TREE}")
        } else {
            format!("{}, {SHOWN_TREE}", HIDDEN.trim_end())
        };
    }
    let count_from = if filter_uses_shown_status {
        SHOWN_STATUS
    } else {
        "nodes n"
    };
    let count_sql = format!(
        "{with}SELECT COUNT(*) FROM {count_from} WHERE {}",
        wanted.join(" AND "),
    );
    let limit = compiler.bind(Value::Integer(i64::from(query.page.limit)));
    let offset = compiler.bind(Value::Integer(i64::from(query.page.offset)));
    let sql = format!(
        "{page_with}SELECT {} FROM {from} WHERE {} ORDER BY {} LIMIT {limit} OFFSET {offset}",
        selected.join(", "),
        wanted.join(" AND "),
        order.join(", "),
    );
    let count_params = compiler.params[..filter_params].to_vec();
    Ok(Compiled {
        sql,
        params: compiler.params,
        count_sql,
        count_params,
    })
}

/// The last key of an item query's order, which makes it total: the ID.
#[cfg(not(feature = "inject-sort-bug"))]
const fn id_tie_break(_conn: &Connection) -> &'static str {
    "n.id ASC"
}

/// The `inject-sort-bug` stand-in for an item query whose order is not total: nodes that tie on
/// every key before the last come out in an order that depends on the replica, not on the data.
/// Leaving the ID out of the order would not show that, since `SQLite` scans `nodes` (a `WITHOUT
/// ROWID` table keyed by ID) in ID order and ties would in practice still come out in ID order.
/// So the order of ties is taken from the name of the folder the index file lives in (a
/// replica's own folder): by descending ID when that name ends in an odd byte, by ascending ID
/// otherwise. An index that is not in a file (the fallback's in-memory one) orders by ascending
/// ID. Only the `inject-sort-bug` feature, which the convergence suite of `keel-core` uses to
/// show that it finds such a defect, builds this.
#[cfg(feature = "inject-sort-bug")]
fn id_tie_break(conn: &Connection) -> &'static str {
    let odd = conn
        .path()
        .and_then(|path| path.rsplit(['/', '\\']).nth(1))
        .and_then(|folder| folder.bytes().last())
        .is_some_and(|byte| byte % 2 == 1);
    if odd { "n.id DESC" } else { "n.id ASC" }
}

/// The statement of a search: the nodes the full-text index finds for `expression` (the match
/// expression `fts::match_expression` built, bound as one parameter), narrowed by the query's
/// filter with the rules of an item query, best match first. The matches are materialized
/// first, so the full-text index is read once and every other condition is looked up per match.
pub(crate) fn compile_search(
    conn: &Connection,
    query: &SearchQuery,
    expression: &str,
) -> Result<Compiled, IndexError> {
    let mut compiler = Compiler {
        conn,
        params: Vec::new(),
        fields: HashMap::new(),
        uses_shown_status: false,
        uses_tree: false,
        adopting: !query.include_deleted,
    };
    let condition = compiler.filter(&query.filter)?;
    let found = compiler.bind(Value::Text(expression.to_owned()));
    let counted_params = compiler.params.len();
    let matches = format!(
        "found AS MATERIALIZED (SELECT node_id, bm25(nodes_fts) AS score \
         FROM nodes_fts WHERE nodes_fts MATCH {found})"
    );
    let count_matches = format!(
        "found AS MATERIALIZED (SELECT node_id FROM nodes_fts WHERE nodes_fts MATCH {found})"
    );

    let mut wanted = vec!["n.id = found.node_id".to_owned(), condition];
    let (with, count_with) = if query.include_deleted {
        (format!("WITH {matches} "), format!("WITH {count_matches} "))
    } else {
        wanted.push("n.deleted = 0".to_owned());
        wanted.push("n.id NOT IN (SELECT id FROM hidden)".to_owned());
        (
            format!("{}, {matches} ", HIDDEN.trim_end()),
            format!("{}, {count_matches} ", HIDDEN.trim_end()),
        )
    };
    let from = if compiler.uses_shown_status {
        SHOWN_STATUS
    } else {
        "nodes n"
    };
    let count_sql = format!(
        "{count_with}SELECT COUNT(*) FROM found CROSS JOIN {from} WHERE {}",
        wanted.join(" AND "),
    );
    let limit = compiler.bind(Value::Integer(i64::from(query.page.limit)));
    let offset = compiler.bind(Value::Integer(i64::from(query.page.offset)));
    // Lower `bm25` is the better match; `rank` and the ID make the order total.
    let sql = format!(
        "{with}SELECT n.id FROM found CROSS JOIN {from} WHERE {} \
         ORDER BY found.score ASC, n.rank ASC, n.id ASC LIMIT {limit} OFFSET {offset}",
        wanted.join(" AND "),
    );
    let count_params = compiler.params[..counted_params].to_vec();
    Ok(Compiled {
        sql,
        params: compiler.params,
        count_sql,
        count_params,
    })
}

struct Compiler<'a> {
    conn: &'a Connection,
    params: Vec<Value>,
    /// The current type of each custom field a query names; `None` for a field that does not
    /// exist or is deleted, whose values are hidden.
    fields: HashMap<FieldId, Option<FieldType>>,
    uses_shown_status: bool,
    /// Whether the page statement needs the `tree` table of [`SHOWN_TREE`] joined as `t`.
    uses_tree: bool,
    /// Whether the statement has the `cut` table of [`HIDDEN`]: a default listing, in which a
    /// node under a deleted parent is placed under the nearest live ancestor.
    adopting: bool,
}

fn text(value: &(impl ToString + ?Sized)) -> Value {
    Value::Text(value.to_string())
}

fn date_column(column: &str, filter: &DateFilter, compiler: &mut Compiler<'_>) -> String {
    match filter {
        DateFilter::Before { date } => {
            format!("{column} < {}", compiler.bind(text(date)))
        }
        DateFilter::After { date } => {
            format!("{column} > {}", compiler.bind(text(date)))
        }
        DateFilter::Between { from, to } => {
            let from = compiler.bind(text(from));
            let to = compiler.bind(text(to));
            format!("{column} >= {from} AND {column} <= {to}")
        }
        DateFilter::Empty => format!("{column} IS NULL"),
    }
}

impl Compiler<'_> {
    /// Adds a value and returns the placeholder that stands for it.
    fn bind(&mut self, value: Value) -> String {
        self.params.push(value);
        format!("?{}", self.params.len())
    }

    /// `column IN (...)` over bound values; an empty list matches nothing.
    fn any_of(&mut self, column: &str, values: Vec<Value>) -> String {
        if values.is_empty() {
            return "0".to_owned();
        }
        let marks: Vec<String> = values.into_iter().map(|value| self.bind(value)).collect();
        format!("{column} IN ({})", marks.join(", "))
    }

    fn filter(&mut self, filter: &Filter) -> Result<String, IndexError> {
        Ok(match filter {
            Filter::And(filters) => self.join(filters, " AND ", "1")?,
            Filter::Or(filters) => self.join(filters, " OR ", "0")?,
            Filter::Not(inner) => format!("(NOT {})", self.filter(inner)?),
            Filter::Predicate(predicate) => {
                format!("COALESCE(({}), 0)", self.predicate(predicate)?)
            }
        })
    }

    fn join(&mut self, filters: &[Filter], glue: &str, empty: &str) -> Result<String, IndexError> {
        if filters.is_empty() {
            return Ok(empty.to_owned());
        }
        let parts = filters
            .iter()
            .map(|filter| self.filter(filter))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(format!("({})", parts.join(glue)))
    }

    fn text_condition(&mut self, column: &str, op: TextOp, value: &str) -> String {
        let value = self.bind(text(value));
        match op {
            TextOp::Equals => format!("lower({column}) = lower({value})"),
            TextOp::Contains => format!("instr(lower({column}), lower({value})) > 0"),
        }
    }

    fn predicate(&mut self, predicate: &Predicate) -> Result<String, IndexError> {
        Ok(match predicate {
            Predicate::Title { op, value } => self.text_condition("n.title", *op, value),
            Predicate::Kind { kinds } => {
                let tags = kinds.iter().map(|kind| text(kind_tag(*kind))).collect();
                self.any_of("n.kind", tags)
            }
            Predicate::Project { projects } => {
                self.any_of("n.project_id", projects.iter().map(text).collect())
            }
            Predicate::Parent {
                parent: Some(parent),
            } => {
                let parent = self.bind(text(parent));
                if self.adopting {
                    format!(
                        "((n.parent_id = {parent} AND NOT EXISTS (SELECT 1 FROM nodes q \
                         WHERE q.id = n.parent_id AND q.deleted <> 0)) \
                         OR n.id IN (SELECT c.id FROM nodes c JOIN cut u ON c.parent_id = u.id \
                         WHERE c.deleted = 0 AND u.anchor = {parent}))"
                    )
                } else {
                    format!("n.parent_id = {parent}")
                }
            }
            Predicate::Parent { parent: None } => "n.parent_id IS NULL".to_owned(),
            Predicate::Status { statuses } => {
                self.uses_shown_status = true;
                self.any_of("n.eff_status", statuses.iter().map(text).collect())
            }
            Predicate::StatusCategory { categories } => {
                self.uses_shown_status = true;
                let tags = categories
                    .iter()
                    .map(|category| text(category_tag(*category)))
                    .collect();
                self.any_of(
                    "(SELECT c.category FROM statuses c \
                     WHERE c.workflow_id = n.eff_workflow AND c.id = n.eff_status)",
                    tags,
                )
            }
            Predicate::Assignee { people } => {
                let any = self.any_of("a.person_id", people.iter().map(text).collect());
                format!("EXISTS (SELECT 1 FROM assignees a WHERE a.node_id = n.id AND {any})")
            }
            Predicate::Unassigned => {
                "NOT EXISTS (SELECT 1 FROM assignees a WHERE a.node_id = n.id)".to_owned()
            }
            Predicate::Priority { priorities } => {
                let tags = priorities
                    .iter()
                    .map(|priority| text(priority_tag(*priority)))
                    .collect();
                self.any_of("n.priority", tags)
            }
            Predicate::NoPriority => "n.priority IS NULL".to_owned(),
            Predicate::StartDate { date } => date_column("n.start_date", date, self),
            Predicate::DueDate { date } => date_column("n.due_date", date, self),
            Predicate::Deleted { deleted: true } => "n.deleted <> 0".to_owned(),
            Predicate::Deleted { deleted: false } => "n.deleted = 0".to_owned(),
            Predicate::Custom { field, op } => self.custom(*field, op)?,
        })
    }

    /// The current type of `field`, or `None` when no value of it is visible.
    fn field_type(&mut self, field: FieldId) -> Result<Option<FieldType>, IndexError> {
        if let Some(known) = self.fields.get(&field) {
            return Ok(*known);
        }
        let row: Option<(String, bool)> = self
            .conn
            .query_row(
                "SELECT field_type, deleted FROM fields WHERE id = ?1",
                [field.to_string()],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        let known = match row {
            Some((tag, false)) => Some(
                FieldType::ALL
                    .into_iter()
                    .find(|field_type| field_type_tag(*field_type) == tag)
                    .ok_or_else(|| {
                        IndexError::Read(keel_domain::ReadError::new(format!(
                            "the index holds field type {tag:?}, which is not a type"
                        )))
                    })?,
            ),
            Some((_, true)) | None => None,
        };
        self.fields.insert(field, known);
        Ok(known)
    }

    fn custom(&mut self, field: FieldId, op: &CustomOp) -> Result<String, IndexError> {
        let Some(field_type) = self.field_type(field)? else {
            // No node has a value: a field that is not defined or is deleted is hidden.
            return Ok(if matches!(op, CustomOp::IsEmpty) {
                "1"
            } else {
                "0"
            }
            .to_owned());
        };
        let has_value = |compiler: &mut Self| {
            format!(
                "SELECT 1 FROM field_values v WHERE v.node_id = n.id AND v.field_id = {}",
                compiler.bind(text(&field))
            )
        };
        if matches!(
            op,
            CustomOp::IsEmpty
                | CustomOp::Date {
                    date: DateFilter::Empty
                }
        ) {
            return Ok(if op.fits(field_type) {
                format!("NOT EXISTS ({})", has_value(self))
            } else {
                "0".to_owned()
            });
        }
        if !op.fits(field_type) {
            return Ok("0".to_owned());
        }
        let found = has_value(self);
        let condition = match op {
            CustomOp::Text { op, value } => self.text_condition("v.value_text", *op, value),
            CustomOp::Number { op, value } => {
                let value = self.bind(Value::Real(*value));
                let comparison = match op {
                    Compare::Equals => "=",
                    Compare::Greater => ">",
                    Compare::GreaterOrEqual => ">=",
                    Compare::Less => "<",
                    Compare::LessOrEqual => "<=",
                };
                format!("v.value_number {comparison} {value}")
            }
            CustomOp::Date { date } => date_column("v.value_date", date, self),
            CustomOp::Options { options } => {
                self.any_of("v.value_option", options.iter().map(text).collect())
            }
            CustomOp::People { people } => {
                self.any_of("v.value_person", people.iter().map(text).collect())
            }
            CustomOp::Checkbox { value } => format!("v.value_bool = {}", i64::from(*value)),
            CustomOp::IsEmpty => unreachable!("handled above"),
        };
        Ok(format!("EXISTS ({found} AND {condition})"))
    }

    /// The expression a sort key orders by, or `None` when no node has a value for it (which
    /// leaves the order to the keys after it).
    fn sort_expr(&mut self, key: SortKey) -> Result<Option<SortExpr>, IndexError> {
        let plain = |sql: &str| SortExpr {
            sql: sql.to_owned(),
            collation: Collation::Plain,
        };
        Ok(Some(match key {
            SortKey::Title => SortExpr {
                sql: "n.title".to_owned(),
                collation: Collation::Text,
            },
            SortKey::Status => {
                self.uses_shown_status = true;
                plain(
                    "SELECT c.position FROM statuses c \
                     WHERE c.workflow_id = n.eff_workflow AND c.id = n.eff_status",
                )
            }
            SortKey::Priority => plain(PRIORITY_ORDER),
            SortKey::StartDate => plain("n.start_date"),
            SortKey::DueDate => plain("n.due_date"),
            SortKey::CreatedAt => plain("n.created_at"),
            SortKey::UpdatedAt => plain("n.updated_at"),
            SortKey::DeletedAt => plain("n.deleted_at"),
            SortKey::Rank => plain("n.rank"),
            SortKey::Tree => {
                self.uses_tree = true;
                plain("t.path")
            }
            SortKey::Custom { field } => {
                let field_type = match self.field_type(field)? {
                    None | Some(FieldType::MultiSelect | FieldType::Person) => return Ok(None),
                    Some(field_type) => field_type,
                };
                let marker = self.bind(text(&field));
                let value = |column: &str| {
                    format!(
                        "SELECT v.{column} FROM field_values v \
                         WHERE v.node_id = n.id AND v.field_id = {marker} AND v.ordinal = 0"
                    )
                };
                match field_type {
                    FieldType::Text | FieldType::Url => SortExpr {
                        sql: value("value_text"),
                        collation: Collation::Text,
                    },
                    FieldType::Number => plain(&value("value_number")),
                    FieldType::Date => plain(&value("value_date")),
                    FieldType::Checkbox => plain(&value("value_bool")),
                    FieldType::SingleSelect => plain(&format!(
                        "SELECT o.position FROM field_values v JOIN field_options o \
                         ON o.field_id = v.field_id AND o.id = v.value_option \
                         WHERE v.node_id = n.id AND v.field_id = {marker} AND v.ordinal = 0"
                    )),
                    FieldType::MultiSelect | FieldType::Person => {
                        unreachable!("returned above, before a value was bound")
                    }
                }
            }
        }))
    }
}
