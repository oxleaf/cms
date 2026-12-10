// The session context `ctx`: the output of `session_get` for the signed-in user. It comes with the
// boot payload and is read again after the user changes their own account.

import { createContext, useContext, useSyncExternalStore } from "react";
import type { AdminData } from "./client";
import type { ReadSessionGetOutput } from "./contract.gen";

export type SessionData = ReadSessionGetOutput.Root;

export interface SessionStore {
  get: () => SessionData | null;
  set: (data: SessionData | null) => void;
  subscribe: (listener: () => void) => () => void;
  /** Reads `session_get` again and keeps its answer; a failure keeps the old context. */
  refresh: (data: AdminData) => Promise<void>;
}

/** Whether a boot payload's `session` is a session context. */
function isSession(value: unknown): value is SessionData {
  if (typeof value !== "object" || value === null) return false;
  const user = (value as { user?: unknown }).user;
  return (
    typeof user === "object" &&
    user !== null &&
    typeof (user as { name?: unknown }).name === "string"
  );
}

export function createSessionStore(initial: unknown): SessionStore {
  let current: SessionData | null = isSession(initial) ? initial : null;
  const listeners = new Set<() => void>();
  const set = (data: SessionData | null): void => {
    current = data;
    for (const listener of listeners) listener();
  };
  const store: SessionStore = {
    get: () => current,
    set,
    subscribe: (listener) => {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
    refresh: async (data) => {
      try {
        set(await data.read("session_get", {}));
      } catch {
        // The old context stays; the next full load reads it again.
      }
    },
  };
  return store;
}

export const SessionContext = createContext<SessionStore | null>(null);

const NONE = (): null => null;
const NEVER = () => () => {};

/** The session context, or `null` without a session. */
export function useSession(): SessionData | null {
  const store = useContext(SessionContext);
  return useSyncExternalStore(store?.subscribe ?? NEVER, store?.get ?? NONE, store?.get ?? NONE);
}

/** The session store of the app. */
export function useSessionStore(): SessionStore | null {
  return useContext(SessionContext);
}
