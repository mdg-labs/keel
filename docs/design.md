# Keel design guide

How Keel looks and behaves on screen. It binds every surface of the desktop app, existing and new.
A UI change that cannot follow it says so in its item and names the deviation; the guide is then
changed first, not worked around.

Keel is built on coss ui (Base UI) with Tailwind v4 (ADR-0009). This guide does not replace the
coss rules in `.claude/skills/coss/`; it says how Keel uses those primitives. Kaneo
(ADR-0011) was an inspiration for the principles below, not a template: Keel's layouts, marks and
colours are its own.

## 1. Character

Keel is a tool people keep open all day and drive from the keyboard. Its look follows from that.

1. **Calm.** Neutral surfaces, one brand colour, colour elsewhere only where it means something.
   Nothing decorates.
2. **Dense, not cramped.** Small type and compact controls so a list or a board shows real work;
   space is spent on separating groups, not on padding every element.
3. **Content first.** The work fills the pane. Chrome is thin bars and quiet controls that step
   back until they are needed.
4. **Legible at a glance.** Status, priority and people are small fixed marks in fixed places, so the
   eye learns where to look.
5. **Keyboard-visible.** Focus is always visible, shortcuts are shown where the action is, and
   nothing is reachable by mouse only.
6. **The same everywhere.** A row is a row in the list, in search and in the trash: the same
   height, hairline and states, with the slots each place needs. A new surface
   is assembled from the patterns in section 6, not drawn afresh.

## 2. Colour

All colour comes from CSS variables in `apps/desktop/src/styles/globals.css`, each defined for
light (`:root`) and dark (`.dark`). Feature code uses the Tailwind classes generated from them and
never a hex value, a Tailwind palette colour (`bg-blue-500`) or an opacity it invents.

### 2.1 Brand colour

coss already uses the name `accent` for the neutral hover surface, so Keel's own colour is called
**brand**.

| Token | Use |
|-------|-----|
| `--brand` | Filled things: primary buttons, the selected navigation marker, checked controls, progress |
| `--brand-foreground` | Text and icons on `--brand` |
| `--brand-text` | Text and icons in the brand colour on a surface: links, an active toolbar control |
| `--brand-subtle` | Background of a selected row or card, the active navigation item |
| `--brand-ring` | Focus rings |

`--primary`, `--primary-foreground`, `--ring`, `--sidebar-primary`, `--sidebar-primary-foreground`
and `--sidebar-ring` are set from these, so coss primitives follow the brand without per-component overrides.

