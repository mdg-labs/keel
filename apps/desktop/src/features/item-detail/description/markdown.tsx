import { Marked, type Token, type Tokens } from "marked";
import { memo, type ReactNode } from "react";
import { Checkbox } from "@/components/ui/checkbox";
import { toastManager } from "@/components/ui/toast";
import { isOpenableUrl } from "../fields/field-value";
import { openInBrowser } from "../fields/url";
import { fitsToParse, MAX_DEPTH, withoutDirectionControls } from "./text";

const markdown = new Marked({ gfm: true });

/** A character reference of HTML, which Markdown reads as the character it names. */
const ENTITY = /&(?:#\d{1,7}|#[xX][\da-fA-F]{1,6}|[a-zA-Z][a-zA-Z\d]{1,31});/g;

// The parser is only ever given one character reference, never text of the description.
// A reference can name a direction control, which is taken out like a written one.
const decode = (text: string) =>
  withoutDirectionControls(
    text.replace(ENTITY, (entity) => new DOMParser().parseFromString(entity, "text/html").body.textContent ?? entity),
  );

/** What an image is called where it would be. */
const imageName = (image: Tokens.Image) => decode(image.text) || "Image";

/** The text `inline` draws for `tokens`, without its formatting. */
function plain(tokens: Token[]): string {
  return tokens
    .map((token) => {
      if (token.type === "image") return imageName(token as Tokens.Image);
      if (token.type === "br") return "\n";
      if ("tokens" in token && token.tokens) return plain(token.tokens);
      if (token.type === "text") return decode(token.text);
      if (token.type === "codespan" || token.type === "escape") return String(token.text);
      return token.raw;
    })
    .join("");
}

/**
 * The address `href` leads to, as a browser reads it, all of it ASCII: a host in punycode, any
 * other such character percent-encoded, and no user name, which would pass for the host. `full` is
 * that address and `short` is it without the slash of an empty path, as addresses are written.
 */
function addressOf(href: string): { full: string; short: string } {
  try {
    const url = new URL(href);
    url.username = "";
    url.password = "";
    const bare = url.pathname === "/" && url.search === "" && url.hash === "";
    return { full: url.href, short: bare ? url.href.slice(0, -1) : url.href };
  } catch {
    // No browser reads it as an address; it is still written with nothing that draws as something else.
    const encoded = encodeURI(href.replace(/\p{Surrogate}/gu, "\uFFFD"));
    return { full: encoded, short: encoded };
  }
}

/** Whether `words` are the address, with or without its scheme, and nothing else. */
const isItself = (words: string, { full, short }: ReturnType<typeof addressOf>) =>
  [full, short].some((address) => [words, `https://${words}`, `http://${words}`].includes(address));

function open(href: string) {
  openInBrowser(href).catch((error: unknown) => {
    toastManager.add({
      type: "error",
      title: "The link could not be opened",
      description: error instanceof Error ? error.message : String(error),
    });
  });
}

/** Where a link goes, written after its words. */
function Destination({ href }: { href: string }) {
  return (
    <>
      {" ("}
      <bdi dir="ltr">{href}</bdi>
      {")"}
    </>
  );
}

/**
 * The words of a link and the address written after them, in one box that is laid out from left to
 * right. The text around the box takes it for one character without a direction of its own, and
 * where the box takes more than one line it has those lines to itself: nothing from outside is drawn
 * inside it. The line of struck text does not carry into such a box, so the box draws it itself.
 */
function WithAddress({ children }: { children: ReactNode }) {
  return (
    <span className="inline-block max-w-full align-top in-[del]:line-through" dir="ltr">
      {children}
    </span>
  );
}

/**
 * A link of a description. Only an address the system browser may be asked to open is a link; any
 * other is written out as text. The element has no `href`, so the webview has nothing to follow,
 * whichever button or key is used on it. Unless the words of a link are the address it leads to
 * (see `addressOf`), that address is written after them, so it is on the screen whatever the words
 * say, and it keeps its place after them (see `WithAddress`).
 */
function Link({ written, words, children }: { written: string; words: string; children: ReactNode }) {
  const href = decode(written);
  if (!isOpenableUrl(href)) {
    const said = href === "" || href === words || href === `mailto:${words}`;
    return said ? (
      <bdi>{children}</bdi>
    ) : (
      <WithAddress>
        <bdi>{children}</bdi>
        <Destination href={href} />
      </WithAddress>
    );
  }
  const address = addressOf(href);
  const link = (
    <a
      className="cursor-pointer rounded-sm text-brand-text underline underline-offset-4 outline-hidden focus-visible:ring-2 focus-visible:ring-brand-ring"
      onClick={(event) => {
        event.preventDefault();
        open(href);
      }}
      onKeyDown={(event) => {
        if (event.key !== "Enter" || event.nativeEvent.isComposing) return;
        event.preventDefault();
        // A key held down is one press.
        if (event.repeat) return;
        open(href);
      }}
      role="link"
      tabIndex={0}
      title={address.short}
    >
      <bdi>{children}</bdi>
    </a>
  );
  if (isItself(words, address)) return link;
  return (
    <WithAddress>
      {link}
      <span className="text-muted-foreground">
        <Destination href={address.short} />
      </span>
    </WithAddress>
  );
}

function TaskBox({ checked }: { checked: boolean }) {
  return (
    <Checkbox
      aria-label={checked ? "Done" : "Not done"}
      checked={checked}
      className="me-1.5 translate-y-0.5 data-disabled:cursor-text data-disabled:opacity-100"
      disabled
    />
  );
}

/** The inline content of a block. Every string of it is drawn as text by React. */
function inline(tokens: Token[], inLink = false): ReactNode {
  return tokens.map((token, index) => {
    // The list of tokens is rebuilt whole from the text, so the position identifies a token.
    const key = index;
    switch (token.type) {
      case "text":
        return (
          <span key={key}>
            {(token as Tokens.Text).tokens ? inline((token as Tokens.Text).tokens!, inLink) : decode(token.text)}
          </span>
        );
      case "escape":
        return <span key={key}>{token.text}</span>;
      case "strong":
        return (
          <strong className="font-semibold" key={key}>
            {inline(token.tokens!, inLink)}
          </strong>
        );
      case "em":
        return <em key={key}>{inline(token.tokens!, inLink)}</em>;
      case "del":
        return <del key={key}>{inline(token.tokens!, inLink)}</del>;
      case "codespan":
        return (
          <code className="rounded-sm bg-muted px-1 font-mono" key={key}>
            {token.text}
          </code>
        );
      // A break in the words of a link would let surrounding text be drawn between them and the address.
      case "br":
        return inLink ? " " : <br key={key} />;
      case "checkbox":
        return <TaskBox checked={(token as Tokens.Checkbox).checked} key={key} />;
      case "link": {
        const link = token as Tokens.Link;
        // A link inside the words of a link would open two addresses at once: it is words only.
        if (inLink) return <span key={key}>{inline(link.tokens, true)}</span>;
        return (
          <Link key={key} words={plain(link.tokens)} written={link.href}>
            {inline(link.tokens, true)}
          </Link>
        );
      }
      // No image is loaded: a picture is named, and linked to where that is possible.
      case "image": {
        const image = token as Tokens.Image;
        const name = imageName(image);
        if (inLink) return <span key={key}>{name}</span>;
        return isOpenableUrl(decode(image.href)) ? (
          <Link key={key} words={name} written={image.href}>
            {name}
          </Link>
        ) : (
          <span key={key}>{name}</span>
        );
      }
      // Raw HTML, and anything else the parser may name, is shown as it is written.
      default:
        return <span key={key}>{token.raw}</span>;
    }
  });
}

const HEADINGS = ["h4", "h5", "h6", "h6", "h6", "h6"] as const;

function block(token: Token, key: number): ReactNode {
  switch (token.type) {
    case "space":
    case "def":
      return null;
    case "paragraph":
      return <p key={key}>{inline(token.tokens!)}</p>;
    // The text of an item in a list without blank lines.
    case "text":
      return <span key={key}>{inline([token])}</span>;
    case "checkbox":
      return <TaskBox checked={(token as Tokens.Checkbox).checked} key={key} />;
    case "heading": {
      // The panel's sections are headings of level 3, so the description's start below them.
      const Heading = HEADINGS[(token as Tokens.Heading).depth - 1] ?? "h6";
      return (
        <Heading className="pt-1 font-semibold" key={key}>
          {inline(token.tokens!)}
        </Heading>
      );
    }
    case "code":
      return (
        <pre className="overflow-x-auto rounded-control bg-muted px-2 py-1.5 font-mono" key={key}>
          <code>{token.text}</code>
        </pre>
      );
    case "blockquote":
      return (
        <blockquote className="space-y-2 border-s-2 ps-3 text-muted-foreground" key={key}>
          {(token as Tokens.Blockquote).tokens.map(block)}
        </blockquote>
      );
    case "list": {
      const list = token as Tokens.List;
      const items = list.items.map((item, index) => (
        <li className={item.task ? "list-none" : undefined} key={index}>
          {item.tokens.map(block)}
        </li>
      ));
      return list.ordered ? (
        <ol className="list-decimal ps-6" key={key} start={list.start || 0}>
          {items}
        </ol>
      ) : (
        <ul className="list-disc ps-6" key={key}>
          {items}
        </ul>
      );
    }
    case "hr":
      return <hr key={key} />;
    case "table": {
      const table = token as Tokens.Table;
      const cell = (written: Tokens.TableCell, index: number) => {
        const Cell = written.header ? "th" : "td";
        const side = written.align === "right" ? "text-right" : written.align === "center" ? "text-center" : "text-left";
        return (
          <Cell className={`border px-2 py-1 ${side}`} key={index}>
            {inline(written.tokens)}
          </Cell>
        );
      };
      return (
        <div className="overflow-x-auto" key={key}>
          <table className="border-collapse">
            <thead>
              <tr>{table.header.map(cell)}</tr>
            </thead>
            <tbody>
              {table.rows.map((row, index) => (
                <tr key={index}>{row.map(cell)}</tr>
              ))}
            </tbody>
          </table>
        </div>
      );
    }
    // Raw HTML, and anything else the parser may name, is shown as it is written.
    default:
      return (
        <p className="whitespace-pre-wrap" key={key}>
          {token.raw.replace(/\n+$/, "")}
        </p>
      );
  }
}

/** How many tokens are drawn: each makes elements, and no one reads this many. */
const MAX_TOKENS = 20_000;
/** How long the addresses of all links may be together: a reference gives many links one address. */
const MAX_ADDRESSES = 100_000;

/** What is nested in a token: the items of a list, the cells of a table, or its own tokens. */
function nested(token: Token | Tokens.TableCell): (Token | Tokens.TableCell)[] {
  if (!("type" in token)) return token.tokens;
  if (token.type === "list") return (token as Tokens.List).items;
  if (token.type === "table") return [...(token as Tokens.Table).header, ...(token as Tokens.Table).rows.flat()];
  return ("tokens" in token && token.tokens) || [];
}

/** Whether the tokens are few and shallow enough to be drawn. */
function drawable(tokens: Token[]): boolean {
  let count = 0;
  let addresses = 0;
  const fits = (list: (Token | Tokens.TableCell)[], depth: number): boolean =>
    depth <= MAX_DEPTH &&
    list.every((token) => {
      count += 1;
      if ("type" in token && (token.type === "link" || token.type === "image")) {
        addresses += (token as Tokens.Link).href.length;
      }
      return count <= MAX_TOKENS && addresses <= MAX_ADDRESSES && fits(nested(token), depth + 1);
    });
  return fits(tokens, 0);
}

/**
 * The Markdown of a description, formatted. The text is split into tokens and each token is drawn
 * as React elements, so no string of the description is ever read as HTML.
 */
export const MarkdownText = memo(function MarkdownText({ text }: { text: string }) {
  let tokens: Token[] | null = null;
  try {
    // Every string of the tokens comes from this or from `decode`: none holds a direction control.
    const source = withoutDirectionControls(text);
    if (fitsToParse(source)) {
      const parsed = markdown.lexer(source);
      if (drawable(parsed)) tokens = parsed;
    }
  } catch {
    // The parser itself gives up on a text nested some thousand deep.
  }
  // Such a text is shown as it is written.
  return (
    <div className="space-y-2">{tokens ? tokens.map(block) : <p className="whitespace-pre-wrap">{text}</p>}</div>
  );
});
