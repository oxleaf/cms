import { parse, wcagContrast } from "culori";
import { expect, test } from "vitest";
import { themeTokens } from "../../tests/theme-tokens";

/** The token of a name of the contrast rules: `text` is `--ox-text`, `muted` is `--ox-text-muted`. */
function token(values: Record<string, string>, name: string): string {
  const value = values[name === "muted" ? "text-muted" : name];
  if (value === undefined) throw new Error(`no token ${name}`);
  return value;
}

function ratio(foreground: string, background: string): number {
  const fg = parse(foreground);
  const bg = parse(background);
  if (fg === undefined || bg === undefined)
    throw new Error(`cannot parse ${foreground} or ${background}`);
  return wcagContrast(fg, bg);
}

const TEXT_TOKENS = [
  "text",
  "text-body",
  "muted",
  "accent",
  "danger",
  "warning",
  "success",
  "info",
  "status-draft",
  "status-published",
  "status-changed",
  "status-scheduled",
  "status-disabled",
];

test("AC-ATHEME-02 the token pairs reach their WCAG contrast in both themes", () => {
  const failures: string[] = [];
  for (const theme of ["light", "dark"] as const) {
    const values = themeTokens(theme);
    const check = (fg: string, bg: string, minimum: number) => {
      const value = ratio(token(values, fg), token(values, bg));
      if (value < minimum)
        failures.push(
          `${theme}: ${fg} on ${bg} is ${value.toFixed(2)}:1, below ${String(minimum)}:1`,
        );
    };
    for (const fg of TEXT_TOKENS)
      for (const bg of ["bg", "nav", "surface", "surface-subtle", "surface-raised"])
        check(fg, bg, 4.5);
    check("on-accent", "accent", 4.5);
    check("on-accent", "danger", 4.5);
    // What stands on a tinted fill: a banner, a tone badge, a disabled button, a highlighted item.
    for (const tone of ["danger", "warning", "success", "info", "accent"]) {
      check(tone, `${tone}-subtle`, 4.5);
      check("text", `${tone}-subtle`, 4.5);
    }
    check("muted", "surface-sunken", 4.5);
    for (const fg of ["border-strong", "focus"])
      for (const bg of ["bg", "surface", "surface-subtle"]) check(fg, bg, 3);
  }
  expect(failures).toEqual([]);
});
