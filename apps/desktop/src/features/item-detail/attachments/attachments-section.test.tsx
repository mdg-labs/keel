// The whole app on the mock core: the section, the panel's drop target and the toasts, with the
// system's dialogs and the shell's file commands answered by the mock.
import { emit } from "@tauri-apps/api/event";
import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { page, userEvent } from "vitest/browser";
import { cleanup } from "vitest-browser-react";
import { toastManager } from "@/components/ui/toast";
import { formatTimestamp } from "@/features/history/format-time";
import { renderApp } from "@/features/shell/render-app";
import type { AttachmentRef } from "@/lib/bindings.gen";
import { installMatchMedia } from "@/test/match-media";
import { contentHash, installMockCore, MAX_ATTACHMENT_BYTES, node, PERSON, person, workflow } from "@/test/mock-core";
import { setViewport } from "@/test/viewport";

type Shell = ReturnType<typeof installMockCore>;

beforeEach(async () => {
  // Wide enough that the page shows beside the panel.
  await setViewport(1280, 800);
  installMatchMedia(false);
  window.localStorage.clear();
});

afterEach(async () => {
  toastManager.close();
  await cleanup();
  clearMocks();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  window.localStorage.clear();
});

const ADA = "018f0000-0000-7000-8000-0000000000a1";
const DAY = 24 * 60 * 60 * 1000;

function attachment(name: string, parts: Partial<AttachmentRef> = {}): AttachmentRef {
  return {
    sha256: contentHash(name),
    file_name: name,
    size: 2500,
    media_type: "application/octet-stream",
    added_by: ADA,
    added_at: Date.now() - 3 * DAY,
    ...parts,
  };
}

/** A workspace with the project `p1` and its task `t1`, which holds `attachments`. */
function seed(attachments: AttachmentRef[] = [], options: { readOnly?: boolean } = {}): Shell {
  const shell = installMockCore(options);
  const keel = node("p1", "project", "KEEL", "Keel");
  keel.workflow = "w1";
  shell.state.projects.push(keel);
  shell.state.workflows.push(workflow("w1", [{ id: "s-todo", name: "To do", category: "todo", color: "#6b7280" }]));
  shell.state.people.push(person(PERSON, "Me"), person(ADA, "Ada Lovelace"));
  const task = node("t1", "task", "KEEL-1", "Write the docs");
  task.status = "s-todo";
  task.attachments = attachments;
  shell.state.items.push(task);
  return shell;
}

async function open() {
  const rendered = await renderApp("/projects/p1/list?item=t1");
  await expect.element(page.getByRole("heading", { name: "Attachments" })).toBeInTheDocument();
  return rendered;
}

const section = () => document.querySelector("[data-slot=item-attachments]") as HTMLElement;
const rows = () => [...section().querySelectorAll<HTMLElement>("[data-slot=attachment]")];
const names = () => rows().map((row) => row.querySelector("[title]")?.textContent);
const addButton = () => page.getByRole("button", { name: "Add attachment" });
const openButton = (name: string) => page.getByRole("button", { name: `Open ${name}` });
const saveButton = (name: string) => page.getByRole("button", { name: `Save ${name} as…` });
const removeButton = (name: string) => page.getByRole("button", { name: `Remove ${name}` });
const toasts = () => [...document.querySelectorAll("[data-slot=toast-title]")].map((title) => title.textContent);
/** The arguments of every call of one command of the shell or of a plugin. */
const argsOf = (shell: Shell, command: string) =>
  shell.calls.filter((call) => call.command === command).map((call) => call.payload);

/** A moment for what would happen wrongly to happen. */
const pause = () => new Promise((resolve) => setTimeout(resolve, 150));

/** A position over the panel, in the physical pixels the webview reports. */
function overPanel() {
  const box = (document.querySelector("[data-slot=drawer-popup]") as HTMLElement).getBoundingClientRect();
  return {
    x: (box.left + box.width / 2) * window.devicePixelRatio,
    y: (box.top + box.height / 2) * window.devicePixelRatio,
  };
}
/** A position beside the panel, on the page it lies over. */
const beside = () => ({ x: 4 * window.devicePixelRatio, y: 4 * window.devicePixelRatio });
const overlay = () => document.querySelector("[data-slot=attachment-drop]") as HTMLElement;

/** The panel is listening for drops once it shows what a drag over it does. */
async function dragOverPanel(paths: string[]) {
  await expect
    .poll(async () => {
      await emit("tauri://drag-enter", { paths, position: overPanel() });
      return overlay().textContent;
    })
    .toBe("Drop files to attach");
}

