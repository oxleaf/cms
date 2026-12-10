// The `--ox-*` tokens of `src/ui/theme.css`, for the contrast and brand tests.

import { readFileSync } from "node:fs";

export type Theme = "light" | "dark";

/** The `--ox-*` values of one theme block of `theme.css`, by name without the prefix. */
export function themeTokens(theme: Theme): Record<string, string> {
  const css = readFileSync(new URL("../src/ui/theme.css", import.meta.url), "utf8");
  const selector =
    theme === "light"
      ? /:root,\s*\[data-theme="light"\]\s*\{([^}]*)\}/
      : /\[data-theme="dark"\]\s*\{([^}]*)\}/;
  const body = selector.exec(css)?.[1];
  if (body === undefined) throw new Error(`theme.css has no ${theme} block`);
  const values: Record<string, string> = {};
  for (const match of body.matchAll(/--ox-([a-z-]+):\s*([^;]+);/g)) {
    values[match[1] ?? ""] = (match[2] ?? "").trim();
  }
  return values;
}
