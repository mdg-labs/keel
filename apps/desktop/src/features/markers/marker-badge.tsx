import { createContext, type ReactNode, useContext } from "react";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Tooltip, TooltipPopup, TooltipTrigger } from "@/components/ui/tooltip";
import type { NodeId } from "@/lib/bindings.gen";
import type { CoreError } from "@/lib/core";
import { cn } from "@/lib/utils";
import { type ItemMarkers, NO_MARKERS } from "./use-item-markers";

const MarkersContext = createContext<ReadonlyMap<NodeId, ItemMarkers>>(NO_MARKERS);

/**
 * Makes the markers of the items a view shows available to the badges of its rows and cards, so
 * that they come from the view's one request per page instead of one per row.
 */
export function ItemMarkersProvider({
  markers,
  children,
}: {
  markers: ReadonlyMap<NodeId, ItemMarkers>;
  children: ReactNode;
}) {
  return <MarkersContext.Provider value={markers}>{children}</MarkersContext.Provider>;
}

/** The markers of an item the enclosing view has read, or none. */
export function useMarkersOf(id: NodeId): ItemMarkers | undefined {
  return useContext(MarkersContext).get(id);
}

const EXPLANATIONS = {
  misplaced: "This item sits where the hierarchy does not allow it. Nothing was moved.",
  incomplete: "This item has no value for a required field.",
} as const;

type MarkerKind = keyof typeof EXPLANATIONS;

/** The markers an item has, in the order the badge names them. */
function kindsOf(markers: ItemMarkers | undefined): MarkerKind[] {
  const kinds: MarkerKind[] = [];
  if (markers?.misplaced) kinds.push("misplaced");
  if (markers && markers.missing.length > 0) kinds.push("incomplete");
  return kinds;
}

/** Whether the item has a marker, so that there is a badge to draw. */
export function hasMarkers(markers: ItemMarkers | undefined): boolean {
  return kindsOf(markers).length > 0;
}

/**
 * The one badge of an item that has markers (docs/design.md section 5: a row never has more than
 * one). It names every marker the item has, and its tooltip says what each means; the fixes are
 * the alerts of the item's panel.
 */
function MarkerBadge({ kinds }: { kinds: readonly MarkerKind[] }) {
  const label = kinds.length > 1 ? "Misplaced, incomplete" : kinds[0] === "misplaced" ? "Misplaced" : "Incomplete";
  return (
    <Tooltip>
      <TooltipTrigger
        render={
          <Badge size="sm" variant="warning">
            {label}
          </Badge>
        }
      />
      <TooltipPopup>{kinds.map((kind) => EXPLANATIONS[kind]).join(" ")}</TooltipPopup>
    </Tooltip>
  );
}

/** The badge of the markers on an item, nothing when it has none. */
export function MarkerBadges({ markers }: { markers: ItemMarkers | undefined }) {
  const kinds = kindsOf(markers);
  if (kinds.length === 0) return null;
  return (
    <span className="flex shrink-0 items-center" data-slot="marker-badges">
      <MarkerBadge kinds={kinds} />
    </span>
  );
}

/** The badges of an item of the enclosing view (`ItemMarkersProvider`). */
export function ItemMarkerBadges({ id }: { id: NodeId }) {
  return <MarkerBadges markers={useMarkersOf(id)} />;
}

/** The hint where the badges would show, when they could not be read: small, with a retry. */
export function ItemMarkersHint({
  error,
  onRetry,
  className,
}: {
  error: CoreError;
  onRetry: () => void;
  className?: string;
}) {
  return (
    <p
      className={cn("flex flex-wrap items-center gap-2 text-muted-foreground text-xs", className)}
      role="status"
      title={error.message}
    >
      Misplaced and incomplete items could not be checked.
      <Button onClick={onRetry} size="xs" variant="ghost">
        Try again
      </Button>
    </p>
  );
}
