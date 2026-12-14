import { useReadOnly } from "@/lib/read-only";
import { NoticeStrip } from "./notice-strip";

/** Tells that the open workspace can be read and not changed; nothing for a writable one. */
export function ReadOnlyBanner() {
  if (!useReadOnly()) return null;
  return (
    <NoticeStrip>
      <strong className="font-medium">This workspace is read-only</strong>{" "}
      <span className="text-muted-foreground">
        It was written by a newer version of Keel. You can read it here; changes are refused.
      </span>
    </NoticeStrip>
  );
}
