// Page helpers that find elements the way a user of assistive technology does: by accessible role
// and name, never by CSS class or test ID. The lookup runs in the page, as a script of its own
// (a string, so that no transpiler helper is serialised with it).

const FIND = String.raw`
const [role, name, exact, within] = arguments;
const scope = within || document;

const IMPLICIT = {
  button: "button", a: "link", textarea: "textbox", select: "combobox", h1: "heading", h2: "heading",
  h3: "heading", h4: "heading", h5: "heading", h6: "heading", ul: "list", ol: "list", li: "listitem",
  nav: "navigation", dialog: "dialog", table: "table", tr: "row", th: "columnheader", td: "cell",
  aside: "complementary", main: "main", fieldset: "group", output: "status",
};
const INPUT = { button: "button", submit: "button", reset: "button", image: "button", checkbox: "checkbox",
  radio: "radio", search: "searchbox", range: "slider", number: "spinbutton" };
const FROM_CONTENT = new Set(["button", "link", "menuitem", "menuitemcheckbox", "menuitemradio", "option",
  "tab", "row", "cell", "gridcell", "columnheader", "rowheader", "heading", "checkbox", "radio", "switch",
  "treeitem", "tooltip", "listitem"]);

function hidden(el) {
  if (el.closest('[aria-hidden="true"], [inert]')) return true;
  const style = getComputedStyle(el);
  return style.display === "none" || style.visibility === "hidden";
}

function roleOf(el) {
  const explicit = el.getAttribute("role");
  if (explicit) return explicit.trim().split(/\s+/)[0];
  const tag = el.tagName.toLowerCase();
  if (tag === "input") {
    const type = (el.getAttribute("type") || "text").toLowerCase();
    return type === "hidden" ? null : INPUT[type] || "textbox";
  }
  if (tag === "a") return el.hasAttribute("href") ? "link" : null;
  if (tag === "img") return el.getAttribute("alt") === "" ? "presentation" : "img";
  if (tag === "section" || tag === "form") {
    return el.hasAttribute("aria-label") || el.hasAttribute("aria-labelledby")
      ? (tag === "form" ? "form" : "region") : null;
  }
  return IMPLICIT[tag] || null;
}

function content(node) {
  if (node.nodeType === 3) return node.nodeValue;
  if (node.nodeType !== 1 || hidden(node)) return "";
  const label = node.getAttribute("aria-label");
  if (label) return label;
  if (node.tagName === "IMG") return node.getAttribute("alt") || "";
  if (node.tagName === "INPUT" || node.tagName === "TEXTAREA") return node.value || "";
  let text = "";
  for (const child of node.childNodes) text += content(child);
  return getComputedStyle(node).display === "inline" ? text : " " + text + " ";
}

function squash(text) {
  return text.replace(/\s+/g, " ").trim();
}

function nameOf(el, role) {
  const by = el.getAttribute("aria-labelledby");
  if (by) {
    const text = by.split(/\s+/).map((id) => document.getElementById(id)).filter(Boolean)
      .map((target) => squash(content(target))).join(" ");
    if (text) return text;
  }
  const label = el.getAttribute("aria-label");
  if (label && label.trim()) return squash(label);
  if (el.labels && el.labels.length > 0) {
    return squash([...el.labels].map((each) => content(each)).join(" "));
  }
  if (el.tagName === "INPUT" && role === "button") return squash(el.value || "");
  if (el.tagName === "IMG") return squash(el.getAttribute("alt") || "");
  if (FROM_CONTENT.has(role)) {
    const text = squash(content(el));
    if (text) return text;
    const wrapper = el.closest("label");
    if (wrapper && (role === "checkbox" || role === "radio" || role === "switch")) {
      return squash(content(wrapper));
    }
  }
  return squash(el.getAttribute("title") || el.getAttribute("placeholder") || "");
}

function shown(el) {
  // An element with display: contents has no box of its own; its children are what is seen.
  return (el.getClientRects().length > 0 || getComputedStyle(el).display === "contents") && !hidden(el);
}

const found = [];
for (const el of scope.querySelectorAll("*")) {
  if (roleOf(el) !== role || !shown(el)) continue;
  const accessible = nameOf(el, role);
  if (name === null || (exact ? accessible === name : accessible.includes(name))) found.push(el);
}
return found;
`;

/**
 * An element named by its role and name, to look inside. It is found again on every lookup, so
 * that a part of the page that is drawn anew (a board column that loaded) does not leave a stale
 * element behind.
 */
export type Within = { role: string; name: string | null; partial?: boolean; within?: Within };

/** The element with this role and name, as a place to look inside (see `Within`). */
export function inside(
  role: string,
  name: string | null,
  options: { partial?: boolean; within?: Within } = {},
): Within {
  return { role, name, ...options };
}

