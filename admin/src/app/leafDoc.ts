// The leaf of the edit screen as `leaf_get` returns it, and what the screen derives from it.

import type { ReadLeafGetOutput } from "../data/contract.gen";
import type { LeafAction } from "./access";

export type LeafDoc = ReadLeafGetOutput.Root;
export type LeafLocalization = ReadLeafGetOutput.LeafLocalization;

/** The `access` prop: per site of the group the user may view, the leaf actions held there. */
export type LeafAccess = Readonly<Record<string, readonly LeafAction[] | undefined>>;

export function accessOf(props: Readonly<Record<string, unknown>>): LeafAccess {
  const value = props["access"];
  return typeof value === "object" && value !== null ? (value as LeafAccess) : {};
}

/** Whether the user holds `action` on `site`. */
export function holds(access: LeafAccess, site: string, action: LeafAction): boolean {
  return access[site]?.includes(action) ?? false;
}

/** The DOM id of the menu button "More publish options", where focus returns after its dialogs. */
export const PUBLISH_MENU_ID = "leaf-publish-more";
