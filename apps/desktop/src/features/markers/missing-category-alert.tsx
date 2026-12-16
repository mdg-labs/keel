import { TriangleAlertIcon } from "lucide-react";
import { Alert, AlertAction, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { STATUS_CATEGORIES } from "@/features/settings/workflows/workflow-data";
import type { StatusCategory } from "@/lib/bindings.gen";
import { useReadOnly } from "@/lib/read-only";

const categoryLabel = (category: StatusCategory) =>
  STATUS_CATEGORIES.find((candidate) => candidate.value === category)?.label ?? category;

/** What a workflow lacks, in the words of the category controls: "To do", "Done" or "To do or Done". */
function lacking(categories: readonly StatusCategory[]) {
  return categories.map(categoryLabel).join(" or ");
}

/** What follows from a category being missing. */
const CONSEQUENCE: Partial<Record<StatusCategory, string>> = {
  todo: "a new item has no status to start in unless one is chosen",
  done: "no status marks an item as finished",
};

/** The badge on a workflow in the list that has no live status of a required category. */
export function MissingCategoryBadge({ categories }: { categories: readonly StatusCategory[] }) {
  return (
    <Badge size="sm" variant="warning">
      {`No ${lacking(categories)} status`}
    </Badge>
  );
}

/**
 * The alert above the statuses of a workflow that has no live status of the categories
 * `categories` (`todo` before `done`), with the button that adds a status of the first of them.
 * `onAdd` opens the dialog that adds a status with the category chosen.
 */
export function MissingCategoryAlert({
  categories,
  onAdd,
}: {
  categories: readonly StatusCategory[];
  onAdd: (category: StatusCategory) => void;
}) {
  const readOnly = useReadOnly();
  const first = categories[0];
  if (first === undefined) return null;
  const both = categories.length > 1;
  const consequences = categories
    .map((category) => `Without a ${categoryLabel(category)} status, ${CONSEQUENCE[category]}.`)
    .join(" ");
  return (
    <Alert variant="warning">
      <TriangleAlertIcon />
      <AlertTitle>{`No ${lacking(categories)} status`}</AlertTitle>
      <AlertDescription>
        {consequences} Add a status of {both ? "each of these categories" : "this category"}, or
        change the category of {both ? "existing statuses" : "an existing status"}, to clear the
        marker.
      </AlertDescription>
      <AlertAction>
        <Button disabled={readOnly} onClick={() => onAdd(first)} size="sm" variant="outline">
          {`Add a ${categoryLabel(first)} status…`}
        </Button>
      </AlertAction>
    </Alert>
  );
}
