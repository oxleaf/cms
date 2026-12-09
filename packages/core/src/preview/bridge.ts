import { applyPreviewUpdate } from "../fields.js";
import type { LeafProps, NotFoundProps, PreviewInfo } from "../types.js";
import {
  PREVIEW_SOURCE,
  PREVIEW_VERSION,
  isPreviewMessage,
  type PreviewRenderedMessage,
  type PreviewReadyMessage,
  type PreviewUpdateMessage,
} from "./messages.js";

/** What a preview bridge works with. */
export interface PreviewBridgeOptions {
  /** The server's props of the page that is shown. */
  getProps(): LeafProps | NotFoundProps | null | undefined;
  /** Shows these props; settles when they are rendered. */
  apply(next: LeafProps): void | Promise<void>;
  /** Default: the global window, when there is one. */
  window?: Window;
}

/** The site side of the live preview, inside the admin's preview frame. */
export interface PreviewBridge {
  /** Attaches the message listener and syncs; does nothing without a window; idempotent. */
  start(): void;
  /** Reads `getProps()` again; call after the page changed. */
  sync(): void;
  /** Detaches the listener and removes both attributes. */
  stop(): void;
  /** Whether the bridge takes updates for the shown page. */
  readonly active: boolean;
}

const READY = "data-oxleaf-preview";
const SEQ = "data-oxleaf-preview-seq";

function previewOf(props: LeafProps | NotFoundProps | null | undefined): PreviewInfo | null {
  if (typeof props !== "object" || props === null || !("preview" in props)) return null;
  const preview = props.preview;
  if (preview === null || typeof preview !== "object") return null;
  const usable =
    preview.mode === "client-merge" &&
    preview.plan !== null &&
    preview.plan !== undefined &&
    !preview.suppress_ready;
  return usable ? preview : null;
}

/**
 * Creates the preview bridge of a page: it tells the admin the page is ready, takes the admin's
 * updates of the previewed leaf from the admin's origin only, merges each into the server's props
 * with `applyPreviewUpdate`, lets `apply` render the result, keeps the scroll position, and
 * reports what it rendered. It is active only inside a frame, for props previewed in client-merge
 * mode.
 */
export function createPreviewBridge(options: PreviewBridgeOptions): PreviewBridge {
  let win: Window | null = null;
  let started = false;
  let base: LeafProps | null = null;
  let preview: PreviewInfo | null = null;
  let lastSeq = 0;
  let queue: PreviewUpdateMessage[] = [];
  let processing = false;
  // Changes whenever the base is replaced or dropped, so an update applied for an older base
  // is not reported.
  let generation = 0;

  const root = (): HTMLElement | null => win?.document?.documentElement ?? null;

  const post = (message: PreviewReadyMessage | PreviewRenderedMessage, origin: string): void => {
    win?.parent.postMessage(message, origin);
  };

  const deactivate = (): void => {
    root()?.removeAttribute(READY);
    root()?.removeAttribute(SEQ);
    base = null;
    preview = null;
    lastSeq = 0;
    queue = [];
    generation += 1;
  };

  const process = async (): Promise<void> => {
    if (processing) return;
    processing = true;
    try {
      while (queue.length > 0 && win !== null && base !== null && preview !== null) {
        const update = queue.shift() as PreviewUpdateMessage;
        const current = { win, base, preview, generation };
        const x = win.scrollX;
        const y = win.scrollY;
        try {
          await options.apply(applyPreviewUpdate(current.base, update.props));
        } catch (error) {
          console.error("@oxleaf/core: the preview update could not be applied", error);
          continue;
        }
        if (current.generation !== generation) continue;
        if (current.win.scrollX !== x || current.win.scrollY !== y) current.win.scrollTo(x, y);
        root()?.setAttribute(SEQ, String(update.seq));
        post(
          {
            source: PREVIEW_SOURCE,
            version: PREVIEW_VERSION,
            type: "preview:rendered",
            seq: update.seq,
          },
          current.preview.admin_origin,
        );
      }
    } finally {
      processing = false;
    }
  };

  const onMessage = (event: MessageEvent): void => {
    if (win === null || base === null || preview === null) return;
    if (event.origin !== preview.admin_origin || event.source !== win.parent) return;
    const data: unknown = event.data;
    if (!isPreviewMessage(data) || data.type !== "preview:update") return;
    if (data.leafId !== preview.leaf_id || data.site !== preview.site) return;
    if (data.seq <= lastSeq) return;
    lastSeq = data.seq;
    queue.push(data);
    void process();
  };

  const sync = (): void => {
    if (!started || win === null) return;
    const props = options.getProps();
    const next = win.parent !== win ? previewOf(props) : null;
    if (next === null) {
      deactivate();
      return;
    }
    if (props === base) return;
    generation += 1;
    base = props as LeafProps;
    preview = next;
    lastSeq = 0;
    queue = [];
    post(
      {
        source: PREVIEW_SOURCE,
        version: PREVIEW_VERSION,
        type: "preview:ready",
        leafId: next.leaf_id,
        site: next.site,
      },
      next.admin_origin,
    );
    root()?.setAttribute(READY, "ready");
    root()?.setAttribute(SEQ, "0");
  };

  return {
    start() {
      if (started) return;
      const target = options.window ?? (typeof window === "undefined" ? undefined : window);
      if (target === undefined) return;
      win = target;
      started = true;
      win.addEventListener("message", onMessage);
      sync();
    },
    sync,
    stop() {
      if (!started) return;
      win?.removeEventListener("message", onMessage);
      deactivate();
      started = false;
      win = null;
    },
    get active() {
      return base !== null;
    },
  };
}
