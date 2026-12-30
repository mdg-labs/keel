import { type ReactNode, useCallback, useEffect, useState } from "react";
import { Skeleton } from "@/components/ui/skeleton";
import { Delayed, ErrorState } from "@/features/shell/states";
import type { ItemDetail_Serialize, NodeId } from "@/lib/bindings.gen";
import { useReadOnly } from "@/lib/read-only";
import { PanelSection } from "../panel-section";
import { SAVE_DELAY_MS, useDescriptionSaver } from "./use-save";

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

/**
 * The description of an item, edited as Markdown source and saved while it is typed (see
 * `DescriptionSaver`). `initial` is the description the item had when the section was shown; the
 * saver reads the item again when it changes. An editor that is being edited (it has focus, or
 * holds typed text that is not saved) keeps its text, and that text is saved; otherwise it takes
 * the text of the core over whole. In a read-only workspace the text is shown and selectable,
 * cannot be typed into and is not sent.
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
      <div
        className="relative w-full rounded-card border border-transparent bg-transparent text-sm ring-ring/24 transition-shadow has-focus-visible:border-ring has-focus-visible:bg-background has-focus-visible:ring-[3px] has-[[aria-invalid]]:border-destructive/36 has-focus-visible:has-[[aria-invalid]]:border-destructive/64 has-focus-visible:has-[[aria-invalid]]:ring-destructive/16 dark:has-focus-visible:bg-background dark:has-[[aria-invalid]]:ring-destructive/24"
        data-slot="description-frame"
      >
        <DescriptionEditor
          host={saver}
          initial={saver.held()}
          invalid={state.status === "failed"}
          readOnly={readOnly}
        />
      </div>
    );
  }

  return (
    <PanelSection title="Description">
      {body}
      {state.status === "failed" ? (
        <ErrorState
          error={{ message: state.message }}
          onRetry={() => saver.retry()}
          title="The description could not be saved"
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
