import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { page, userEvent } from "vitest/browser";
import { cleanup } from "vitest-browser-react";
import { renderApp } from "@/features/shell/render-app";
import { installMatchMedia } from "@/test/match-media";
import { installMockCore, PERSON, person, refuse } from "@/test/mock-core";
import { SYSTEM_PERSON } from "./use-people";
// The popups of Base UI have no size rules without the stylesheet.
import "@/styles/globals.css";

type Shell = ReturnType<typeof installMockCore>;

/**
 * A shell with the app's own person "Me" (the one `workspace_info` names), the human "Ada
 * Lovelace", the agent "Claude via MCP" and the deleted human "Grace Hopper".
 */
function seed(options: { readOnly?: boolean } = {}): Shell {
  const shell = installMockCore(options);
  const ada = person("u1", "Ada Lovelace");
  ada.email = "ada@example.com";
  const agent = person("u2", "Claude via MCP");
  agent.kind = "agent";
  shell.state.people.push(person(PERSON, "Me"), ada, agent, person("u3", "Grace Hopper", true));
  return shell;
}

/** The core's refusal of `email` (`PersonError::InvalidEmail`). */
function emailRefusal(email: string): string {
  return `invalid: the email "${email}" is not valid: it needs text before and after one @, no whitespace, and at most 254 characters`;
}

/** The command of the last `core_execute` of `type`. */
function lastCommand(shell: Shell, type: string): unknown {
  const call = shell.callsOf(`core_execute:${type}`).at(-1);
  return (call?.payload as { command: unknown } | undefined)?.command;
}

/** The row of a list section (`People` or `Deleted people`) that shows `text`. */
function rowIn(section: string, text: string) {
  return page
    .getByRole("region", { name: section, exact: true })
    .getByRole("listitem")
    .filter({ hasText: text });
}

/** Opens the "…" menu of the row called `name` and chooses `item`. */
async function chooseAction(name: string, item: string) {
  await page.getByRole("button", { name: `${name} actions`, exact: true }).click();
  await page.getByRole("menuitem", { name: item, exact: true }).click();
}

/** The field (label, input and message) that holds the input called `label` in the open dialog. */
function fieldOf(label: string): Element | null {
  return page.getByRole("textbox", { name: label, exact: true }).element().closest("[data-slot=field]");
}

beforeEach(() => {
  installMatchMedia(false);
  window.localStorage.clear();
});

afterEach(async () => {
  await cleanup();
  clearMocks();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  window.localStorage.clear();
});

