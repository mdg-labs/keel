# The Keel export format, version 1

A Keel export is one JSON document that holds a workspace, or one project of it, for other tools
to read. `keel export json` and the app write it, and `Core::export_json` in `keel-core` builds it.

The app writes the two formats of `keel export`: JSON of the workspace ("Export workspace as
JSON…" in Settings) or of one project ("Export as JSON…" in the project's menu), and the
[CSV table](#csv) of one project ("Export as CSV…" there). The command palette has these too. The
app has no options: it leaves out what is deleted, as `keel` does without `--include-deleted`, and
its CSV begins with the byte order mark, as without `--no-bom`.

The app exports through the workspace it has open, so while it reads a large one, whatever else it
asks of that workspace, such as another page's content or saving a change, waits until the read is
done.

```bash
keel export json                                  # the whole workspace, on standard output
keel export json -o keel.json                     # into a file, which is replaced if it is there
keel export json --project GRD                    # one project (key prefix, name or ID)
keel export json --include-deleted -o keel.json   # with what is deleted
```

Neither `keel` nor the app writes an export into the folder of the workspace it reads, where it
could replace one of the workspace's own files; [agent access](agent-access.md#export) says what
`keel` answers and which network shares and mounts of the folder are not recognised. This holds for
the JSON export and the [CSV table](#csv) alike.

The export is not a backup: Keel does not import it, and it does not hold the history. A backup of
the workspace is what restores one.

`keel-core` also has `Core::canonical_export`. It renders the stored containers as they are, to a
depth of 64 levels, in the shape of the storage layout, which can change with the storage: it is for
tests and diagnostics. A tool reads the export described here.

`keel export csv` and the app also write something else for spreadsheets: a [CSV table](#csv) of
one project's items, which `Core::export_csv` builds.

An export, JSON or CSV, writes nothing: it adds no commit and no history entry, and it works on a workspace that
is read-only (one written by a newer Keel, or one an older Keel holds back from being migrated).
Of a newer Keel's workspace it holds what this version understands. `keel` opens the workspace as
every read does (see [agent access](agent-access.md)).

## Conventions

These hold for the JSON; the [CSV table](#csv) has its own.

- The file is UTF-8 without a byte order mark, indented, and ends with a line break.
- **Equal documents give equal bytes.** The keys of an object and the entries of an array have a
  fixed order.
- Every key listed below is always there, with `null` where there is no value. The one exception
  is `cascaded_from` in [`deleted`](#deleted).
- An **ID** is a UUID as a lower-case string.
- A **time** is an integer: milliseconds since 1970-01-01T00:00:00Z.
- A **date** is a string `YYYY-MM-DD`, a calendar date in no time zone.
- **`created_at`, `created_by`, `updated_at`, `updated_by`**: when the entity was created and last
  changed (times), and by which person (IDs).

### `deleted`

Without `--include-deleted` the export holds nothing that is deleted, and `deleted` is `null`
everywhere. With it, a deleted entity has an object:

| Key | Content |
|-----|---------|
| `deleted_at` | Time of the deletion. |
| `deleted_by` | ID of the person who deleted it. |
| `cascaded_from` | Only on an item that was deleted together with one above it: the ID of that item. |

A deleted project marks nothing below it: its items are under it as they were, with `deleted`
`null` unless they were deleted themselves. Without `--include-deleted` the project and everything
in it is left out.

### References to what the export does not hold

An ID can name something the export has no entry for:

- what is deleted, in an export without `--include-deleted`: a person (an assignee, a person field
  value, `created_by`), an option of a field (a field value), or anything a saved view names;
- the system person, `00000000-0000-7000-8000-000000000001`, which migrations and repairs write
  as and which has no entry in `people`;
- what [could not be read](#unreadable), such as a project's `workflow`, a person, or an item at
  one end of a dependency;
- in an export of one project, another project or a status of another workflow that a saved view
  names.

## Top level

| Key | Content |
|-----|---------|
| `format` | Always `"keel-export"`. |
| `version` | `1`. A change that a reader of version 1 could misread raises it. |
| `workspace` | The [workspace](#workspace). |
| `people` | [People](#people), by ID. |
| `workflows` | [Workflows](#workflows), oldest first. |
| `fields` | [Custom fields](#fields), oldest first. |
| `projects` | [Projects](#projects) with their items, in the order of the project list. |
| `dependencies` | [Dependencies](#dependencies), oldest first. |
| `views` | [Saved views](#views): those of the workspace, then those of each project in the order of `projects`, each group in the order the app lists them. |
| `unreadable` | [What the workspace holds and could not be read](#unreadable). |

### One project

With `--project`, `projects` holds that project, `dependencies` and `views` are its own (no view
of the whole workspace), and `workflows`, `fields` and `people` hold what it uses:

- the workflow the project follows;
- the fields that are enabled for it, that one of its items holds a value for, or that one of its
  views names;
- the people named anywhere in the export (assignees, person field values, authors, a view's
  filter).

A deleted project can only be exported with `--include-deleted`.

## Workspace

| Key | Content |
|-----|---------|
| `id` | ID. |
| `name` | Text. |
| `created_at`, `created_by`, `updated_at`, `updated_by` | See [Conventions](#conventions). |

## People

| Key | Content |
|-----|---------|
| `id` | ID. |
| `kind` | `"human"` or `"agent"`. |
| `display_name` | Text. |
| `email` | Text, or `null`. |
| `created_at`, `created_by`, `updated_at`, `updated_by` | See [Conventions](#conventions). |
| `deleted` | See [`deleted`](#deleted). |

## Workflows

| Key | Content |
|-----|---------|
| `id` | ID. |
| `name` | Text. |
| `statuses` | The statuses in display order, see below. |
| `transitions` | `null` when an item may move between any two statuses. Otherwise the allowed moves, each `{"from": status ID, "to": status ID}`; a move of a status the export leaves out is left out with it. |
| `created_at`, `created_by`, `updated_at`, `updated_by` | See [Conventions](#conventions). |
| `deleted` | See [`deleted`](#deleted). |

A status:

| Key | Content |
|-----|---------|
| `id` | ID. |
| `name` | Text. |
| `category` | `"todo"`, `"in_progress"` or `"done"`. |
| `color` | The colour as the workspace stores it (text). |
| `deleted` | See [`deleted`](#deleted). |

## Fields

| Key | Content |
|-----|---------|
| `id` | ID. |
| `name` | Text. |
| `type` | `"text"`, `"number"`, `"date"`, `"single_select"`, `"multi_select"`, `"person"`, `"checkbox"` or `"url"`. |
| `required` | Boolean. |
| `options` | The options of a select field in display order, each `{"id", "name", "deleted"}`; empty for the other types. |
| `created_at`, `created_by`, `updated_at`, `updated_by` | See [Conventions](#conventions). |
| `deleted` | See [`deleted`](#deleted). |

## Projects

| Key | Content |
|-----|---------|
| `id` | ID. |
| `key` | The key prefix of the project's items (`GRD` for `GRD-7`). |
| `name` | Text. |
| `workflow` | ID of the workflow its items follow, or `null`. |
| `enabled_fields` | IDs of the custom fields enabled for its items, in display order. |
| `attachments` | [Attachment references](#attachment-references). |
| `created_at`, `created_by`, `updated_at`, `updated_by` | See [Conventions](#conventions). |
| `deleted` | See [`deleted`](#deleted). |
| `items` | The [items](#items) directly under the project. |

## Items

Epics, tasks and subtasks form a tree: each has the items under it in its own `items`, in their
order in the outline. An item below a deleted one that is not deleted itself (two copies of the
workspace can produce that when their changes are merged) is where the app shows it: with
`--include-deleted` under the deleted item, without it under the nearest item or project above
that is not deleted, after that one's own items.

Items nest as in the outline down to 32 levels below their project. Everything under an item of the
32nd level is in that item's `items`, one after the other in outline order, each with empty
`items`. Keel's commands do not nest that deep; only another client can write such a chain. An
item more than 64 levels below its project is [not read](#unreadable).

| Key | Content |
|-----|---------|
| `id` | ID. |
| `key` | Display key, such as `GRD-7`. |
| `title` | Text. |
| `type` | `"epic"`, `"task"` or `"subtask"`. |
| `status` | ID of the status the app shows for the item, or `null` when it shows none. |
| `priority` | `"low"`, `"medium"`, `"high"`, `"urgent"` or `null`. |
| `assignees` | IDs of people, in ID order. |
| `start_date`, `due_date` | Date, or `null`. |
| `field_values` | An object from field ID to the value, see below. |
| `description` | Markdown, `""` when there is none. |
| `attachments` | [Attachment references](#attachment-references). |
| `created_at`, `created_by`, `updated_at`, `updated_by` | See [Conventions](#conventions). |
| `deleted` | See [`deleted`](#deleted). |
| `items` | The items under this one. |

A field value is `{"type": <the field's type>, "value": <value>}`:

| `type` | `value` |
|--------|---------|
| `text`, `url` | Text. |
| `number` | Number. |
| `date` | Date. |
| `single_select` | ID of an option. |
| `multi_select` | Array of option IDs. |
| `person` | ID of a person. |
| `checkbox` | Boolean. |

Only values the app shows are there. A field without a value has no key, and neither has one whose
stored value Keel reads as empty (written before the field's type was changed on another copy of
the workspace, for example) nor, without `--include-deleted`, a deleted field.

### Attachment references

The export names attachments; it does not hold their content.

| Key | Content |
|-----|---------|
| `sha256` | SHA-256 of the content, 64 lower-case hex digits. |
| `file_name` | Text. |
| `size` | Bytes. |
| `media_type` | Such as `application/pdf`. |
| `added_by` | ID of a person. |
| `added_at` | Time. |

## Dependencies

A dependency makes one item wait for another of the same project.

| Key | Content |
|-----|---------|
| `id` | ID. |
| `from` | ID of the item that has to finish first. |
| `to` | ID of the item that waits. |
| `kind` | `"finish_to_start"`: the waiting item starts after the other is due. |
| `created_at`, `created_by` | Time and person ID. |
| `deleted` | See [`deleted`](#deleted). |

They are the dependencies the app lists: without `--include-deleted`, none whose items are deleted,
in a deleted project or [unreadable](#unreadable); and of two for the same pair of items only the
earlier one.

## Views

| Key | Content |
|-----|---------|
| `id` | ID. |
| `name` | Text. |
| `kind` | `"list"`, `"board"`, `"gantt"` or `"calendar"`. |
| `scope` | `{"type": "workspace"}` or `{"type": "project", "project": ID}`. |
| `filter` | Which items the view shows, see below. |
| `sort` | The order, an array of `{"key": <sort key>, "direction": "ascending" or "descending"}`. |
| `group_by` | What a board splits its columns by, or `null`. |
| `columns` | The columns of a list, in order; empty for the app's own choice. |
| `created_at`, `created_by`, `updated_at`, `updated_by` | See [Conventions](#conventions). |
| `deleted` | See [`deleted`](#deleted). |

A view is exported as it is stored: it can name a field, status, person or project that is
deleted or does not exist.

`sort` keys, `group_by` and `columns` are objects with a `type`; the type `custom` also has
`field` (a field ID):

| Where | Types |
|-------|-------|
| sort key | `title`, `status`, `priority`, `start_date`, `due_date`, `created_at`, `updated_at`, `deleted_at`, `rank`, `tree`, `custom` |
| `group_by` | `status`, `assignee`, `priority`, `kind`, `parent`, `custom` |
| column | `title`, `key`, `kind`, `status`, `assignees`, `priority`, `start_date`, `due_date`, `created_at`, `updated_at`, `custom` |

### Filters

A filter is a tree:

| Filter | Matches |
|--------|---------|
| `{"type": "and", "value": [filter, …]}` | All of them; everything when the array is empty. |
| `{"type": "or", "value": [filter, …]}` | At least one of them; nothing when the array is empty. |
| `{"type": "not", "value": filter}` | What the filter does not. |
| `{"type": "predicate", "value": predicate}` | What the predicate does. |

A predicate is an object with a `type` and the keys of that type:

| `type` | Other keys |
|--------|------------|
| `title` | `op` (`equals` or `contains`), `value` |
| `kind` | `kinds`: `project`, `epic`, `task`, `subtask` |
| `project` | `projects`: IDs |
| `parent` | `parent`: ID, or `null` for the projects |
| `status` | `statuses`: IDs |
| `status_category` | `categories` |
| `assignee` | `people`: IDs |
| `unassigned`, `no_priority` | none |
| `priority` | `priorities` |
| `start_date`, `due_date` | `date`: a date condition |
| `deleted` | `deleted`: boolean |
| `custom` | `field`: ID, `op`: a field condition |

A date condition is `{"type": "before", "date"}`, `{"type": "after", "date"}`,
`{"type": "between", "from", "to"}` (both days included) or `{"type": "empty"}`.

A field condition is one of:

| `type` | Other keys |
|--------|------------|
| `is_empty` | none |
| `text` | `op` (`equals` or `contains`), `value` |
| `number` | `op` (`equals`, `greater`, `greater_or_equal`, `less`, `less_or_equal`), `value` |
| `date` | `date`: a date condition |
| `options` | `options`: option IDs |
| `people` | `people`: person IDs |
| `checkbox` | `value`: boolean |

## Unreadable

What the workspace holds and this version of Keel cannot read, for example a view of a kind a newer
Keel added, or an item another client wrote in a shape Keel does not write, is left out of the rest
of the export and listed here, whatever project was asked for.

| Key | Content |
|-----|---------|
| `entity` | `"workspace"`, `"person"`, `"peer"`, `"workflow"`, `"field"`, `"view"`, `"dependency"` or `"node"` (a project or an item). |
| `id` | Text: the ID of what was left out, or the key it is stored under when that is not an ID. `"meta"` for the workspace; a number for a peer (a process that wrote to the workspace; peers are not otherwise exported); for a node without a readable ID, its place in the tree, as `12345@6`. |
| `reason` | What could not be read, in words. |

- **A node takes what is below it.** Nothing under a project or item that is left out is exported,
  and it has no entry of its own.
- **A node in a place Keel does not write** is left out too: an item that is under no project, a
  project below another node, and an item more than 64 levels below its project.
- **A field** listed here is also left out of the projects' `enabled_fields` and the items'
  `field_values`.
- **Two nodes with one ID**, which Keel does not create: at most one is exported, and the other is
  listed here under the same ID unless it hangs below a node that is left out.
- **The workspace is the exception:** `workspace` is still there, and a value of it that could not
  be read is empty (`""` for the name, `0` for a time, the system person for a person).

The rules are those of [ARCHITECTURE.md](../ARCHITECTURE.md), section 4.1.

## CSV

`keel export csv` and the app write the live items of one project as a table. It is narrower than
the JSON export: one project, names in place of IDs, no dependencies, views or attachments, and no
deleted items.

```bash
keel export csv --project GRD                  # on standard output
keel export csv --project GRD -o garden.csv    # into a file, which is replaced if it is there
keel export csv --project GRD --no-bom         # without the byte order mark
```

The first row is the header. Then comes one row per epic, task and subtask, in the order of the
outline: an item before the items under it, and the items under one parent in their order. A
project without items is the header row alone. An item that [cannot be read](#unreadable), and what
is under it, is not in the table, and only the JSON export says so.

### The file

- UTF-8, beginning with a byte order mark, which `--no-bom` leaves out. Excel on Windows reads
  UTF-8 without one as the local code page.
- Cells are separated by commas and quoted as RFC 4180 has it: a cell that holds a comma, a `"` or
  a line break is in `"`, with each `"` in it written twice.
- Every row ends in CRLF. A line break inside a cell stays as it is stored.

In Windows PowerShell, use `-o` and not `>`, which writes another encoding.

### Columns

| Column | Content |
|--------|---------|
| `key` | Display key, such as `GRD-7`. |
| `title` | Text. |
| `type` | `epic`, `task` or `subtask`. |
| `parent` | Key of the item it is under; empty for an item directly under the project. It is the parent the app shows: below a deleted item, the nearest one above that is not deleted. |
| `status` | Name of the status the app shows, or empty when it shows none. |
| `priority` | `low`, `medium`, `high` or `urgent`, or empty for an item without a priority. |
| `assignees` | Display names, joined with `; `, in the order of the people's IDs. |
| `start`, `due` | Date `YYYY-MM-DD`, or empty. |
| one per custom field | See below. |
| `description` | Markdown, empty when there is none. |
| `created_at`, `updated_at` | Time in UTC, `YYYY-MM-DDTHH:MM:SS.sssZ`. |

Between `due` and `description` stands one column for each custom field that is enabled for the
project and not deleted, in the project's order, named by the field. A field can have the name of
another column, and two fields can have one name (copies of a workspace that were merged can
produce that), so tell the columns apart by position: the first nine and the last three are fixed.
An export of an earlier Keel has no `priority` column, and so eight fixed columns before the
fields; the sixth column, `priority` or `assignees`, says which of the two a file is.

The import reads `priority` ignoring case and surrounding spaces. An empty cell is no priority.
Any other text than the four values is a problem of the import, which names the row, the column
and the reason (`"P1" is not low, medium, high or urgent`), and nothing is imported.

A custom value is written by the field's type:

| Type | Cell |
|------|------|
| `text`, `url` | The text. |
| `number` | The number in decimal notation, such as `2.5`. |
| `date` | Date `YYYY-MM-DD`. |
| `single_select` | Name of the option. |
| `multi_select` | Names of the options, joined with `; `. |
| `person` | Display name. |
| `checkbox` | `true` or `false`. |

A cell is empty when the item has no value, or a stored one that Keel reads as empty (written
before the field's type was changed on another copy of the workspace, for example). A deleted
person or option is still written by name. A name that itself holds `; ` cannot be told apart
from two names.

### Cells that would run as formulas

Titles, descriptions and names also come from agents and imports, and a spreadsheet runs a cell
that begins with `=`, `+`, `-`, `@`, a tab or a carriage return as a formula. So a cell gets one
`'` before it when **its first character that is not a `'` is one of those six**. This holds for
every cell, the header included, and so also for a negative number (`'-5`) and a description that
begins with a list (`'- one`).

To read a cell back: when it begins with one or more `'` followed by one of the six characters,
remove one `'`. Every other cell is the value as it is.

| Value | Cell |
|-------|------|
| `=1+1` | `'=1+1` |
| `'=1+1` | `''=1+1` |
| `'quoted'` | `'quoted'` |

Apart from that `'`, cells hold text exactly as stored, control characters included.

### Reading it back

`keel import csv` creates new items from such a table, and so does the app ("Import from CSV…" in
a project's menu, where the columns are chosen in place of `--map` and the delimiter is always
detected); [agent access](agent-access.md#import) has the command and every rule of the reading. It
takes the `'` off by the rule above. From an export it
brings back the titles, the hierarchy, types, statuses, priorities, assignees, dates, custom values
and descriptions, into a project that follows a workflow with those statuses and has those fields
enabled. It does not bring back:

- the keys: Keel assigns new ones, and `parent` is followed to the row whose `key` it names;
- `created_at` and `updated_at`, which it ignores;
- a `text` value stored as an empty string: the export writes it as an empty cell, like no value, so
  the new item has no value, and a saved filter on "is empty" for the field, which leaves the old
  item out, includes the new one;
- what a CSV export does not hold, such as dependencies and attachments.

Before anything is written, the preview of the app's dialog and `keel import csv --dry-run` show
the priority of each row they list. The dialog reads it from a column named `priority`, or from
the column that "Priority" is chosen for.

A cell that names a deleted person or option, which the export still writes by name, is a problem
of the import, as is a name that two live people, statuses or options bear, and a name that holds
`;` among several values. So is a column named like two fields of the project. When only one column
of the file has that name, `--map "<column>=field:<ID>"` says which field it is; when two have it,
as in an export of such a project, `--map` reaches neither, so rename one of the fields, and its
column in the file to match. A header with the first nine and the last three columns of this table,
or the same without `priority`, is read by position, so a field named like one of them is read as
the field. A column of it can be
[left out](agent-access.md#leaving-a-column-out) (`--map "status="`, when no other column has the
name), and the others are still read by position.
An export with a field whose name is longer than 200 characters is refused as a whole.
