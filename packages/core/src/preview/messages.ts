import { isObject } from "../json.js";
import type { PreviewProps } from "../types.js";

/** The `source` of every preview message. */
export const PREVIEW_SOURCE = "oxleaf";
/** The `version` of the preview messages. */
export const PREVIEW_VERSION = 1;

interface PreviewEnvelope {
  source: "oxleaf";
  version: 1;
}

/** Sent by the page to the admin when it can take updates. */
export interface PreviewReadyMessage extends PreviewEnvelope {
  type: "preview:ready";
  leafId: string;
  site: string;
}

/** Sent by the admin: the whole unsaved form of the previewed leaf. */
export interface PreviewUpdateMessage extends PreviewEnvelope {
  type: "preview:update";
  leafId: string;
  site: string;
  seq: number;
  props: PreviewProps;
}

/** Sent by the page after it rendered an update. */
export interface PreviewRenderedMessage extends PreviewEnvelope {
  type: "preview:rendered";
  seq: number;
}

export type PreviewMessage = PreviewReadyMessage | PreviewUpdateMessage | PreviewRenderedMessage;

function isSeq(value: unknown): boolean {
  return typeof value === "number" && Number.isInteger(value) && value >= 1;
}

/**
 * True for a value that has one of the three shapes: the right source, version and type, strings
 * for `leafId` and `site`, an integer of at least 1 for `seq`, and for an update a `props` object
 * with a `fields` object and a `refs` object holding the objects `leaves` and `assets`.
 */
export function isPreviewMessage(value: unknown): value is PreviewMessage {
  if (
    !isObject(value) ||
    value["source"] !== PREVIEW_SOURCE ||
    value["version"] !== PREVIEW_VERSION
  ) {
    return false;
  }
  const addressed = typeof value["leafId"] === "string" && typeof value["site"] === "string";
  switch (value["type"]) {
    case "preview:ready":
      return addressed;
    case "preview:rendered":
      return isSeq(value["seq"]);
    case "preview:update": {
      const props = value["props"];
      const refs = isObject(props) ? props["refs"] : undefined;
      return (
        addressed &&
        isSeq(value["seq"]) &&
        isObject(props) &&
        isObject(props["fields"]) &&
        isObject(refs) &&
        isObject(refs["leaves"]) &&
        isObject(refs["assets"])
      );
    }
    default:
      return false;
  }
}