describe("the list", () => {
  it("shows each attachment with name, size, who added it and when", async () => {
    const added = Date.now() - 3 * DAY;
    seed([attachment("plan.pdf", { added_at: added }), attachment("notes.txt", { size: 12, added_by: PERSON })]);
    await open();
    await expect.poll(names).toEqual(["plan.pdf", "notes.txt"]);
    const [plan, notes] = rows();
    expect(plan.querySelector("[data-slot=attachment-details]")?.textContent).toBe(
      "2.5 KB · Ada Lovelace · 3 days ago",
    );
    expect(notes.querySelector("[data-slot=attachment-details]")?.textContent).toBe("12 bytes · Me · 3 days ago");
    expect(section().querySelector("[data-slot=panel-section-header]")?.textContent).toBe("Attachments2");
    await userEvent.hover(plan.querySelector("time") as HTMLElement);
    await expect.element(page.getByText(formatTimestamp(added), { exact: true })).toBeVisible();
  });

  it("shows a file whose time no date can hold, which can still be removed", async () => {
    seed([attachment("plan.pdf", { added_at: 9e15 })]);
    await open();
    await expect.poll(names).toEqual(["plan.pdf"]);
    expect(rows()[0].querySelector("[data-slot=attachment-details]")?.textContent).toBe(
      "2.5 KB · Ada Lovelace · unknown time",
    );
    expect(rows()[0].querySelector("time")).toBeNull();
    await expect.element(openButton("plan.pdf")).toBeEnabled();
    await expect.element(saveButton("plan.pdf")).toBeEnabled();
    await removeButton("plan.pdf").click();
    await expect.poll(names).toEqual([]);
  });

  it("is its header and the add action alone without attachments, and asks the shell about none", async () => {
    const shell = seed();
    await open();
    await expect.element(addButton()).toBeEnabled();
    expect(section().textContent).toBe("Attachments");
    expect(section().querySelector("[data-slot=panel-section]")!.children).toHaveLength(1);
    expect(shell.callsOf("attachment_missing")).toHaveLength(0);
  });

  it("shows placeholders while the files are being read", async () => {
    const shell = seed([attachment("plan.pdf")]);
    let release = () => {};
    shell.state.gates.set("attachment_missing", new Promise<void>((resolve) => (release = resolve)));
    await open();
    await expect.element(page.getByRole("status", { name: "Loading attachments" })).toBeInTheDocument();
    expect(rows()).toHaveLength(0);
    release();
    await expect.poll(names).toEqual(["plan.pdf"]);
  });

  it("shows a failed read with the message, and reads again on Try again", async () => {
    const shell = seed([attachment("plan.pdf")]);
    shell.state.failNext.set("attachment_missing", () => {
      throw { kind: "storage", message: "the attachment folder cannot be read" };
    });
    await open();
    await expect.element(page.getByText("The attachments could not be loaded")).toBeVisible();
    expect(section().textContent).toContain("the attachment folder cannot be read");
    await page.getByRole("button", { name: "Try again" }).click();
    await expect.poll(names).toEqual(["plan.pdf"]);
  });

  it("names a file the workspace no longer holds, which cannot be opened or saved", async () => {
    const shell = seed([attachment("plan.pdf"), attachment("lost.txt")]);
    shell.state.missingContent.add(contentHash("lost.txt"));
    await open();
    await expect.poll(names).toEqual(["plan.pdf", "lost.txt"]);
    expect(rows()[1].querySelector("[data-slot=attachment-details]")?.textContent).toBe(
      "File missing from the workspace · Ada Lovelace · 3 days ago",
    );
    await expect.element(openButton("lost.txt")).toBeDisabled();
    await expect.element(saveButton("lost.txt")).toBeDisabled();
    await expect.element(removeButton("lost.txt")).toBeEnabled();
    await expect.element(openButton("plan.pdf")).toBeEnabled();
    await expect.element(saveButton("plan.pdf")).toBeEnabled();
  });

  it("cannot add or remove in a read-only workspace, where files still open and save", async () => {
    seed([attachment("plan.pdf")], { readOnly: true });
    await open();
    await expect.poll(names).toEqual(["plan.pdf"]);
    await expect.element(addButton()).toBeDisabled();
    await expect.element(removeButton("plan.pdf")).toBeDisabled();
    await expect.element(openButton("plan.pdf")).toBeEnabled();
    await expect.element(saveButton("plan.pdf")).toBeEnabled();
  });
});

