// The signed-in chrome: the sidebar and the header with their menus, the command palette and the
// shortcuts dialog. It is a chunk of its own, so the public screens never load it; a document with
// a session loads it before its first render.

import { useEffect, useState, type ComponentType } from "react";

/** What the chrome's chunk provides. */
export interface ChromeModule {
  Sidebar: ComponentType;
  Header: ComponentType;
}

let loaded: ChromeModule | null = null;
let loading: Promise<ChromeModule> | null = null;

/** Loads the chrome's chunk once; a failed load is tried again on the next call. */
export function loadChrome(): Promise<ChromeModule> {
  loading ??= import("./Chrome").then(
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

/** The chrome, once loaded; `wanted` starts the load when it has not happened yet. */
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
      },
    );
    return () => {
      active = false;
    };
  }, [wanted, chrome]);
  return chrome;
}
