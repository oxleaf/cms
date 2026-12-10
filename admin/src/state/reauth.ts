// Signing in again after the session expired: at most one dialog, the calls that failed meanwhile
// wait in its queue, and each is retried once after the sign-in, in the order they failed.

import { AdminError, retryAfterSeconds } from "../data/errors";

/** What the dialog shows beside the password. */
export type ReauthProblem =
  { kind: "invalid" } | { kind: "throttled"; seconds: number } | { kind: "failed" };

export interface ReauthState {
  open: boolean;
  busy: boolean;
  problem: ReauthProblem | null;
  /** Grows each time the dialog opens. */
  opened: number;
}

export interface Reauth {
  getState: () => ReauthState;
  subscribe: (listener: () => void) => () => void;
  /**
   * A call answered `unauthenticated`: it waits for the dialog and then runs `retry` once. A retry
   * that fails rejects with its error and does not open the dialog again.
   */
  enqueue<T>(retry: () => Promise<T>): Promise<T>;
  /** "Sign in" with the session's email and the typed password. */
  submit(email: string, password: string): Promise<void>;
  /** "Sign out instead": leaves for the sign-in screen; the queued calls never settle. */
  signOut(): void;
}

export interface ReauthOptions {
  /** The session operation `session_reauth`. */
  signIn: (input: { email: string; password: string }) => Promise<{ ctx: unknown }>;
  /** The new session context. */
  onSignedIn?: (ctx: unknown) => void;
  location?: { assign(url: string): void };
}

interface Waiting {
  retry: () => Promise<unknown>;
  resolve: (value: unknown) => void;
  reject: (reason: unknown) => void;
}

export function createReauth(options: ReauthOptions): Reauth {
  let state: ReauthState = { open: false, busy: false, problem: null, opened: 0 };
  let queue: Waiting[] = [];
  const listeners = new Set<() => void>();
  const update = (patch: Partial<ReauthState>) => {
    state = { ...state, ...patch };
    for (const listener of listeners) listener();
  };

  return {
    getState: () => state,
    subscribe(listener) {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
    enqueue<T>(retry: () => Promise<T>): Promise<T> {
      return new Promise<T>((resolve, reject) => {
        queue.push({ retry, resolve: resolve as (value: unknown) => void, reject });
        if (!state.open)
          update({ open: true, busy: false, problem: null, opened: state.opened + 1 });
      });
    },
    async submit(email, password) {
      if (state.busy) return;
      update({ busy: true, problem: null });
      let ctx: unknown;
      try {
        ({ ctx } = await options.signIn({ email, password }));
      } catch (error) {
        const failure = error instanceof AdminError ? error : null;
        if (failure?.kind === "unauthenticated")
          update({ busy: false, problem: { kind: "invalid" } });
        else if (failure?.kind === "rate_limited")
          update({
            busy: false,
            problem: { kind: "throttled", seconds: retryAfterSeconds(failure) ?? 0 },
          });
        else update({ busy: false, problem: { kind: "failed" } });
        return;
      }
      options.onSignedIn?.(ctx);
      const waiting = queue;
      queue = [];
      update({ open: false, busy: false, problem: null });
      for (const call of waiting) {
        try {
          call.resolve(await call.retry());
        } catch (error) {
          call.reject(error);
        }
      }
    },
    signOut() {
      (options.location ?? window.location).assign("/admin/login");
    },
  };
}
