// The preview controller of a leaf on a site: it loads the preview frame from `preview_url`, accepts
// only the messages of that frame, and either streams the unsaved form to the page (client merge)
// or leaves saving and reloading to the autosave runner (autosave and reload).

import type {
  AssetRef,
  FullLeafRef,
  LeafRef,
  PreviewRefs,
  PreviewUpdateMessage,
} from "@oxleaf/core";
import type { AdminData } from "../data/client";
import type { LeafForm } from "../form/model";
import type { Fields } from "../form/types";
import {
  PREVIEW_FIRST_REFS_WAIT_MS,
  PREVIEW_READY_TIMEOUT_MS,
  PREVIEW_UPDATE_DEBOUNCE_MS,
} from "../lib/timing";
import type { LeafConflict } from "../state/conflict";
import { createAutosaveRunner } from "./autosave";
import { extractReferences } from "./refs";

export type PreviewPhase = "closed" | "loading" | "ready" | "unavailable";

/** The most identifiers one `refs_resolve` read takes, leaves and assets together (delivery.md 13.8). */
const MAX_REFS = 200;

export type PreviewMode = "client-merge" | "autosave-reload";

/** What `preview_url` gave for the current load. */
export interface PreviewTarget {
  url: string;
  origin: string;
  mode: PreviewMode;
}

/** The window of the preview frame: the admin only ever posts to it. */
export interface PreviewWindow {
  postMessage(message: unknown, targetOrigin: string): void;
}

/** The preview `iframe`, as far as the controller uses it. */
export interface PreviewFrame {
  src: string;
  referrerPolicy: string;
  readonly contentWindow: PreviewWindow | null;
  addEventListener(type: "load", listener: () => void): void;
  removeEventListener(type: "load", listener: () => void): void;
}

/** A `message` event of the admin window. */
export interface PreviewMessageEvent {
  readonly data: unknown;
  readonly origin: string;
  readonly source: unknown;
}

/** Where `message` events arrive: the admin window. */
export interface MessageSource {
  addEventListener(type: "message", listener: (event: PreviewMessageEvent) => void): void;
  removeEventListener(type: "message", listener: (event: PreviewMessageEvent) => void): void;
}

export interface PreviewState {
  phase: PreviewPhase;
  /** The renderer's preview mode, once a load answered. */
  mode: PreviewMode | null;
  /** The `seq` of the last update the page reported rendered. */
  renderedSeq: number;
}

export interface PreviewControllerOptions {
  data: AdminData;
  /** The form of the edited leaf; its leaf and site are the ones previewed. */
  form: LeafForm;
  /** The form's conflict flow, which suspends autosave while it knows a newer version. */
  conflict?: LeafConflict | null;
  /** Whether the user may edit the leaf on the site; autosave runs only then. */
  mayEdit?: boolean;
  /** Where `message` events arrive; the global window by default. */
  messages?: MessageSource | null;
}