The default brand is **Keel teal, the colour of the logo: `#14b8a6`** (`assets/keel-logo-transparent.svg`;
Tailwind's `teal-500`). The logo's other two colours are the neutrals the app already uses,
`#262626` and `#fafafa`. The Keel mark's teal is fixed: it is `--logo-teal` (`#14b8a6`) in light and in
dark and does not follow the brand colour the user picks.

- `--brand` is `#14b8a6` in light and in dark, so a primary button is the logo's colour.
- `--brand-foreground` is the logo's dark neutral, `#262626`, in both themes, as on the app icon:
  white text on this teal does not have enough contrast.
- `--brand-text` is a darker teal in light (`teal-700`) and a lighter one in dark (`teal-400`),
  because the logo teal itself is too light for text on a white surface.
- `--brand-subtle` is a mix of `--brand` with `--background`: 12% brand in light, 16% in dark.
- `--brand-ring` has to reach 3:1 on every surface (section 8), which a mix with the surface does
  not: the logo teal is 2.5:1 on white. In light it is `--brand` darkened with 20% black; in dark
  it is `--brand` itself. Graphite sets a neutral instead (`neutral-500` in light, `neutral-400`
  in dark), because its `--brand` is a near-black or near-white.

The user can choose another brand colour from a fixed palette: Keel teal (default), Graphite
(neutral, the look before this guide), Blue, Indigo, Violet, Rose, Amber, Green. A palette entry is
one set of the five tokens for light and one for dark. Every entry meets the contrast rules of
section 8; a colour that cannot is not in the palette. The choice is a device preference, like the
theme, and applies to the whole app.

A project is not a theme. A project's own colour and icon (when it has them) are an identity mark
shown next to its name, never a recolouring of the interface.

### 2.2 Surfaces

Four levels, used consistently:

| Token | Use |
|-------|-----|
| `--surface-canvas` | The window behind everything: the sidebar and the board's background |
| `--background` | The content pane |
| `--surface-sunken` | Recessed areas inside the pane: board lanes, group headers, code |
| `--card` / `--popover` | Raised things: board cards, menus, dialogs, toasts |

Borders are `--border` (hairline, 1 px). Shadows are only on raised things and stay faint
(`shadow-xs/5` for cards, `shadow-lg/5` for popups). A surface never gets both a strong border and a
shadow.

### 2.3 Meaning

| Colour | Tokens | Means |
|--------|--------|-------|
| Red | `--destructive`, `--overdue` | Destructive actions, refusals, overdue dates |
| Amber | `--warning` | Warnings, markers that need attention (duplicate, missing category, misplaced, incomplete), read-only |
| Green | `--success` | Success confirmations, the done category |
| Blue | `--info` | Neutral information |
| Priority | `--priority-urgent`, `--priority-high`, `--priority-medium`, `--priority-low` | Only inside the priority mark |

A status's own colour (user data) appears only in its status mark, never as a background or text
colour. No meaning is carried by colour alone: priority also has a shape per level, status a shape
per category, and errors have text.

### 2.4 Marks and chips

| Token | Use |
|-------|-----|
| `--chip-border`, `--chip-foreground`, `--chip-icon` | The chip (section 5.3) |
| `--avatar`, `--avatar-foreground`, `--avatar-border` | Initials avatars |
| `--card-border`, `--card-border-hover` | Board cards |
| `--lane` | Board lanes (an alias of `--surface-sunken` that can diverge) |

## 3. Type

Inter for text, Geist Mono for item keys and code (ADR-0009). Numbers that change or line up
(counts, dates in columns) use tabular figures.

| Role | Size / line | Weight | Where |
|------|-------------|--------|-------|
| Meta | 11 px / 16 | 400, mono for keys | Item keys, timestamps in dense rows, keyboard hints |
| Small | 12 px / 16 | 400 or 500 | Chips, counts, property labels, table headers, help text |
| **UI (default)** | **13 px / 20** | 400, 500 for names | Rows, cards, menus, toolbars, sidebar, property values |
| Body | 14 px / 22 | 400 | Forms, dialogs, settings descriptions, the description editor |
| Title | 15 px / 20 | 600 | The name in a header bar, dialog titles, settings section titles |
| Item title | 20 px / 28 | 600 | The title of the open item in the detail panel |

There is no page-level `h1` larger than Title: a page is named in its header bar. Text is sentence
case everywhere, including buttons and menu items. Muted text is `--muted-foreground`; nothing is
lighter than that.

## 4. Space and size

A 4 px grid. The sizes that recur:

| Thing | Size |
|-------|------|
| Header bar | 44 px high, `border-b` |
| Toolbar | 40 px high, `border-b` |
| Row (list, search, trash, sidebar item, menu item) | **32 px** high; 36 px where a row holds editors (list); a search row with an excerpt line is as tall as its two lines need |
| Compact control (toolbar buttons, chips' parents, segmented control) | 28 px high |
| Default control (forms, dialogs) | 32 px high |
| Chip | 22 px high |
| Icon | 14 px in rows, cards, chips and toolbars; 16 px in the sidebar and in empty states' buttons |
| Avatar | 20 px in rows, cards and chips, those of the detail panel included; no surface uses the 24 px large size |
| Card padding | 12 px; gap between cards 6 px; gap between lanes 12 px |
| Pane padding | 0 for lists and boards (they run edge to edge); 32 px for reading pages (settings) |
| Radius | 6 px controls and chips, 8 px cards and inputs, 10 px popups and dialogs, 12 px lanes |

Reading pages (settings, long forms) keep their text column to 720 px. Lists and boards use the
whole pane and scroll inside it; no view sets a fixed pixel height on itself.

## 5. Marks

Small fixed-size elements that mean the same thing everywhere. They live in one place
(`apps/desktop/src/components/marks/`) and features never draw their own.

1. **Status mark.** A 14 px ring in the status's colour whose fill shows the category: empty for
   to do, half for in progress, full with a check for done. Shown before a status name, alone on
   cards and in group headers.
2. **Priority mark.** Four short bars; none, one, two, three or all four are filled, in the
   priority's colour; urgent is filled and uses `--priority-urgent`. "No priority" is four empty
   bars in the muted colour. 14 px.
3. **Chip.** 22 px, hairline border, 12 px text, optional 12 px icon. For secondary facts on a row
   or card: due date, a custom field value, a count. A chip that can be edited is a button with the
   same look. An overdue date chip uses `--overdue` for its text and icon.
4. **Item key.** Mono, Meta size, muted, never wraps.
5. **Kind icon.** One icon each for epic, task and subtask, muted, 14 px. There is no "kind" badge.
6. **Avatar.** Initials on `--avatar`, 1 px `--avatar-border`. More than three people collapse into
   "+n". Nobody assigned shows a dashed empty avatar.
7. **Count.** Small, muted, tabular, directly after the name it counts.
8. **Shortcut hint.** The coss `Kbd`, muted, Meta size.

Badges (`Badge`) are for states of a thing that are not one of the marks above: "read-only",
"deleted", "current", "agent". They are small and outlined; a row never has more than one.

The markers that need attention (misplaced, incomplete) are one badge. An item with one marker
shows that marker's name; an item with both shows a single badge that names both ("Misplaced,
incomplete"), in list rows, board cards and the detail panel's header alike. The badge's tooltip
says what each marker means, and the detail panel carries one alert for each marker with its fix,
so nothing is hidden by there being one badge.

The markers on settings entities (duplicate prefix, duplicate name, missing category) are not part
of that badge; each is its own warning `Badge`. A workflow without a live `todo` or `done` status
has the badge "No To do status", "No Done status" or "No To do or Done status" on its row in the
workflow list, and on its page an alert above the statuses that says what follows (a new item has
no status to start in unless one is chosen; no status marks an item as finished), how to fix it
(add a status of the category, or change the category of an existing one), and a button that opens
"Add status" with the missing category chosen (the first, when both are missing). Badge and alert
go away when the core stops reporting the marker.

## 6. Patterns

### 6.1 Frame

- The sidebar sits on `--surface-canvas`, 240 px wide, collapsible. The content pane is
  `--background` with a hairline on its left.
- Every route renders a **header bar**: the sidebar toggle, then where you are (workspace, then
  project or page, as a breadcrumb whose last part is the Title), then page-level actions on the
  right.
- A view with controls renders a **toolbar** under it: view switch on the left, count, then
  filter, sort, group, and the primary action on the right.
- Banners that concern the whole workspace (read-only, synced folder) are one-line strips under the
  header bar, full width, tinted with the colour of their meaning, with at most one action.

### 6.2 Sidebar

Workspace switcher at the top; under it the **command palette button**: a full-width outline button,
28 px high, with a 16 px command icon and the label "Command palette" in UI size, muted, and its shortcut
hint (Ctrl and K, two hints, section 5.8) at the right edge; it opens the palette (6.10). Then
Search, Activity; then Projects as a collapsible group with an add button in its label; then Views as
a collapsible group; then Trash; Settings, the theme switch, the brand colour picker and the version
at the foot. Items are 32 px rows: icon, name, optional count or mark on the right. The Views group
lists the saved views of the workspace, then those of each project, each scope under a Small, muted
label (the workspace, or the project's name); a view is a row with a bookmark icon, its name and a
"…" menu, and the group reads "No saved views yet" when there are none. The current item has `--brand-subtle` behind it and
a 2 px `--brand` marker at its left edge. Row actions ("…") appear on hover and on keyboard focus.
The Keel mark, 20 px, sits before the workspace switcher.

### 6.3 Row

The pattern for an item in a list:

`[priority mark] [key] [kind icon] title ………… [chips] [status mark + name] [due chip] [avatars]`

- Fixed-width slots for marks and for the right-hand cluster, so columns line up without a table
  grid being drawn. The title takes the rest and truncates.
- Hover: `--accent` background. Selected (its panel is open): `--brand-subtle`. Keyboard focus: an
  inset 2 px `--brand-ring`. The three are distinguishable from each other.
- Rows are separated by a hairline, not by gaps.
- A list's rows take the keyboard as one: the title of a row is its focus target for the row's
  keys, and only one title at a time is a tab stop (the one that had the focus last). The cell
  controls and the drag handle of every row stay tab stops, so Tab goes on through them. The
  arrows or `J` and `K` move between rows, Home and End go to the first and the last, PageUp and
  PageDown move by a page, Enter opens the panel, and `S`, `P`, `A` and `D` open the editor of the
  row's status, priority, assignees and due date, Delete asks to delete it. Esc closes the panel
  and the focus is on its row again. The keys are for a focused row, not for a field or an
  editor, and a list that is loading, empty or failed has no row for them.
- A search result is the same row with slots of its own, because a search spans projects and a
  list does not:
  `[status mark] [key] [kind icon] title ………… [project]`. The status mark comes first, and there
  are no chips, due date or avatars. The right-hand slot is the name of the project, in Small,
  muted, which truncates; a search limited to one project leaves it out. Height, hairline, hover,
  selected and focus are the row's own, as above.
- An item in the trash is the same row with slots of its own, because the trash needs who deleted
  the item, when, and the way back, which a list row has no slot for:
  `[key] [kind icon] title ………… [project] [deleted by, when] [Restore]`. There is no priority
  mark, chip, status mark, due date or avatar. The project and the deletion line are in Small,
  muted, and truncate; Restore is a small ghost button, and the right-hand slot is empty for an
  item that is hidden only because an item above it was deleted. That row carries a second line,
  under its title, that names the item above as a link to it and says that restoring that item
  restores this one; the row grows to hold both lines and keeps its hairline. Height, hairline,
  hover, selected and focus are the row's own, as above.
- A search result whose match is in the description carries a second line under its title: an
  excerpt of the description in Small, muted, on one line that truncates. The matched words are
  marked, with `--brand-subtle` behind them and the text colour unchanged (on a selected row, whose
  own background is `--brand-subtle`, they are underlined in `--brand-ring` as well), and `…` stands
  at the side where the excerpt is cut out of a longer description. Matches in the title are marked
  the same way. A result that matched in its title alone stays one 32 px line; one with an excerpt
  grows to hold both lines and keeps its hairline.
- A group header is a 32 px row on `--surface-sunken`: collapse arrow, the group's mark, name,
  count, and an add button at the right.
- A list keeps a 28 px header line of column names in Small, muted; a sortable name is a button and
  shows its direction.
- "Add item" is a row in the same pattern (a plus icon and placeholder text), not an input with a
  button.
- The list view adds a start date before the due date.

A `Table` is used only for data that is a real grid (the transition matrix). Lists of items,
people, fields, workflows and deleted things are rows.

### 6.4 Card and lane

- A lane is `--lane` with a 12 px radius and fills the pane's height; its header is 32 px: status
  mark, name, count, add button. An empty lane is just the lane; it does not say "No items".
- A card is `--card`, hairline `--card-border`, 8 px radius, 12 px padding: first line key and
  avatars, then the title (UI size, weight 500, up to three lines), then one line of marks and
  chips. The line ends with the item's marker badge (section 5), inside the card, and wraps below
  the chips only when the lane is too narrow for both. Hover changes the border to
  `--card-border-hover`; focus is the brand ring; a card of a done status is dimmed.
- While dragged, a card lifts (larger shadow, 2 degree tilt, its marker badge kept) and its place
  stays visible as a dashed outline. A lane that cannot take it is dimmed.
- A board's cards take the keyboard: the title of a card is its focus target for the card's keys.
  Unlike the list, no card is a tab stop of its own kind: Tab goes through every card title and
  control in page order. The arrows or `H`, `J`, `K` and `L` move between the cards of a lane, and
  across to the card at the same place in the next lane that has cards (its last card when the lane
  is shorter), so an empty lane is passed through; Enter opens the panel. Alt with Up or Down moves
  the card in its lane, Alt with Left or Right into the lane beside it, placed last there. A move
  that sends nothing says why: the workflow does not allow it, there is no lane that way, the card
  is already first or last, or the workspace is read-only. A move that is made, and the core's
  message when it refuses one, are announced as well, all in a live region, and the card has the
  focus again where it is drawn. The keys are for a focused card, not for a field or an editor, and
  `G` then `L` still goes to the list. A lane that is loading has no card for the keys.

### 6.5 Detail panel

- A side panel 720 px wide, and the whole window when that is narrower, in **one column** at every
  window width: there is no properties rail.
- The view behind the panel stays readable: its backdrop dims it with 32% black and does not blur
  it. Other drawers and dialogs keep their own backdrop.
- Its header bar: the path to the item as a breadcrumb (the project, the items above, then the key),
  then actions and close. Each crumb opens what it names, and the key copies on click; the key never
  wraps or truncates.
- The actions are, from the left, the item actions menu ("…") and **"Open as page"**, a ghost icon
  button with a full-screen icon that opens the item's page (6.13); close is after them. The
  button's tooltip shows its shortcut, Alt and Enter, which works while the focus is in the panel,
  also in one of its fields, and not while a menu, a list or a dialog above the panel is open. What
  was typed in the field that had the focus is sent, as when the panel is closed.
- A path too long for the bar keeps the project and the direct parent and collapses the crumbs
  between them into one "…" crumb whose menu lists them. What still does not fit truncates, and is
  full in its tooltip.
- **The breadcrumb is where the parent is shown and changed**; the content has no parent field.
  - A chevron next to the direct parent's crumb opens a menu: "Change parent…", which opens the
    parent picker in a popover at the breadcrumb, and for an item under another item "Move to the
    top of <project>", disabled with its reason where the hierarchy does not allow that. The item
    actions menu offers "Move to…", with the same picker.
  - A moved item goes to the end of its new parent's children. A refusal of the core is shown in
    one line under the header bar, and the path stays the one the item has.
  - In a read-only workspace the crumbs still open what they name and the moving entries are
    disabled.
- The title is a borderless field in Item title size.
- Under the title is one row of **chips** (5.3) for the key properties, in this order: status,
  priority, assignees, start date, due date. Each is a button and a tab stop that opens the
  property's editor, and the row wraps where it does not fit.
  - An unset property reads as its name in muted text ("Priority", "Due date"), as in the "New
    item" dialog (6.7).
  - Status and priority carry their marks (5.1, 5.2). Assignees are the avatar stack, 20 px in the
    chip, and the name, or how many there are. The dates have the dialog's two icons and are
    written as in section 9; an overdue due date uses `--overdue`.
  - A refusal of the core is one line under the row, and the chip it is about is marked invalid. In
    a read-only workspace the chips are disabled.
  - The alerts of the item's markers (section 5) follow the row.
- The content is two tabs, "Details" and "History". Details holds the sections in this order:
  Description, Sub-items, Dependencies, Attachments, Fields.
- Sections start with a 28 px section header: Title-weight UI text, an optional count and the
  section's add action.
  - A section with nothing in it is its header line with its add action and nothing else: no line
    that says it is empty, and no count of zero.
  - "Sub-items" says in its header how many of the items are done ("1 of 4 done") once there is at
    least one.
  - "Dependencies" shows its "Depends on" and "Blocks" groups only when they hold something.
- **Description** has two states: rendered, and being edited as Markdown source.
  - Rendered, the Markdown is formatted, in Body size, with none of its marks: headings (weight
    600), emphasis, strikethrough, lists, numbered and task lists (their boxes only show), quotes,
    code, tables and rules. Raw HTML is shown as text. No image is loaded: a picture is named, and
    linked where its address can be opened.
  - A link opens in the system's browser, and is a link only for an `http://` or `https://`
    address the app may hand to it; any other address is written out after the link's words. A link
    whose words are not its destination, with or without the scheme, has the destination after them,
    muted, and it is the link's tooltip. The destination is written as the browser reads it, in
    ASCII: a host in punycode, other such characters percent-encoded, no user name. A link inside
    the words of a link is words only, so one click or Enter opens one address.
  - The rendered text holds none of the characters that set a text direction (the Unicode
    bidirectional controls), whether written as they are or as references, and a paragraph or line
    separator is a space. Blocks run left to right, and letters of a right-to-left script read right
    to left within them. A link's words and the destination written after them are one piece, laid
    out left to right, words first, also in a right-to-left sentence; nothing else is drawn inside
    it, and a line break in the words of a link is a space. A piece that does not fit on what is
    left of a line moves to the next one, and one longer than a line has its lines to itself.
  - A description that would cost too much to format shows its source: more than 15,000 characters
    (about 2,500 words), too many table cells, elements or levels of nesting, or too much emphasis
    or quoting without a blank line.
  - A click on the text or Enter on it opens the editor with the source, with the caret where the
    click was when that can be told, and so does "Edit description", the section header's action.
    Leaving the editor or Esc in it brings the rendered text back; after Esc the focus is on it,
    and the next Esc closes the panel. The editor stays in place of the rendered text while it
    holds text that will not be saved as things are: its save failed, or the workspace turned
    read-only before it was sent.
  - An empty description reads "Add a description. Markdown is supported." in muted text and
    opens the editor the same way: the one section that says it is empty. In a read-only workspace
    the rendered text does not open, and an empty description is the header alone.
- **Fields** holds the custom fields and, after them, one line that says who created and who last
  updated the item. A field is a property row: label in Small, muted, 96 px wide; value as a ghost
  button 28 px high that opens its editor, or a field typed in place. An empty value reads "None"
  in muted text. The rows are in two columns where the section is 512 px wide or more.
  - A label wider than its column wraps, inside a word where the word alone is wider: it is never
    cut and never reaches the value.
  - A field's value is one quiet control. All values start at one left edge, the text of a ghost
    button's; a chip or a checkbox starts there too. A refusal of the core is one line under the
    row, and the control is marked invalid. In a read-only workspace the controls are disabled, and
    a text field is read-only.
  - **Text**: a field typed in place. Enter or leaving it sends, Esc puts the held text back.
  - **Number** and **URL**: a ghost value that becomes a field on activation. Enter or leaving it
    sends, Esc sends nothing; Enter and Esc give the focus back to the value. A number has no
    stepper buttons; the arrow keys step it.
  - A URL is shown without `https://` (another scheme is shown), and its row takes both columns.
    One that does not fit is cut in the middle: the path gives way before the host, and the end
    stays. A host that does not fit either is cut at its start, never at its end, which says whose
    site it is. The tooltip has the whole address. A ghost icon button beside the value opens an
    `http` or `https` address in the browser; while an edit of the address is saved it opens
    nothing and can still be focused.
  - **Date**: the calendar. **Single select**: the list of options, "None" first.
  - **Multi select**: the chosen options as chips (5.3), which wrap. It opens a list of the
    options with a check on each chosen one; the row itself does not list them.
  - **Person**: a field typed in place that lists the people, without a chevron; its clear button
    shows on hover and focus.
  - **Checkbox**: one checkbox, with "None" beside it while it is not set. While it is set, the
    row's "…" button (on hover and focus) has "Clear value", which makes it not set again.
- **Loading** (6.9): skeletons of the title, the chip row and the description.
- History is a timeline: a small icon per entry, who, what changed, when (relative, exact on
  hover), Small and muted except for the names and values. The Activity page draws the same
  entries, each with what it is about.
  - The icon tells the kind of change: created, edited, moved, status, people, attachment,
    dependency, deleted or restored.
  - An entry says what happened once. A change of one property is one line ("Priority: urgent →
    high"). What the command did ("Created the item", "Removed an attachment") is said only where
    it adds something to the changes under it.
  - A creation reads "Created the item" and lists the values a person set, not the item's ID, key,
    kind or place.
  - An edit of the description reads "Edited the description", with the size of the change muted.
  - A project's item counter is never shown: not as a line of an entry, and the entry a new item
    leaves on its project, which tells of nothing else, is not listed, so one creation is one
    entry. The history the core answers holds it, so while older entries are left to load, the
    Activity page gives their total as an upper bound ("Showing 13 of up to 30").
  - A dependency names both its items by key and title, predecessor first, each a link that opens
    the item (a deleted or hidden one is text). Where the loaded history does not hold the two
    items, the entry names none.
- **Attachments** are a section of the content, under the dependencies: the section header with
  the name, the count and the add action ("Add attachment", which opens the system's file dialog
  for one or more files), then one row for each file, separated by hairlines.
  - A row is a file icon (14 px, muted), the file name in UI size, which truncates and is full in
    its tooltip, and under it one line in Small, muted: the size, who added it and when (relative
    within a week, the exact time on hover). The row is as tall as its two lines need.
  - Its actions are ghost icon buttons, 28 px, at the right, which appear on hover and on keyboard
    focus: "Open", "Save as…" and "Remove". Remove runs at once and offers Undo in a toast; the
    focus moves to the next row.
  - Open opens a copy of the file with the system's default program, and only for a file that
    program shows or plays, judged by the last ending of the name, in any case:
    - documents: `.csv`, `.docx`, `.json`, `.log`, `.md`, `.odp`, `.ods`, `.odt`, `.pdf`,
      `.pptx`, `.rtf`, `.tsv`, `.txt`, `.xlsx`, but no HTML, SVG or Microsoft Office format that can
      hold a macro;
    - pictures: `.bmp`, `.gif`, `.heic`, `.jpeg`, `.jpg`, `.png`, `.tif`, `.tiff`, `.webp`;
    - audio and video: `.avi`, `.flac`, `.m4a`, `.m4v`, `.mkv`, `.mov`, `.mp3`, `.mp4`, `.ogg`,
      `.wav`, `.webm`;
    - archives: `.7z`, `.zip`.

    Every other file is for "Save as…" only, one without an ending included: the system may run
    it. Open then starts nothing, and a toast names the file and the type and points to "Save
    as…". The rule holds for every attachment, whoever added it and wherever, and the shell
    enforces it on the name the copy would have, so `invoice.pdf.exe` and `setup.exe. ` are both
    `.exe` files.
  - Files dropped anywhere on the panel are attached. While files are over the panel it is outlined
    with `--brand-ring` and says "Drop files to attach".
  - A file the workspace no longer holds keeps its row, says "File missing from the workspace" in
    `--warning-foreground` in place of the size, and has Open and Save as… disabled.
  - A file that cannot be attached, opened or saved is a toast with the file's name and the core's
    reason.
  - **States (6.9).** Empty: the header alone. Loading: after 200 ms, skeletons in the
    shape of rows. Error: "The attachments could not be loaded", the message and "Try again". In a
    read-only workspace the add action and Remove are disabled and files cannot be dropped.

### 6.6 Settings

Settings have their own navigation (a list of sections beside the page) and reading-width pages. A
page is a Title and one sentence, then **settings sections**: a section title, a one-line
description, and a bordered group of **settings rows** (name and description on the left, the
control or a "…" menu on the right). Lists of workflows, statuses, fields, options and people are
settings rows, reordered by move controls where order matters; a drag handle is added when the list
gets drag and drop.

### 6.7 Dialogs, menus, toasts

- A dialog has a Title, at most one sentence of explanation, Body-size fields, and its actions at
  the bottom right with the primary one last. Destructive confirmations name what is affected and
  say whether it can be undone.
- A field's error (a refusal of the core, or a missing required value) shows under that field with
  the control marked invalid, and goes, with the mark, as soon as the field is edited. An error
  about the whole action, or about no single field, stays until the next submit.
- The shortcuts dialog (`?`) lists every shortcut under headings: the actions that have one, in the
  order they are registered, then the keys of the list and of the board and the ones other parts
  handle (Ctrl K, Ctrl B, Ctrl Z, Esc and Alt Enter in the panel, Shift Enter in the palette). A shortcut is its keys as shortcut hints; a sequence shows "then"
  between its keys, and a second way to press it "or". The focus starts on the dialog, and Esc
  closes it.
- "New item" leads with the title field in Item title size; the properties are a row of chips;
  required custom fields follow as fields.
- Menu items are 32 px with a 14 px muted icon and an optional shortcut hint on the right;
  destructive items come last after a separator (a menu whose only item is destructive has no
  separator). A chosen item of a radio or check group shows its check at the right. A menu fades in
  over 180 ms, and appears at once under reduced motion.
- A menu item or palette row that cannot run now and has to say why is listed disabled, with the
  reason under its title in Small, muted; the reason wraps, and a menu does not grow wider than
  the reason's 224 px for it.
- "Import from CSV…" opens the system's file dialog and then one dialog, up to 768 px wide, that
  scrolls as a whole. From the top: **Columns**, one line for each column of the file with its name
  (truncates, full in the tooltip), an arrow and a select of what it is read as ("Ignore" first);
  the **problems**, when there are any, under their count as a table of row, column and reason that
  scrolls at 192 px and says how many more are not listed; and the **preview**, a table of the
  first rows under the file's names of the columns that are read (but for the key column, which
  only names rows for parents), one line each, scrolling sideways, a cell with a problem marked
  "Problem" in `--destructive-foreground`. Every text of the file is drawn as text. The footer has "Cancel" and the primary "Import", which is disabled while
  there is a problem and shows the busy state while it runs, when the dialog cannot be closed.
  When writing the tasks reported an error, the dialog stays and shows, as an error (6.9) in place
  of its content and with only "Close", either how many tasks were created all the same and what
  failed, or that it cannot be told whether they were created.
- A change whose write reported an error after it was made counts as made: what follows a success
  happens, Undo takes it back, and a warning toast "The change was made, but saving it failed" gives
  the reason. When it cannot be told whether a change was made, an error toast "It is not known
  whether the change was made" (or one that names the change) says so, and no other message says
  that it was not made. A dialog or a one-line field that would add a second thing if it were sent
  again closes or empties, and Undo and Redo forget what was done before. Both toasts stay until
  their "Dismiss" is pressed.
- A description that was not saved, or may not have been, by the time its section is gone is
  offered in a toast that names the item and stays until it is dismissed. Its action is "Copy
  text", and "Dismiss" once the text is copied, or from the start when the text is empty. Nothing is
  said of it while its save is still being made.
- An undo or redo that runs for more than half a second, such as that of a large import, shows a
  loading toast, "Undoing…" or "Redoing…", until it is answered.
- A toast is a title with an icon for its kind, at most one further line that gives a reason, and
  at most one action. The title is never cut: it wraps to as many lines as it needs, so a name or an
  item key in it shows without a hover, and a long one leaves the action inside the toast. A title
  taller than 40 % of the window's height, such as one with a very long field name, scrolls. The
  reason is one line, truncated, full in the tooltip. Refusals of the core are shown where the user
  acted when there is such a place, and as a toast otherwise.

### 6.8 Controls

- One primary (brand) button per view at most. Everything else is `outline` or `ghost`.
- An icon-only button always has a tooltip naming it and showing its shortcut if it has one.
- Toolbar controls are ghost, 28 px; one with an active setting shows a small count.
- Switching between two or three views of the same thing uses the segmented control.
- A **closed select** (a status, a priority, a custom field and every other select) takes no
  typeahead: a letter, digit or sign typed while its button has the focus changes nothing, where
  the platform's own select would jump to a match. Enter, Space and the up and down arrows open the
  list, and typing in the open list moves the highlight. For the app's shortcuts (`C`, `?`, `/`, and
  `G` then a view's letter) a closed select is a button, not a text field: they are heard on it
  where they are heard on any button, such as on the item page, in a row of the list and on the
  search page, and not in the detail panel, a dialog or a popover, which keep their keys. On the item
  page no view is open, so a `G` sequence does nothing there.

### 6.9 Empty, loading, error

- **Empty:** an icon, one line saying what is not there, one line or button saying how to add it.
  "Nothing matches the filter" is different from "nothing here yet" and offers "Clear filters".
  A search that finds nothing has no adding to offer, so its second line says what to try.
- **Loading:** skeletons in the shape of what is coming (rows, cards, properties), shown only after
  200 ms. A spinner only inside the button (or menu item) that was pressed, or for a whole-window
  start.
- **Error:** in place of the content, an icon, what failed in plain words, the core's message, and
  "Try again". An inline error under a control is text in `--destructive-foreground` with the
  control marked invalid. A failed request is never shown as an empty state.
- **Whole-window start and error:** the whole-window start and its error show the Keel mark, 40 px,
  above the message.

### 6.10 Command palette

One dialog for going somewhere or doing something without the pointer. Ctrl K opens it from
anywhere, also from a field, and closes it again, but not while an update is downloading or
installing, when nothing that takes input opens over its dialog; the sidebar's button (6.2) opens
it too. Esc closes it, and focus returns to what had it before.

- Opened while a panel, a dialog or a menu is closing, it does not give the focus back into what
  closes: the focus goes to what had it before that one opened. After a panel that a click on the
  row opened, or that the palette opened for a chosen item, it goes to the item's row (on the
  board its card, on the calendar its chip), and where the view does not draw the item, to where
  the view's keys start.
- Where what had the focus is gone, it goes to where the view's keys start: the list's row that
  holds the tab stop, a board's first card, the day of the calendar or the row of the Gantt chart
  that holds the tab stop, and the search field on the search page.
- The search field is at the top (search icon, placeholder "Search items or run a command", focused
  when the palette opens), the list is under it, and a footer line of shortcut hints, in Small,
  muted, closes it: up and down arrows "Move", Enter "Run", Esc "Close".
- The list is **sections**, each a Small, medium-weight, muted label over its rows. Items come
  first: "Recent items" (the last five opened here) while the field is empty, "Items" once it holds
  text. Text that is an item key (`KEEL-12`) finds that item, also by a key it had before; other text
  is searched once the typing has rested, and at most eight matches are listed. After the items come
  the actions, in sections named by what they do: Go to, Create, Workspace, Appearance, View and
  Projects for the built-in ones, in the order they are registered. An action that does not apply where the user
  is (New item outside a project) is not listed; typed text keeps the actions whose title or keywords
  have a word that begins with each of its words.
- An item row is its kind icon (5.5), its item key (5.4) and its title in UI size, which truncates;
  when the item was found by a key it had before, "was KEEL-3" stands at the right in Meta, muted.
  An action row is its icon (14 px, muted), its title in UI size and, at the right, its shortcut
  hint when it has one. A row that cannot run shows why (6.7).
- The highlighted row has `--accent` behind it. The first row is highlighted when the list
  changes, the arrow keys move the highlight, and Enter or a click opens the item or runs the action.
  Choosing an item opens its detail panel over the current page; Shift and Enter on an item's row
  opens its page (6.13) instead. An action whose work is still
  under way (an export) is listed disabled, with a spinner in place of its icon.
- **States:** while text is being searched the field is followed, after 200 ms, by three skeleton
  rows in the shape of item rows (kind icon, key and title), announced as "Searching items", and
  the actions stay listed. When the search fails the error state "The items could not
  be searched" follows the field with the core's message and "Try again"; the actions stay listed.
  When nothing matches, and the search has finished, the list is replaced by the compact empty
  state: a search icon, "No matches" and the hint "Try other words, or the key of an item.".

### 6.11 Calendar

The items of a project laid out on a month or a week, for planning by date. It is a view of the
project page beside List and Board, in the frame of 6.1.

- **Header bar and toolbar.** The header bar is the project's, as for the list and the board. The
  toolbar is the one every view has (6.1): the view switch (6.8), the item count, Filter, Save
  view, project settings and the primary action ("New item"). It holds nothing of the calendar's
  navigation.
- **Navigation row.** The calendar's own **header row** is its first element, under the toolbar and
  above the weekday names, at every width. It is 40 px high with a `--border` hairline under it, on
  `--background`, with the toolbar's horizontal padding, and its controls are 28 px high (section
  4). From the left it holds a segmented control "Month" and "Week", previous and next icon buttons
  (tooltips "Previous month" or "Previous week" and the next ones), a ghost "Today" button, and the
  range as text ("December 2026", "14 to 20 December") in the Title weight, `--foreground`, with
  tabular figures. The controls and the range text are 8 px apart. The row never wraps and never
  scrolls; it needs about 250 px for the controls and the range text, so at 1024 px with the sidebar
  open every control is visible and none is clipped. Dates are shown in local time and are date-only
  (Q11): an item is on a day, never at an hour.
- **Grid.** Seven columns under a 28 px line of weekday names in Small, muted, with a hairline
  between cells. The week starts on the first day of the locale (`Intl.Locale` week info) and on
  Monday when the platform does not say. The month layout shows whole weeks and its rows share the
  pane's height; the week layout is one tall row of seven day columns. Both fill the pane and
  scroll inside it, and no view sets a pixel height on itself. A day cell has its number in Small
  at the top left.
- **Today, weekends, other months** are told apart by surface tokens, never by a new colour:
  weekend cells are `--surface-sunken`; the cell of today is `--brand-subtle`, its number in
  `--brand-text` and weight 600 (and `aria-current="date"`); a day outside the month keeps
  `--background`, its number in `--muted-foreground`; a weekend day outside the month has both
  the `--surface-sunken` cell and the muted number.
- **Items.** An item is a chip built from the card of 6.4, 22 px high, `--card` with a hairline
  `--card-border`, a 6 px radius: its status mark (5.1), its title in UI size (truncates) and its
  key (5.4) at the right. When the cell is too narrow the key goes first, then the title
  truncates; the full line is in the tooltip. Hover, focus, selected (its panel is open) and done
  follow the card (6.4). An item past its due day and not of the done category shows a 12 px
  clock icon in `--overdue` before its key (2.3, 5.3). Priority, avatars and chips are not shown
  here.
- **Dates.** An item with both a start and a due date is one **bar** across its days, the same
  chip stretched; it breaks at the end of a week with a square end and carries its title again at
  the start of the next row. An item with only a due date, or only a start date, is a one-day chip
  on that day. An item with no date is not on the calendar.
- **Overflow.** A month cell shows as many 22 px chips, 2 px apart, as fit under its number; the
  last line is "+N more", a ghost button that opens a popover (6.7) listing every item of the day as
  rows (6.3). The week layout does not truncate; it scrolls.
- **Dependencies.** The calendar draws no links. An item whose start day is on or before the due
  day of an item it depends on (finish to start) carries a 12 px warning icon in `--destructive`
  next to its key, with the tooltip "Starts before KEEL-4 is due" naming the predecessor, in light
  and dark alike. The violation is shown, never refused: the core accepts the dates, so a drag
  that causes one is carried out and the mark appears (see the Gantt, 6.12).
- **Moving and resizing.** Dragging a chip or bar moves it by whole days with the board's drag and
  drop (`@dnd-kit/core`, Q19): it lifts as in 6.4, its place stays visible as a dashed outline, and
  the day under it is outlined with the brand ring. A dated span keeps its length; a one-date chip
  moves its one date. A span has a 6 px handle at each end, shown on hover and on keyboard focus,
  with the `ew-resize` cursor; dragging one changes the start or the due date, and cannot cross the
  other. Each drop is one command; the chip stays in its new place only when the core accepts, and a
  refusal puts it back and is shown as a toast (6.7). A read-only workspace has no handles and no
  drag.
- **Keyboard.** The tab order is the toolbar, then the navigation row (the Month and Week control,
  previous, next, Today), then the grid, which is one tab stop for its days. The arrows or `H`, `J`,
  `K` and `L` move between days (Up and Down by a week), Home and End go to the first and last day
  of the week, PageUp and PageDown to the previous and next month or week. Enter on a day opens the
  popover of its items, and Enter on a chip opens the detail panel as on the board (6.4); Esc closes
  the popover and the panel and returns the focus. On a focused chip, Alt with the arrows moves it
  by a day (Left, Right) or a week (Up, Down), and Alt and Shift with Left or Right moves its due
  date alone. A move that sends nothing, or that the core refuses, is announced in a live region, as
  on the board. Focus is the brand ring on a chip, and an inset 2 px `--brand-ring` on a day.
- **States (6.9).** Empty, when the project has no item with a date: a calendar icon, "No dated
  items" and "Give an item a start or a due date to see it here.", in place of the grid; the toolbar
  and the navigation row stay. A month with no items still shows its grid. A filter that hides every
  dated item is "Nothing matches the filter" with "Clear filters". Loading: after 200 ms a grid of
  empty day cells with a few chip-shaped skeletons. Error: in place of the grid, "The calendar could
  not be loaded", the core's message and "Try again"; a failed request is never an empty calendar.
- **Dark and width.** Every colour above is a token with a dark value and a value per brand colour,
  so the calendar holds in dark and with every brand colour. At 1024 px with the sidebar open each
  day column is about 110 px: the key is dropped from chips and the weekday names stay full; the
  layout does not scroll sideways.

### 6.12 Gantt

The items of a project with dates on a timeline, with the dependencies between them. It is a view
of the project page in the frame of 6.1, drawn by DHTMLX Gantt Community (ADR-0010), whose look is
Keel's.

- **Header bar and toolbar.** The header bar is the project's. The toolbar holds the view switch
  (6.8), the count, a segmented control for the scale, "Day", "Week" and "Month", a ghost "Today"
  button that scrolls the timeline to today, then filter, and the primary action ("New item") at
  the right. The scale is a view setting and does not change data.
- **Grid and timeline.** The grid is on the left and the timeline on the right, one row of 32 px
  for each item, aligned across both, with a hairline between rows (6.3). The grid's columns are
  key (5.4), title with its kind icon (5.5) and a collapse arrow for parents, start and due date;
  dates are tabular, in Small, written as in the list view, and an overdue due date uses
  `--overdue` (5.3). A 28 px header line of column names in Small, muted, matches the timeline's
  scale lines in height. Grid and timeline scroll together vertically. At 1024 px the key and start
  columns drop out, in that order, and the width of the grid can be changed by dragging its edge. An
  item without a date is not drawn; a row with one date is a one-day bar, with both a bar between
  its days.
- **Bars.** A bar is 22 px high in its 32 px row with a 6 px radius, and takes the colour of the
  status's category (2.3, 5.1), never the status's own colour: to do `--muted-foreground`, in
  progress `--brand-ring`, done `--success-foreground`. These are the bar fills, rather than
  `--brand` and `--success`, because a bar is a mark that needs 3:1 against `--background` and the
  logo teal is 2.5:1 on white (2.1). A bar carries no text; its row in the grid names it, and its
  tooltip gives the title and the two dates. The row follows 6.3 for hover (`--accent`),
  selected (`--brand-subtle`) and focus (the brand ring).
- **Links.** A finish-to-start link is drawn in `--muted-foreground` and in `--foreground` on hover.
  When the successor starts on or before the due day of the predecessor, the link is drawn in
  `--destructive` and dashed, in light and dark alike, and the successor's row carries the same
  warning icon and tooltip as the calendar's chip (6.11), next to its key. The violation is shown,
  never refused: the core accepts the dates, a move or a resize that causes one is carried out, and
  the link turns red. The red is a class on the link (DHTMLX's `link_class` template); no
  `--dhx-gantt-*` variable carries it.
- **Editing.** A bar is moved and resized by dragging, a link is made by dragging from a bar's end,
  and each is a core command whose answer is written back (ADR-0010); a refusal puts the bar back
  and is shown as a toast (6.7). A link is removed on the chart, by selecting it and pressing
  Delete or by "Remove dependency" in its context menu, with an Undo toast, and in the Dependencies
  section of the detail panel (6.5). The progress knob is off. Double-click or Enter on a bar or a
  row opens the detail panel (6.5), and no editor or confirm of DHTMLX is shown: DHTMLX's lightbox,
  confirm and message UI are never shown, and every dialog is coss ui (6.7). A read-only workspace
  has no handles and no drag.
- **Theme.** Keel's tokens are mapped onto DHTMLX's base `--dhx-gantt-*` variables on `html:root`,
  where DHTMLX derives the others, so `.dark` on `<html>` restyles the chart without a remount:

  | `--dhx-gantt-*` | Keel token |
  |-----------------|------------|
  | `font-family` | `--font-sans` |
  | `base-colors-background` | `--background` |
  | `base-colors-background-alt` | `--muted` |
  | `base-colors-text-base` | `--foreground` |
  | `base-colors-text-light` | `--muted-foreground` |
  | `base-colors-text-on-fill` | `--primary-foreground` |
  | `base-colors-border`, `base-colors-border-light` | `--border` |
  | `base-colors-select`, `base-colors-hover-color` | `--accent` |
  | `base-colors-icons`, `base-colors-neutral` | `--muted-foreground` |
  | `base-colors-primary` | `--primary` |
  | `base-colors-error` | `--destructive` |
  | `border-radius` | 6 px, `calc(var(--radius) * 0.6)` |
  | `task-background` | `--primary` (a category's class sets the colour of the bar, above) |
  | `task-color` | `--primary-foreground` |
  | `link-background` | `--muted-foreground` |
  | `link-background-hover` | `--foreground` |

  A mapped variable is always a Keel token or a calculation of one, never a hex value; the font is
  Keel's, because DHTMLX's own face loads from a remote host.
- **Keyboard.** The grid's rows take the keys of a list (6.3): the arrows or `J` and `K` move
  between rows, Home and End go to the first and last, Enter opens the panel. On a focused row, Alt
  with Left or Right moves its bar by a day, and Alt and Shift with Left or Right moves its due date
  alone. DHTMLX's own keyboard navigation is off, as it would open its lightbox and confirm. The
  scale control and "Today" are tab stops of the toolbar. Focus is visible on the row and its bar.
- **States (6.9).** Empty, when the project has no item with a date: a gantt icon, "No dated items"
  and "Give an item a start or a due date to see it on the timeline."; a filter that hides all of
  them is "Nothing matches the filter" with "Clear filters". Loading: after 200 ms, skeleton rows
  in the grid and bar-shaped skeletons in the timeline. Error: "The timeline could not be loaded",
  the core's message and "Try again", in place of the chart; a failed request is never an empty
  chart. The chart is loaded as its own chunk, and the loading state covers that too.
- **Dark and width.** The chart's colours are the mapping above, the three bar categories and the
  violated link, all Keel tokens, so it holds in dark and with every brand colour. The bars and
  the links are to keep 3:1 against `--background` in both themes and with every brand colour. The
  token test of section 8 covers `--muted-foreground`, `--brand-ring`, `--foreground`,
  `--success-foreground` and `--destructive` against `--background` at 3:1, in both themes and with
  every brand colour. At 1024 px the grid narrows as described and the timeline takes the rest.

### 6.13 Item page

One item as a page with its own address, for reading and working on it at length. It is opened
from the detail panel (6.5) or the command palette (6.10), and it shows what the panel shows, with
the same sections, so that nothing is in one and not in the other.

- **Header bar.** The frame of 6.1. The breadcrumb is the workspace and then the panel's path: the
  project, the items above, and the key with its kind icon and marker badge. Crumbs, the parent's
  chevron menu, the collapsing of a long path and the copying key are those of 6.5. The item actions
  menu ("…": "Move to…", "Delete…") is the page-level action at the right. The page's heading is
  the key and the title, for assistive technology; on screen the title field stands for it.
- **Column and rail.** From a window width of 1280 px, the content is a column of at most 720 px
  and at its right is a **properties rail** 256 px wide, with a hairline on its left. The column
  holds the title, the marker alerts and the "Details" and "History" tabs; Details holds
  Description, Sub-items, Dependencies and Attachments. The rail holds every built-in property
  (Status, Priority, Assignees, Start date, Due date) and then every custom field as property rows
  (6.5, "Fields"), and under them who created and who last updated the item. There is no chip row
  and no "Fields" section.
- A built-in property's row has the editor its chip has in the panel. An unset one reads "None", a
  date carries no icon beside its label, and an overdue due date uses `--overdue`. A refusal of the
  core is one line under its row.
- **Narrow.** Below 1280 px the rail's rows move under the title, above the alerts and the tabs, in
  two columns where the column is 512 px wide or more. Nothing scrolls sideways.
- **Going there and back.** Opening the page is an entry in the window's history, and the panel is
  not: Back (Alt and Left) returns to the view the page was opened from, with no panel over it, and
  the focus on the item where the view draws it. A sub-item, a dependency or a parent opened from the page shows on
  the page and is an entry of its own, so Back steps through them first. The project's crumb leads
  to the project's list, also from a page opened by its address. In the description's editor, Alt
  and Left is the editor's own key while it can move the caret.
- What was typed in a field is sent when the page is left, the window's history included.
- **Focus.** A page that opens takes the focus, on its scrolling area, so that Tab and the
  scrolling keys start there.
- "Delete…" leaves for the view of the project that was open last, or its list, with the Undo toast
  of the panel.
- Files dropped anywhere on the page are attached, as on the panel.
- **States (6.9).** Loading: after 200 ms, skeletons of the title, the property rows and the
  description. Not found, for an item that is deleted, does not exist or belongs to another project
  than the address says: "Item not found". Error: "The item could not be loaded", the message and
  "Try again". The header bar of these states reads the workspace, the project as a link, and
  "Item". In a read-only workspace the editors are disabled as in the panel.

## 7. Motion

Hover and press respond within 120 ms; popups, the panel and toasts move for 180 ms with an
ease-out curve; nothing else animates. Dragging follows the pointer without easing. With
`prefers-reduced-motion`, movement is replaced by a fade or removed.

## 8. Accessibility

- Text has a contrast of at least 4.5:1 against its background, marks and control borders 3:1, in
  both themes and for every palette entry. This is checked by a test over the token values.
- Keyboard focus is always visible as the brand ring and is never removed for looks.
- Pointer targets are at least 28 by 28 px; marks inside a row are not separate targets unless they
  are buttons of that size.
- Every control has a name: visible text, or a tooltip and an accessible label.
- A checkbox field with no value and an unchecked one are both announced as not checked, so the
  "None" shown beside the box of an unset field is the box's accessible description.
- Disabled controls stay readable and say why when it is not obvious (read-only workspace).

## 9. Writing

Sentence case. Buttons are verbs ("Create project"). No full stop on single-sentence labels and
toasts; full sentences in descriptions and dialogs. Destructive actions are named as what they do
("Delete item"), and an ellipsis on a label means it opens something that needs more input.
Dates are relative within a week ("Tomorrow", "3 days ago") and absolute beyond, always exact on
hover.

## 10. For a new surface

Before building:

1. Which pattern of section 6 is it? If none fits, the guide gets a new pattern first.
2. Does it need the header bar's actions, a toolbar, both?
3. What are its empty, loading and error states (6.9)?
4. Which marks does it show (section 5)? None are redrawn.
5. Does every colour, size and text style come from sections 2 to 4?
6. Can everything be done from the keyboard, and is focus visible throughout?
7. Does it hold in dark, with every brand colour, and at 1024 px window width?

Not allowed in feature code: hex colours or palette classes, text sizes outside section 3, fixed
pixel heights on views, a second way to show status or priority, `Table` for a list of things, an
icon-only button without a tooltip, a page-level heading above Title size.
