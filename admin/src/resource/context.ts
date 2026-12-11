// The resource descriptions and the time zone of the views, read from the contexts the app
// provides.

import { useContext } from "react";
import { DescriptionContext, TimeZoneContext } from "../data/resources";
import type { ResourceDescription, ResourceJson } from "./types";

/** The resource descriptions of the document. */
export function useDescription(): ResourceDescription {
  return useContext(DescriptionContext);
}

/** The description with this handle, or `null`. */
export function resourceOf(description: ResourceDescription, handle: string): ResourceJson | null {
  return description.resources.find((resource) => resource.handle === handle) ?? null;
}

/** The time zone of the views. */
export function useTimeZone(): string | undefined {
  return useContext(TimeZoneContext);
}