export interface PreviewController {
  getState: () => PreviewState;
  subscribe: (listener: () => void) => () => void;
  /** The preview frame; `null` when it is gone. */
  attach(frame: PreviewFrame | null): void;
  /** The pane opened: resolves the form's references and loads the frame. */
  open(): void;
  /** "Refresh preview", "Try again", and every reload after an autosave. */
  load(): void;
  /** The pane closed. */
  close(): void;
  destroy(): void;
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

/** Clears a timer; returns `null` to store in its place. */
function stopTimer(timer: ReturnType<typeof setTimeout> | null): null {
  if (timer !== null) clearTimeout(timer);
  return null;
}

export function createPreviewController(options: PreviewControllerOptions): PreviewController {
  const { data, form } = options;
  const leaf = form.leaf ?? "";
  const site = form.site;
  const messages: MessageSource | null =
    options.messages === undefined
      ? typeof window === "undefined"
        ? null
        : window
      : options.messages;

  let state: PreviewState = { phase: "closed", mode: null, renderedSeq: 0 };
  const listeners = new Set<() => void>();
  const update = (patch: Partial<PreviewState>) => {
    state = { ...state, ...patch };
    for (const listener of listeners) listener();
  };

  let open = false;
  let frame: PreviewFrame | null = null;
  let target: PreviewTarget | null = null;
  // The target of the current load is known but not on the frame yet.
  let srcPending = false;
  // Grows with every load and close: an answer to an older load is dropped.
  let loads = 0;
  // A `load` event of the frame counts only after its `src` was set by a load.
  let awaitingLoad = false;
  let readyTimer: ReturnType<typeof setTimeout> | null = null;
  let updateTimer: ReturnType<typeof setTimeout> | null = null;
  let firstTimer: ReturnType<typeof setTimeout> | null = null;
  // The last `seq` sent since the last accepted ready message.
  let seq = 0;
  // A ready message was accepted and its first update is not sent yet.
  let waitingFirst = false;

  // The resolved references of this editing session; `null` for one that does not resolve.
  const leafRefs = new Map<string, LeafRef | null>();
  const fullRefs = new Map<string, FullLeafRef | null>();
  const assetRefs = new Map<string, AssetRef | null>();
  const queued = { leaves: new Set<string>(), full: new Set<string>(), assets: new Set<string>() };
  let resolving = false;
  // A read failed: nothing more is asked until the next load.
  let refsHeld = false;
  // The resolution started when the pane opened has not answered yet.
  let initialPending = false;

  const clientMerge = () => state.mode !== "autosave-reload";

  const refsOf = (fields: Fields): PreviewRefs => {
    const found = extractReferences(fields, form.schema, form.contentType);
    const leaves: Record<string, LeafRef> = {};
    const assets: Record<string, AssetRef> = {};
    for (const id of found.leaves) {
      const ref = leafRefs.get(id);
      if (ref !== undefined && ref !== null) leaves[id] = ref;
    }
    for (const id of found.assets) {
      const ref = assetRefs.get(id);
      if (ref !== undefined && ref !== null) assets[id] = ref;
    }
    // The full forms that `full` relations need; the member is left out when there are none.
    const full: Record<string, FullLeafRef> = {};
    for (const id of found.full) {
      const ref = fullRefs.get(id);
      if (ref !== undefined && ref !== null) full[id] = ref;
    }
    return Object.keys(full).length === 0 ? { leaves, assets } : { leaves, assets, full };
  };

  const sendUpdate = () => {
    const to = target;
    const page = frame?.contentWindow ?? null;
    if (state.phase !== "ready" || to === null || page === null) return;
    waitingFirst = false;
    firstTimer = stopTimer(firstTimer);
    seq += 1;
    const fields = form.values.fields;
    const message: PreviewUpdateMessage = {
      source: "oxleaf",
      version: 1,
      type: "preview:update",
      leafId: leaf,
      site,
      seq,
      props: { fields, refs: refsOf(fields) },
    };
    page.postMessage(message, to.origin);
  };

  const flushRefs = async (): Promise<void> => {
    const waiting = queued.leaves.size + queued.full.size + queued.assets.size;
    if (resolving || refsHeld || waiting === 0) return;
    // One read at a time, of at most MAX_REFS identifiers; the rest waits for the next one.
    const leaves = [...queued.leaves].slice(0, MAX_REFS);
    const full = [...queued.full].slice(0, MAX_REFS - leaves.length);
    const assets = [...queued.assets].slice(0, MAX_REFS - leaves.length - full.length);
    for (const id of leaves) queued.leaves.delete(id);
    for (const id of full) queued.full.delete(id);
    for (const id of assets) queued.assets.delete(id);
    resolving = true;
    let added = false;
    try {
      // `full` is sent only when a `full` relation needs it.
      const input = full.length === 0 ? { site, leaves, assets } : { site, leaves, full, assets };
      const answer = (await data.read("refs_resolve", input)) as {
        leaves?: Record<string, unknown>;
        full?: Record<string, unknown>;
        assets?: Record<string, unknown>;
      };
      for (const id of leaves) {
        const value = answer.leaves?.[id];
        const ref = isRecord(value) ? (value as unknown as LeafRef) : null;
        if (ref !== null && (leafRefs.get(id) ?? null) === null) added = true;
        leafRefs.set(id, ref);
      }
      for (const id of full) {
        const value = answer.full?.[id];
        const ref = isRecord(value) ? (value as unknown as FullLeafRef) : null;
        if (ref !== null && (fullRefs.get(id) ?? null) === null) added = true;
        fullRefs.set(id, ref);
      }
      for (const id of assets) {
        const value = answer.assets?.[id];
        const ref = isRecord(value) ? (value as unknown as AssetRef) : null;
        if (ref !== null && (assetRefs.get(id) ?? null) === null) added = true;
        assetRefs.set(id, ref);
      }
    } catch {
      // Nothing is cached, and nothing more is asked until the next load: a read that fails
      // again is not repeated on every change.
      refsHeld = true;
      queued.leaves.clear();
      queued.full.clear();
      queued.assets.clear();
    } finally {
      resolving = false;
    }
    const initial = initialPending;
    initialPending = false;
    if (open && state.phase === "ready" && (added || (initial && waitingFirst))) sendUpdate();
    await flushRefs();
  };

  const requestRefs = () => {
    const found = extractReferences(form.values.fields, form.schema, form.contentType);
    for (const id of found.leaves) if (!leafRefs.has(id)) queued.leaves.add(id);
    for (const id of found.full) if (!fullRefs.has(id)) queued.full.add(id);
    for (const id of found.assets) if (!assetRefs.has(id)) queued.assets.add(id);
    void flushRefs();
  };

  const beginFirstUpdate = () => {
    waitingFirst = true;
    firstTimer = stopTimer(firstTimer);
    if (!initialPending) {
      sendUpdate();
      return;
    }
    firstTimer = setTimeout(() => {
      firstTimer = null;
      if (waitingFirst) sendUpdate();
    }, PREVIEW_FIRST_REFS_WAIT_MS);
  };

  const onMessage = (event: PreviewMessageEvent) => {
    const current = target;
    if (!open || current === null || current.mode !== "client-merge" || frame === null) return;
    const source = frame.contentWindow;
    if (source === null || event.source !== source || event.origin !== current.origin) return;
    const message = event.data;
    if (!isRecord(message) || message["source"] !== "oxleaf" || message["version"] !== 1) return;
    if (message["type"] === "preview:ready") {
      if (message["leafId"] !== leaf || message["site"] !== site) return;
      // A late ready message after the frame timed out waits for the next load.
      if (state.phase !== "loading" && state.phase !== "ready") return;
      readyTimer = stopTimer(readyTimer);
      updateTimer = stopTimer(updateTimer);
      seq = 0;
      update({ phase: "ready", renderedSeq: 0 });
      beginFirstUpdate();
      return;
    }
    if (message["type"] === "preview:rendered") {
      const rendered = message["seq"];
      if (typeof rendered !== "number" || !Number.isInteger(rendered)) return;
      if (rendered < 1 || rendered > seq) return;
      update({ renderedSeq: rendered });
    }
  };

  const onLoad = () => {
    if (!awaitingLoad) return;
    awaitingLoad = false;
    if (state.mode === "autosave-reload" && state.phase === "loading") {
      readyTimer = stopTimer(readyTimer);
      update({ phase: "ready" });
    }
  };

  const applySrc = () => {
    if (!srcPending || frame === null || target === null) return;
    srcPending = false;
    frame.referrerPolicy = "no-referrer";
    awaitingLoad = true;
    frame.src = target.url;
    readyTimer = stopTimer(readyTimer);
    readyTimer = setTimeout(() => {
      readyTimer = null;
      if (state.phase === "loading") update({ phase: "unavailable" });
    }, PREVIEW_READY_TIMEOUT_MS);
  };

  const runner = createAutosaveRunner({
    form,
    conflict: options.conflict ?? null,
    reload: () => {
      controller.load();
    },
  });
  const syncRunner = () => {
    runner.setActive(
      open && state.mode === "autosave-reload" && form.leaf !== null && options.mayEdit === true,
    );
  };

  let lastValues = form.values;
  const unsubscribeForm = form.subscribe(() => {
    if (form.values === lastValues) return;
    lastValues = form.values;
    if (!open || !clientMerge()) return;
    requestRefs();
    updateTimer = stopTimer(updateTimer);
    updateTimer = setTimeout(() => {
      updateTimer = null;
      // Before the first update is sent, that update covers the change.
      if (!waitingFirst) sendUpdate();
    }, PREVIEW_UPDATE_DEBOUNCE_MS);
  });

  // An asset saved meanwhile (its alt text) is resolved again.
  const unsubscribeAssets = form.onAssetUpdated((asset) => {
    assetRefs.delete(asset);
    if (open && clientMerge()) requestRefs();
  });

  messages?.addEventListener("message", onMessage);

  const controller: PreviewController = {
    getState: () => state,
    subscribe(listener) {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
    attach(next) {
      if (frame === next) return;
      frame?.removeEventListener("load", onLoad);
      frame = next;
      frame?.addEventListener("load", onLoad);
      applySrc();
    },
    open() {
      if (open) return;
      open = true;
      if (clientMerge()) {
        requestRefs();
        initialPending = resolving;
      }
      controller.load();
    },
    load() {
      if (!open) return;
      if (refsHeld) {
        refsHeld = false;
        if (clientMerge()) requestRefs();
      }
      loads += 1;
      const current = loads;
      readyTimer = stopTimer(readyTimer);
      updateTimer = stopTimer(updateTimer);
      firstTimer = stopTimer(firstTimer);
      waitingFirst = false;
      awaitingLoad = false;
      srcPending = false;
      target = null;
      update({ phase: "loading" });
      data.read("preview_url", { leaf, site }).then(
        (answer) => {
          if (current !== loads || !open) return;
          let origin: string;
          try {
            origin = new URL(answer.url).origin;
          } catch {
            update({ phase: "unavailable" });
            return;
          }
          target = { url: answer.url, origin, mode: answer.mode };
          update({ mode: answer.mode });
          syncRunner();
          srcPending = true;
          applySrc();
        },
        () => {
          if (current === loads && open) update({ phase: "unavailable" });
        },
      );
    },
    close() {
      if (!open) return;
      open = false;
      refsHeld = false;
      loads += 1;
      readyTimer = stopTimer(readyTimer);
      updateTimer = stopTimer(updateTimer);
      firstTimer = stopTimer(firstTimer);
      waitingFirst = false;
      awaitingLoad = false;
      srcPending = false;
      target = null;
      syncRunner();
      update({ phase: "closed", renderedSeq: 0 });
    },
    destroy() {
      controller.close();
      controller.attach(null);
      runner.destroy();
      unsubscribeForm();
      unsubscribeAssets();
      messages?.removeEventListener("message", onMessage);
      listeners.clear();
    },
  };
  return controller;
}
