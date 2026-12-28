# The Keel export format, version 1

A Keel export is one JSON document that holds a workspace, or one project of it, for other tools
to read. `keel export json` writes it, and `Core::export_json` in `keel-core` builds it.

```bash
keel export json                                  # the whole workspace, on standard output
keel export json -o keel.json                     # into a file, which is replaced if it is there
keel export json --project GRD                    # one project (key prefix, name or ID)
keel export json --include-deleted -o keel.json   # with what is deleted
```

The export is not a backup: Keel does not import it, and it does not hold the history. A backup of
the workspace is what restores one.

`keel-core` also has `Core::canonical_export`. It renders the stored containers as they are, in the
shape of the storage layout, which can change with the storage: it is for tests and diagnostics.
A tool reads the export described here.

An export writes nothing: it adds no commit and no history entry, and it works on a workspace that
is read-only (one written by a newer Keel, or one an older Keel holds back from being migrated).
Of a newer Keel's workspace it holds what this version understands. `keel` opens the workspace as
every read does (see [agent access](agent-access.md)).

## Conventions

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
| `unreadable` | [Views and dependencies that could not be read](#unreadable). |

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
| `created_at`, `created_by`, `updated_at`, `updated_by` | See [Conventions](#conventions). |
| `deleted` | See [`deleted`](#deleted). |
| `items` | The [items](#items) directly under the project. |

## Items

Epics, tasks and subtasks form a tree: each has the items under it in its own `items`, in their
order in the outline. An item below a deleted one that is not deleted itself (two copies of the
workspace can produce that when their changes are merged) is where the app shows it: with
`--include-deleted` under the deleted item, without it under the nearest item or project above
that is not deleted, after that one's own items.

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

They are the dependencies the app lists: without `--include-deleted`, none whose items are deleted
or in a deleted project; and of two for the same pair of items only the earlier one.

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

A view or a dependency that the workspace holds and this version of Keel cannot read, for example
one of a kind a newer Keel added, is not in `views` or `dependencies`. It is listed here, whatever
project was asked for (a dependency in every export that has a project in it).

| Key | Content |
|-----|---------|
| `entity` | `"view"` or `"dependency"`. |
| `id` | ID. |
| `reason` | What could not be read, in words. |
