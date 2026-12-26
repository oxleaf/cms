// The signed-in chrome: the sidebar and the header with their menus, the command palette and the
// shortcuts dialog. It is a chunk of its own, so the public screens never load it; a document with
// a session loads it before its first render. A chunk that fails to load follows the one-reload
// rule of `views.ts`; when the page does not reload again, the crash screen takes the header's
// place.

import { createElement, useEffect, useState, type ComponentType } from "react";
import type { HeaderProps } from "./Chrome";
import { Crash } from "./ErrorBoundary";
import { DOCUMENT_PAGE, loadChunk } from "./chunks";
import type { SidebarProps } from "./Sidebar";

/** What the chrome's chunk provides. */
export interface ChromeModule {
  Sidebar: ComponentType<SidebarProps>;
  Header: ComponentType<HeaderProps>;
}

/** How the chrome's chunk is imported; tests replace `load`. */
export const CHROME_CHUNK = { load: (): Promise<ChromeModule> => import("./Chrome") };

/** The chrome of a chunk that could not be loaded: no sidebar, and the crash screen. */
const CRASHED: ChromeModule = {
  Sidebar: () => null,
  Header: () => createElement("div", { className: "p-6" }, createElement(Crash)),
};

let loaded: ChromeModule | null = null;
let loading: Promise<ChromeModule> | null = null;

/**
 * Loads the chrome's chunk once, with the one-reload rule; a failed load rejects with a
 * `ChunkLoadError` and is tried again on the next call.
 */
export function loadChrome(): Promise<ChromeModule> {
  loading ??= loadChunk(() => CHROME_CHUNK.load(), DOCUMENT_PAGE).then(
    (module) => {
      loaded = module;
      return module;
    },
    (error: unknown) => {
      loading = null;
      throw error;
    },
  );
  return loading;
}

/**
 * The chrome, once loaded; `wanted` starts the load when it has not happened yet. A load that
 * fails gives the crash screen in the header's place.
 */
export function useChrome(wanted: boolean): ChromeModule | null {
  const [chrome, setChrome] = useState<ChromeModule | null>(loaded);
  useEffect(() => {
    if (!wanted || chrome !== null) return undefined;
    let active = true;
    loadChrome().then(
      (module) => {
        if (active) setChrome(module);
      },
      (error: unknown) => {
        console.error(error);
        if (active) setChrome(CRASHED);
      },
    );
    return () => {
      active = false;
    };
  }, [wanted, chrome]);
  return chrome;
}
