# Using Keel from Claude Code

Keel has two programs for agents. `keel` is a command line that reads and changes a workspace.
`keel-mcp` is a stdio MCP server that gives an MCP client, such as Claude Code, the same reads and
changes as tools. Both run the same `keel-core` commands as the app, so the same rules apply, and
every change is recorded under the agent's own identity ("Claude via CLI", "Claude via MCP"), not
under yours. The design is in [ARCHITECTURE.md](../ARCHITECTURE.md) section 6 and
[ADR-0012](adr/0012-agent-access-process-model.md).

This guide is for Windows 11. The commands run in Git Bash and in PowerShell unless it says
otherwise. The Keel installer puts both programs next to the app; you can also build them from the
repository.

## Before you start: a workspace

Neither program creates a new workspace (`keel` can bring one back from a
[backup](#restore)). The app creates one called "My workspace" the first time it
starts, so start the app once (the installed one, or from the repository as
[Development setup](development.md) describes) before you use `keel` or `keel-mcp`. Without a workspace, `keel-mcp` ends with `there is no workspace in <folder>` and
`keel workspace list` prints `No workspaces.`.

All three programs find the workspaces in the data folder: `%APPDATA%\Keel`, or the folder in the
`KEEL_DATA_DIR` environment variable when that is set and not empty. Leave it unset for your own
projects. To try the programs on a throwaway workspace, give the app and every program the same
temporary folder:

```bash
export KEEL_DATA_DIR="$(mktemp -d)"
pnpm --dir apps/desktop tauri dev    # creates "My workspace" there; close the window afterwards
```

In PowerShell, set `$env:KEEL_DATA_DIR` to an empty folder in the same way. Never point a trial at
the folder that holds your real projects, and keep the data folder out of OneDrive
([development setup](development.md#where-the-repository-lives)).

## Install `keel` and `keel-mcp`

### With the installer

The installer installs `keel.exe` and `keel-mcp.exe` in the app's install folder, next to
`keel-desktop.exe`, built from the same commit as the app. They need no Rust toolchain. It installs
for the current user, into `%LOCALAPPDATA%\Keel` unless you choose another folder. It does not add
that folder to `PATH`, so run the programs by their full path. In PowerShell:

```powershell
& "$env:LOCALAPPDATA\Keel\keel.exe" --version
& "$env:LOCALAPPDATA\Keel\keel-mcp.exe" --version
```

In Git Bash:

```bash
"$LOCALAPPDATA/Keel/keel.exe" --version
"$LOCALAPPDATA/Keel/keel-mcp.exe" --version
```

Where this guide writes `keel` or `keel-mcp`, use that path.

An update is a new run of the installer, which replaces both programs. Close the Claude Code
sessions that use `keel-mcp` first: Windows does not let a running program's file be replaced, and
the installer looks only for a running app.

To build the installer yourself, you need the whole
[development setup](development.md#prerequisites). From the repository root, in Git Bash:

```bash
pnpm --dir apps/desktop install --frozen-lockfile
bash scripts/build-installer.sh
```

The installer is `target/release/bundle/nsis/Keel_<version>_x64-setup.exe`.
`pnpm --dir apps/desktop tauri build` on its own builds one without the two programs.

### From the repository

You need the Rust toolchain of the [development setup](development.md#prerequisites); the two
programs need no Node. From the repository root:

```bash
cargo install --locked --path crates/keel-cli
cargo install --locked --path crates/keel-mcp
keel --version
keel-mcp --version
```

Cargo copies `keel.exe` and `keel-mcp.exe` to `%USERPROFILE%\.cargo\bin`, which rustup puts on
`PATH`. Open a new terminal if `keel` is not found. To update, run the same two commands again
after you pull.

Do not run the programs from `target\debug` or `target\release`, and do not register a path
there with Claude Code. An MCP client keeps its server running for the whole session, and Windows
does not let a build replace the file of a running program: with a server running, a reinstall of
`keel-mcp` fails with an access error (`os error 5`). A running server also holds its workspace
folder. Close the Claude Code sessions that use `keel-mcp` before you reinstall.

## Choose the workspace and the agent name

| What | Option | Environment variable | Default |
|------|--------|----------------------|---------|
| Workspace, by name or ID | `--workspace` | `KEEL_WORKSPACE` | the only workspace of the data folder; with several, the program fails and lists them |
| Agent name | `--agent` | `KEEL_AGENT` | `Claude` |

`keel workspace list` prints the workspaces with their IDs. An option wins over the variable, and
an empty variable counts as not set. A workspace that is read from an older snapshot is marked
read-only there with the reason (`damaged_snapshot` with `--json`); its name is the older state's
and can be missing. While there is such a workspace, a name that no workspace has is refused with a
message that says so and lists the IDs, not as no match: choose that workspace by its ID.

The agent's name makes its identity: a person of kind `agent` called "<name> via CLI" for `keel`
and "<name> via MCP" for `keel-mcp`. The two are different people. The same name in the same
workspace is always the same person, so a name that differs only in case or outer spaces does not
make another one. Use one name per agent that should be told apart in history, for example
`--agent "Claude Code"`. The person is written by the first command that changes something;
reading, a refused command and a command that changes nothing write none.

## Register the server in Claude Code

This changes your Claude Code settings, so run it yourself. The syntax is from the Claude Code
documentation, [Connect Claude Code to tools via MCP](https://code.claude.com/docs/en/mcp)
("Adding a local stdio server", "Scopes").

For the programs built from the repository:

```bash
claude mcp add --transport stdio --scope user keel -- keel-mcp
```

For the installed server, give its full path. In PowerShell:

```powershell
claude mcp add --transport stdio --scope user keel -- "$env:LOCALAPPDATA\Keel\keel-mcp.exe"
```

In Git Bash:

```bash
claude mcp add --transport stdio --scope user keel -- "$LOCALAPPDATA/Keel/keel-mcp.exe"
```

Everything before `--` is for `claude`; everything after it is the server's command line, passed
on unchanged. To name the agent or the workspace, add the options there:

```bash
claude mcp add --transport stdio --scope user keel -- keel-mcp --agent "Claude Code" --workspace "My workspace"
```

- `--scope user` makes the server available in every project you open in Claude Code and keeps the
  entry in your `~/.claude.json`. The default, `local`, limits it to the current project (also in
  `~/.claude.json`). `project` writes a `.mcp.json` in the project folder, which is meant to be
  committed: do not put a workspace name, a path or a data folder of yours in it.
- To set an environment variable for the server, use `--env KEY=value`, with another option
  between it and the server name (`--env KEEL_AGENT="Claude Code" --transport stdio keel -- keel-mcp`),
  because a name that follows `--env` directly is read as another `KEY=value`.
- The documentation page names no Windows-specific step for a stdio server. `keel-mcp.exe` is a
  native program: its full path is the command for the installed one, and its bare name is enough
  for the one built from the repository, which is on `PATH`.
- `claude mcp list` shows whether the server connects, `claude mcp get keel` shows its entry,
  `claude mcp remove keel` removes it, and `/mcp` in a session shows its status.

Claude Code starts the server as a child process and talks to it over its standard input and
output. Standard output carries protocol messages only. A start that fails says why on standard
error (no workspace, or several and none chosen).

On Windows, Claude Code ends the server by closing its standard input and, if the process is still
running 300 ms later, ending its process tree (the documentation page above). After its input
closes the server goes on with the calls it already has for several seconds, which is longer than
that, so a session that ends while a call runs can cut the call off. A change the server answered
is in the workspace even when the process is killed (the test
`a_killed_server_leaves_every_acknowledged_change_in_the_workspace` in `crates/keel-mcp` does
that). A call that got no answer may or may not have been made: read the task before you repeat it.

Then ask Claude for something that needs Keel, for example "list my Keel projects" or "create a
task called Water the beds in project GRD".

## What each program offers

Every tool of the server maps to one core query or command, with the same validation as the app,
but for `back_up_workspace`, which is the core's [backup](#saving-from-a-running-keel-mcp).
A name argument takes a key, a name or an ID: a project by key prefix (`GRD`), name or ID, a task by
key (`GRD-7`) or ID.

| MCP tool | `keel` command |
|----------|----------------|
| `list_projects`, `get_project` | `project list`, `project show <project>` |
| `list_tasks` (filters, sort, page) | `task list` (`--project --status --category --assignee --unassigned --kind --parent --priority --due-before --due-after --sort --limit --offset --deleted`) |
| `get_task` (with its description and its dependencies) | `task show <task>` |
| `list_children` | `task children <project or task>` |
| `search` | `search <words>` |
| `list_workflows`, `list_fields`, `list_people`, `list_views` | `workflow list`, `field list`, `person list`, `view list` |
| `get_history` | `history <project or task>` |
| `get_activity` | `history [--since <date or time>]` (the whole workspace) |
| `create_project`, `rename_project` | `project create <name> --key <prefix>`, `project rename` |
| `delete_project`, `restore_project` | `project delete`, `project restore` |
| `create_task` (no description) | `task create <title> --project <p>` or `--parent <p>` (also `--kind --description --description-file --status --assignee --priority --start-date --due-date --field --first --after`) |
| `update_task` (title, dates, priority) | `task edit <task>` |
| `set_description` | `task describe <task>` |
| `set_status` | `task status <task> <status>` |
| `set_assignees` | `task assign <task>` (`--set`, `--add`, `--remove`, `--clear`) |
| `set_field_value` | `task field <task> NAME=VALUE`, `--clear NAME` |
| `move_task` | `task move <task> --parent <p>` (`--first`, `--after <sibling>`) |
| `add_dependency`, `remove_dependency` (`task`, `depends_on`) | `task depend <task> --on <task>`, `task undepend <task> --on <task>` |
| `delete_task`, `restore_task` | `task delete`, `task restore` |
| none | `task attach <task> <file>`, `task attachments <task>`, `task attachment <task> <name> -o <file>`, `task detach <task> <name>` |
| `back_up_workspace` (no argument; the server names the file) | `workspace backup <file>` |

`keel <command> --help` has every option. Reads print text for people; add `--json` for one JSON
value on standard output. The [exports](#export) print their own format either way: `export json`
JSON and `export csv` CSV. A list is one page: `--limit` (1 to 1000, default 100) and `--offset`,
and the answer says how many there are.

Creating, changing, moving, deleting and restoring workflows, custom field definitions, people and
saved views, and batches of commands, have no tool and no subcommand of their own. They are
reachable through `keel query` and `keel exec` (below). The server offers no tool that takes a raw
command, raw document data or SQL.

[Attachments](#attachments) have subcommands of `keel` and no tool.

Behaviour of the server worth knowing:

- Calls run one at a time, in the order they were sent. Before every call the server takes in what
  other processes (the app, `keel`) wrote since the last one, so a read sees them.
- An answer to a change says `changed`. `changed: false` means it was already so, and nothing was
  written. A tool error that carries `"changed": true` means the change was made and the answer
  could not be completed: do not repeat the call.
- A write that fails is one of three errors, and only the first says that nothing was written. Its
  `kind` tells which. `storage` (without `changed`): the core read the workspace again and it holds
  nothing of the command, so the call may be repeated. `recovered`: the command's commit reached
  the log and the write failed after that (its flush may not have completed), and the workspace
  read again holds the commit, which the core finds by the command's ID. It carries `"changed":
  true`, and `command_id`, `version` (the document version after the command) and `created` (the
  entities the command created, each as `{"type": …, "id": …}`: `project` for `create_project`,
  `item` for `create_task` and `dependency` for `add_dependency`; empty for a call that creates
  nothing, such as `update_task`). It has none of a successful answer's `key`, `id` or view: do not
  repeat the call, and read the task or project to see the result (a created project or task by
  the `project` or `item` ID in `created`; a `dependency` entry has no read of its own, and
  `get_task` lists the dependency). `outcome_unknown` (without `changed`): the commit was made and
  the core cannot say whether the log holds it, because the workspace could not be read again or it
  changed in other ways too: read the workspace before repeating the call, and open it again first
  when it is closed. `changed: true` is told only when the core found the commit, never from a version
  alone.
- A dependency makes `task` wait for `depends_on` (`keel task depend KEEL-3 --on KEEL-2`: KEEL-3
  starts after KEEL-2 is due); both are keys or IDs of tasks of one project. `get_task` and `keel
  task show` list the dependencies of a task in both directions: `depends_on` (`Depends on` in the
  text) holds the tasks it waits for and `blocks` (`Blocks`) the tasks that wait for it, each with
  its key, title and the dependency's state: `kept` (the waiting task starts after the other is
  due), `violated` (it starts on the due day or before) or `unscheduled` (a date is missing). A
  dependency whose other task is deleted is listed only with `--deleted` (`include_deleted`), the
  task marked `deleted`. A task on itself, a project, tasks of two projects, a deleted task, a pair
  that has a dependency already and a dependency that would close a cycle are refused (exit code 1,
  a tool error of kind `validation`) and write nothing. Removing a dependency that is not there
  changes nothing and answers `changed: false`. The answer to either call names the task it waits
  for (`predecessor` in the server's answer, `depends_on` in the JSON of `keel`).
- `set_description` and `set_assignees` replace the whole text or the whole set, so read the task
  with `get_task` right before. `create_task` takes no description; set it with `set_description`.
- A date or the priority is taken away with a `clear_` argument of `update_task`, never with
  `null`. An argument that is `null` counts as left out, except the `value` of `set_field_value`,
  where `null` clears the field.
- A line that starts with `note:` after an answer's JSON tells what could make the answer
  incomplete: a repair that normalization made, damage in another process's log, a workspace that a
  newer Keel made read-only, that is read-only because an older Keel had it open when it was to
  be upgraded, or whose newest snapshot is damaged or of another workspace, so that it was opened
  from an older one and
  changes made after that one may be missing (each of these three refuses every change; restoring a
  backup is the way back from the last). A note that says the workspace is **kept in memory only**
  means that the folder no longer gives back what the server holds: have it
  [saved](#saving-from-a-running-keel-mcp) before the session ends.

Example: a call of `create_task` and the answer's first fields.

```json
{"name": "create_task", "arguments": {"parent": "GRD", "title": "Water the beds"}}
```

```text
{"action":"created","changed":true,"id":"01a2843e-c056-7342-9fa9-9ce88bda0d2a","key":"GRD-7","kind":"task", ...}
```

## Export

`keel export json` writes the workspace, or one project with `--project <key>`, as documented,
versioned JSON for other tools: [the export format](export-format.md). It prints the JSON, with or
without `--json`; with `-o <file>` it writes the file, replacing one that is there, and prints
nothing. `--include-deleted` adds what is deleted. The server has no tool for it.

`keel export csv --project <key>` writes the items of one project as a CSV table for
spreadsheets, with [these columns](export-format.md#csv). It prints CSV with or without `--json`,
and takes `-o <file>` in the same way; `--no-bom` leaves out the byte order mark. The server has
no tool for it either.

```bash
keel export json --project GRD -o garden.json
keel export csv --project GRD -o garden.csv
```

A `-o` inside the folder of the workspace being read is refused and the file there stays as it is,
as a [backup](#backup)'s destination is: it could be one of the workspace's own files. The exit code
is 1 and the kind `validation`. `keel` tells the folder by the volume and file numbers it has on disk
and not by how the path is spelled, so this holds for `..`, a relative path, another case on Windows
and a link or junction. It holds for a network share, or a drive mapped to one, only where the server
reports the disk's own numbers, as Windows does for a share of a local drive. Not recognised are a
share or mount that reports numbers of its own, as some network file servers do, and one that starts
at a folder *inside* the workspace folder, such as its `attachments` folder, from which there is no
way up to the workspace folder. When a folder above the destination is there and cannot be looked at,
nothing is written.

In Windows PowerShell, use `-o` and not `>`, which writes another encoding.

## Import

`keel import csv <file> --project <key>` creates the tasks of a CSV file in a project. The whole
file is checked before anything is written: when any row has a problem, **nothing is written**, the
exit code is 1 and every problem is listed with its row, its column and the reason. A file without
problems is written as one commit of the agent (the agent's first write also writes its person, as
for every command). Import only creates: it changes no existing task, and it creates no person,
status, field or option. The server has no tool for it.

```bash
keel import csv garden.csv --project GRD --dry-run    # what would be created, and every problem
keel import csv garden.csv --project GRD
keel import csv jira.csv --project GRD --map "Summary=title" --map "Issue key=key"
keel import csv garden.csv --project GRD --map "status="    # the status column is not read
```

`--dry-run` prints the plan, writes nothing and exits with 0, also when the plan has problems; it
works on a read-only workspace, which refuses the import itself.

### Columns

The first row is the header. These names, which are the ones
[`keel export csv`](export-format.md#csv) writes, are recognised ignoring case and surrounding
spaces. A column of any other name is ignored and listed. Only `title` is required, and a row needs
no value in any other column (except a required custom field).

| Column | What the import does with it |
|--------|------------------------------|
| `key` | Only names the row for the `parent` cells of the file. Keel gives each task a new key. |
| `title` | The title. |
| `type` | `epic`, `task` or `subtask`; `task` when the cell is empty or there is no column. |
| `parent` | The `key` cell of another row of the file, else the key of an existing task of the project. Empty: directly under the project. |
| `status` | The name of a status of the project's workflow. Empty: the workflow's initial status. |
| `priority` | `low`, `medium`, `high` or `urgent`, in any case. Empty: no priority. |
| `assignees` | Names of people, separated by `;`. An email or ID works too. |
| `start`, `due` | A date `YYYY-MM-DD`. No other format is read. |
| a custom field enabled for the project, by its name | See below. |
| `description` | Markdown, as it is. |
| `created_at`, `updated_at` | Ignored: the import does not set them. |

A custom value is read by the field's type: `text` and `url` as they are; `number` with a decimal
point (`2.5`, not `2,5`); `date` as `YYYY-MM-DD`; `single_select` as the name of an option;
`multi_select` as names of options separated by `;`; `person` as the name of a person;
`checkbox` as `true` or `false`, in any case. An empty cell is no value.

Dependencies and attachments do not come over: the export has no column for them.

A file of another tool is read with `--map "<column>=<target>"`, repeated for several columns. A
target is one of the names above (but not `created_at` or `updated_at`) or a field of the project
by name or ID; `field:<name>` means the field when it is named like one of those columns. The text
is split at its last `=`. A column that `--map` reads takes its target from a column that is named
so.

### Leaving a column out

`--map "<column>="`, with no target, leaves a column out: none of its values is read, so none is a
problem, and the plan lists the column as `ignored`. It is for a column whose name the import knows
and whose values should not come over, such as a `status` the project's workflow does not have; the
tasks then get what they get without the column. A column the import does not know needs no
mapping.

- An ignored column claims no target: another column that is named so, or that `--map` names, is
  still read as it.
- Ignoring the title column without reading another as `title` is a problem: every task needs a
  title. So is leaving out a column that holds a required custom field.
- Without the `key` column no row is named, so a `parent` cell can only name a task of the project.
- The rules of `--map` hold: a column the file does not have, a name two columns share and a column
  mapped twice are problems.
- `--map` names a column by its name only. An export of a project with a field named like a fixed
  column has two columns of one name, and `--map` reaches neither: remove one from the file, or
  rename the field. The core also takes a column by its place in the header (`map_at`, with places
  counted from 0 as in `columns`); the CLI has no spelling for that.
- The limits of [the file](#the-file) count an ignored column like any other.
- A header laid out like the export is still read by position, whichever of its columns are left
  out.

### What is a problem

- A value that does not resolve: a status, person or option that the project does not have, that is
  deleted, or whose name two of them bear. When a live and a deleted one share a name, the live one
  is taken.
- A `priority` that is none of `low`, `medium`, `high` and `urgent`.
- A name that holds a `;`, also a deleted one's, in `assignees` or a `multi_select` cell: it
  cannot be told apart from two names. A cell with several values reports its first problem.
- A parent that is neither a key of the file nor of a task of the project, a key two rows have and
  a third one names, a cycle, and a place the hierarchy does not allow (a subtask goes under a
  task).
- What any new task is refused for: an empty title or one over 500 characters, a due date before
  the start date, a required field without a value, a text over 10,000 characters, a URL that is not
  `http` or `https`.
- Two columns that are read as the same thing, and no column for the title.
- A row with another number of cells than the header.

A field can have the name of another column. A header that begins with the export's first nine
columns and ends with its last three is read by position, as the export writes it, so the columns
between are fields. So is one that begins with those nine without `priority`, as exports were
written before there was that column; its tasks get no priority. In any other file such a name
means the fixed column; use `field:` in `--map` for the field.

### The file

- UTF-8, with or without a byte order mark. In Excel, save as "CSV UTF-8".
- Cells separated by `,` or `;`: `;` when the header line has more of them than of `,` outside
  quotes, else `,`. `--delimiter ","` or `--delimiter ";"` says which.
- Quoted as RFC 4180 has it, with LF or CRLF line ends. A quoted cell that is not closed, or that
  has text after its closing quote, refuses the file.
- The `'` that the export writes before a cell a spreadsheet would run as a formula is taken off
  again ([the rule](export-format.md#cells-that-would-run-as-formulas)). Another apostrophe stays.
- Rows without any text are skipped. Row numbers count the header as row 1 and a row with line
  breaks inside quotes as one row; empty lines are not counted.
- At most 5,000 rows, 200 columns and 32 MiB; split a larger file. The header line is at most
  64 KiB and a column name at most 200 characters.

Parents are created before the tasks under them, and tasks under one parent keep the order of their
rows. If the workspace changes between the check and the write (the app or another agent wrote
meanwhile), nothing is imported and the error has the kind `conflict`: run the command again.

With `--json`, `--dry-run` prints the plan (`project`, `delimiter`, `columns`, `ignored_columns`,
`rows`, `problems`; the `fields` of a row list each custom value with its `field` ID, `name` and
`value`). A row's `priority` is `low`, `medium`, `high`, `urgent` or `null`, and in the text output
the line of a row with a priority says `priority <level>`. `columns` lists every
column of the file in the order of the header, each with:

| Key | Value |
|-----|-------|
| `column` | The name in the header. |
| `kind` | `fixed` (read as a column of the table above), `field` (read as a custom field), `ignored` (left out by `--map`) or `unmapped` (not read: a name the import does not read, a target another column has, or a problem of the column). |
| `target` | The column of the table above, or the name of the field; `null` when the column is not read. |
| `field` | The ID of the field for `field`, which tells it from a column of the same name; else `null`. |

Each entry of `problems` has its `row`, `column` (`null` for a problem of the row as a whole) and
`reason`, which says what is wrong. Four problems also have a `fault`, and their line in the text
output, and so in the `message` of a refused import, adds what it means for `--map`:

| `fault` | What is wrong |
|---------|---------------|
| `no_title` | No column is read as the title. |
| `title_ignored` | A column named `title` is left out and no other is read as the title. |
| `ambiguous_field` | A `--map` target is the name of more than one field; `field:<ID>` says which. |
| `ambiguous_column` | A `--map` column is the name of more than one column. |

`ignored_columns` names the `unmapped` columns; those left out by `--map` are not among them. An
import prints `changed`, `project`, `items` (each with its `row`, `id` and
`key`), `ignored_columns` and `version`, and a refused import is an error of the kind `validation`
that also holds `problems` and `ignored_columns`.

## Attachments

```bash
keel task attach GRD-1 ./plan.pdf                  # at most 100 MiB
keel task attachments GRD-1
keel task attachment GRD-1 plan.pdf -o ./copy.pdf
keel task detach GRD-1 plan.pdf
```

`attach` copies the file into the workspace folder and attaches the copy under the file's name, so
the original can be moved or deleted afterwards. A task holds one content once: attaching the same
bytes again, under any name, changes nothing. `attachments` lists name, size, media type (read from
the extension) and SHA-256; `attachment` and `detach` take the name, ignoring case, or the SHA-256,
which is needed when two attachments of a task have one name. `attachment` replaces a file that is
at `-o`, and refuses a `-o` inside the workspace folder as an [export](#export) does. An attachment
whose content the workspace does not hold (a workspace restored from a
backup of the document only) is listed as `(content missing)` (`"stored": false` with `--json`),
and writing it out fails with `not_found`; attaching the original file again puts the content back.

`detach` takes the reference off the task. The content stays in the workspace and nothing removes
it, so it is in every backup that holds the attachments (a backup of the document only holds none);
history shows both changes. A deleted task takes no attachment.

`keel exec` runs `add_attachment` and `remove_attachment` too, but only for content the workspace
already holds, and it does not put a file there.

## Backup

`keel workspace backup <file>` writes the whole workspace, with its history and its attachments,
to one file, by convention named `*.keelbackup`. It is a zip archive (rename a copy to `.zip` to
look inside it); [ADR-0014](adr/0014-persistence-on-disk.md) describes what it holds. The server
has a tool for it, which takes no destination
([below](#saving-from-a-running-keel-mcp)).

```bash
keel workspace backup garden.keelbackup
```

A file that exists is not replaced without `--force`, and a destination inside the workspace folder
is refused. The command prints where the backup is, how many files it holds and its size; with
`--json` it prints the report, which lists every file with its size and SHA-256. It warns about an
attachment whose content does not match its name, and about a log it could not read in full, whose
unread changes the backup therefore may lack (`mismatched_attachments` and `left_out` in the
report); the exit code is 0 then, because the backup was written.

The backup itself changes nothing in the workspace, and it works on a read-only one. Opening the
workspace for it is the same open as for any read: it migrates a document of an older version and
repairs what a merge left.

Keel also writes a backup on its own. Before an open (by the app, `keel` or `keel-mcp`) migrates a
workspace to a newer version, it saves the document as it was, without attachments, to
`backups/<workspace id>/pre-schema-v<version>-<time>.keelbackup` in the data folder, and Keel
never removes it. If that file cannot be written, nothing is migrated and the open fails with the
reason.

### Saving from a running `keel-mcp`

The tool `back_up_workspace` backs up the workspace as the server holds it, to
`backups/<workspace id>/mcp-<time>.keelbackup` in the data folder (`<time>` in milliseconds since
1970). It takes no argument and replaces no file. The answer has the `path`, the `size`, the number
of `files`, and what `keel workspace backup --json` warns about (`mismatched_attachments`,
`left_out`). Keel never removes these files.

It matters when the workspace folder stops giving back what the server has read, for example
because its snapshot was removed or damaged from outside. The server then holds the document in
memory only, read-only, and every answer carries a note that says so. The call that finds the loss
fails, unless it is `back_up_workspace` itself. `keel workspace backup` opens the folder anew and
cannot save that document, so a server that ends without this call loses what only it held. Ask
Claude to back the workspace up, then close the Claude Code sessions that use `keel-mcp` and the
app, and [restore](#restore) the file:

```bash
keel workspace restore "<path of the answer>" --set-aside-existing
```

A server that was registered with a `KEEL_DATA_DIR` of its own needs the same one here.

The attachments and `workspace.json` are read from the folder. With `workspace.json` gone the tool
fails and the server goes on holding the document: put the file back and call it again. A workspace
that was opened from an older snapshot because the newest one is damaged is not backed up, by this
tool or by `keel`: restore an earlier backup.

## Restore

`keel workspace restore <file>` makes a workspace in the data folder from a backup file, on this
machine or another one. It is the same workspace: it keeps its ID, its history and the attachments
the backup holds. The server has no tool for it, and it takes no `--workspace` and no identity: it
is not a change inside a workspace, so the history does not record it.

```bash
keel workspace restore garden.keelbackup
```

The whole file is checked before anything is written. A file that is cut off, has a checksum that
does not match, or has a newer backup format than this `keel` reads is refused. A backup of a
workspace that a newer Keel wrote restores and opens read-only. The command prints where the
workspace is; with `--json` it prints the report.

**When the workspace is there already**, the restore is refused and names it. To replace it, close
the app and every other program that has it open, and run:

```bash
keel workspace restore garden.keelbackup --set-aside-existing
```

The old folder is moved to `replaced/<workspace id>-<time>/` in the data folder, with everything in
it. Keel never deletes it; remove it yourself once you no longer need it. If a program still has the
workspace open, the restore is refused and nothing is moved. A restore does not merge: what was
changed after the backup was made is only in the folder that was set aside.

**When the newest snapshot of a workspace is damaged, or belongs to another workspace**, `keel`
and `keel-mcp` read it from the older one, read-only, and say so in a note; the listings mark it
with the same reason. The app shows such a workspace read-only too, unless
the older snapshot holds no person (it is the one the creation of the workspace wrote): then the
app does not open it, and its start fails with the reason. Restore a backup with
`--set-aside-existing`, as above, or with "Restore from a backup…" in the app, which its start
screen offers as well.

**A backup of the document only**, such as the one Keel writes before a migration, restores without
attachment files, and the command says so. Those of a folder that was set aside stay there, in its
`attachments/`. To go back to an older version of Keel after a migration, restore that backup with
`--set-aside-existing` using the newer `keel`, and then open the workspace only with the older
Keel: a newer one migrates it again.

**If a restore fails**, it removes what it wrote and moves back what it had set aside. A folder
named `<workspace id>-restored` with only `workspace.lock` in it may stay in `workspaces/`: it is
not a workspace, and the next restore uses it. When the message says the workspace is restored but
not flushed, it is in place. **If it is stopped halfway** (the machine was switched off), run it
again: what it left is not a workspace, and the next restore clears it. If you start the app first
and there is no other workspace, it creates "My workspace" in that place, with an ID of its own,
and the restore still works next to it. If `keel workspace list` does not show your workspace and a
folder for it is in `replaced/`, you can instead close Keel and move that folder back into
`workspaces/`.

## `keel query` and `keel exec`

`keel query` runs one core `Query` and `keel exec` one core `Command`, each given as JSON, and
prints the core's answer as one JSON value. Together they reach everything the core can do. The
JSON is one object: `type` names the query or command in snake_case and the other keys are that
variant's fields. Entities are named by ID here; nothing is looked up by name. A key the variant
does not have, a repeated key, a value of the wrong type and text after the object are refused
before anything runs, with the list of valid names. `keel exec --list` prints the names of all
commands and opens no workspace; `cargo doc -p keel-core --open` shows what each variant takes
(`Query` in `crates/keel-core/src/query.rs`, `Command` in `crates/keel-core/src/commands/mod.rs`).

Read the workflows of a workspace, as JSON:

```bash
keel query '{"type": "list_workflows", "include_deleted": false}'
```

Create a project through a command. The answer holds the version, what was created and changed,
and the `inverse` command that undoes it:

```bash
keel exec '{"type": "create_project", "name": "Kitchen", "key_prefix": "KIT", "workflow": null}'
```

`exec` runs as the agent, with the client `cli`, in one commit (a `batch` is one commit of all its
commands or none). A query is refused by `exec` and a command by `query`.

**In Windows PowerShell 5.1 the quotes inside a JSON argument are lost** (`keel query` with the
argument above fails with `key must be a string`), and text piped into a program loses the
characters outside ASCII (`Gärten` arrives as `G?rten`, with exit code 0). Give the JSON in a file
with `--file`:

```powershell
Set-Content -Encoding utf8 query.json '{"type": "list_workflows", "include_deleted": false}'
keel query --file query.json
```

`Set-Content -Encoding utf8` writes a byte order mark, which `keel query` and `keel exec` ignore.
`>` writes UTF-16, which they refuse (exit code 2). Text without non-ASCII characters can also be
piped: `'{"type": "list_workflows"}' | keel query -`. A description file for `task describe
--file` or `task create --description-file` is read as it is: a byte order mark or the line breaks
`Set-Content` adds become part of the text. Write such a file without a mark:

```powershell
[System.IO.File]::WriteAllText("$PWD\description.md", "Gärten`n- tomatoes", (New-Object System.Text.UTF8Encoding($false)))
keel task describe GRD-2 --file description.md
```

Git Bash does not have this problem: single quotes keep the JSON as it is.

A text argument that looks like an option (`--name=…`, or one word that starts with a dash) is
refused with exit code 2, so that a missing value is not taken for the text. A Markdown list
(`- one`) is accepted; for anything else, give the text in a file.

## Exit codes and errors

| Code | Meaning |
|------|---------|
| 0 | Success, also for a command that changed nothing (`No change: …`) |
| 1 | A refusal or a failure: an unknown or ambiguous name, a workspace that cannot be opened, a command the core refuses, JSON that is not a query or a command, output that cannot be written |
| 2 | Wrong usage: an unknown command or option, an invalid value, options that contradict each other, a file or standard input that cannot be read |

Without `--json` an error is one `keel: <message>` line (or several) on standard error. With
`--json`, standard error holds one object, `{"kind": "...", "message": "..."}`. The kinds are the
core's (`validation`, `not_found`, `read_only`, `conflict`, `storage`, `recovered`,
`outcome_unknown`), `usage` for exit code 2 and `output`. The last two kinds are the write failures
the server's list above describes: `recovered` carries `"changed": true` and the command was
written, `outcome_unknown` says to read the workspace before running the command again; the text
of each says so. An unknown or ambiguous name lists the candidates, with their IDs. A note that is
not an error (a workspace of a newer Keel, one an older Keel had open when it was to be
upgraded, or one whose newest snapshot is damaged or of another workspace, opened read-only; a
repair the open made)
comes first, as
`keel: note: …` or, with `--json`, a `{"kind": "note", …}` object per line; with `--json` the error,
if there is one, is the last line and its kind is never `note`.

A name that a live and a deleted project (or person) share is refused as ambiguous, with the IDs of
both, only where deleted ones are candidates too: the project that `project rename`, `project
delete` and `project restore` (and their tools) act on, the people of `task assign --remove` and
`set_assignees`, and every read with `--deleted` or `include_deleted`. Give the ID there. Elsewhere
the live one is taken: `project show Dup` and `task list --project Dup` answer for the live project
`Dup`. `keel task create` with a description is two commits, the task and then its
description. When the second fails, the task exists, and the error names its key, with exit code 1
and, in the JSON error, `created` (its `key` and `id`) next to the core's `kind`. What it says of
the description follows the failure: it is missing (any kind but the next two, such as `storage`,
with `"missing": "description"`: set it with `keel task describe`); it was written all the same
(kind `recovered`, with `"changed": true` and no `missing`: do not set it again); or it is not
known whether it was written (kind `outcome_unknown`, no `missing`: read the task, and set the
description only if it has none).

The MCP server reports the same way: a refusal of the core is a tool error whose structured
content holds `kind` and `message`, a call whose arguments cannot be read is a tool error of kind
`usage`, and the server goes on. Only a tool name that does not exist is a protocol error.

## What history shows

```bash
keel history GRD-1                # one task or project, newest first
keel history --since 2026-12-01   # the whole workspace; a date starts at 00:00 UTC
```

An entry has the time in UTC, the author with kind and client, the command, the entity (its key and
title) and, for each field it changed, the old and the new value:

```text
2026-12-17 13:43:15Z  Claude via CLI (agent, cli)  set_status  node GRD-1 Plan the garden beds
    status_id: "01a2843d-eeb0-7471-8483-11391ad22af3" -> "01a2843d-eeb0-7471-8483-113acb2c51ed"
```

Everything an agent does is there under its name, and what you do in the app is under yours
(`Me (human, app)`). The creation of the agent's person is an entry of its own, authored by the
new person. Creating a task also adds an entry for its project, whose item counter changed.
The app shows the same entries in its Activity page and in the history of an item, but leaves out
the project's item counter: the entry that holds nothing else, and that line in any other entry.
`keel history`, `get_history` and `get_activity` keep it. `--json` gives the entries as objects
(`time`, `author`, `client`, `command`, `entity`, `changes`); the MCP server has `get_history` for
an entity and `get_activity` for the workspace.

## Soft deletes and restoring

Deletes are soft. `delete_project`, `delete_task`, `keel project delete` and
`keel task delete` are soft deletes: the item and everything below it get a mark, disappear from
lists and from names, and stay in the document and in history.

- A delete says how to undo it. `keel` prints the command with the workspace and the entity by
  ID, because the folder's other workspaces can hold the same keys and a key can change:
  `Restore it with: keel --workspace <workspace ID> task restore <task ID>` (a workspace without
  a readable ID is left out of the line). The server answers with a `restore` member, the tool
  and its arguments.
- `remove_dependency` and `keel task undepend` are soft deletes too: the dependency stays in the
  document and in history. To bring it back, add it again (`add_dependency`, `keel task depend`),
  which writes a new one. The answer says how only when the removal can be undone that way: the
  server's `restore` member is the `add_dependency` call, and `keel` prints `Restore it with:
  keel --workspace <workspace ID> task depend <task ID> --on <predecessor ID>`. While one of the
  two tasks is deleted the core would refuse to add the dependency again, and the answer names no
  restore. A dependency is hidden, not removed, while one of its tasks is deleted.
- `keel task detach` takes an [attachment](#attachments) off a task and keeps its content.
- Deleted projects and tasks are listed with `--deleted` (`include_deleted` in the tools) and are
  marked as deleted. The app shows them in its trash.
- A restore brings back what the delete took, as it was, including what was below it. Deleting an
  item that is already deleted, or restoring one that is not, is refused.
- The answer of `keel exec` holds the `inverse` command that undoes it. Some commands have none;
  the docs of `Command` in `keel-core` say which.

## A deleted agent identity

An agent's person can be deleted, for example in the people settings of the app or with the
`delete_person` command. A deleted person refuses every command of its identity (exit code 1 for
`keel`, a tool error for the server; the message names the person and says to restore it) until it
is restored. Reading still works, and another agent name still writes.

```bash
keel person list --deleted                  # shows the ID of "Claude via CLI (deleted)"
keel --agent "Claude Admin" exec '{"type": "restore_person", "id": "<person id>"}'
```

The restore has to run as another identity, as here, or in the app's people settings. Restoring a
person that is not deleted is refused.

## The app and agents at the same time

The app, `keel` and `keel-mcp` are separate processes that open the workspace folder at the same
time and share nothing but its files. The running app takes in what another process wrote within
a moment (it looks every 100 ms), and the server looks before every call. Two things to know:

- While the app and a server both have the workspace open, none of them compacts the update log,
  so it grows until one of them is alone. Nothing is lost. A program that is read-only because of
  the workspace's version (held back by an older Keel, or a workspace a newer Keel wrote) does not
  count: it lets go of the workspace lock between calls, so it keeps neither a compaction nor a
  later migration waiting.
- Ctrl+Z in the app puts back the value that was there before your own change, also when an agent
  changed the same thing since.

Opening a workspace can fail because of another program:

- **The workspace needs a migration and another process holds on to it.** The first open by a newer
  Keel migrates the document, which needs the workspace to itself. An older Keel that is writing it
  is recognised, and the open is then read-only. While another process keeps the workspace open
  without being recognised like that (an older Keel that is still opening it, or a Keel that opened
  it from an older snapshot, for example), the open fails, changes nothing and says that `another
  process has the workspace open, so it cannot be migrated`. Close that process, or wait for it to
  end, and open the workspace again: run the command again, or restart the server or the app.
- **Another process has the workspace to itself,** to compact, migrate or restore it. An open waits
  up to 2 s for it and then fails, saying so. Wait for it to finish and try again.
