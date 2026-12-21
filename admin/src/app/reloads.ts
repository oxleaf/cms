// What the current screen reloads after a successful action: the one place that maps an action to
// the props of the table in admin-architecture.md 4.8. An action the table does not name reloads
// every prop of the screen.

import type { ScreenName } from "../data/client";

/** Nothing, every prop of the screen, or these props. */
export type Reload = "none" | "all" | readonly string[];

const EDIT = ["leaf", "access", "revision_count", "recent_revisions"] as const;
/** After a copy into the draft the form is created again, with the references of the new draft. */
const EDIT_COPY = ["leaf", "refs", "access", "revision_count", "recent_revisions"] as const;

const LEAF_EDIT: Readonly<Partial<Record<string, Reload>>> = {
  leaf_reorder: ["owned_children"],
  leaf_update: EDIT,
  leaf_publish: EDIT,
  leaf_unpublish: EDIT,
  leaf_schedule: EDIT,
  leaf_unschedule: EDIT,
  leaf_enable: EDIT,
  leaf_disable: EDIT,
  leaf_translate: EDIT_COPY,
  revision_restore: EDIT_COPY,
  // The control navigates to the leaf's panel.
  leaf_delete: "none",
};

const TREE_ACTIONS: ReadonlySet<string> = new Set(["leaf_move", "leaf_reorder", "leaf_delete"]);

const USER_ACTIONS: ReadonlySet<string> = new Set([
  "user_update",
  "invitation_resend",
  "user_deactivate",
  "user_reactivate",
  "token_revoke",
]);

/** An `EnableLeaf` that creates the site's document as a copy of another site's draft. */
function enablesCopy(input: unknown): boolean {
  if (typeof input !== "object" || input === null) return false;
  const fields = input as Readonly<Record<string, unknown>>;
  return typeof fields["source"] === "string" || fields["start_from"] === "copy";
}

/** What `screen` (shown with `view`) reloads after `action` with `input` succeeded. */
export function reloadAfter(
  action: string,
  input: unknown,
  screen: ScreenName | null,
  view: string | null,
): Reload {
  // `UpdateAccount` and `ChangePassword` read `ctx` again through `session_get`.
  if (action === "account_update" || action === "password_change") return "none";
  switch (screen) {
    case "leaf.edit":
      if (action === "leaf_enable" && enablesCopy(input)) return EDIT_COPY;
      return LEAF_EDIT[action] ?? "all";
    case "leaf.create":
      // The control navigates with `replace` to the new leaf's edit screen.
      return action === "leaf_create" ? "none" : "all";
    case "panel":
      // The tree loads the children of every expanded item again under the new `root`.
      return view === "panel.tree" && TREE_ACTIONS.has(action) ? ["root"] : "all";
    case "asset.detail":
      // `DeleteAsset`: the control navigates to the asset's folder in the library.
      if (action === "asset_delete") return "none";
      return action === "asset_update" || action === "asset_move" ? ["asset", "usages"] : "all";
    case "user.detail":
      return USER_ACTIONS.has(action) ? ["record", "related"] : "all";
    default:
      return "all";
  }
}

/** What reloads after two actions: the union of both. */
export function mergeReloads(first: Reload, second: Reload): Reload {
  if (first === "none") return second;
  if (second === "none") return first;
  if (first === "all" || second === "all") return "all";
  return [...new Set([...first, ...second])];
}
