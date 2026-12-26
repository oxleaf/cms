import {
  ArrowRightLeft,
  Bot,
  FileText,
  FolderTree,
  History,
  Images,
  List,
  Settings,
  Trash2,
  Users,
  type LucideIcon,
} from "lucide-react";
import { panelOf, type PanelKind, type SchemaDescription, type SitePlace } from "../data/schema";
import type { ScreenState } from "./adminRouter";
import { leafPanel } from "./crumbs";

/** The icon of a panel, by its kind. */
export const PANEL_ICONS: Readonly<Record<PanelKind, LucideIcon>> = {
  tree: FolderTree,
  list: List,
  single: FileText,
};

/** The icons of the screens that belong to no panel, in the sidebar and the header. */
export const SCREEN_ICONS = {
  assets: Images,
  trash: Trash2,
  users: Users,
  tokens: Bot,
  redirects: ArrowRightLeft,
  audit: History,
} as const satisfies Readonly<Record<string, LucideIcon>>;

const BY_SCREEN: Readonly<Record<string, LucideIcon>> = {
  assets: SCREEN_ICONS.assets,
  "asset.detail": SCREEN_ICONS.assets,
  trash: SCREEN_ICONS.trash,
  users: SCREEN_ICONS.users,
  "user.invite": SCREEN_ICONS.users,
  "user.detail": SCREEN_ICONS.users,
  roles: SCREEN_ICONS.users,
  "role.detail": SCREEN_ICONS.users,
  "account.tokens": SCREEN_ICONS.tokens,
  redirects: SCREEN_ICONS.redirects,
  audit: SCREEN_ICONS.audit,
  account: Settings,
};

/** The icon before the breadcrumbs: that of the panel or the screen they start at. */
export function screenIcon(
  screen: ScreenState,
  schema: SchemaDescription | null,
  place: SitePlace | null,
): LucideIcon | null {
  if (screen.error !== null || screen.screen === null) return null;
  const handle = screen.screen === "panel" ? screen.params["panel"] : leafPanel(screen);
  if (handle !== undefined && handle !== null && schema !== null && place !== null) {
    const panel = panelOf(schema, place.group.handle, handle);
    if (panel !== null) return PANEL_ICONS[panel.kind];
  }
  return BY_SCREEN[screen.screen] ?? null;
}
