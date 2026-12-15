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

/** The badge of one marker, with a tooltip that says what it means. */
export function MarkerBadge({ kind }: { kind: keyof typeof EXPLANATIONS }) {
  return (
    <Tooltip>
      <TooltipTrigger
        render={
          <Badge size="sm" variant="warning">
            {kind === "misplaced" ? "Misplaced" : "Incomplete"}
          </Badge>
        }
      />
      <TooltipPopup>{EXPLANATIONS[kind]}</TooltipPopup>
    </Tooltip>
  );
}

/** The badges of the markers on an item, nothing when it has none. */
export function MarkerBadges({ markers }: { markers: ItemMarkers | undefined }) {
  if (!markers || (!markers.misplaced && markers.missing.length === 0)) return null;
  return (
    <span className="flex shrink-0 items-center gap-1" data-slot="marker-badges">
      {markers.misplaced ? <MarkerBadge kind="misplaced" /> : null}
      {markers.missing.length > 0 ? <MarkerBadge kind="incomplete" /> : null}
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
