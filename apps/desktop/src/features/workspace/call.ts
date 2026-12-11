import { useCallback, useEffect, useState } from "react";
import {
  commands,
  type Command_Deserialize,
  events,
  type Executed_Serialize,
  type Query_Deserialize,
  type QueryResult_Serialize,
} from "@/lib/bindings.gen";

/** Why a request did not give a result, as text for the screen. */
export type Failure = {
  message: string;
  /** The workspace was written by a newer Keel: it can be read and not changed. */
  readOnly: boolean;
};

export type Outcome<T> = { ok: true; data: T } | { ok: false; failure: Failure };

/** The error of a command of the shell: a `CommandError` or a `KeelError` (ADR-0008). */
type TypedError = { kind: string; message: string };
type Typed<T, E extends TypedError> =
  | { status: "ok"; data: T }
  | { status: "error"; error: E };

function isTypedError(error: unknown): error is TypedError {
  return (
    typeof error === "object" &&
    error !== null &&
    "kind" in error &&
    typeof error.kind === "string" &&
    "message" in error &&
    typeof error.message === "string"
  );
}

function failed<T>(message: string, readOnly = false): Outcome<T> {
  return { ok: false, failure: { message, readOnly } };
}

/**
 * Settles a call of a generated binding into a value the screen can render. Three kinds of
 * failure end up as a `Failure`: the typed error of the command, an `error` that is not an object
 * with a `kind` (Tauri rejects framework failures such as an unknown command with a plain string,
 * ADR-0008), and a promise that rejects.
 */
export async function call<T, E extends TypedError>(
  request: Promise<Typed<T, E>>,
): Promise<Outcome<T>> {
  try {
    const result = await request;
    if (result.status === "ok") return { ok: true, data: result.data };
    if (isTypedError(result.error)) {
      return failed(result.error.message, result.error.kind === "read_only");
    }
    return failed(`The app could not run the command: ${String(result.error)}`);
  } catch (error) {
    return failed(`The command did not finish: ${String(error)}`);
  }
}

/** Runs a core command and settles what it answers. */
export function execute(command: Command_Deserialize): Promise<Outcome<Executed_Serialize>> {
  return call(commands.coreExecute(command));
}

type Answer<K extends QueryResult_Serialize["type"]> = Extract<
  QueryResult_Serialize,
  { type: K }
>["value"];

/**
 * Asks the core a query and settles the kind of answer the query is documented to give. An answer
 * of another kind is a failure, never an empty value.
 */
export async function ask<K extends QueryResult_Serialize["type"]>(
  query: Query_Deserialize,
  answer: K,
): Promise<Outcome<Answer<K>>> {
  const outcome = await call(commands.coreQuery(query));
  if (!outcome.ok) return outcome;
  if (outcome.data.type !== answer) {
    return failed(`The core answered ${query.type} with ${outcome.data.type}, not ${answer}`);
  }
  return { ok: true, data: outcome.data.value as Answer<K> };
}

export type Loaded<T> =
  | { status: "loading" }
  | { status: "ready"; data: T }
  | { status: "error"; failure: Failure };

/**
 * Loads a value when it mounts and again on `reload`. `load` is told whether it is a load after
 * the first. While a reload is under way the earlier value stays; a failed load replaces it with
 * the error, never with an empty value. `load` has to be stable (`useCallback`).
 */
export function useLoaded<T>(load: (again: boolean) => Promise<Outcome<T>>) {
  const [state, setState] = useState<Loaded<T>>({ status: "loading" });
  const [generation, setGeneration] = useState(0);

  useEffect(() => {
    let current = true;
    void load(generation > 0).then((outcome) => {
      if (!current) return;
      setState(
        outcome.ok
          ? { status: "ready", data: outcome.data }
          : { status: "error", failure: outcome.failure },
      );
    });
    return () => {
      current = false;
    };
  }, [load, generation]);

  const reload = useCallback(() => setGeneration((value) => value + 1), []);
  return { state, reload };
}

/** Calls `onChange` whenever the core reports a change (`core-changed`). */
export function useCoreChanged(onChange: () => void) {
  useEffect(() => {
    let active = true;
    let unlisten: (() => void) | undefined;
    events.coreChanged.listen(() => onChange()).then(
      (stop) => {
        if (active) unlisten = stop;
        else stop();
      },
      (error: unknown) => {
        console.error("Keel: cannot listen for core-changed", error);
      },
    );
    return () => {
      active = false;
      unlisten?.();
    };
  }, [onChange]);
}

/** Runs a write: tracks that it is pending and what it failed with. */
export function useAction<A>(run: (argument: A) => Promise<Outcome<unknown>>) {
  const [pending, setPending] = useState(false);
  const [failure, setFailure] = useState<Failure | null>(null);

  const start = useCallback(
    async (argument: A): Promise<boolean> => {
      setPending(true);
      setFailure(null);
      const outcome = await run(argument);
      setPending(false);
      if (!outcome.ok) setFailure(outcome.failure);
      return outcome.ok;
    },
    [run],
  );
  const clear = useCallback(() => setFailure(null), []);
  return { start, pending, failure, clear };
}
