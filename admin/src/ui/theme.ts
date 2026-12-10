// The admin's theme: `<html data-theme>` always holds the resolved value, `light` or `dark`.

export type ThemeSetting = "system" | "light" | "dark";

const QUERY = "(prefers-color-scheme: dark)";

let stopListening: (() => void) | null = null;

/**
 * Applies a theme setting at once, without a reload. `system` follows `prefers-color-scheme` and
 * keeps listening for changes; `light` and `dark` set the value and stop listening.
 */
export function applyTheme(setting: ThemeSetting): void {
  stopListening?.();
  stopListening = null;
  const root = document.documentElement;
  if (setting !== "system") {
    root.dataset["theme"] = setting;
    return;
  }
  const media = window.matchMedia(QUERY);
  root.dataset["theme"] = media.matches ? "dark" : "light";
  const listener = (event: MediaQueryListEvent) => {
    root.dataset["theme"] = event.matches ? "dark" : "light";
  };
  media.addEventListener("change", listener);
  stopListening = () => {
    media.removeEventListener("change", listener);
  };
}
