// What the spec files of the Playwright suite need (docs/spec/harness.md 6.4). A spec file
// imports from this file only, never from `@playwright/test`.
//
// The constants, the types, the tag-driven viewport, `skipUnlessOutcome`, the axe helper and the
// helpers for the test-mode endpoints are complete. The parts that need a running fixture app
// (the worker app of 6.3 and the MCP client behind `agent`) arrive with the fixture apps; until
// then they fail with a message that says so.

import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import AxeBuilder from "@axe-core/playwright";
import { test as base, expect } from "@playwright/test";
import type { APIRequestContext, Page } from "@playwright/test";

export { expect } from "@playwright/test";
export type {
  APIRequestContext,
  APIResponse,
  BrowserContext,
  FrameLocator,
  Locator,
  Page,
  TestInfo,
} from "@playwright/test";

// ---------------------------------------------------------------------------------------------
// Constants (docs/spec/harness.md 7.4). `oxleaf::testing::ux` defines the same values.
// ---------------------------------------------------------------------------------------------

export const FIXTURE_NOW = "2026-12-01T12:00:00Z";
export const FIXTURE_PASSWORD: string = "oxleaf-fixture-password-1";
export const FIXTURE_AGENT_TOKEN: string = "oxl_fixtureAgentTokenFixtureAgentTokenFixtureAA";
export const FIXTURE_IVY_INVITATION_TOKEN: string = "fixtureInvitationTokenFixtureInvitationToke";

/** The symbolic names of the `ux` seed with their UUIDs: `ids["leaf.about"]`. */
export const ids: Record<string, string> = JSON.parse(
  readFileSync(fileURLToPath(new URL("./fixture-ids.json", import.meta.url)), "utf8"),
) as Record<string, string>;

// ---------------------------------------------------------------------------------------------
// Types
// ---------------------------------------------------------------------------------------------

/** The fixture users of docs/spec/admin-ux.md 4.8, by fixture name. */
export type FixtureUser = "ada" | "paula" | "eddie" | "tess" | "bob" | "ivy" | "dirk" | "nora";

/** An entry of `GET /__oxleaf/test/actions` (docs/spec/actions.md, the write log). */
export interface WriteLogEntry {
  /** The action's struct name, for example `UpdateLeaf`. */
  action: string;
  actor: { kind: string; [key: string]: unknown };
  source: string;
  leafId?: string;
  assetId?: string;
  site?: string;
  at: string;
}

/** A job that `POST /__oxleaf/test/scheduler/run` executed (docs/spec/harness.md 5.6). */
export interface ExecutedJob {
  job: string | null;
  operation: string | null;
  leaf: string | null;
  asset: string | null;
  site: string | null;
  outcome: string | null;
}

/** A mail of `GET /__oxleaf/test/mail`. `links` holds the URLs of `text`, in order. */
export interface CapturedMail {
  to: string;
  subject: string;
  text: string;
  links: string[];
}

/** The body of `POST /__oxleaf/test/faults` (docs/spec/harness.md 5.8). */
export interface FaultInput {
  target: string;
  status?: number;
  delayMs?: number;
  count?: number;
  validationError?: { field: string; key: string; args?: Record<string, unknown> };
}

/** A tool of the MCP server's `tools/list`. */
export interface McpTool {
  name: string;
  description?: string;
  inputSchema?: unknown;
  _meta?: Record<string, unknown>;
}

export interface Agent {
  listTools(): Promise<McpTool[]>;
  /** Finds the tool generated from the action (by `_meta["oxleaf/action"]`); falls back to the derived wire name when the token does not list it. */
  call(
    action: string,
    input: unknown,
  ): Promise<{ status: number; isError: boolean; result: unknown; error?: unknown }>;
}

/** The app instance of one Playwright worker (docs/spec/harness.md 6.3). */
export interface WorkerApp {
  /** The worker's `APP_URL`: `http://localhost:<base port + worker index>`. */
  baseURL: string;
}

// ---------------------------------------------------------------------------------------------
// The extended test object
// ---------------------------------------------------------------------------------------------

function notBuilt(what: string): Error {
  return new Error(
    `tests/e2e/fixture.ts: ${what} is not built yet; it arrives with the fixture apps (docs/spec/harness.md 6.3 and 6.4)`,
  );
}

/**
 * `test` with one app instance per worker, the reset before each test and the viewport that
 * follows the tag `@narrow`. The browser clock is not touched: a test sets it as
 * docs/spec/admin-ux.md 7.5 says.
 */
export const test = base.extend<{ resetApp: void }, { workerApp: WorkerApp }>({
  // One app process and database per worker: copies the project's template, starts the release
  // binary and waits for `GET /up`.
  workerApp: [
    // Playwright reads a fixture's dependencies from the destructuring pattern, so it stays `{}`.
    async ({}, _use) => {
      throw notBuilt("the worker app");
    },
    { scope: "worker" },
  ],

  baseURL: async ({ workerApp }, use) => {
    await use(workerApp.baseURL);
  },

  // 1024×768 for a test tagged `@narrow`, else the default of the config.
  viewport: async ({ viewport }, use, testInfo) => {
    await use(testInfo.tags.includes("@narrow") ? { width: 1024, height: 768 } : viewport);
  },

  // Every test starts from the fixture snapshot.
  resetApp: [
    async ({ request }, use) => {
      const response = await request.post("/__oxleaf/test/reset");
      expect(response.status(), "POST /__oxleaf/test/reset").toBe(204);
      await use();
    },
    { auto: true },
  ],
});