describe("the people list", () => {
  it("shows the kind of each person, marks the app's own person and lists the deleted apart", async () => {
    seed();
    await renderApp("/settings/people");
    const ada = rowIn("People", "Ada Lovelace");
    await expect.element(ada.getByText("ada@example.com", { exact: true })).toBeInTheDocument();
    const agent = rowIn("People", "Claude via MCP");
    await expect.element(agent.getByText("Agent", { exact: true })).toBeInTheDocument();
    await expect.element(agent.getByText("agent", { exact: true })).toBeInTheDocument();

    const me = rowIn("People", "Me");
    await expect.element(me.getByText("Human", { exact: true })).toBeInTheDocument();
    await expect.element(me.getByText("you", { exact: true })).toBeInTheDocument();
    expect(page.getByText("you", { exact: true }).elements()).toHaveLength(1);

    const deleted = page.getByRole("region", { name: "Deleted people" });
    await expect.element(deleted.getByText("Grace Hopper", { exact: true })).toBeInTheDocument();
    expect(rowIn("People", "Grace Hopper").elements()).toHaveLength(0);
  });

  it("is a list of rows with an avatar and at most one badge each, and no table", async () => {
    seed();
    await renderApp("/settings/people");
    await expect.element(rowIn("People", "Ada Lovelace")).toBeInTheDocument();
    expect(document.querySelector("table")).toBeNull();
    expect(document.querySelectorAll("h1")).toHaveLength(1);
    for (const name of ["Ada Lovelace", "Claude via MCP", "Me"]) {
      const row = rowIn("People", name).element();
      expect(row.querySelectorAll("[data-slot=badge]").length).toBeLessThanOrEqual(1);
      expect(row.querySelector("[data-slot=avatar-mark]")).not.toBeNull();
    }
  });

  it("shows the system person read-only, without actions", async () => {
    const shell = seed();
    const system = person(SYSTEM_PERSON, "System");
    shell.state.people.push(system);
    await renderApp("/settings/people");
    const row = rowIn("People", "System");
    await expect.element(row.getByText("System", { exact: true }).first()).toBeInTheDocument();
    expect(row.getByRole("button").elements()).toHaveLength(0);
    await expect
      .element(page.getByRole("button", { name: "Ada Lovelace actions", exact: true }))
      .toBeInTheDocument();
  });

  it("shows no deleted section when nobody is deleted", async () => {
    const shell = seed();
    shell.state.people.pop();
    await renderApp("/settings/people");
    await expect.element(rowIn("People", "Ada Lovelace")).toBeInTheDocument();
    expect(page.getByText("Deleted people", { exact: true }).elements()).toHaveLength(0);
  });

  it("shows a skeleton while the people load", async () => {
    const shell = seed();
    let release = () => {};
    shell.state.gates.set(
      "core_query:list_people",
      new Promise<void>((resolve) => {
        release = resolve;
      }),
    );
    await renderApp("/settings/people");
    await expect.element(page.getByRole("status", { name: "Loading people" })).toBeInTheDocument();
    release();
    await expect.element(rowIn("People", "Ada Lovelace")).toBeInTheDocument();
    expect(page.getByRole("status", { name: "Loading people" }).elements()).toHaveLength(0);
  });

  it("offers to add a person when the list holds only the app's own person", async () => {
    const shell = installMockCore();
    shell.state.people.push(person(PERSON, "Me"));
    await renderApp("/settings/people");
    await expect.element(rowIn("People", "Me")).toBeInTheDocument();
    await expect.element(page.getByText("No one else yet", { exact: true })).toBeInTheDocument();
    expect(page.getByText("Deleted people", { exact: true }).elements()).toHaveLength(0);

    await page.getByRole("button", { name: "Add person", exact: true }).click();
    await page.getByRole("textbox", { name: "Name", exact: true }).fill("Ada Lovelace");
    await page.getByRole("button", { name: "Create person", exact: true }).click();
    await expect.element(rowIn("People", "Ada Lovelace")).toBeInTheDocument();
    expect(page.getByText("No one else yet", { exact: true }).elements()).toHaveLength(0);
    expect(shell.callsOf("core_execute:create_person")).toHaveLength(1);
  });

  it("shows the error with a retry, never an empty list", async () => {
    const shell = seed();
    shell.state.failNext.set(
      "core_query:list_people",
      refuse({ kind: "storage", message: "the index is unreadable" }),
    );
    await renderApp("/settings/people");
    await expect
      .element(page.getByText("The people could not be loaded", { exact: true }))
      .toBeInTheDocument();
    await expect.element(page.getByText("the index is unreadable", { exact: true })).toBeInTheDocument();
    expect(page.getByText("No one else yet", { exact: true }).elements()).toHaveLength(0);

    await page.getByRole("button", { name: "Try again" }).click();
    await expect.element(rowIn("People", "Ada Lovelace")).toBeInTheDocument();
  });
});