/** Where to look and how to match. */
export type Lookup = {
  /** Matches the name as a substring instead of in full. */
  partial?: boolean;
  /** Looks inside this element only. */
  within?: Within;
  /** How long to wait for a match, in milliseconds. */
  timeout?: number;
};

/** Thrown when the place to look inside is not there (yet, or any more). */
class ScopeMissing extends Error {}

const POLL_MS = 100;
const SCOPE_TIMEOUT_MS = 1_000;
const DEFAULT_TIMEOUT_MS = 15_000;

type ElementReference = Parameters<WebdriverIO.Browser["$"]>[0];

async function matches(
  browser: WebdriverIO.Browser,
  role: string,
  name: string | null,
  lookup: Lookup,
): Promise<WebdriverIO.Element[]> {
  let scope: WebdriverIO.Element | null = null;
  if (lookup.within) {
    const { within } = lookup;
    try {
      scope = await find(browser, within.role, within.name, {
        partial: within.partial,
        within: within.within,
        timeout: SCOPE_TIMEOUT_MS,
      });
    } catch (error) {
      if (error instanceof NotFound) throw new ScopeMissing(error.message);
      throw error;
    }
  }
  const references = await browser.execute(FIND, role, name, lookup.partial !== true, scope);
  const found = await Promise.all((references as unknown as ElementReference[]).map((ref) => browser.$(ref)));
  return found;
}

/** Thrown when no element with the role and name appeared in time. */
class NotFound extends Error {}

function describe(role: string, name: string | null, lookup: Lookup): string {
  return `${role}${name === null ? "" : ` named ${lookup.partial ? "containing " : ""}"${name}"`}`;
}

/**
 * The one visible element with this role and name. Waits for it to appear, and fails when no
 * element appears in time or when more than one matches (a lookup that is not specific enough).
 */
export async function find(
  browser: WebdriverIO.Browser,
  role: string,
  name: string | null,
  lookup: Lookup = {},
): Promise<WebdriverIO.Element> {
  const timeout = lookup.timeout ?? DEFAULT_TIMEOUT_MS;
  const deadline = Date.now() + timeout;
  for (;;) {
    let found: WebdriverIO.Element[] = [];
    try {
      found = await matches(browser, role, name, lookup);
    } catch (error) {
      // An element that went away between the lookup and the read of its reference: look again.
      if (Date.now() > deadline) throw error;
    }
    if (found.length === 1) return found[0] as WebdriverIO.Element;
    if (found.length > 1) {
      throw new Error(`${found.length} elements match ${describe(role, name, lookup)}, expected one`);
    }
    if (Date.now() > deadline) {
      throw new NotFound(`no ${describe(role, name, lookup)} appeared within ${timeout} ms`);
    }
    await new Promise((resolve) => setTimeout(resolve, POLL_MS));
  }
}

/** The visible elements with this role and name, as they are now (no waiting). */
export function findAll(
  browser: WebdriverIO.Browser,
  role: string,
  name: string | null,
  lookup: Lookup = {},
): Promise<WebdriverIO.Element[]> {
  return matches(browser, role, name, lookup);
}

/** Waits until no element has this role and name. */
export async function waitForGone(
  browser: WebdriverIO.Browser,
  role: string,
  name: string | null,
  lookup: Lookup = {},
): Promise<void> {
  const timeout = lookup.timeout ?? DEFAULT_TIMEOUT_MS;
  const deadline = Date.now() + timeout;
  for (;;) {
    try {
      if ((await matches(browser, role, name, lookup)).length === 0) return;
    } catch (error) {
      // Nothing is found where there is no place to look.
      if (error instanceof ScopeMissing) return;
      // An element replaced while it was read: look again, until the time is up.
      if (Date.now() > deadline) throw error;
    }
    if (Date.now() > deadline) {
      throw new Error(`${describe(role, name, lookup)} was still there after ${timeout} ms`);
    }
    await new Promise((resolve) => setTimeout(resolve, POLL_MS));
  }
}

/** Waits until `check` is true, polling; `what` names what was waited for, in the failure. */
export async function waitFor(
  browser: WebdriverIO.Browser,
  what: string,
  check: () => Promise<boolean>,
  timeout = DEFAULT_TIMEOUT_MS,
): Promise<void> {
  await browser.waitUntil(
    async () => {
      try {
        return await check();
      } catch {
        // An element that was replaced while it was read: the next poll looks again.
        return false;
      }
    },
    { timeout, interval: POLL_MS, timeoutMsg: `${what} did not happen within ${timeout} ms` },
  );
}

/** The text of the one element with this role and name, read again each time it is asked. */
export async function textOf(
  browser: WebdriverIO.Browser,
  role: string,
  name: string | null,
  lookup: Lookup = {},
): Promise<string> {
  return (await find(browser, role, name, lookup)).getText();
}
