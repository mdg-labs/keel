import { useState } from "react";
import { Alert, AlertAction, AlertDescription } from "@/components/ui/alert";
import { Button } from "@/components/ui/button";
import type { LocalDate, NodeId } from "@/lib/bindings.gen";
import { ask } from "@/lib/core";
import { type Condition, itemsFilter } from "./ast";

/** The most rows the check reads: the most one page holds (`MAX_PAGE_LIMIT`). */
const CHECK_LIMIT = 1000;

/**
 * Tells the user when a quick add made an item that the filter bar's conditions hide. After each
 * create, `onCreated` asks the core whether the new item is among the matches of the conditions
 * (by its title, then by its ID); a check that fails counts as "hidden", because the item may well
 * be. The notice goes away when the conditions change.
 */
export function useHiddenNotice(
  projectId: NodeId,
  conditions: readonly Condition[],
  today: LocalDate,
  onClear: () => void,
) {
  // The conditions the last create was hidden under: the notice is shown for those only, so it
  // goes away when they change.
  const [hiddenUnder, setHiddenUnder] = useState<string | null>(null);
  const conditionsKey = JSON.stringify(conditions);

  async function onCreated(id: string, title: string) {
    if (conditions.length === 0) return;
    const raisedUnder = conditionsKey;
    let visible: boolean;
    try {
      const page = await ask(
        {
          type: "items",
          filter: itemsFilter(projectId, conditions, today, [
            { type: "predicate", value: { type: "title", op: "equals", value: title } },
          ]),
          sort: [{ key: { type: "rank" }, direction: "ascending" }],
          page: { limit: CHECK_LIMIT, offset: 0 },
        },
        "items",
      );
      visible = page.rows.some((row) => row.node.id === id);
    } catch {
      visible = false;
    }
    setHiddenUnder(visible ? null : raisedUnder);
  }

  const notice = hiddenUnder === conditionsKey ? (
    <Alert variant="warning">
      <AlertDescription>
        The item you added does not match the active filters, so it is not shown.
      </AlertDescription>
      <AlertAction>
        <Button
          onClick={() => {
            setHiddenUnder(null);
            onClear();
          }}
          size="xs"
          variant="outline"
        >
          Clear filters
        </Button>
      </AlertAction>
    </Alert>
  ) : null;

  return { onCreated, notice };
}
