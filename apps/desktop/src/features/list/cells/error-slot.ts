import { createContext } from "react";

/**
 * Where a row draws the message of a refused edit: a line of its own under the row's cells, which
 * grows the row only while a message shows. A cell outside a row has none and draws it in place.
 */
export const ErrorSlot = createContext<HTMLElement | null>(null);
