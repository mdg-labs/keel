import { useRef, useState } from "react";
import { Button } from "@/components/ui/button";
import { NoticeStrip } from "@/features/shell/notice-strip";
import type { LocalDate, NodeId } from "@/lib/bindings.gen";
import { ask } from "@/lib/core";
import { type Condition, itemsFilter } from "./ast";

/** The most rows the check reads: the most one page holds (`MAX_PAGE_LIMIT`). */
const CHECK_LIMIT = 1000;

/**
 * Tells the user when a quick add made an item, or a drop moved one, that the filter bar's
 * conditions hide. After each, `onCreated` or `onMoved` asks the core whether the item is among
 * the matches of the conditions (by its title, then by its ID); a check that fails counts as
 * "hidden", because the item may well be. Only the check that was started last sets the notice: the
 * answer of an earlier one that arrives later is dropped. The notice says whether the item was
 * added or moved, and goes away when the conditions change.
 */
export function useHiddenNotice(
  projectId: NodeId,
  conditions: readonly Condition[],
  today: LocalDate,
  onClear: () => void,
) {
  // The conditions the last create or move was hidden under, and which of the two it was: the
  // notice is shown for those conditions only, so it goes away when they change.
  const [hidden, setHidden] = useState<{ under: string; how: "added" | "moved" } | null>(null);
  const conditionsKey = JSON.stringify(conditions);
  const latest = useRef(0);

  async function check(id: string, title: string, how: "added" | "moved") {
    latest.current += 1;
    const mine = latest.current;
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
    if (mine === latest.current) setHidden(visible ? null : { under: raisedUnder, how });
  }

  const onCreated = (id: string, title: string) => check(id, title, "added");
  const onMoved = (id: string, title: string) => check(id, title, "moved");

  const notice = hidden?.under === conditionsKey ? (
    <NoticeStrip
      action={
        <Button
          className="text-ui sm:text-ui"
          onClick={() => {
            setHidden(null);
            onClear();
          }}
          size="sm"
          variant="outline"
        >
          Clear filters
        </Button>
      }
    >
      The item you {hidden.how} does not match the active filters, so it is not shown.
    </NoticeStrip>
  ) : null;

  return { onCreated, onMoved, notice };
}
