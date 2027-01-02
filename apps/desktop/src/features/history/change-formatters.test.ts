import { describe, expect, it } from "vitest";
import coreCommands from "../../../../../crates/keel-core/src/commands/mod.rs?raw";
import { commandLabel, describeChange, entryContent } from "./change-formatters";
import { formatLocalDate, formatTimestamp } from "./format-time";
import {
  ADA,
  change,
  DOING,
  entry,
  fields,
  GONE,
  LEGACY,
  namesIn,
  readyNames,
  sized,
  STRANGER,
  TODO,
} from "./test-fixtures";

const names = readyNames();
const describeOne = (field: string, old: unknown, now: unknown) =>
  describeChange(change(field, old as never, now as never), names);

describe("describeChange", () => {
  it("shows status IDs as names, deleted ones too, and an unknown one as unknown", () => {
    expect(describeOne("status_id", TODO, DOING)).toBe("Status: To do → In progress");
    expect(describeOne("status_id", DOING, LEGACY)).toBe("Status: In progress → Legacy (deleted)");
    expect(describeOne("status_id", LEGACY, "s-gone")).toBe(
      "Status: Legacy (deleted) → unknown status",
    );
    expect(describeOne("status_id", null, TODO)).toBe("Status: To do");
    expect(describeOne("status_id", TODO, null)).toBe("Status cleared (was To do)");
  });

  it("shows assignees by name, deleted and unknown people included", () => {
    expect(describeOne(`assignee_ids.${ADA}`, null, true)).toBe("Assigned Ada Lovelace");
    expect(describeOne(`assignee_ids.${GONE}`, true, null)).toBe("Unassigned Gone Person (deleted)");
    expect(describeOne(`assignee_ids.${STRANGER}`, null, true)).toBe("Assigned unknown person");
  });

  it("says which field a project enabled or disabled, by its name", () => {
    expect(describeOne("field_ids.f-size", null, true)).toBe("Field enabled: Size");
    expect(describeOne("field_ids.f-points", true, null)).toBe("Field disabled: Points");

    const gone = fields();
    gone[0]!.tombstone = { deleted_at: 0, deleted_by: ADA };
    expect(describeChange(change("field_ids.f-size", true, null), readyNames({ fields: gone }))).toBe(
      "Field disabled: Size (deleted)",
    );
  });

  it("shows an enabled field it cannot name as unknown, never by its path", () => {
    expect(describeOne("field_ids.f-gone", null, true)).toBe("Field enabled: unknown field");
    expect(describeChange(change("field_ids.f-size", null, true), namesIn("pending"))).toBe(
      "Field enabled: …",
    );
    expect(describeChange(change("field_ids.f-size", true, null), namesIn("failed"))).toBe(
      "Field disabled: unknown field",
    );
  });

  it("shows the whole list of enabled fields that an older entry holds", () => {
    expect(describeOne("field_ids", null, ["f-size"])).toBe("field_ids: f-size");
    expect(describeOne("field_ids", ["f-size"], ["f-size", "f-note"])).toBe(
      "field_ids: f-size → f-size, f-note",
    );
  });

  it("shows the size of a description edit and never its text", () => {
    expect(describeChange(sized("description", { added: 13, removed: 7 }), names)).toBe(
      "Edited the description (6 characters longer: 13 added, 7 removed)",
    );
    expect(describeChange(sized("description", { added: 0, removed: 7 }), names)).toBe(
      "Edited the description (7 characters shorter: 0 added, 7 removed)",
    );
    expect(describeChange(sized("description", { added: 1, removed: 2 }), names)).toBe(
      "Edited the description (1 character shorter: 1 added, 2 removed)",
    );
    expect(describeChange(sized("description", { added: 3, removed: 3 }), names)).toBe(
      "Edited the description (same length: 3 added, 3 removed)",
    );
  });

  it("falls back to the raw field name for a field it does not know", () => {
    expect(describeOne("mystery_field", 1, 2)).toBe("mystery_field: 1 → 2");
    expect(describeOne("mystery_field", null, { a: [1, "x"] })).toBe('mystery_field: {"a":[1,"x"]}');
    expect(describeChange(sized("mystery_text", { added: 2, removed: 0 }), names)).toBe(
      "mystery_text changed (2 added, 0 removed)",
    );
  });

  it("formats dates and shows the position as a place", () => {
    expect(describeOne("due_date", "2026-03-10", "2026-04-02")).toBe(
      `Due date: ${formatLocalDate("2026-03-10")} → ${formatLocalDate("2026-04-02")}`,
    );
    expect(describeOne("position", 0, 2)).toBe("Position: 1 → 3");
  });

  it("renders a custom field value by the field's current definition", () => {
    const set = (id: string, type: string, value: unknown) =>
      describeOne(`fields.${id}`, null, { type, value });
    expect(set("f-size", "single_select", "f-size-o1")).toBe("Size: Large");
    expect(set("f-size", "single_select", "f-size-o2")).toBe("Size: Small (deleted)");
    expect(set("f-size", "single_select", "f-size-o9")).toBe("Size: unknown option");
    expect(set("f-tags", "multi_select", ["f-tags-o1", "f-tags-o2"])).toBe("Tags: Urgent, Later");
    expect(set("f-points", "number", 3.5)).toBe("Points: 3.5");
    expect(set("f-ok", "checkbox", true)).toBe("Reviewed: Yes");
    expect(set("f-owner", "person", GONE)).toBe("Owner: Gone Person (deleted)");
    expect(set("f-start", "date", "2026-03-10")).toBe(`Kickoff: ${formatLocalDate("2026-03-10")}`);
    expect(describeOne("fields.f-points", { type: "number", value: 1 }, null)).toBe(
      "Points cleared (was 1)",
    );
  });

  it("shows a value of a former type, and of an unknown field, as plain text", () => {
    expect(describeOne("fields.f-points", null, { type: "text", value: "three" })).toBe("Points: three");
    expect(describeOne("fields.f-gone", null, { type: "text", value: "x" })).toBe(
      "fields.f-gone: x",
    );
  });

  it("shows a name list that has not loaded as a placeholder and one that failed as unknown", () => {
    const pending = (change: ReturnType<typeof sized>) => describeChange(change, namesIn("pending"));
    const failed = (change: ReturnType<typeof sized>) => describeChange(change, namesIn("failed"));
    const status = change("status_id", TODO, DOING);
    expect(pending(status)).toBe("Status: … → …");
    expect(pending(change(`assignee_ids.${ADA}`, null, true))).toBe("Assigned …");
    expect(failed(status)).toBe("Status: unknown status → unknown status");
    expect(failed(change(`assignee_ids.${ADA}`, null, true))).toBe("Assigned unknown person");
  });
});