describe("adding and editing a person", () => {
  it("adds a human person and shows it after the refetch", async () => {
    const shell = seed();
    await renderApp("/settings/people");
    await page.getByRole("button", { name: "Add person", exact: true }).click();
    await page.getByRole("textbox", { name: "Name", exact: true }).fill("  Alan Turing  ");
    await page.getByRole("textbox", { name: "Email", exact: true }).fill(" alan@example.com ");
    await page.getByRole("button", { name: "Create person", exact: true }).click();

    await expect.element(rowIn("People", "Alan Turing")).toBeInTheDocument();
    await expect.element(page.getByText("alan@example.com", { exact: true })).toBeInTheDocument();
    expect(lastCommand(shell, "create_person")).toEqual({
      type: "create_person",
      kind: "human",
      display_name: "Alan Turing",
      email: "alan@example.com",
    });
    expect(page.getByRole("dialog").elements()).toHaveLength(0);
  });

  it("sends no email when the field is empty", async () => {
    const shell = seed();
    await renderApp("/settings/people");
    await page.getByRole("button", { name: "Add person", exact: true }).click();
    await page.getByRole("textbox", { name: "Name", exact: true }).fill("Alan Turing");
    await page.getByRole("button", { name: "Create person", exact: true }).click();
    await expect.element(rowIn("People", "Alan Turing")).toBeInTheDocument();
    expect(lastCommand(shell, "create_person")).toEqual({
      type: "create_person",
      kind: "human",
      display_name: "Alan Turing",
      email: null,
    });
  });

  it("edits a person and shows the new values after the refetch", async () => {
    const shell = seed();
    await renderApp("/settings/people");
    await chooseAction("Ada Lovelace", "Edit…");
    const name = page.getByRole("textbox", { name: "Name", exact: true });
    await expect.element(name).toHaveValue("Ada Lovelace");
    await expect.element(page.getByRole("textbox", { name: "Email", exact: true })).toHaveValue("ada@example.com");
    await name.fill("Ada King");
    await page.getByRole("textbox", { name: "Email", exact: true }).fill("");
    await page.getByRole("button", { name: "Save", exact: true }).click();

    await expect.element(rowIn("People", "Ada King")).toBeInTheDocument();
    expect(page.getByText("ada@example.com", { exact: true }).elements()).toHaveLength(0);
    expect(lastCommand(shell, "update_person")).toEqual({
      type: "update_person",
      id: "u1",
      display_name: "Ada King",
      email: null,
    });
  });

  it("shows the core's refusal of a blank name at the name", async () => {
    const shell = seed();
    await renderApp("/settings/people");
    await page.getByRole("button", { name: "Add person", exact: true }).click();
    await page.getByRole("textbox", { name: "Name", exact: true }).fill("   ");
    shell.state.failNext.set(
      "core_execute:create_person",
      refuse({ kind: "validation", message: "invalid: the display name is empty" }),
    );
    await page.getByRole("button", { name: "Create person", exact: true }).click();

    const alert = page.getByRole("alert");
    await expect.element(alert).toHaveTextContent("invalid: the display name is empty");
    expect(fieldOf("Name")?.contains(alert.element())).toBe(true);
    expect(page.getByRole("dialog").elements()).toHaveLength(1);
  });

  it("shows the core's refusal of an email at the email and sends the corrected one", async () => {
    const shell = seed();
    await renderApp("/settings/people");
    await page.getByRole("button", { name: "Add person", exact: true }).click();
    await page.getByRole("textbox", { name: "Name", exact: true }).fill("Alan Turing");
    await page.getByRole("textbox", { name: "Email", exact: true }).fill("alan at example");
    await page.getByRole("button", { name: "Create person", exact: true }).click();

    const alert = page.getByRole("alert");
    await expect.element(alert).toHaveTextContent(emailRefusal("alan at example"));
    expect(fieldOf("Email")?.contains(alert.element())).toBe(true);
    expect(shell.callsOf("core_execute:create_person")).toHaveLength(1);
    expect(page.getByRole("dialog").elements()).toHaveLength(1);

    await page.getByRole("textbox", { name: "Email", exact: true }).fill("alan@localhost");
    await page.getByRole("button", { name: "Create person", exact: true }).click();
    await expect.element(rowIn("People", "Alan Turing")).toBeInTheDocument();
    expect(lastCommand(shell, "create_person")).toEqual({
      type: "create_person",
      kind: "human",
      display_name: "Alan Turing",
      email: "alan@localhost",
    });
  });

  it("shows the core's refusal of a changed email at the email when a person is edited", async () => {
    const shell = seed();
    await renderApp("/settings/people");
    await chooseAction("Ada Lovelace", "Edit…");
    await page.getByRole("textbox", { name: "Email", exact: true }).fill("ada@");
    await page.getByRole("button", { name: "Save", exact: true }).click();

    const alert = page.getByRole("alert");
    await expect.element(alert).toHaveTextContent(emailRefusal("ada@"));
    expect(fieldOf("Email")?.contains(alert.element())).toBe(true);
    expect(shell.state.people.find((candidate) => candidate.id === "u1")?.email).toBe("ada@example.com");
  });

  it("clears the refusal shown at the name once the name is edited, and keeps the one at the email", async () => {
    const shell = seed();
    await renderApp("/settings/people");
    await page.getByRole("button", { name: "Add person", exact: true }).click();
    const name = page.getByRole("textbox", { name: "Name", exact: true });
    const email = page.getByRole("textbox", { name: "Email", exact: true });
    await name.fill("   ");
    shell.state.failNext.set(
      "core_execute:create_person",
      refuse({ kind: "validation", message: "invalid: the display name is empty" }),
    );
    await page.getByRole("button", { name: "Create person", exact: true }).click();
    await expect.element(page.getByRole("alert")).toHaveTextContent("invalid: the display name is empty");
    await expect.element(name).toHaveAttribute("aria-invalid", "true");

    await email.fill("alan@example.com");
    await expect.element(page.getByRole("alert")).toHaveTextContent("invalid: the display name is empty");

    await name.fill("Alan");
    await expect.element(page.getByRole("alert")).not.toBeInTheDocument();
    expect(name.element().hasAttribute("aria-invalid")).toBe(false);
  });

  it("clears the refusal shown at the email once the email is edited, and keeps the one at the name", async () => {
    seed();
    await renderApp("/settings/people");
    await page.getByRole("button", { name: "Add person", exact: true }).click();
    const name = page.getByRole("textbox", { name: "Name", exact: true });
    const email = page.getByRole("textbox", { name: "Email", exact: true });
    await name.fill("Alan Turing");
    await email.fill("alan at example");
    await page.getByRole("button", { name: "Create person", exact: true }).click();
    await expect.element(page.getByRole("alert")).toHaveTextContent(emailRefusal("alan at example"));
    await expect.element(email).toHaveAttribute("aria-invalid", "true");

    await name.fill("Alan Turing 2");
    await expect.element(page.getByRole("alert")).toHaveTextContent(emailRefusal("alan at example"));

    await email.fill("alan@example.com");
    await expect.element(page.getByRole("alert")).not.toBeInTheDocument();
    expect(email.element().hasAttribute("aria-invalid")).toBe(false);
  });

  it("keeps the refusal of the action when a field is edited", async () => {
    const shell = seed();
    await renderApp("/settings/people");
    await chooseAction("Ada Lovelace", "Edit…");
    shell.state.failNext.set(
      "core_execute:update_person",
      refuse({ kind: "validation", message: "invalid: the system person cannot be changed" }),
    );
    await page.getByRole("button", { name: "Save", exact: true }).click();
    await expect
      .element(page.getByRole("alert"))
      .toHaveTextContent("invalid: the system person cannot be changed");

    await page.getByRole("textbox", { name: "Name", exact: true }).fill("Ada King");
    await expect
      .element(page.getByRole("alert"))
      .toHaveTextContent("invalid: the system person cannot be changed");
  });

  it("saves a person whose stored email breaks the core's rule when the email is not changed", async () => {
    const shell = seed();
    shell.state.people.find((candidate) => candidate.id === "u1")!.email = "bob at work ";
    await renderApp("/settings/people");
    await chooseAction("Ada Lovelace", "Edit…");
    await expect.element(page.getByRole("textbox", { name: "Email", exact: true })).toHaveValue("bob at work ");
    await page.getByRole("textbox", { name: "Name", exact: true }).fill("Ada King");
    await page.getByRole("button", { name: "Save", exact: true }).click();

    await expect.element(rowIn("People", "Ada King")).toBeInTheDocument();
    expect(lastCommand(shell, "update_person")).toEqual({
      type: "update_person",
      id: "u1",
      display_name: "Ada King",
      email: "bob at work ",
    });
  });

  it("sends the command again after the core refused the first one", async () => {
    const shell = seed();
    await renderApp("/settings/people");
    await page.getByRole("button", { name: "Add person", exact: true }).click();
    await page.getByRole("textbox", { name: "Name", exact: true }).fill("   ");
    shell.state.failNext.set(
      "core_execute:create_person",
      refuse({ kind: "validation", message: "invalid: the display name is empty" }),
    );
    await page.getByRole("button", { name: "Create person", exact: true }).click();
    await expect.element(page.getByRole("alert")).toHaveTextContent("invalid: the display name is empty");

    await page.getByRole("textbox", { name: "Name", exact: true }).fill("Alan Turing");
    await page.getByRole("button", { name: "Create person", exact: true }).click();
    await expect.element(rowIn("People", "Alan Turing")).toBeInTheDocument();
    expect(shell.callsOf("core_execute:create_person")).toHaveLength(2);
    expect(page.getByRole("dialog").elements()).toHaveLength(0);
  });

  it("shows the core's refusal for the system person as a message of the action", async () => {
    const shell = seed();
    await renderApp("/settings/people");
    await chooseAction("Ada Lovelace", "Edit…");
    shell.state.failNext.set(
      "core_execute:update_person",
      refuse({ kind: "validation", message: "invalid: the system person cannot be changed" }),
    );
    await page.getByRole("button", { name: "Save", exact: true }).click();

    const alert = page.getByRole("alert");
    await expect.element(alert).toHaveTextContent("invalid: the system person cannot be changed");
    expect(fieldOf("Name")?.contains(alert.element())).toBe(false);
    expect(fieldOf("Email")?.contains(alert.element())).toBe(false);
    expect(page.getByRole("dialog").elements()).toHaveLength(1);
  });
});

