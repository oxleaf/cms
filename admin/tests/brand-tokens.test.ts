import { converter, parse } from "culori";
import { expect, test } from "vitest";
import { themeTokens, type Theme } from "./theme-tokens";

/** The tokens that hold a brand colour exactly, by theme: the rows of the brand's palette table. */
const BRAND_TOKENS: readonly [token: string, theme: Theme, hex: string][] = [
  ["bg", "light", "#F3F2EF"],
  ["text", "light", "#2B1A12"],
  ["text-inverse", "light", "#F3F2EF"],
  ["on-accent", "light", "#F3F2EF"],
  ["accent", "light", "#A9481E"],
  ["surface", "dark", "#2B1A12"],
];

/** A colour channel from 0 to 1 as a whole number from 0 to 255. */
const channel = (value: number) => Math.round(Math.min(1, Math.max(0, value)) * 255);

test("AC-ATHEME-11 the brand-exact tokens equal the brand colours within 2 per channel", () => {
  const toRgb = converter("rgb");
  const failures: string[] = [];
  for (const [name, theme, hex] of BRAND_TOKENS) {
    const value = themeTokens(theme)[name];
    const converted = value === undefined ? undefined : toRgb(parse(value));
    const brand = toRgb(parse(hex));
    if (converted === undefined || brand === undefined) {
      failures.push(`${theme} ${name}: cannot convert ${String(value)}`);
      continue;
    }
    for (const key of ["r", "g", "b"] as const) {
      const distance = Math.abs(channel(converted[key]) - channel(brand[key]));
      if (distance > 2)
        failures.push(`${theme} ${name}: ${key} differs from ${hex} by ${String(distance)}`);
    }
  }
  expect(failures).toEqual([]);
});
