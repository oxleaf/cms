// The router adapter that feature code uses, the same in both outcomes of the admin's experiment.

import {
  createContext,
  useContext,
  type AnchorHTMLAttributes,
  type ComponentType,
  type ReactNode,
} from "react";
import type { ScreenName } from "../data/client";
import type { AdminError } from "../data/errors";

/** What the current screen shows. */
export interface ScreenState {
  screen: ScreenName | null;
  /** The view name: the module of `src/routes/` that renders it. */
  view: string | null;
  params: Record<string, string>;
  query: Record<string, string>;
  props: Record<string, unknown>;
  /** The load error, when the screen's load failed. */
  error: AdminError | null;
}

export interface AdminRouter {
  /** `to` is an admin path with its query. */
  navigate(to: string, opts?: { replace?: boolean }): Promise<void>;
  /** A partial reload of the current screen's props; all props without `only`. */
  reload(only?: readonly string[]): Promise<void>;
  /**
   * The props `only` of another screen, without navigating: a partial load of that screen. `null`
   * when the screen redirects or its load fails.
   */
  screenProps(
    screen: ScreenName,
    params: Record<string, string>,
    only: readonly string[],
  ): Promise<Record<string, unknown> | null>;
  useScreen(): ScreenState;
  /** True once a navigation has been pending for 300 ms. */
  usePending(): boolean;
  /** The unsaved-changes guard; `false` cancels the navigation. */
  setGuard(guard: (() => Promise<boolean>) | null): void;
  Link: ComponentType<
    { to: string; children: ReactNode } & AnchorHTMLAttributes<HTMLAnchorElement>
  >;
}

export const RouterContext = createContext<AdminRouter | null>(null);

/** The admin router of the app. */
export function useAdminRouter(): AdminRouter {
  const router = useContext(RouterContext);
  if (router === null) throw new Error("No admin router is provided.");
  return router;
}
