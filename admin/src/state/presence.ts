// Presence polling while a leaf's edit screen is open: who else has it open, and whether its
// working draft changed or went to the trash. One poll at a time; no socket, no event stream.

import { subscribeCallSuccess, type AdminData } from "../data/client";
import { AdminError } from "../data/errors";
import type { LeafForm } from "../form/model";
import type { LeafConflict } from "./conflict";

/** Another user who has the leaf open. */
export interface PresentUser {
  user: string;
  name: string;
  site: string;
}

/** What `presence_poll` answers. */
export interface PresenceAnswer {
  version: number | null;
  status: string | null;
  updated_at: string | null;
  updated_by: unknown;
  present: readonly PresentUser[];
  trashed: { by: unknown; at: string } | null;
}

export interface PresenceOptions {
  data: AdminData;
  leaf: string;
  site: string;
  intervalMs: number;
  /**
   * Grows whenever the base version changes or a save starts; with `saving`, it decides whether an
   * answer still applies.
   */
  epoch: () => number;
  saving: () => boolean;
  /** An answer that applies: the "Also here" list was replaced before. Return `true` to stop. */
  onAnswer?: (answer: PresenceAnswer) => boolean | void;
  /** The document whose visibility resumes polling; `document` by default. */
  visibility?: Pick<Document, "addEventListener" | "removeEventListener" | "visibilityState">;
}

export interface PresenceState {
  present: readonly PresentUser[];
}

export interface Presence {
  getState: () => PresenceState;
  subscribe: (listener: () => void) => () => void;
  /** Starts polling: the first poll at once. A stopped poller may start again. */
  start: () => void;
  /** Stops polling and aborts the request in flight. */
  stop: () => void;
}

function answerOf(value: unknown): PresenceAnswer {
  const raw = (typeof value === "object" && value !== null ? value : {}) as Record<string, unknown>;
  const present = Array.isArray(raw["present"]) ? (raw["present"] as PresentUser[]) : [];
  const trashed = raw["trashed"];
  return {
    version: typeof raw["version"] === "number" ? raw["version"] : null,
    status: typeof raw["status"] === "string" ? raw["status"] : null,
    updated_at: typeof raw["updated_at"] === "string" ? raw["updated_at"] : null,
    updated_by: raw["updated_by"] ?? null,
    present,
    trashed:
      typeof trashed === "object" && trashed !== null
        ? (trashed as { by: unknown; at: string })
        : null,
  };
}

/**
 * A presence poller. Once started, the first poll goes out at once and each next one an interval
 * after the previous settled. When the document becomes visible again and the last poll started
 * more than an interval ago, it polls at once. An expired session pauses polling until any other
 * call succeeds.
 */
export function createPresence(options: PresenceOptions): Presence {
  let state: PresenceState = { present: [] };
  const listeners = new Set<() => void>();
  let stopped = true;
  let paused = false;
  let inFlight: AbortController | null = null;
  let timer: ReturnType<typeof setTimeout> | null = null;
  let lastStart = Number.NEGATIVE_INFINITY;
  let unsubscribe: (() => void) | null = null;
  const visibility = options.visibility ?? (typeof document === "undefined" ? undefined : document);

  const schedule = () => {
    if (stopped || paused) return;
    if (timer !== null) clearTimeout(timer);
    timer = setTimeout(() => {
      timer = null;
      poll();
    }, options.intervalMs);
  };

  const poll = () => {
    if (stopped || paused || inFlight !== null) return;
    if (timer !== null) {
      clearTimeout(timer);
      timer = null;
    }
    lastStart = Date.now();
    const controller = new AbortController();
    inFlight = controller;
    const epoch = options.epoch();
    options.data
      .read(
        "presence_poll",
        { leaf: options.leaf, site: options.site },
        { signal: controller.signal, onUnauthenticated: "ignore" },
      )
      .then(
        (value) => {
          if (stopped || inFlight !== controller) return;
          if (options.epoch() !== epoch || options.saving()) return;
          const answer = answerOf(value);
          state = { present: answer.present };
          for (const listener of listeners) listener();
          if (options.onAnswer?.(answer) === true) presence.stop();
        },
        (error: unknown) => {
          if (inFlight !== controller) return;
          if (error instanceof AdminError && error.kind === "unauthenticated") paused = true;
        },
      )
      .finally(() => {
        if (inFlight !== controller) return;
        inFlight = null;
        schedule();
      });
  };

  const onVisible = () => {
    if (visibility?.visibilityState !== "visible") return;
    if (inFlight === null && Date.now() - lastStart > options.intervalMs) poll();
  };

  const presence: Presence = {
    getState: () => state,
    subscribe(listener) {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
    start() {
      if (!stopped) return;
      stopped = false;
      paused = false;
      visibility?.addEventListener("visibilitychange", onVisible);
      unsubscribe = subscribeCallSuccess(() => {
        if (!paused || stopped) return;
        paused = false;
        schedule();
      });
      poll();
    },
    stop() {
      if (stopped) return;
      stopped = true;
      inFlight?.abort();
      inFlight = null;
      if (timer !== null) clearTimeout(timer);
      timer = null;
      visibility?.removeEventListener("visibilitychange", onVisible);
      unsubscribe?.();
      unsubscribe = null;
    },
  };
  return presence;
}

/** Creates a presence poller and starts it. */
export function startPresence(options: PresenceOptions): Presence {
  const presence = createPresence(options);
  presence.start();
  return presence;
}

/**
 * The presence poller of a leaf form: an answer from before the base version changed or a save
 * started is dropped; another version is "a newer version arrives"; the leaf in the trash opens
 * the trashed dialog. Polling stops once the trashed dialog is open, however it opened.
 */
export function createLeafPresence(options: {
  form: LeafForm;
  conflict: LeafConflict;
  data: AdminData;
  intervalMs: number;
  visibility?: PresenceOptions["visibility"];
}): Presence {
  const { form, conflict } = options;
  const presence = createPresence({
    data: options.data,
    leaf: form.leaf ?? "",
    site: form.site,
    intervalMs: options.intervalMs,
    epoch: () => form.getState().epoch,
    saving: () => form.getState().save.phase === "saving",
    onAnswer: (answer) => {
      if (answer.trashed !== null) {
        conflict.trashed({ actor: answer.trashed.by, at: answer.trashed.at });
        return true;
      }
      if (answer.version !== null && answer.version !== form.baseVersion) {
        void conflict.newerVersion({ actor: answer.updated_by, at: answer.updated_at });
      }
      return false;
    },
    ...(options.visibility === undefined ? {} : { visibility: options.visibility }),
  });
  let unsubscribe: (() => void) | null = null;
  return {
    ...presence,
    start() {
      if (conflict.getState().trashed !== null) return;
      unsubscribe ??= conflict.subscribe(() => {
        if (conflict.getState().trashed !== null) presence.stop();
      });
      presence.start();
    },
    stop() {
      unsubscribe?.();
      unsubscribe = null;
      presence.stop();
    },
  };
}