describe("adding", () => {
  it("attaches the files chosen in the dialog, each undone on its own", async () => {
    const shell = seed();
    shell.state.openPath = ["C:\\files\\a.txt", "C:\\files\\b.txt"];
    await open();
    await addButton().click();
    await expect.poll(names).toEqual(["a.txt", "b.txt"]);
    expect(argsOf(shell, "plugin:dialog|open")).toEqual([
      { options: { title: "Attach files", multiple: true, directory: false } },
    ]);
    expect(argsOf(shell, "attachment_add")).toEqual([
      { workspace: "w1", node: "t1", path: "C:\\files\\a.txt" },
      { workspace: "w1", node: "t1", path: "C:\\files\\b.txt" },
    ]);
    expect(toasts()).toEqual([]);
    await userEvent.keyboard("{Control>}z{/Control}");
    await expect.poll(names).toEqual(["a.txt"]);
  });

  it("does nothing when the dialog is closed without a file", async () => {
    const shell = seed();
    shell.state.openPath = null;
    await open();
    await addButton().click();
    await expect.poll(() => argsOf(shell, "plugin:dialog|open").length).toBe(1);
    await pause();
    expect(shell.callsOf("attachment_add")).toHaveLength(0);
    await expect.element(addButton()).toBeEnabled();
  });

  it("says why the file dialog could not be shown", async () => {
    const shell = seed();
    shell.state.failNext.set("plugin:dialog|open", () => {
      throw new Error("no dialog here");
    });
    await open();
    await addButton().click();
    await expect.poll(toasts).toEqual(["The file dialog could not be opened"]);
    expect(shell.callsOf("attachment_add")).toHaveLength(0);
  });

  it("gives the core's reason for a file over the limit and attaches the others", async () => {
    const shell = seed();
    shell.state.files.set("C:\\files\\big.iso", { size: MAX_ATTACHMENT_BYTES + 1, content: "big" });
    shell.state.openPath = ["C:\\files\\big.iso", "C:\\files\\a.txt"];
    await open();
    await addButton().click();
    await expect.poll(names).toEqual(["a.txt"]);
    await expect.poll(toasts).toEqual(["Could not attach big.iso"]);
    await expect
      .element(page.getByText(`invalid: the file is larger than the ${MAX_ATTACHMENT_BYTES} bytes an attachment can have`))
      .toBeInTheDocument();
  });

  it("adds no second row for content the item holds, and says the workspace has the file", async () => {
    const shell = seed([attachment("a.txt")]);
    shell.state.openPath = ["C:\\files\\a.txt"];
    await open();
    await addButton().click();
    await expect.poll(toasts).toEqual(["File is in the workspace"]);
    expect(names()).toEqual(["a.txt"]);
  });

  it("opens and saves a missing file again once it is attached again", async () => {
    const shell = seed([attachment("lost.txt")]);
    shell.state.missingContent.add(contentHash("lost.txt"));
    shell.state.openPath = ["C:\\files\\lost.txt"];
    await open();
    await expect.element(openButton("lost.txt")).toBeDisabled();
    await addButton().click();
    await expect.element(openButton("lost.txt")).toBeEnabled();
    await expect.element(saveButton("lost.txt")).toBeEnabled();
    expect(section().textContent).not.toContain("File missing from the workspace");
    expect(names()).toEqual(["lost.txt"]);
  });

  it("attaches nothing to a workspace that was switched to while the dialog was open", async () => {
    const shell = seed();
    shell.state.openPath = ["C:\\files\\a.txt"];
    let release = () => {};
    shell.state.gates.set("plugin:dialog|open", new Promise<void>((resolve) => (release = resolve)));
    await open();
    await addButton().click();
    await expect.poll(() => argsOf(shell, "plugin:dialog|open").length).toBe(1);
    // The shell has another workspace open; the call names the one the files were chosen for.
    shell.state.openWorkspaceId = "w2";
    release();
    await expect.poll(() => argsOf(shell, "attachment_add")).toEqual([
      { workspace: "w1", node: "t1", path: "C:\\files\\a.txt" },
    ]);
    await pause();
    expect(shell.state.items[0].attachments).toEqual([]);
    expect(toasts()).toEqual([]);
  });
});

