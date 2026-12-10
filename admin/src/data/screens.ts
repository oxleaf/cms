// Screen props in the SPA outcome: one POST to `/admin/api/screens/{screen}` per navigation.

import type { ScreenName } from "./client";
import { AdminError, parseResponse } from "./errors";
import type { Transport } from "./transport";

/** What a screen load answers: the view and its props, or where to go instead. */
export type ScreenResult =
  | { kind: "view"; view: string; props: Record<string, unknown> }
  | { kind: "redirect"; to: string; replace: boolean };

export interface ScreenRequest {
  screen: ScreenName;
  params: Record<string, string>;
  query: Record<string, string>;
  /** Only these props (a partial reload). */
  only?: readonly string[];
  signal?: AbortSignal;
}

export type ScreenFetcher = (request: ScreenRequest) => Promise<ScreenResult>;

/** The screen fetcher over a transport. */
export function createScreenFetcher(
  transport: Transport,
  onVersion?: (version: string | null) => void,
): ScreenFetcher {
  return async (request) => {
    const body: Record<string, unknown> = { params: request.params, query: request.query };
    if (request.only !== undefined) body["only"] = request.only;
    let response;
    try {
      response = await transport(
        `/admin/api/screens/${encodeURIComponent(request.screen)}`,
        body,
        request.signal,
      );
    } catch (cause) {
      throw new AdminError("network", 0, cause instanceof Error ? cause.message : String(cause));
    }
    onVersion?.(response.adminVersion);
    const data = parseResponse(response.status, response.text) as Record<string, unknown>;
    if (typeof data["redirect"] === "string") {
      return { kind: "redirect", to: data["redirect"], replace: data["replace"] === true };
    }
    return {
      kind: "view",
      view: String(data["screen"]),
      props: (data["props"] ?? {}) as Record<string, unknown>,
    };
  };
}
