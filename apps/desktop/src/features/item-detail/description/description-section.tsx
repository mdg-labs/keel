import { type ReactNode, useCallback, useEffect, useState } from "react";
import { Skeleton } from "@/components/ui/skeleton";
import { ErrorState } from "@/features/shell/states";
import type { ItemDetail_Serialize, NodeId } from "@/lib/bindings.gen";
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
    <div aria-label="Loading description" className="flex flex-col gap-2" role="status">
      <Skeleton className="h-28 w-full" />
    </div>
  );
}

/**
 * The description of an item, edited as Markdown source and saved while it is typed (see
 * `DescriptionSaver`). `initial` is the description the item had when the section was shown; the
 * saver reads the item again when it changes and merges what it finds into the editor, without
 * touching what is typed.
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

  let body: ReactNode;
  if (editor.status === "failed") {
    return (
      <div className="flex flex-col gap-2">
        <h3 className="font-medium text-sm">Description</h3>
        <ErrorState
          error={{ message: editor.message }}
          onRetry={retry}
          title="The description editor could not be loaded"
        />
      </div>
    );
  }
  if (editor.status === "loading") body = <LoadingDescription />;
  else {
    const { DescriptionEditor } = editor.module;
    body = (
      <div
        className="relative w-full rounded-lg border border-input bg-background not-dark:bg-clip-padding text-base shadow-xs/5 ring-ring/24 transition-shadow has-focus-visible:border-ring has-focus-visible:ring-[3px] has-[[aria-invalid]]:border-destructive/36 has-focus-visible:has-[[aria-invalid]]:border-destructive/64 has-focus-visible:has-[[aria-invalid]]:ring-destructive/16 has-focus-visible:shadow-none sm:text-sm dark:bg-input/32 dark:has-[[aria-invalid]]:ring-destructive/24"
        data-slot="description-frame"
      >
        <DescriptionEditor host={saver} initial={saver.held()} invalid={state.status === "failed"} />
      </div>
    );
  }

  return (
    <div className="flex flex-col gap-2">
      <h3 className="font-medium text-sm">Description</h3>
      {body}
      {state.status === "failed" ? (
        <ErrorState
          error={{ message: state.message }}
          onRetry={() => saver.retry()}
          title="The description could not be saved"
        />
      ) : null}
    </div>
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
