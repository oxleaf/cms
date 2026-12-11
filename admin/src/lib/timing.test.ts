import { readdirSync, readFileSync, statSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { expect, test } from "vitest";
import * as timing from "./timing";

const SRC = fileURLToPath(new URL("..", import.meta.url));

function files(dir: string): string[] {
  return readdirSync(dir).flatMap((name) => {
    const path = join(dir, name);
    return statSync(path).isDirectory() ? files(path) : [path];
  });
}

test("AC-ABUILD-27 every delay is a constant of timing.ts", () => {
  expect({ ...timing }).toEqual({
    PREVIEW_UPDATE_DEBOUNCE_MS: 150,
    PREVIEW_AUTOSAVE_DEBOUNCE_MS: 1000,
    PREVIEW_READY_TIMEOUT_MS: 10000,
    PREVIEW_FIRST_REFS_WAIT_MS: 1000,
    PICKER_SEARCH_DEBOUNCE_MS: 250,
    PALETTE_SEARCH_DEBOUNCE_MS: 150,
    BACKUP_INTERVAL_MS: 2000,
    BACKUP_MAX_AGE_DAYS: 7,
    PENDING_SKELETON_MS: 300,
    UI_STATE_DEBOUNCE_MS: 500,
    CHUNK_RELOAD_WINDOW_MS: 10000,
    PRESENCE_IDLE_MS: 600000,
    PRESENCE_HIDDEN_GRACE_MS: 120000,
    UPLOAD_RELOAD_INTERVAL_MS: 2000,
    UPLOAD_STALL_TIMEOUT_MS: 60000,
  });
  const literal = /\b(setTimeout|setInterval)\s*\(([\s\S]*?),\s*(\d+(?:\.\d+)?)\s*\)/g;
  const offenders: string[] = [];
  for (const path of files(SRC)) {
    if (path.endsWith(join("lib", "timing.ts")) || !/\.(ts|tsx)$/.test(path)) continue;
    for (const match of readFileSync(path, "utf8").matchAll(literal)) {
      if (Number(match[3]) > 0) offenders.push(`${path}: ${match[0].slice(0, 60)}`);
    }
  }
  expect(offenders).toEqual([]);
});
