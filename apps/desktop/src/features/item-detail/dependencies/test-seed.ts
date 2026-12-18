import type { Dependency_Serialize } from "@/lib/bindings.gen";
import { installMockCore, node, PERSON, person, workflow } from "@/test/mock-core";

export type Shell = ReturnType<typeof installMockCore>;

/** A dependency row of the mock core: the item `from` has to be done before the item `to` starts. */
export function dependency(id: string, from: string, to: string): Dependency_Serialize {
  return {
    id,
    from,
    to,
    kind: "finish_to_start",
    created_at: Number(id.replace(/\D/g, "")),
    created_by: PERSON,
    tombstone: null,
  };
}

/**
 * A workspace with the projects `p1` and `p2`, the tasks `t1` to `t5` of `p1` (KEEL-1 to KEEL-5) and
 * `x1` of `p2`, and two dependencies: `t2` before `t1` (kept: `t1` starts the day after `t2` is due)
 * and `t1` before `t3` (violated: `t3` starts before `t1` is due). `t4` and `t5` have no
 * dependency and no dates.
 */
export function seed(options: { readOnly?: boolean } = {}): Shell {
  const shell = installMockCore(options);
  const keel = node("p1", "project", "KEEL", "Keel");
  keel.workflow = "w1";
  shell.state.projects.push(keel, node("p2", "project", "WEB", "Website"));
  shell.state.workflows.push(
    workflow("w1", [
      { id: "s-todo", name: "To do", category: "todo", color: "#6b7280" },
      { id: "s-done", name: "Done", category: "done", color: "#22c55e" },
    ]),
  );
  shell.state.people.push(person(PERSON, "Me"));
  const add = (id: string, key: string, title: string, start: string | null, due: string | null, status = "s-todo") => {
    const item = node(id, "task", key, title);
    item.status = status;
    item.start_date = start;
    item.due_date = due;
    shell.state.items.push(item);
    return item;
  };
  add("t1", "KEEL-1", "Write the docs", "2026-06-10", "2026-06-20");
  add("t2", "KEEL-2", "Design the layout", "2026-06-01", "2026-06-09", "s-done");
  add("t3", "KEEL-3", "Review the docs", "2026-06-15", "2026-06-25");
  add("t4", "KEEL-4", "Collect the screenshots", null, null);
  add("t5", "KEEL-5", "Translate the docs", null, null);
  add("x1", "WEB-1", "Website copy", null, null);
  shell.state.itemProjects.set("x1", "p2");
  shell.state.dependencies.push(dependency("d1", "t2", "t1"), dependency("d2", "t1", "t3"));
  return shell;
}
