import { skipToken, useQuery } from "@tanstack/react-query";
import { useNavigate, useSearch } from "@tanstack/react-router";
import { ItemDetailPanel } from "./panel";

/**
 * The detail panel of the route the app is on: it follows the `item` search parameter, so it
 * opens on any route and from a link, and closing it removes the parameter. Nothing renders until
 * the workspace is open. The query below only reads the state of the one `Shell` runs (it has no
 * query function, so it never fetches).
 */
export function ItemDetailHost() {
  const workspace = useQuery({ queryKey: ["workspace-info"], queryFn: skipToken });
  const { item } = useSearch({ strict: false });
  const navigate = useNavigate();

  if (!workspace.isSuccess) return null;
  return (
    <ItemDetailPanel
      itemId={item}
      onClose={() => void navigate({ to: ".", search: (previous) => ({ ...previous, item: undefined }) })}
    />
  );
}
