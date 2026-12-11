// The resource descriptions of the document, read with `resource_describe` after boot, and the time
// zone the resource views format in. Only the contexts live here, so the entry can provide them
// without loading the renderer under `src/resource/`.

import { createContext } from "react";
import type { ResourceDescription } from "../resource/types";

/** A description without resources, extensions or labels. */
export const EMPTY_DESCRIPTION: ResourceDescription = {
  resources: [],
  extensions: [],
  nav: [],
  slots: [],
  labels: { capabilities: {}, audit_codes: {}, target_kinds: {}, messages: {} },
};

export const DescriptionContext = createContext(EMPTY_DESCRIPTION);

/** The time zone dates are formatted and date filters computed in; the browser's when unset. */
export const TimeZoneContext = createContext<string | undefined>(undefined);
