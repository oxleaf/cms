// What the spec files of the Playwright suite need. A spec file imports from this file only, never
// from `@playwright/test`.

import type { ChildProcess } from "node:child_process";
import { spawn } from "node:child_process";
import { cpSync, mkdirSync, openSync, readFileSync, rmSync, closeSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import AxeBuilder from "@axe-core/playwright";
import { test as base, expect } from "@playwright/test";
import type { APIRequestContext, Locator, Page } from "@playwright/test";
import {
  appEnvironment,
  baseEnvironment,
  binaryOf,
  createPostgresDatabase,
  dropPostgresDatabase,
  e2eDatabase,
  FIXTURE_PASSWORD as PASSWORD,
  postgresDatabase,
  projectDirectory,
  projectNamed,
  ROOT,
  runCommand,
  stopProcess,
} from "./global-setup.ts";

export { expect } from "@playwright/test";
export type {
  APIRequestContext,
  APIResponse,
  Browser,
  BrowserContext,
  FrameLocator,
  Locator,
  Page,
  Request,
  TestInfo,
} from "@playwright/test";

// `oxleaf::testing::ux` defines the same values.
export const FIXTURE_NOW = "2026-12-01T12:00:00Z";
export { FIXTURE_PASSWORD } from "./global-setup.ts";
export const FIXTURE_AGENT_TOKEN: string = "oxl_fixtureAgentTokenFixtureAgentTokenFixtureAA";
export const FIXTURE_IVY_INVITATION_TOKEN: string = "fixtureInvitationTokenFixtureInvitationToke";

/** The symbolic names of the `ux` seed with their UUIDs: `ids["leaf.about"]`. */
export const ids: Record<string, string> = JSON.parse(
  readFileSync(fileURLToPath(new URL("./fixture-ids.json", import.meta.url)), "utf8"),
) as Record<string, string>;

/** The fixture users of the UX fixture, by fixture name. */
export type FixtureUser = "ada" | "paula" | "eddie" | "tess" | "bob" | "ivy" | "dirk" | "nora";

/** An entry of the write log, `GET /__oxleaf/test/actions`. */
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

/** A job that `POST /__oxleaf/test/scheduler/run` executed. */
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

/** The body of `POST /__oxleaf/test/faults`. */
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

/** The app instance of one Playwright worker. */
export interface WorkerApp {
  /** The worker's `APP_URL`: `http://localhost:<base port + worker index>`. */
  baseURL: string;
}

/** How long a worker's app may take to answer `GET /up`. */
const BOOT_LIMIT_MS = 10_000;

function sleep(ms: number): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

/** The status of `GET <url>`, or `null` when nothing answers. */
async function statusOf(url: string): Promise<number | null> {
  try {
    const response = await fetch(url, { signal: AbortSignal.timeout(1_000) });
    await response.arrayBuffer();
    return response.status;
  } catch {
    return null;
  }
}

/** The last lines of a worker's app log, for an error message. */
function logTail(file: string): string {
  try {
    return readFileSync(file, "utf8").split("\n").slice(-40).join("\n");
  } catch {
    return "";
  }
}

/**
 * A registration that serves the UX seed with another content model: `ux-owned` lets categories own
 * records, `ux-video` gives articles a video and videos in their text.
 */
export type FixtureVariant = "ux-owned" | "ux-video";

/** A started app: its process, its `APP_URL` and the directory it was given. */
interface StartedApp {
  app: ChildProcess;
  baseURL: string;
  directory: string;
}

/**
 * Starts the app of worker `slot` on a copy of the project's template and waits for `GET /up`.
 * On Postgres the database is a copy of the template database, and the directory gets the asset
 * disk and its snapshot.
 */
async function startWorkerApp(
  projectName: string,
  slot: number,
  variant: FixtureVariant | null,
): Promise<StartedApp> {
  const project = projectNamed(projectName);
  const template = projectDirectory(project, "template");
  const directory = projectDirectory(project, slot);
  rmSync(directory, { recursive: true, force: true });
  mkdirSync(directory, { recursive: true });
  if (e2eDatabase() === "postgres") {
    await createPostgresDatabase(
      postgresDatabase(project, slot),
      postgresDatabase(project, "template"),
    );
  }
  // Every process that wrote the template has exited, so its files are complete; a `-wal` file such
  // a process left holds committed transactions and is copied with it, a `-shm` file is not.
  cpSync(template, directory, {
    recursive: true,
    filter: (source) => !source.endsWith("-shm"),
  });
  const env = appEnvironment(project, slot);
  if (variant !== null) env["OXLEAF_FIXTURE"] = variant;
  return serveApp(projectName, slot, env, directory);
}

/** Stops an app and removes its directory and, on Postgres, the database of its slot. */
async function removeApp(projectName: string, slot: number, started: StartedApp): Promise<void> {
  await stopProcess(started.app);
  rmSync(started.directory, { recursive: true, force: true });
  if (e2eDatabase() === "postgres") {
    await dropPostgresDatabase(postgresDatabase(projectNamed(projectName), slot));
  }
}

/** Starts the release binary of a project's app with `env` and waits for `GET /up`. */
async function serveApp(
  projectName: string,
  slot: number,
  env: Record<string, string>,
  directory: string,
): Promise<StartedApp> {
  const project = projectNamed(projectName);
  const binary = binaryOf(project);
  const baseURL = env["APP_URL"] as string;
  const log = join(directory, "app.log");
  const out = openSync(log, "a");
  const app = spawn(binary, [], {
    cwd: join(ROOT, project.appDir),
    env: { ...baseEnvironment(), ...env },
    stdio: ["ignore", out, out],
  });
  closeSync(out);

  const deadline = Date.now() + BOOT_LIMIT_MS;
  for (;;) {
    if (app.exitCode !== null || app.signalCode !== null) {
      throw new Error(
        `${project.name} worker ${slot}: ${project.binary} exited with code ${app.exitCode} before GET /up answered:\n${logTail(log)}`,
      );
    }
    if ((await statusOf(`${baseURL}/up`)) === 200) break;
    if (Date.now() > deadline) {
      await stopProcess(app);
      throw new Error(
        `${project.name} worker ${slot}: GET ${baseURL}/up did not answer 200 within ${BOOT_LIMIT_MS} ms:\n${logTail(log)}`,
      );
    }
    await sleep(25);
  }
  return { app, baseURL, directory };
}

/** The slot offset of the app a test starts without test mode, beside the worker's own. */
const PLAIN_SLOT = 50;

/**
 * Starts the project's app without test mode on a database of its own: the app's own registration,
 * migrated, with one administrator (`admin@oxleaf.test`, `FIXTURE_PASSWORD`) and a fixture snapshot
 * of that state, so a reset that ran would visibly undo later changes. The fixture variables are
 * left out, so the app serves its own content model.
 */
async function startPlainApp(projectName: string, workerIndex: number): Promise<StartedApp> {
  const project = projectNamed(projectName);
  const slot = PLAIN_SLOT + workerIndex;
  const directory = projectDirectory(project, slot);
  rmSync(directory, { recursive: true, force: true });
  mkdirSync(join(directory, "assets"), { recursive: true });
  if (e2eDatabase() === "postgres") await createPostgresDatabase(postgresDatabase(project, slot));
  const env = appEnvironment(project, slot);
  const port = env["PORT"] as string;
  delete env["OXLEAF_FIXTURE"];
  for (const [variable] of project.sites) delete env[variable];
  // The starter kit's own sites.
  env["OXLEAF_SITE_EN_URL"] = `http://localhost:${port}`;
  env["OXLEAF_SITE_NL_URL"] = `http://localhost:${port}`;
  const commands = { ...env };
  delete commands["PORT"];
  delete commands["SERVER_PORT"];
  await runCommand(project, ["migrate", "--force"], commands);
  await runCommand(
    project,
    ["oxleaf:user", "--email", "admin@oxleaf.test", "--name", "Plain Admin", "--password-stdin"],
    commands,
    PASSWORD,
  );
  await runCommand(project, ["oxleaf:fixture:snapshot"], commands);
  delete env["OXLEAF_TEST_MODE"];
  return serveApp(projectName, slot, env, directory);
}

/**
 * `test` with one app instance per worker, the reset before each test and the viewport that follows
 * the tag `@narrow`. The browser clock is not touched: a test sets it itself.
 */
export const test = base.extend<
  { resetApp: void; staticHtml: (html: string) => Promise<Page>; plainApp: WorkerApp },
  { workerApp: WorkerApp; variant: FixtureVariant | null }
>({
  variant: [null, { option: true, scope: "worker" }],
  // One app process and database per worker: copies the project's template to
  // `target/harness/e2e/<project>/w<index>/`, starts the release binary in the app's directory and
  // waits for `GET /up`. At the worker's end the app is stopped and the directory removed.
  workerApp: [
    async ({ variant }, use, workerInfo) => {
      const { name } = workerInfo.project;
      const started = await startWorkerApp(name, workerInfo.parallelIndex, variant);
      try {
        await use({ baseURL: started.baseURL });
      } finally {
        await removeApp(name, workerInfo.parallelIndex, started);
      }
    },
    { scope: "worker", timeout: 30_000 },
  ],

  baseURL: async ({ workerApp }, use) => {
    await use(workerApp.baseURL);
  },

  // A second app of the worker's project, started for the test without test mode
  // (`OXLEAF_TEST_MODE` unset) on a database of its own; stopped and removed after the test.
  plainApp: [
    async ({}, use, testInfo) => {
      const { name } = testInfo.project;
      const started = await startPlainApp(name, testInfo.parallelIndex);
      try {
        await use({ baseURL: started.baseURL });
      } finally {
        await removeApp(name, PLAIN_SLOT + testInfo.parallelIndex, started);
      }
    },
    { timeout: 30_000 },
  ],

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

  // Loads an HTML document, such as the body of a `request.get`, into a page of its own with
  // JavaScript off, so a test inspects what the server sent with locators. The page's context
  // closes with the test.
  staticHtml: async ({ browser }, use) => {
    const contexts: Array<Awaited<ReturnType<typeof browser.newContext>>> = [];
    await use(async (html) => {
      const context = await browser.newContext({ javaScriptEnabled: false });
      contexts.push(context);
      const page = await context.newPage();
      await page.setContent(html, { waitUntil: "domcontentloaded" });
      return page;
    });
    for (const context of contexts) await context.close();
  },
});

/**
 * Starts a session for a fixture user through `POST /__oxleaf/test/login`, so that the session
 * cookie lands in the page's browser context. Call it after the reset and before the first
 * navigation.
 */
export async function loginAs(page: Page, user: FixtureUser): Promise<void> {
  const response = await page
    .context()
    .request.post("/__oxleaf/test/login", { data: { email: `${user}@oxleaf.test` } });
  expect(response.status(), `POST /__oxleaf/test/login as ${user}`).toBe(204);
}

/**
 * Signs in as a fixture user through `/__oxleaf/test/login` in the given request context, which is
 * not the page's, and dispatches one action through the admin's JSON transport with the admin
 * origin and that session. Resolves with `data`, rejects with the error body. For setting up state,
 * never instead of the step an AC checks.
 */
export async function actAs(
  request: APIRequestContext,
  user: FixtureUser,
  action: string,
  input: Record<string, unknown>,
): Promise<unknown> {
  const login = await request.post("/__oxleaf/test/login", {
    data: { email: `${user}@oxleaf.test` },
  });
  expect(login.status(), `POST /__oxleaf/test/login as ${user}`).toBe(204);
  const origin = new URL(login.url()).origin;
  const response = await request.post(`/admin/api/actions/${action}`, {
    data: input,
    headers: { Origin: origin },
  });
  const body = (await response.json()) as { data?: unknown; error?: unknown };
  if (response.status() !== 200 || body.error !== undefined) {
    throw new Error(`${action} as ${user} answered ${response.status()}: ${JSON.stringify(body)}`);
  }
  return body.data;
}

/**
 * Saves a leaf's working draft on a site as another fixture user, in the given request context
 * (not the page's): reads `leaf_get` and dispatches `leaf_update` with its version and the fields
 * `change` returns. For setting up a concurrent write, never instead of the step an AC checks.
 */
export async function updateAs(
  request: APIRequestContext,
  user: FixtureUser,
  leaf: string,
  site: string,
  change: (fields: Record<string, unknown>) => Record<string, unknown>,
): Promise<void> {
  const login = await request.post("/__oxleaf/test/login", {
    data: { email: `${user}@oxleaf.test` },
  });
  expect(login.status(), `POST /__oxleaf/test/login as ${user}`).toBe(204);
  const read = await request.post("/admin/api/reads/leaf_get", {
    data: { leaf, site },
    headers: { Origin: new URL(login.url()).origin },
  });
  expect(read.status(), "leaf_get").toBe(200);
  const doc = (
    (await read.json()) as { data: { version: number; fields: Record<string, unknown> } }
  ).data;
  await actAs(request, user, "leaf_update", {
    leaf,
    site,
    base_version: doc.version,
    fields: change(doc.fields),
  });
}

/** The MCP protocol revision the client speaks. */
const MCP_VERSION = "2026-07-28";

/** One answer of the MCP endpoint: the HTTP status and the JSON-RPC message, or the error body. */
interface McpAnswer {
  status: number;
  message: Record<string, unknown> | null;
}

function record(value: unknown): Record<string, unknown> | null {
  return typeof value === "object" && value !== null && !Array.isArray(value)
    ? (value as Record<string, unknown>)
    : null;
}

/** The body of an MCP answer: one JSON document, or the `data:` lines of an event stream. */
function mcpMessage(text: string, id: number): Record<string, unknown> | null {
  try {
    return record(JSON.parse(text));
  } catch {
    // An event stream: the message with the request's id.
    for (const line of text.split("\n")) {
      if (!line.startsWith("data:")) continue;
      try {
        const message = record(JSON.parse(line.slice("data:".length)));
        if (message?.["id"] === id) return message;
      } catch {
        // Not a JSON line.
      }
    }
    return null;
  }
}

/**
 * The wire name of an action by the naming rule: the struct `<Verb><Resource>` is the tool
 * `<resource>_<verb>` in snake case (`UpdateLeaf` is `leaf_update`).
 */
function wireName(action: string): string {
  const words = action.match(/[A-Z][a-z0-9]*/g) ?? [action];
  const [verb, ...resource] = words.map((word) => word.toLowerCase());
  return [...resource, verb].join("_");
}

/**
 * An MCP client for an agent token: the `2026-07-28` protocol over `POST /mcp` with `Authorization:
 * Bearer <token>`. Each request carries the protocol version in its headers and in `params._meta`,
 * as a modern request must.
 */
export function agent(token: string, baseURL: string): Agent {
  let nextId = 1;

  async function send(method: string, params: Record<string, unknown>): Promise<McpAnswer> {
    const id = nextId++;
    const headers: Record<string, string> = {
      "content-type": "application/json",
      accept: "application/json, text/event-stream",
      authorization: `Bearer ${token}`,
      "mcp-protocol-version": MCP_VERSION,
      "mcp-method": method,
    };
    if (method === "tools/call" && typeof params["name"] === "string") {
      headers["mcp-name"] = params["name"];
    }
    const body = {
      jsonrpc: "2.0",
      id,
      method,
      params: {
        ...params,
        _meta: {
          "io.modelcontextprotocol/protocolVersion": MCP_VERSION,
          "io.modelcontextprotocol/clientCapabilities": {},
        },
      },
    };
    const response = await fetch(new URL("/mcp", baseURL), {
      method: "POST",
      headers,
      body: JSON.stringify(body),
    });
    return { status: response.status, message: mcpMessage(await response.text(), id) };
  }

  /** Every tool of `tools/list`, page by page; `null` when the server refuses the list. */
  async function tools(): Promise<{ tools: McpTool[] } | { refused: McpAnswer }> {
    const listed: McpTool[] = [];
    let cursor: string | undefined;
    do {
      const answer = await send("tools/list", cursor === undefined ? {} : { cursor });
      const result = record(answer.message?.["result"]);
      if (answer.status !== 200 || result === null) return { refused: answer };
      listed.push(...((Array.isArray(result["tools"]) ? result["tools"] : []) as McpTool[]));
      cursor = typeof result["nextCursor"] === "string" ? result["nextCursor"] : undefined;
    } while (cursor !== undefined);
    return { tools: listed };
  }

  return {
    async listTools(): Promise<McpTool[]> {
      const listing = await tools();
      if ("refused" in listing) {
        throw new Error(
          `tools/list answered ${listing.refused.status}: ${JSON.stringify(listing.refused.message)}`,
        );
      }
      return listing.tools;
    },

    async call(action, input) {
      const listing = await tools();
      const tool =
        "tools" in listing
          ? listing.tools.find((entry) => entry._meta?.["oxleaf/action"] === action)
          : undefined;
      const answer = await send("tools/call", {
        name: tool?.name ?? wireName(action),
        arguments: input,
      });
      const message = answer.message;
      const result = record(message?.["result"]);
      if (message !== null && "error" in message) {
        return { status: answer.status, isError: true, result: null, error: message["error"] };
      }
      if (answer.status !== 200 || result === null) {
        return { status: answer.status, isError: true, result: null, error: message };
      }
      const isError = result["isError"] === true;
      return isError
        ? {
            status: answer.status,
            isError,
            result,
            error: result["structuredContent"] ?? result["content"],
          }
        : { status: answer.status, isError, result };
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

/**
 * The status badge of a leaf screen's action bar, by its text. The action bar is the `group` named
 * by the screen's `h1` (admin-ux.md 5.7), so a badge of the Sites card, the status card or a
 * reference row never matches (7.2: a status badge inside a located container). It is found behind
 * an open modal dialog too, which hides the page from the accessibility tree but not from view.
 */
export function statusBadge(page: Page, text: string): Locator {
  return page
    .getByRole("main", { includeHidden: true })
    .getByRole("group", { includeHidden: true })
    .filter({ has: page.getByRole("heading", { level: 1, includeHidden: true }) })
    .getByText(text, { exact: true });
}

const NAME_MISMATCH = "label-content-name-mismatch";

/**
 * The widgets named by the visible words they start with: a tree item by its title, an "Add block"
 * option by its label. The rest of their visible text (type and status, or the block's
 * description) is their accessible description. WCAG 2.5.3 holds, since the name is the visible
 * label, but axe's label-content-name-mismatch wants every visible word in the name, so that one
 * rule skips these elements; every other rule scans them. The selectors follow the ids of their
 * descriptions: when those change, the rule fails the scan instead of skipping more. The sidebar's
 * two menu buttons, the site switcher and the user menu, skip it too: axe counts their
 * `aria-hidden` initials, and the user menu's email, as words of a label the name leaves out.
 */
const NAMED_BY_FIRST_WORDS =
  '[role="treeitem"][aria-describedby^="tree-type-"], [role="option"][aria-describedby$="-description"], nav[aria-label] button[aria-haspopup="menu"]';

/**
 * The empty spans with which Base UI keeps the focus in an open menu: focusable and `aria-hidden`
 * by design, since they pass the focus on. Axe leaves them for review while it sees a modal layer,
 * but it looks for that layer at fixed points of the window, and Base UI cuts the menu's button out
 * of it: with a button at such a point (the site switcher at 1440×900) it reports them instead.
 */
const FOCUS_GUARD = "[data-base-ui-focus-guard]";

/** The axe run every admin screen passes. */
export async function expectNoSeriousA11yViolations(page: Page): Promise<void> {
  await expect(page.locator("[aria-busy=true]")).toHaveCount(0);
  // Excludes the preview document inside the iframe; the iframe element itself is still scanned.
  const axe = () =>
    new AxeBuilder({ page }).exclude({ fromFrames: ['iframe[title^="Preview of"]', "html"] });
  const results = await axe()
    .withTags(["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa"])
    .disableRules(NAME_MISMATCH)
    .exclude(FOCUS_GUARD)
    .analyze();
  const mismatch = await axe().withRules(NAME_MISMATCH).exclude(NAMED_BY_FIRST_WORDS).analyze();
  const serious = [...results.violations, ...mismatch.violations].filter(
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
