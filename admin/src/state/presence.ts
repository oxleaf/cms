// Presence polling while a leaf's edit screen is open: who else has it open, and whether its
// working draft changed or went to the trash. One poll at a time; no socket, no event stream. A
// poller that nobody looks at pauses, so a forgotten tab lets the site and its database sleep.

import { subscribeCallSuccess, type AdminData } from "../data/client";
import { AdminError } from "../data/errors";
import type { LeafForm } from "../form/model";
import { PRESENCE_HIDDEN_GRACE_MS, PRESENCE_IDLE_MS } from "../lib/timing";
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
  onAnswer?: (answer: PresenceAnswer) => boolean;
  /** The document whose visibility pauses and resumes polling; `document` by default. */
  visibility?: Pick<Document, "addEventListener" | "removeEventListener" | "visibilityState">;
  /** Where the user's activity is listened for; `window` by default. */
  activity?: ActivityTarget;
}

/** The events of `window` the poller listens to for activity. */
export interface ActivityTarget {
  addEventListener: (
    type: string,
    listener: (event: Event) => void,
    options?: AddEventListenerOptions,
  ) => void;
  removeEventListener: (
    type: string,
    listener: (event: Event) => void,
    options?: EventListenerOptions,
  ) => void;
}

/** The events on the window that count as activity, besides `pageshow` from the back/forward cache. */
const ACTIVITY_EVENTS = ["pointerdown", "pointermove", "keydown", "wheel", "focus"] as const;

/** Activity is listened for in the capture phase, so no handler can hide it, and passively. */
const LISTENING: AddEventListenerOptions = { capture: true, passive: true };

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
 * A presence poller. Once started, the first poll goes out at once, or, in a hidden document, when
 * the document becomes visible; each next one an interval after the previous settled. A poll that
 * is due is not sent, and no timer is set, once `PRESENCE_IDLE_MS` have passed since the last
 * activity or the document has been hidden for `PRESENCE_HIDDEN_GRACE_MS`: the poller is dormant
 * until the next activity, which polls at once (D-COST-05). Activity is the start, a pointer, key
 * or wheel event on the window, the document becoming visible, the window gaining focus and a
 * page restored from the back/forward cache. An expired session pauses polling until any other
 * call succeeds.
 */
export function createPresence(options: PresenceOptions): Presence {
  let state: PresenceState = { present: [] };
  const listeners = new Set<() => void>();
  let stopped = true;
  let paused = false;
  /** A poll was due while the user was idle or the document hidden: none is sent until activity. */
  let dormant = false;
  let inFlight: AbortController | null = null;
  let timer: ReturnType<typeof setTimeout> | null = null;
  let lastActivity = Number.NEGATIVE_INFINITY;
  let hiddenSince: number | null = null;
  let unsubscribe: (() => void) | null = null;
  const visibility = options.visibility ?? (typeof document === "undefined" ? undefined : document);
  const activity = options.activity ?? (typeof window === "undefined" ? undefined : window);

  const isHidden = () => visibility?.visibilityState === "hidden";

  const schedule = () => {
    if (stopped || paused) return;
    if (timer !== null) clearTimeout(timer);
    timer = setTimeout(() => {
      timer = null;
      poll();
    }, options.intervalMs);
  };

  /** Whether a poll that is due now waits for activity instead. */
  const shouldRest = (now: number) =>
    now - lastActivity >= PRESENCE_IDLE_MS ||
    (hiddenSince !== null && now - hiddenSince >= PRESENCE_HIDDEN_GRACE_MS);

  const poll = () => {
    if (stopped || paused || inFlight !== null) return;
    if (timer !== null) {
      clearTimeout(timer);
      timer = null;
    }
    if (shouldRest(Date.now())) {
      dormant = true;
      return;
    }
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

  /** Activity: remembered; during a pause it polls at once and resumes the schedule. */
  const onActivity = () => {
    lastActivity = Date.now();
    if (stopped || paused || !dormant) return;
    dormant = false;
    poll();
  };

  const onVisibilityChange = () => {
    if (isHidden()) {
      hiddenSince ??= Date.now();
      return;
    }
    hiddenSince = null;
    onActivity();
  };

  const onPageShow = (event: Event) => {
    if ((event as PageTransitionEvent).persisted) onActivity();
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
      lastActivity = Date.now();
      visibility?.addEventListener("visibilitychange", onVisibilityChange);
      for (const type of ACTIVITY_EVENTS) activity?.addEventListener(type, onActivity, LISTENING);
      activity?.addEventListener("pageshow", onPageShow, LISTENING);
      unsubscribe = subscribeCallSuccess(() => {
        if (!paused || stopped) return;
        paused = false;
        schedule();
      });
      if (isHidden()) {
        // Mounted in a hidden document (a tab opened in the background): the first poll goes out
        // when the document becomes visible.
        hiddenSince = Date.now();
        dormant = true;
        return;
      }
      hiddenSince = null;
      dormant = false;
      poll();
    },
    stop() {
      if (stopped) return;
      stopped = true;
      dormant = false;
      inFlight?.abort();
      inFlight = null;
      if (timer !== null) clearTimeout(timer);
      timer = null;
      visibility?.removeEventListener("visibilitychange", onVisibilityChange);
      for (const type of ACTIVITY_EVENTS)
        activity?.removeEventListener(type, onActivity, LISTENING);
      activity?.removeEventListener("pageshow", onPageShow, LISTENING);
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
  activity?: PresenceOptions["activity"];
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
    ...(options.activity === undefined ? {} : { activity: options.activity }),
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
