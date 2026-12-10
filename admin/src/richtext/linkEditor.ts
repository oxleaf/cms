// What the rich text "Link" control asks for: the link to apply, or to remove the link. The app
// shows the link editor in a popover; a test hands in an editor of its own through the context.

import { createContext } from "react";

/** The answer of a link editor: apply `link` (a link object without `text`), remove, or cancel. */
export type LinkAnswer =
  { action: "apply"; link: Record<string, unknown> } | { action: "remove" } | { action: "cancel" };

/** A link editor that answers in place of the popover; `current` is the selection's link. */
export type LinkEditorOverride = (current: Record<string, unknown> | null) => Promise<LinkAnswer>;

export const LinkEditorContext = createContext<LinkEditorOverride | null>(null);