describe("commandLabel", () => {
  it("has words for every command in the core's list", () => {
    const table = /^command_table! \{\r?\n([\s\S]*?)^\}/m.exec(coreCommands)?.[1] ?? "";
    const names = [...table.matchAll(/^\s*\w+ => "([^"]+)",/gm)].map((row) => row[1]!);
    // Every row of the table was read, so that none passes unchecked.
    expect(names).toHaveLength(table.match(/=>/g)?.length ?? 0);
    expect(names).toContain("batch");
    expect(names.filter((name) => commandLabel(name) === name)).toEqual([]);
  });

  it("has words for the commits the core writes outside that list", () => {
    const names = [
      "create_workspace",
      "normalize_keys",
      "normalize_ranks",
      "repair:schema-register",
      "migrate:add-views",
    ];
    expect(names.filter((name) => commandLabel(name) === name)).toEqual([]);
  });

  it("names a command in words and an unknown one by its name", () => {
    expect(commandLabel("set_status")).toBe("Changed the status");
    expect(commandLabel("future_command")).toBe("future_command");
  });

  it("names the dependency commands, not by their raw names", () => {
    expect(commandLabel("add_dependency")).toBe("Added a dependency");
    expect(commandLabel("remove_dependency")).toBe("Removed a dependency");
  });

  it("names the attachment commands, not by their raw names", () => {
    expect(commandLabel("add_attachment")).toBe("Added an attachment");
    expect(commandLabel("remove_attachment")).toBe("Removed an attachment");
  });
});

