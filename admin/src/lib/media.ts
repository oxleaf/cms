import { useSyncExternalStore } from "react";

/** The viewport widths of the admin's layouts. */
export const WIDE = "(min-width: 1280px)";
export const SUPPORTED = "(min-width: 1024px)";

/** Whether a media query matches, kept current as the viewport changes. */
export function useMediaQuery(query: string): boolean {
  return useSyncExternalStore(
    (onChange) => {
      if (typeof window.matchMedia !== "function") return () => {};
      const media = window.matchMedia(query);
      media.addEventListener("change", onChange);
      return () => {
        media.removeEventListener("change", onChange);
      };
    },
    // Without media queries (a test document) the widest layout applies.
    () => typeof window.matchMedia !== "function" || window.matchMedia(query).matches,
    () => true,
  );
}