describe("deleting and restoring a person", () => {
  it("deletes after a confirmation that notes the assignments, and lists the person as deleted", async () => {
    const shell = seed();
    await renderApp("/settings/people");
    await chooseAction("Ada Lovelace", "Delete person");
    await expect
      .element(page.getByRole("alertdialog").getByText(/Assignments to this person stay on their items and read as a deleted person, and you can restore the person from the deleted people\./))
      .toBeInTheDocument();
    expect(shell.callsOf("core_execute:delete_person")).toHaveLength(0);
    await page.getByRole("button", { name: "Delete person", exact: true }).click();

    const deleted = page.getByRole("region", { name: "Deleted people" });
    await expect.element(deleted.getByText("Ada Lovelace", { exact: true })).toBeInTheDocument();
    expect(rowIn("People", "Ada Lovelace").elements()).toHaveLength(0);
    expect(lastCommand(shell, "delete_person")).toEqual({ type: "delete_person", id: "u1" });
  });

  it("shows the core's refusal in the confirmation and keeps the person", async () => {
    const shell = seed();
    await renderApp("/settings/people");
    await chooseAction("Ada Lovelace", "Delete person");
    shell.state.failNext.set(
      "core_execute:delete_person",
      refuse({ kind: "validation", message: "invalid: the system person cannot be changed" }),
    );
    await page.getByRole("button", { name: "Delete person", exact: true }).click();
    await expect
      .element(page.getByRole("alertdialog").getByRole("alert"))
      .toHaveTextContent("invalid: the system person cannot be changed");
    await page.getByRole("button", { name: "Cancel", exact: true }).click();
    await expect.element(rowIn("People", "Ada Lovelace")).toBeInTheDocument();
  });

  it("restores a deleted person and lists it again after the refetch", async () => {
    const shell = seed();
    await renderApp("/settings/people");
    await page.getByRole("button", { name: "Restore Grace Hopper", exact: true }).click();

    await expect.element(rowIn("People", "Grace Hopper")).toBeInTheDocument();
    expect(page.getByText("Deleted people", { exact: true }).elements()).toHaveLength(0);
    expect(lastCommand(shell, "restore_person")).toEqual({ type: "restore_person", id: "u3" });
  });

  it("shows the core's refusal of a restore under the row", async () => {
    const shell = seed();
    await renderApp("/settings/people");
    shell.state.failNext.set(
      "core_execute:restore_person",
      refuse({ kind: "validation", message: "invalid: person u3 is not deleted" }),
    );
    await page.getByRole("button", { name: "Restore Grace Hopper", exact: true }).click();
    await expect
      .element(page.getByRole("region", { name: "Deleted people" }).getByRole("alert"))
      .toHaveTextContent("invalid: person u3 is not deleted");
  });
});

