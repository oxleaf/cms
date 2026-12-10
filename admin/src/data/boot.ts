// The boot payload: JSON in the shell's `#oxleaf-boot` element, read once by `main.tsx`.

import type { ScreenName } from "./client";
import type { ErrorKindWire } from "./errors";

export type PageState =
  | {
      status: 200;
      screen: ScreenName;
      /** The view the props are for: `panel.list` for the screen `panel`. */
      view: string;
      params: Record<string, string>;
      query: Record<string, string>;
      props: unknown;
    }
  | {
      status: 403 | 404 | 422 | 500 | 503;
      screen: ScreenName | null;
      error: { kind: ErrorKindWire };
    };

export interface Boot {
  admin_version: string;
  language: "en" | "nl";
  theme: "system" | "light" | "dark";
  poll_interval_ms: number;
  session: unknown;
  page?: PageState;
}

/** Reads the boot payload of the document. */
export function readBoot(doc: Document): Boot {
  const element = doc.getElementById("oxleaf-boot");
  return JSON.parse(element?.textContent ?? "{}") as Boot;
}
