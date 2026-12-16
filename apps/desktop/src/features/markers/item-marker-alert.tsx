import { TriangleAlertIcon } from "lucide-react";
import { useState } from "react";
import { Alert, AlertAction, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { Button } from "@/components/ui/button";
import { useItemEdits } from "@/features/item-detail/use-item-edits";
import { ParentPicker } from "@/features/items/parent-picker";
import type { FieldDef_Serialize, ItemDetail_Serialize } from "@/lib/bindings.gen";
import { useReadOnly } from "@/lib/read-only";
import { useCoreQuery } from "@/lib/use-core";
import type { ItemMarkers } from "./use-item-markers";

/** Puts the focus on the first control of the field's row in the Fields section. */
function focusField(id: string) {
  document
    .querySelector(`[data-field="${CSS.escape(id)}"]`)
    ?.querySelector<HTMLElement>(
      "input:not([disabled]), button:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex='-1'])",
    )
    ?.focus();
}

/**
 * The alert for an item the core marks `misplaced`: it says where the problem is and offers the
 * move. Nothing is moved until a parent is chosen, which sends `MoveItem`; the marker is gone once
 * the item is read again.
 */
function MisplacedAlert({ detail }: { detail: ItemDetail_Serialize }) {
  const readOnly = useReadOnly();
  const { run, errors, pending } = useItemEdits();
  const [moving, setMoving] = useState(false);
  const { node } = detail;
  return (
    <Alert variant="warning">
      <TriangleAlertIcon />
      <AlertTitle>Misplaced item</AlertTitle>
      <AlertDescription>
        <p>
          This item sits where the hierarchy does not allow it, for example after a concurrent
          move. Nothing was moved; choose a new parent to clear the marker.
        </p>
        {moving ? (
          <div className="flex flex-col gap-1" role="group" aria-label="Move item">
            <ParentPicker
              autoFocus
              disabled={pending || readOnly}
              invalid={errors.parent !== undefined}
              item={node}
              onChange={(parent) =>
                void run("parent", {
                  type: "move_item",
                  id: node.id,
                  new_parent: parent,
                  place: { type: "last" },
                })
              }
              projectId={detail.project}
              value={detail.parent}
            />
            {errors.parent ? (
              <p className="text-destructive-foreground text-xs" role="alert">
                {errors.parent}
              </p>
            ) : null}
          </div>
        ) : null}
      </AlertDescription>
      {moving ? null : (
        <AlertAction>
          <Button disabled={readOnly} onClick={() => setMoving(true)} size="sm" variant="outline">
            Move…
          </Button>
        </AlertAction>
      )}
    </Alert>
  );
}

/**
 * The alert for an item the core marks `incomplete`: it names the required fields without a value
 * and moves the focus to the first of them in the Fields section. Nothing is filled in.
 */
function IncompleteAlert({
  detail,
  missing,
}: {
  detail: ItemDetail_Serialize;
  missing: readonly string[];
}) {
  const readOnly = useReadOnly();
  const fields = useCoreQuery(
    { type: "list_fields", project: detail.project, include_deleted: false },
    "fields",
  );
  // The fields in the order the Fields section shows them.
  const named: FieldDef_Serialize[] = (fields.data ?? []).filter((field) => missing.includes(field.id));
  const first = named[0];
  return (
    <Alert variant="warning">
      <TriangleAlertIcon />
      <AlertTitle>Incomplete item</AlertTitle>
      <AlertDescription>
        <p>
          {named.length > 0
            ? `These required fields have no value: ${named.map((field) => field.name).join(", ")}.`
            : "Some required fields have no value."}{" "}
          Nothing was filled in.
        </p>
      </AlertDescription>
      {first ? (
        <AlertAction>
          <Button
            disabled={readOnly}
            onClick={() => focusField(first.id)}
            size="sm"
            variant="outline"
          >
            Fill in {first.name}
          </Button>
        </AlertAction>
      ) : null}
    </Alert>
  );
}

/**
 * The alerts of the markers on the open item, each with the fix it offers; nothing for an item
 * without a marker. No fix is applied by itself: each is a button that starts a user action.
 */
export function ItemMarkerAlerts({
  detail,
  markers,
}: {
  detail: ItemDetail_Serialize;
  markers: ItemMarkers | undefined;
}) {
  if (!markers || (!markers.misplaced && markers.missing.length === 0)) return null;
  return (
    <div className="mt-2 flex flex-col gap-2" data-slot="item-marker-alerts">
      {markers.misplaced ? <MisplacedAlert detail={detail} /> : null}
      {markers.missing.length > 0 ? (
        <IncompleteAlert detail={detail} missing={markers.missing} />
      ) : null}
    </div>
  );
}