describe("entryContent", () => {
  it("says a deletion and a restore of a project, person, field or view once", () => {
    for (const kind of ["project", "person", "field", "view"]) {
      expect(entryContent(entry(`delete_${kind}`, [change("deleted", false, true)]))).toEqual({
        summary: `Deleted the ${kind}`,
        changes: [],
      });
      expect(entryContent(entry(`restore_${kind}`, [change("deleted", true, false)]))).toEqual({
        summary: `Restored the ${kind}`,
        changes: [],
      });
    }
  });

  it("says a reorder of a view, a status or a field option once", () => {
    const reorders = [
      ["reorder_view", "rank", "Reordered the view"],
      ["reorder_status", "statuses.s1.rank", "Reordered the statuses"],
      ["reorder_field_option", "options.o1.rank", "Reordered the field options"],
    ] as const;
    for (const [command, field, summary] of reorders) {
      expect(entryContent(entry(command, [change(field, "80", "818180")]))).toEqual({
        summary,
        changes: [],
      });
    }
  });

  it("says a deleted status or field option once", () => {
    expect(entryContent(entry("delete_status", [change("statuses.s1.deleted", false, true)]))).toEqual(
      { summary: "Deleted a status", changes: [] },
    );
    expect(
      entryContent(entry("delete_field_option", [change("options.o1.deleted", false, true)])),
    ).toEqual({ summary: "Deleted a field option", changes: [] });
  });

  it("says a change of one property of what a command is about by its line alone", () => {
    const lines = [
      ["rename_workspace", change("name", "Home", "Office")],
      ["rename_workflow", change("name", "Flow", "Flow 2")],
      ["rename_field", change("name", "Weight", "Effort")],
      ["rename_view", change("name", "Mine", "Ours")],
      ["set_field_required", change("required", false, true)],
      ["change_field_type", change("type", "single_select", "text")],
      ["set_project_workflow", change("workflow_id", "w1", "w2")],
    ] as const;
    for (const [command, line] of lines) {
      expect(entryContent(entry(command, [line]))).toEqual({ summary: null, changes: [line] });
    }
  });

  it("names the command over an item that a change of a workflow or a field type also changed", () => {
    const moved = change("status_id", TODO, DOING);
    expect(entryContent(entry("set_project_workflow", [moved]))).toEqual({
      summary: "Changed the project workflow",
      changes: [moved],
    });
    const converted = change(
      "fields.f-size",
      { type: "single_select", value: "f-size-o1" },
      { type: "text", value: "Large" },
    );
    expect(entryContent(entry("change_field_type", [converted]))).toEqual({
      summary: "Changed the field type",
      changes: [converted],
    });
  });

  it("says a renamed project by its title line alone", () => {
    const renamed = change("title", "Web", "Site");
    expect(entryContent(entry("rename_project", [renamed]))).toEqual({
      summary: null,
      changes: [renamed],
    });
  });
});

describe("time", () => {
  it("formats a timestamp in the requested zone", () => {
    // 2023-11-14T22:13:20Z is the 14th in UTC and the 15th in Tokyo, in every machine's zone.
    expect(formatTimestamp(1_700_000_000_000, { locale: "en-US", timeZone: "UTC" })).toContain(
      "Nov 14, 2023",
    );
    expect(formatTimestamp(1_700_000_000_000, { locale: "en-US", timeZone: "Asia/Tokyo" })).toContain(
      "Nov 15, 2023",
    );
  });

  it("formats a date-only value as the same day in every zone and leaves other text alone", () => {
    expect(formatLocalDate("2026-03-10", "en-US")).toBe("Mar 10, 2026");
    expect(formatLocalDate("2026-02-30", "en-US")).toBe("2026-02-30");
    expect(formatLocalDate("soon", "en-US")).toBe("soon");
  });
});