describe("dropping files", () => {
  it("attaches the files dropped on the panel, and outlines it while they are over it", async () => {
    const shell = seed();
    await open();
    await dragOverPanel(["C:\\files\\a.txt", "C:\\files\\b.txt"]);
    expect(overlay().getBoundingClientRect().height).toBeGreaterThan(200);
    await emit("tauri://drag-drop", { paths: ["C:\\files\\a.txt", "C:\\files\\b.txt"], position: overPanel() });
    await expect.poll(names).toEqual(["a.txt", "b.txt"]);
    expect(overlay().textContent).toBe("");
    expect(argsOf(shell, "attachment_add")).toEqual([
      { workspace: "w1", node: "t1", path: "C:\\files\\a.txt" },
      { workspace: "w1", node: "t1", path: "C:\\files\\b.txt" },
    ]);
  });

  it("takes nothing dropped beside the panel, and drops the outline when the files leave", async () => {
    const shell = seed();
    await open();
    await dragOverPanel(["C:\\files\\a.txt"]);
    await emit("tauri://drag-over", { position: beside() });
    await expect.poll(() => overlay().textContent).toBe("");
    await emit("tauri://drag-over", { position: overPanel() });
    await expect.poll(() => overlay().textContent).toBe("Drop files to attach");
    await emit("tauri://drag-leave", null);
    await expect.poll(() => overlay().textContent).toBe("");
    await emit("tauri://drag-drop", { paths: ["C:\\files\\a.txt"], position: beside() });
    await pause();
    expect(shell.callsOf("attachment_add")).toHaveLength(0);
  });

  it("takes files dropped while the panel shows the history", async () => {
    const shell = seed();
    await open();
    await dragOverPanel(["C:\\files\\a.txt"]);
    await page.getByRole("tab", { name: "History" }).click();
    await expect.poll(() => document.querySelector("[data-slot=item-attachments]")).toBeNull();
    await emit("tauri://drag-drop", { paths: ["C:\\files\\a.txt"], position: overPanel() });
    await expect.poll(() => shell.state.items[0].attachments.map((held) => held.file_name)).toEqual(["a.txt"]);
  });

  it("takes nothing in a read-only workspace", async () => {
    const shell = seed([], { readOnly: true });
    await open();
    await pause();
    await emit("tauri://drag-enter", { paths: ["C:\\files\\a.txt"], position: overPanel() });
    await emit("tauri://drag-drop", { paths: ["C:\\files\\a.txt"], position: overPanel() });
    await pause();
    expect(overlay().textContent).toBe("");
    expect(shell.callsOf("attachment_add")).toHaveLength(0);
  });
});

describe("opening and saving", () => {
  it("asks the shell to open the attachment", async () => {
    const shell = seed([attachment("plan.pdf")]);
    await open();
    await openButton("plan.pdf").click();
    await expect.poll(() => argsOf(shell, "attachment_open")).toEqual([
      { workspace: "w1", node: "t1", sha256: contentHash("plan.pdf") },
    ]);
    expect(toasts()).toEqual([]);
  });

  it("says why a file did not open, and reads the files again", async () => {
    const shell = seed([attachment("plan.pdf")]);
    await open();
    await expect.poll(names).toEqual(["plan.pdf"]);
    shell.state.missingContent.add(contentHash("plan.pdf"));
    await openButton("plan.pdf").click();
    await expect.poll(toasts).toEqual(["Could not open plan.pdf"]);
    await expect.element(page.getByText("File missing from the workspace")).toBeInTheDocument();
    await expect.element(openButton("plan.pdf")).toBeDisabled();
  });

  it("says that a file the system may run is only for Save as…", async () => {
    const shell = seed([attachment("invoice.pdf.exe")]);
    shell.state.savePath = "D:\\out\\invoice.pdf.exe";
    await open();
    await openButton("invoice.pdf.exe").click();
    await expect.poll(toasts).toEqual(["Could not open invoice.pdf.exe"]);
    await expect
      .element(
        page.getByText(
          "invalid: Keel does not open .exe files, which may run a program. Use Save as… to keep a copy",
        ),
      )
      .toBeInTheDocument();
    await saveButton("invoice.pdf.exe").click();
    await expect.poll(() => argsOf(shell, "attachment_save").length).toBe(1);
  });

  it("saves to the file chosen in the save dialog", async () => {
    const shell = seed([attachment("plan.pdf")]);
    shell.state.savePath = "D:\\out\\copy.pdf";
    await open();
    await saveButton("plan.pdf").click();
    await expect.poll(toasts).toEqual(["Attachment saved"]);
    expect(argsOf(shell, "plugin:dialog|save")).toEqual([
      { options: { title: "Save attachment as", defaultPath: "plan.pdf" } },
    ]);
    expect(argsOf(shell, "attachment_save")).toEqual([
      { workspace: "w1", node: "t1", sha256: contentHash("plan.pdf"), path: "D:\\out\\copy.pdf" },
    ]);
  });

  it("writes nothing when the save dialog is closed without a file", async () => {
    const shell = seed([attachment("plan.pdf")]);
    shell.state.savePath = null;
    await open();
    await saveButton("plan.pdf").click();
    await expect.poll(() => argsOf(shell, "plugin:dialog|save").length).toBe(1);
    await pause();
    expect(shell.callsOf("attachment_save")).toHaveLength(0);
    expect(toasts()).toEqual([]);
  });

  it("says why a file could not be saved", async () => {
    const shell = seed([attachment("plan.pdf")]);
    shell.state.failNext.set("attachment_save", () => {
      throw { kind: "storage", message: "cannot write D:\\out\\copy.pdf: access is denied" };
    });
    await open();
    await saveButton("plan.pdf").click();
    await expect.poll(toasts).toEqual(["Could not save plan.pdf"]);
    await expect.element(page.getByText("cannot write D:\\out\\copy.pdf: access is denied")).toBeInTheDocument();
  });
});