// ---------------------------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------------------------

/**
 * Starts a session for a fixture user through `POST /__oxleaf/test/login`, so that the session
 * cookie lands in the page's browser context (docs/spec/admin-ux.md 7.4). Call it after the
 * reset and before the first navigation.
 */
export async function loginAs(page: Page, user: FixtureUser): Promise<void> {
  const response = await page
    .context()
    .request.post("/__oxleaf/test/login", { data: { email: `${user}@oxleaf.test` } });
  expect(response.status(), `POST /__oxleaf/test/login as ${user}`).toBe(204);
}

/**
 * An MCP client for an agent token: the `2026-07-28` protocol over `POST /mcp` with
 * `Authorization: Bearer <token>` (docs/spec/admin-ux.md 7.4).
 */
export function agent(token: string, baseURL: string): Agent {
  void token;
  void baseURL;
  return {
    listTools(): Promise<McpTool[]> {
      return Promise.reject(notBuilt("the MCP client of agent()"));
    },
    call(): Promise<{ status: number; isError: boolean; result: unknown; error?: unknown }> {
      return Promise.reject(notBuilt("the MCP client of agent()"));
    },
  };
}

/** Sets the app clock: `POST /__oxleaf/test/clock`. */
export async function setAppClock(request: APIRequestContext, now: string): Promise<void> {
  const response = await request.post("/__oxleaf/test/clock", { data: { now } });
  expect(response.status(), "POST /__oxleaf/test/clock").toBe(204);
}

/** Runs the scheduled jobs due at the app clock's now and returns the executed jobs. */
export async function runScheduler(request: APIRequestContext): Promise<ExecutedJob[]> {
  const response = await request.post("/__oxleaf/test/scheduler/run");
  expect(response.status(), "POST /__oxleaf/test/scheduler/run").toBe(200);
  return (await response.json()) as ExecutedJob[];
}

/** Every write action dispatched since the reset, oldest first. */
export async function actions(request: APIRequestContext): Promise<WriteLogEntry[]> {
  const response = await request.get("/__oxleaf/test/actions");
  expect(response.status(), "GET /__oxleaf/test/actions").toBe(200);
  return (await response.json()) as WriteLogEntry[];
}

/** The captured mails, newest last. */
export async function mail(request: APIRequestContext): Promise<CapturedMail[]> {
  const response = await request.get("/__oxleaf/test/mail");
  expect(response.status(), "GET /__oxleaf/test/mail").toBe(200);
  return (await response.json()) as CapturedMail[];
}

/** Registers a fault for the next operations on its target. */
export async function setFault(request: APIRequestContext, fault: FaultInput): Promise<void> {
  const response = await request.post("/__oxleaf/test/faults", { data: fault });
  expect(response.status(), "POST /__oxleaf/test/faults").toBe(204);
}

/** Clears every fault. */
export async function clearFaults(request: APIRequestContext): Promise<void> {
  const response = await request.delete("/__oxleaf/test/faults");
  expect(response.status(), "DELETE /__oxleaf/test/faults").toBe(204);
}

/** The axe run of docs/spec/admin-ux.md 7.7. */
export async function expectNoSeriousA11yViolations(page: Page): Promise<void> {
  await expect(page.locator("[aria-busy=true]")).toHaveCount(0);
  const results = await new AxeBuilder({ page })
    .withTags(["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa"])
    // Excludes the preview document inside the iframe; the iframe element itself is still scanned.
    .exclude({ fromFrames: ['iframe[title^="Preview of"]', "html"] })
    .analyze();
  const serious = results.violations.filter(
    (v) => v.impact === "serious" || v.impact === "critical",
  );
  expect(serious, JSON.stringify(serious, null, 2)).toEqual([]);
}

/** The recorded outcome of an experiment, or `null` when it is not recorded. */
function recordedOutcome(experiment: string, key?: string): string | null {
  const file = fileURLToPath(new URL(`../../docs/experiments/${experiment}.json`, import.meta.url));
  let outcome: unknown;
  try {
    outcome = (JSON.parse(readFileSync(file, "utf8")) as { outcome?: unknown }).outcome;
  } catch {
    return null;
  }
  if (key !== undefined) {
    const value =
      typeof outcome === "object" && outcome !== null
        ? (outcome as Record<string, unknown>)[key]
        : undefined;
    return typeof value === "string" ? value : null;
  }
  return typeof outcome === "string" ? outcome : null;
}

/**
 * Skips the running test unless the experiment recorded this outcome:
 * `skipUnlessOutcome("inertia-dual", "spa")`, `skipUnlessOutcome("image-formats", "on", "avif")`.
 * It is the first statement of every test whose AC carries an `@outcome` tag.
 */
export function skipUnlessOutcome(experiment: string, value: string, key?: string): void {
  const recorded = recordedOutcome(experiment, key);
  test.skip(
    recorded !== value,
    `the outcome ${experiment}${key === undefined ? "" : `:${key}`} is ${recorded ?? "not recorded"}, not ${value}`,
  );
}
