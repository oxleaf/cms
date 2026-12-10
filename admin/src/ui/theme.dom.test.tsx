import { afterEach, expect, test, vi } from "vitest";
import { applyTheme } from "./theme";

afterEach(() => {
  vi.unstubAllGlobals();
});

test("AC-ATHEME-05 system follows the colour scheme until a fixed theme is chosen", () => {
  let matches = true;
  const listeners = new Set<(event: MediaQueryListEvent) => void>();
  vi.stubGlobal("matchMedia", (query: string) => ({
    get matches() {
      return matches;
    },
    media: query,
    addEventListener: (_type: string, listener: (event: MediaQueryListEvent) => void) => {
      listeners.add(listener);
    },
    removeEventListener: (_type: string, listener: (event: MediaQueryListEvent) => void) => {
      listeners.delete(listener);
    },
  }));
  const change = (next: boolean) => {
    matches = next;
    for (const listener of listeners) listener({ matches: next } as MediaQueryListEvent);
  };
  const seen: (string | undefined)[] = [];

  applyTheme("system");
  seen.push(document.documentElement.dataset["theme"]);
  change(false);
  seen.push(document.documentElement.dataset["theme"]);
  applyTheme("dark");
  seen.push(document.documentElement.dataset["theme"]);
  change(false);
  seen.push(document.documentElement.dataset["theme"]);

  expect(seen).toEqual(["dark", "light", "dark", "dark"]);
  expect(listeners.size).toBe(0);
});
