import { afterEach, expect, test, vi } from "vitest";
import { createSearchController } from "./search";

afterEach(() => {
  vi.useRealTimers();
});

test("AC-ADATA-37 the palette's search is debounced and an older answer never wins", async () => {
  vi.useFakeTimers();
  const started: { query: string; at: number; signal: AbortSignal }[] = [];
  const shown: string[] = [];
  let lastKeystroke = 0;
  const controller = createSearchController({
    search: (query, signal) => {
      started.push({ query, at: Date.now(), signal });
      const delay = query === "he" ? 300 : 50;
      return new Promise<string>((resolve) =>
        setTimeout(() => {
          resolve(`results of ${query}`);
        }, delay),
      );
    },
    onResults: (_query, results) => {
      shown.push(results);
    },
  });

  lastKeystroke = Date.now();
  controller.input("he");
  await vi.advanceTimersByTimeAsync(160);
  lastKeystroke = Date.now();
  controller.input("hello");
  await vi.advanceTimersByTimeAsync(1000);

  expect(started.map((request) => request.query)).toEqual(["he", "hello"]);
  expect(started[0]?.signal.aborted).toBe(true);
  expect(started[1]?.signal.aborted).toBe(false);
  expect(shown).toEqual(["results of hello"]);
  expect((started[1]?.at ?? 0) - lastKeystroke).toBeGreaterThanOrEqual(150);
  expect(started[0]?.at ?? 0).toBeGreaterThanOrEqual(150);
});