describe("removing", () => {
  const removals = (shell: Shell) =>
    shell.callsOf("core_execute:remove_attachment").map((call) => (call.payload as { command: unknown }).command);

  it("removes at once, offers Undo and moves the focus to the next row", async () => {
    const shell = seed([attachment("plan.pdf"), attachment("notes.txt")]);
    await open();
    await removeButton("plan.pdf").click();
    await expect.poll(names).toEqual(["notes.txt"]);
    expect(removals(shell)).toEqual([{ type: "remove_attachment", node: "t1", sha256: contentHash("plan.pdf") }]);
    await expect.poll(toasts).toEqual(["Attachment removed"]);
    await expect.poll(() => document.activeElement?.getAttribute("aria-label")).toBe("Open notes.txt");
    expect(document.querySelector("[data-slot=toast-description]")?.textContent).toBe("plan.pdf");
    await page.getByRole("button", { name: "Undo" }).click();
    await expect.poll(names).toEqual(["notes.txt", "plan.pdf"]);
  });

  /** Starts to remove `plan.pdf`, and holds the removal until the returned function is called. */
  async function holdRemoval(shell: Shell) {
    let release = () => {};
    shell.state.gates.set("core_execute:remove_attachment", new Promise<void>((resolve) => (release = resolve)));
    await removeButton("plan.pdf").click();
    await expect.poll(() => removals(shell).length).toBe(1);
    return release;
  }

  it("leaves the focus on a control outside the section that got it during the removal", async () => {
    const shell = seed([attachment("plan.pdf"), attachment("notes.txt")]);
    await open();
    const release = await holdRemoval(shell);
    const title = page.getByRole("textbox", { name: "Title" });
    await title.click();
    release();
    await expect.poll(names).toEqual(["notes.txt"]);
    await pause();
    expect(document.activeElement).toBe(title.element());
  });

  it("moves the focus to the next row from the panel that holds the section", async () => {
    const shell = seed([attachment("plan.pdf"), attachment("notes.txt")]);
    await open();
    const release = await holdRemoval(shell);
    const panel = document.querySelector("[data-slot=drawer-popup]") as HTMLElement;
    panel.focus();
    expect(document.activeElement).toBe(panel);
    release();
    await expect.poll(() => document.activeElement?.getAttribute("aria-label")).toBe("Open notes.txt");
  });

  it("offers no Undo for a file the workspace no longer holds", async () => {
    const shell = seed([attachment("lost.txt")]);
    shell.state.missingContent.add(contentHash("lost.txt"));
    await open();
    await removeButton("lost.txt").click();
    await expect.poll(toasts).toEqual(["Attachment removed"]);
    await expect.poll(() => section().textContent).toBe("Attachments");
    await expect.element(page.getByRole("button", { name: "Undo" })).not.toBeInTheDocument();
    await expect.poll(() => document.activeElement?.getAttribute("aria-label")).toBe("Add attachment");
  });

  it("does not say that a removal failed when that cannot be told", async () => {
    const shell = seed([attachment("plan.pdf")]);
    await open();
    shell.state.writeFails.set("core_execute:remove_attachment", "unknown");
    await removeButton("plan.pdf").click();
    await expect.poll(toasts).toEqual(["It is not known whether the change was made"]);
    await pause();
    expect(toasts()).toEqual(["It is not known whether the change was made"]);
  });

  it("keeps the row and says why when the removal fails", async () => {
    const shell = seed([attachment("plan.pdf")]);
    shell.state.failNext.set("core_execute:remove_attachment", () => {
      throw { kind: "storage", message: "the disk is full" };
    });
    await open();
    await removeButton("plan.pdf").click();
    await expect.poll(toasts).toEqual(["Could not remove plan.pdf"]);
    expect(names()).toEqual(["plan.pdf"]);
  });
});