describe("dismissing the person dialog while its command runs", () => {
  /** Holds the command `key` until `release` is called. */
  function hold(shell: Shell, key: string) {
    let release: () => void = () => {};
    shell.state.gates.set(
      key,
      new Promise<void>((resolve) => {
        release = resolve;
      }),
    );
    return () => release();
  }

  const cancel = () => page.getByRole("button", { name: "Cancel", exact: true });

  async function tryToDismiss(dialog: ReturnType<typeof page.getByRole>) {
    await expect.element(cancel()).toBeDisabled();
    await expect.element(page.getByRole("button", { name: "Close", exact: true })).toBeDisabled();
    await userEvent.keyboard("{Escape}");
    await new Promise((resolve) => setTimeout(resolve, 400));
    await expect.element(dialog).toBeInTheDocument();
  }

  async function openAdd() {
    await renderApp("/settings/people");
    await page.getByRole("button", { name: "Add person", exact: true }).click();
    await page.getByRole("textbox", { name: "Name", exact: true }).fill("Alan Turing");
    return page.getByRole("dialog", { name: "New person" });
  }

  async function openEdit() {
    await renderApp("/settings/people");
    await chooseAction("Ada Lovelace", "Edit…");
    await page.getByRole("textbox", { name: "Name", exact: true }).fill("Ada King");
    return page.getByRole("dialog", { name: "Edit person" });
  }

  it("keeps the new person dialog open until the person is created", async () => {
    const shell = seed();
    const dialog = await openAdd();
    const release = hold(shell, "core_execute:create_person");
    await page.getByRole("button", { name: "Create person", exact: true }).click();

    await tryToDismiss(dialog);
    release();
    await expect.element(dialog).not.toBeInTheDocument();
    await expect.element(rowIn("People", "Alan Turing")).toBeInTheDocument();
    expect(shell.callsOf("core_execute:create_person")).toHaveLength(1);
  });

  it("keeps the edit person dialog open until the person is saved", async () => {
    const shell = seed();
    const dialog = await openEdit();
    const release = hold(shell, "core_execute:update_person");
    await page.getByRole("button", { name: "Save", exact: true }).click();

    await tryToDismiss(dialog);
    release();
    await expect.element(dialog).not.toBeInTheDocument();
    await expect.element(rowIn("People", "Ada King")).toBeInTheDocument();
    expect(shell.callsOf("core_execute:update_person")).toHaveLength(1);
  });

  it("can dismiss the person dialog again once the command is refused", async () => {
    const shell = seed();
    const dialog = await openAdd();
    await page.getByRole("textbox", { name: "Email", exact: true }).fill("not an address");
    shell.state.failNext.set(
      "core_execute:create_person",
      refuse({ kind: "validation", message: emailRefusal("not an address") }),
    );
    const release = hold(shell, "core_execute:create_person");
    await page.getByRole("button", { name: "Create person", exact: true }).click();

    await tryToDismiss(dialog);
    release();
    await expect.element(dialog.getByText(emailRefusal("not an address"))).toBeInTheDocument();
    await expect.element(cancel()).toBeEnabled();
    await userEvent.keyboard("{Escape}");
    await expect.element(dialog).not.toBeInTheDocument();
  });
});

describe("in a read-only workspace", () => {
  const button = (name: string) => page.getByRole("button", { name, exact: true });

  it("lists the people with Add person, the menus and Restore disabled", async () => {
    const shell = seed({ readOnly: true });
    await renderApp("/settings/people");
    await expect.element(rowIn("People", "Ada Lovelace")).toBeInTheDocument();
    await expect.element(rowIn("Deleted people", "Grace Hopper")).toBeInTheDocument();
    await expect.element(button("Add person")).toBeDisabled();
    await expect.element(button("Ada Lovelace actions")).toBeDisabled();
    await expect.element(button("Claude via MCP actions")).toBeDisabled();
    await expect.element(button("Restore Grace Hopper")).toBeDisabled();
    expect(shell.callsOf("core_execute")).toHaveLength(0);
  });

  it("disables the Add person action of the page that holds only the app's own person", async () => {
    const shell = installMockCore({ readOnly: true });
    shell.state.people.push(person(PERSON, "Me"));
    await renderApp("/settings/people");
    await expect.element(page.getByText("No one else yet", { exact: true })).toBeInTheDocument();
    await expect.element(button("Add person")).toBeDisabled();
    expect(shell.callsOf("core_execute")).toHaveLength(0);
  });
});

