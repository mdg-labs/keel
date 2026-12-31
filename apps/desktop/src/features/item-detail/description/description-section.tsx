import { PencilIcon } from "lucide-react";
import {
  type KeyboardEvent,
  type MouseEvent,
  type ReactNode,
  useCallback,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import { flushSync } from "react-dom";
import { Button } from "@/components/ui/button";
import { Skeleton } from "@/components/ui/skeleton";
import { Delayed, ErrorState } from "@/features/shell/states";
import type { ItemDetail_Serialize, NodeId } from "@/lib/bindings.gen";
import { useReadOnly } from "@/lib/read-only";
import { cn } from "@/lib/utils";
import { PanelSection } from "../panel-section";
import { WithTooltip } from "../property-row";
import type { EditorHandle } from "./editor";
import { MarkdownText } from "./markdown";
import { normalizeBreaks, PLACEHOLDER, sourceOffset } from "./text";
import { type EditorHost, SAVE_DELAY_MS, useDescriptionSaver } from "./use-save";

type EditorModule = typeof import("./editor");

/** Loads the editor module (CodeMirror is about 170 KB gzipped, so it stays out of the main bundle). */
export type LoadEditor = () => Promise<EditorModule>;

let loaded: EditorModule | null = null;
let loading: Promise<EditorModule> | null = null;

/** The module of the editor, loaded once; a failed load is tried again by the next call. */
const loadEditor: LoadEditor = () => {
  loading ??= import("./editor").then(
    (module) => {
      loaded = module;
      return module;
    },
    (error: unknown) => {
      loading = null;
      throw error;
    },
  );
  return loading;
};

type Editor = { status: "loading" } | { status: "failed"; message: string } | { status: "ready"; module: EditorModule };

function useEditorModule(load: LoadEditor): { editor: Editor; retry: () => void } {
  const [attempt, setAttempt] = useState(0);
  const [editor, setEditor] = useState<Editor>(() =>
    load === loadEditor && loaded ? { status: "ready", module: loaded } : { status: "loading" },
  );

  useEffect(() => {
    let current = true;
    load().then(
      (module) => {
        if (current) setEditor({ status: "ready", module });
      },
      (error: unknown) => {
        if (current) {
          setEditor({ status: "failed", message: error instanceof Error ? error.message : String(error) });
        }
      },
    );
    return () => {
      current = false;
    };
  }, [load, attempt]);

  const retry = useCallback(() => {
    setEditor({ status: "loading" });
    setAttempt((previous) => previous + 1);
  }, []);
  return { editor, retry };
}

function LoadingDescription() {
  return (
    <Delayed>
      <div aria-label="Loading description" className="flex flex-col gap-2" role="status">
        <Skeleton className="h-28 w-full" />
      </div>
    </Delayed>
  );
}

/** The box the rendered text and the editor share, so that the text does not move between them. */
const FRAME = "w-full rounded-card border border-transparent text-sm ring-ring/24 transition-shadow";

/** The offset in `source` of the character drawn at a point of `view`, when that can be told. */
function caretAt(view: Element, source: string, x: number, y: number): number | undefined {
  const at = document.caretPositionFromPoint(x, y);
  if (!at || at.offsetNode.nodeType !== Node.TEXT_NODE || !view.contains(at.offsetNode)) return undefined;
  return sourceOffset(source, at.offsetNode.textContent ?? "", at.offset);
}

/**
 * The description of an item. While it is not being edited its Markdown is shown formatted; a
 * click or Enter on it, or the "Edit" action of the header, opens the source in the editor, and
 * leaving the editor or Escape in it brings the formatted text back.
 *
 * The source is saved while it is typed (see `DescriptionSaver`). `initial` is the description the
 * item had when the section was shown; the saver reads the item again when it changes. An editor
 * that is being edited (it has focus, or holds typed text that is not saved) keeps its text, and
 * that text is saved; otherwise it takes the text of the core over whole. The formatted view draws
 * the text of the editor, so the editor stays mounted, hidden, beside it. It stays on show in place
 * of the view while the text in it is not the core's and will not be sent as things are: its save
 * was refused, or the workspace is read-only. In a read-only workspace the text cannot be edited.
 */
export function DescriptionSection({
  itemId,
  itemKey,
  initial,
  load = loadEditor,
  delay = SAVE_DELAY_MS,
}: {
  itemId: NodeId;
  itemKey: string;
  initial: string;
  load?: LoadEditor;
  /** How long typing has to pause before the text is sent. */
  delay?: number;
}) {
  const { saver, state } = useDescriptionSaver(itemId, itemKey, initial, delay);
  const { editor, retry } = useEditorModule(load);
  const readOnly = useReadOnly();
  const handle = useRef<EditorHandle>(null);
  const frame = useRef<HTMLDivElement>(null);
  const view = useRef<HTMLDivElement>(null);
  const pointerDown = useRef(false);
  const [editing, setEditing] = useState(false);
  /** The text of the editor. */
  const [text, setText] = useState(() => saver.held());

  const failed = state.status === "failed";
  const unsent = readOnly && normalizeBreaks(text) !== normalizeBreaks(saver.held());
  const viewable = !failed && !unsent;
  const showView = viewable && !editing;
  // The hidden view keeps what it last drew, so that typing does not render the text again.
  const [drawn, setDrawn] = useState(text);
  if (showView && drawn !== text) setDrawn(text);
  const empty = drawn.trim() === "";

  useEffect(() => {
    const down = () => {
      pointerDown.current = true;
    };
    const up = () => {
      pointerDown.current = false;
    };
    window.addEventListener("pointerdown", down, true);
    window.addEventListener("pointerup", up, true);
    window.addEventListener("pointercancel", up, true);
    return () => {
      window.removeEventListener("pointerdown", down, true);
      window.removeEventListener("pointerup", up, true);
      window.removeEventListener("pointercancel", up, true);
    };
  }, []);

  // Ends editing once focus is somewhere else.
  const leave = useCallback(() => {
    // A window that loses focus blurs the editor and leaves it the active element.
    if (frame.current?.contains(document.activeElement)) return;
    // Never at once: the focus is between two elements, and the panel takes it when the one it
    // was on goes away before the next one has it.
    const close = () => {
      setTimeout(() => {
        if (!frame.current?.contains(document.activeElement)) setEditing(false);
      });
    };
    if (!pointerDown.current) {
      close();
      return;
    }
    // The view is not as high as the editor: it waits until the click that took the focus is over,
    // so that what is under the pointer does not move away from it.
    const released = () => {
      window.removeEventListener("pointerup", released, true);
      window.removeEventListener("pointercancel", released, true);
      close();
    };
    window.addEventListener("pointerup", released, true);
    window.addEventListener("pointercancel", released, true);
  }, []);

  const [host] = useState<EditorHost>(() => ({
    attach(port, attached) {
      setText(attached);
      saver.attach(port, attached);
    },
    detach: (port) => saver.detach(port),
    edited(next, byUser) {
      setText(next);
      saver.edited(next, byUser);
    },
    focused() {
      setEditing(true);
      saver.focused();
    },
    blurred() {
      saver.blurred();
      leave();
    },
  }));

  // One of the view and the editor is on show. The one that comes is shown before the focus moves
  // to it and the one that goes is hidden after: the focus is never on nothing, where the panel
  // would take it. It moves when Escape closes the editor and when a failed save brings it back.
  useLayoutEffect(() => {
    const rendered = view.current;
    const box = frame.current;
    if (!rendered || !box) return;
    const [next, last] = showView ? [rendered, box] : [box, rendered];
    next.hidden = false;
    if (last.contains(document.activeElement)) {
      if (showView) rendered.focus();
      else handle.current?.focus();
    }
    last.hidden = true;
    if (showView && empty && readOnly) rendered.hidden = true;
  });

  function edit(caret?: number) {
    flushSync(() => setEditing(true));
    handle.current?.focus(caret);
  }

  function onViewClick(event: MouseEvent<HTMLDivElement>) {
    if (readOnly || (event.target as Element).closest("[role=link]")) return;
    // A drag over the text selects it to be copied.
    if (window.getSelection()?.isCollapsed === false) return;
    edit(caretAt(event.currentTarget, normalizeBreaks(drawn), event.clientX, event.clientY));
  }

  function onViewKeyDown(event: KeyboardEvent<HTMLDivElement>) {
    if (readOnly || event.target !== event.currentTarget) return;
    if (event.key !== "Enter" || event.nativeEvent.isComposing) return;
    // The editor gets the focus during this key press and would take it as a line break.
    event.preventDefault();
    edit();
  }

  function onEditorKeyDown(event: KeyboardEvent<HTMLDivElement>) {
    if (event.key !== "Escape" || event.nativeEvent.isComposing || !viewable) return;
    // This press closes the editor; the panel is closed by the next one.
    event.preventDefault();
    event.stopPropagation();
    setEditing(false);
  }

  let body: ReactNode;
  if (editor.status === "failed") {
    return (
      <PanelSection title="Description">
        <ErrorState
          error={{ message: editor.message }}
          onRetry={retry}
          title="The description editor could not be loaded"
        />
      </PanelSection>
    );
  }
  if (editor.status === "loading") body = <LoadingDescription />;
  else {
    const { DescriptionEditor } = editor.module;
    body = (
      <>
        <div
          aria-label="Description"
          className={cn(
            FRAME,
            "wrap-break-word px-3 py-2 leading-5.5 outline-hidden focus-visible:border-ring focus-visible:bg-background focus-visible:ring-[3px]",
            !readOnly && "cursor-text",
          )}
          data-slot="description-view"
          onClick={onViewClick}
          onKeyDown={onViewKeyDown}
          ref={view}
          role="group"
          tabIndex={readOnly ? -1 : 0}
        >
          {empty ? <p className="text-muted-foreground">{PLACEHOLDER}</p> : <MarkdownText text={drawn} />}
        </div>
        <div
          className={cn(
            FRAME,
            "relative bg-transparent has-focus-visible:border-ring has-focus-visible:bg-background has-focus-visible:ring-[3px] has-[[aria-invalid]]:border-destructive/36 has-focus-visible:has-[[aria-invalid]]:border-destructive/64 has-focus-visible:has-[[aria-invalid]]:ring-destructive/16 dark:has-focus-visible:bg-background dark:has-[[aria-invalid]]:ring-destructive/24",
          )}
          data-slot="description-frame"
          onKeyDown={onEditorKeyDown}
          ref={frame}
        >
          <DescriptionEditor
            handle={handle}
            host={host}
            initial={saver.held()}
            invalid={failed}
            readOnly={readOnly}
          />
        </div>
      </>
    );
  }

  return (
    <PanelSection
      action={
        editor.status === "ready" && showView && !readOnly ? (
          <WithTooltip label="Edit description">
            <Button aria-label="Edit description" onClick={() => edit()} size="icon-sm" variant="ghost">
              <PencilIcon />
            </Button>
          </WithTooltip>
        ) : null
      }
      title="Description"
    >
      {body}
      {state.status === "failed" ? (
        <ErrorState
          error={{ message: state.message }}
          onRetry={() => {
            // The button goes away with the failure: the focus stays with the text.
            handle.current?.focus();
            saver.retry();
          }}
          title={
            state.unknown
              ? "It is not known whether the description was saved"
              : "The description could not be saved"
          }
        />
      ) : null}
    </PanelSection>
  );
}

/** The `description` slot of the detail panel. */
export function descriptionSlot(options: { load?: LoadEditor; delay?: number } = {}): (detail: ItemDetail_Serialize) => ReactNode {
  return (detail) => (
    <DescriptionSection
      itemId={detail.node.id}
      itemKey={detail.node.key}
      key={detail.node.id}
      delay={options.delay}
      load={options.load}
      initial={detail.description}
    />
  );
}
