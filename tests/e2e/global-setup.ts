// Global setup of the Playwright suite, and the table of the projects it serves.
//
// For every selected project the setup builds the template `target/harness/e2e/<project>/template/`
// with the project's release binary: a migrated SQLite database, its asset directory, the seed and
// the fixture snapshot beside both, which `POST /__oxleaf/test/reset` restores. For a project with
// an SSR sidecar it starts one `node bootstrap/ssr/app.js` in the app's directory, on the
// framework's fixed address. The renderer gate runs the React starter separately from Vue.
// The returned teardown stops the sidecar and removes the templates.
//
// With `OXLEAF_E2E_DB=postgres` (the release gate `e2e-postgres`) the databases live on the
// harness's Postgres cluster instead (`OXLEAF_TEST_PG_URL`): the template is the database
// `oxleaf_tpl_e2e_<project>`, with the fixture snapshot in its schema `oxleaf_snapshot`, and the
// template directory holds only the asset disk and its snapshot. The cluster is the harness's own
// (`pnpm harness pg start`), and `pnpm harness pg sweep` drops what a crashed run left.
//
// The worker fixture of `fixture.ts` copies a template per worker and starts the app on it.

import type { ChildProcess } from "node:child_process";
import { execFileSync, spawn } from "node:child_process";
import { existsSync, mkdirSync, readdirSync, rmSync, symlinkSync } from "node:fs";
import { connect } from "node:net";
import { join, relative, sep } from "node:path";
import { fileURLToPath } from "node:url";
import type { FullConfig } from "@playwright/test";
import { copyReactFile } from "../../fixtures/starter/react/overlay.ts";

/** The repository root. */
export const ROOT = fileURLToPath(new URL("../..", import.meta.url));

/** Where the projects' templates and worker directories live. */
const E2E_DIR = join(ROOT, "target/harness/e2e");

// `oxleaf::testing::ux` defines the same value.
export const FIXTURE_PASSWORD: string = "oxleaf-fixture-password-1";

/** The fixed test key: the 32 bytes of `oxleaf-fixed-test-key-0123456789`, base64-encoded. */
const TEST_APP_KEY = "base64:b3hsZWFmLWZpeGVkLXRlc3Qta2V5LTAxMjM0NTY3ODk=";

/** The address the framework renders through when `INERTIA_SSR` is on. */
export const SSR_PORT = 13714;

/** The harness's Postgres cluster when the gate does not name it (`pnpm harness pg start`). */
const DEFAULT_PG_URL = "postgres://oxleaf@127.0.0.1:54329/postgres";
/** The advisory lock the test kit holds around a copy of a template database. */
const TEMPLATE_LOCK = 7301;

/** The database every app of this run uses: `OXLEAF_E2E_DB`, SQLite when it is not set. */
export function e2eDatabase(): "sqlite" | "postgres" {
  const value = process.env["OXLEAF_E2E_DB"];
  if (value === undefined || value === "" || value === "sqlite") return "sqlite";
  if (value === "postgres") return "postgres";
  throw new Error(`tests/e2e: OXLEAF_E2E_DB must be "sqlite" or "postgres", not "${value}"`);
}

export interface E2eProject {
  name: string;
  /** The fixture app's directory, relative to the root; the app runs there (its base path). */
  appDir: string;
  /** The app's release binary, relative to the root. */
  binary: string;
  /** The seed: `ux` through `oxleaf:fixture:load`, or the app's own through `db:seed`. */
  seed: "ux" | "starter";
  /** The value of `OXLEAF_FIXTURE`; `null` leaves it unset. */
  fixture: string | null;
  basePort: number;
  /** True for a project whose app renders through the SSR sidecar. */
  ssr: boolean;
  /** The `OXLEAF_SITE_<HANDLE>_URL` variables with the host of each origin. */
  sites: Array<[variable: string, host: string]>;
}

const UX_SITES: E2eProject["sites"] = [
  ["OXLEAF_SITE_DEMO_EN_URL", "localhost"],
  ["OXLEAF_SITE_DEMO_NL_URL", "localhost"],
  ["OXLEAF_SITE_BRAND_B_EN_URL", "brand-b.localhost"],
];

/** The projects of `playwright.config.ts` with their app, seed, base port and sidecar. */
export const PROJECTS: readonly E2eProject[] = [
  {
    name: "inertia-vue",
    appDir: "fixtures/starter",
    binary: "target/release/starter",
    seed: "ux",
    fixture: "ux",
    basePort: 4100,
    ssr: true,
    sites: UX_SITES,
  },
  {
    name: "inertia-react",
    appDir: "fixtures/inertia-react",
    binary: "target/release/inertia-react",
    seed: "ux",
    fixture: "ux",
    basePort: 4200,
    ssr: false,
    sites: UX_SITES,
  },
  {
    name: "minijinja",
    appDir: "fixtures/minijinja",
    binary: "target/release/minijinja",
    seed: "ux",
    fixture: "ux",
    basePort: 4300,
    ssr: false,
    sites: UX_SITES,
  },
  {
    name: "starter-seed",
    appDir: "fixtures/starter",
    binary: "target/release/starter",
    seed: "starter",
    fixture: null,
    basePort: 4400,
    ssr: true,
    sites: [
      ["OXLEAF_SITE_EN_URL", "localhost"],
      ["OXLEAF_SITE_NL_URL", "localhost"],
    ],
  },
  {
    name: "starter-react",
    appDir: "target/harness/e2e/starter-react/app",
    binary: "target/release/starter",
    seed: "starter",
    fixture: null,
    basePort: 4800,
    ssr: true,
    sites: [
      ["OXLEAF_SITE_EN_URL", "localhost"],
      ["OXLEAF_SITE_NL_URL", "localhost"],
    ],
  },
  {
    name: "extension",
    appDir: "fixtures/minijinja",
    binary: "target/release/minijinja",
    seed: "ux",
    fixture: "ux",
    basePort: 4600,
    ssr: false,
    sites: UX_SITES,
  },
  {
    // The UX fixture with following: the `ux` seed in the registration `ux-follow`, in which
    // `demo-nl` follows `demo-en`.
    name: "follow",
    appDir: "fixtures/starter",
    binary: "target/release/starter",
    seed: "ux",
    fixture: "ux-follow",
    basePort: 4700,
    ssr: false,
    sites: UX_SITES,
  },
];

export function projectNamed(name: string): E2eProject {
  const project = PROJECTS.find((entry) => entry.name === name);
  if (!project) throw new Error(`tests/e2e: unknown project "${name}"`);
  return project;
}

/** `target/harness/e2e/<project>/template` or `…/w<index>`. */
export function projectDirectory(project: E2eProject, slot: "template" | number): string {
  return join(E2E_DIR, project.name, slot === "template" ? "template" : `w${slot}`);
}

/**
 * The Postgres database of a slot: `oxleaf_tpl_e2e_<project>` for the template, `oxleaf_e2e_w<i>`
 * for a worker. A worker's index is unique among the workers that run at one time, whatever
 * their project, and the fixture drops the database when the worker ends.
 */
export function postgresDatabase(project: E2eProject, slot: "template" | number): string {
  return slot === "template"
    ? `oxleaf_tpl_e2e_${project.name.replace(/-/g, "_")}`
    : `oxleaf_e2e_w${slot}`;
}

/** The URL of a database of the harness's cluster. */
function postgresUrl(database: string): string {
  const url = new URL(process.env["OXLEAF_TEST_PG_URL"] || DEFAULT_PG_URL);
  url.pathname = `/${database}`;
  return url.toString();
}

/** The database variables of a slot's app and commands. */
function databaseEnvironment(
  project: E2eProject,
  slot: "template" | number,
  directory: string,
): Record<string, string> {
  return e2eDatabase() === "postgres"
    ? {
        DB_CONNECTION: "postgres",
        DATABASE_URL: postgresUrl(postgresDatabase(project, slot)),
      }
    : {
        DB_CONNECTION: "sqlite",
        DATABASE_URL: `sqlite://${join(directory, "db.sqlite")}?mode=rwc`,
      };
}

/**
 * Runs statements on the cluster's maintenance database with `psql`, in one session, each in a
 * transaction of its own (`CREATE DATABASE` refuses a transaction block). Throws with the output
 * when one fails; the session ends with `psql`, which releases an advisory lock it took.
 */
async function postgresStatements(statements: string[]): Promise<void> {
  const args = ["-X", "-q", "-v", "ON_ERROR_STOP=1", "-d", postgresUrl("postgres")];
  for (const statement of statements) args.push("-c", statement);
  const child = spawn("psql", args, { stdio: ["ignore", "pipe", "pipe"] });
  let output = "";
  child.stdout.on("data", (chunk: Buffer) => (output += chunk.toString()));
  child.stderr.on("data", (chunk: Buffer) => (output += chunk.toString()));
  const code = await new Promise<number | null>((resolve, reject) => {
    child.on("error", reject);
    child.on("close", resolve);
  });
  if (code !== 0) {
    throw new Error(
      `tests/e2e: psql exited with code ${code}:\n${statements.join("\n")}\n${output}`,
    );
  }
}

function identifier(name: string): string {
  return `"${name.replace(/"/g, '""')}"`;
}

/**
 * Creates a database of the cluster, replacing one a crashed run left, empty or as a copy of
 * `template`. Postgres refuses two copies of one template at a time, so the copy holds the
 * advisory lock the test kit uses for the same purpose.
 */
export async function createPostgresDatabase(name: string, template?: string): Promise<void> {
  await postgresStatements([
    `SELECT pg_advisory_lock(${TEMPLATE_LOCK})`,
    `DROP DATABASE IF EXISTS ${identifier(name)} WITH (FORCE)`,
    template === undefined
      ? `CREATE DATABASE ${identifier(name)}`
      : `CREATE DATABASE ${identifier(name)} TEMPLATE ${identifier(template)}`,
  ]);
}

/** Drops a database of the cluster; its app has stopped. */
export async function dropPostgresDatabase(name: string): Promise<void> {
  await postgresStatements([`DROP DATABASE IF EXISTS ${identifier(name)} WITH (FORCE)`]);
}

/**
 * The environment of the app of worker `slot`, or of the commands that build the template:
 * the table of the harness's worker environment, with the database and the asset directory in the
 * slot's directory. A server listens on `SERVER_PORT` outside Laravel Cloud, which reads `PORT`;
 * the template's commands start no server and get neither.
 */
export function appEnvironment(
  project: E2eProject,
  slot: "template" | number,
): Record<string, string> {
  const port = project.basePort + (slot === "template" ? 0 : slot);
  const directory = projectDirectory(project, slot);
  const env: Record<string, string> = {};
  if (slot !== "template") {
    env["PORT"] = String(port);
    env["SERVER_PORT"] = String(port);
  }
  Object.assign(env, {
    APP_ENV: "production",
    APP_DEBUG: "false",
    APP_KEY: TEST_APP_KEY,
    APP_URL: `http://localhost:${port}`,
    OXLEAF_TEST_MODE: "1",
    OXLEAF_ADMIN_POLL_INTERVAL_MS: "1000",
    ...databaseEnvironment(project, slot, directory),
    OXLEAF_ASSETS_LOCAL_ROOT: join(directory, "assets"),
    INERTIA_SSR: project.ssr ? "true" : "false",
    QUEUE_CONNECTION: "sync",
  });
  if (project.fixture !== null) env["OXLEAF_FIXTURE"] = project.fixture;
  for (const [variable, host] of project.sites) env[variable] = `http://${host}:${port}`;
  return env;
}

/** What an app process inherits from this one: nothing but these, so no developer setting leaks. */
export function baseEnvironment(): Record<string, string> {
  const env: Record<string, string> = {};
  for (const name of ["PATH", "HOME", "TMPDIR"]) {
    const value = process.env[name];
    if (value !== undefined) env[name] = value;
  }
  return env;
}

/** The release binary of a project's app; throws when it was not built. */
export function binaryOf(project: E2eProject): string {
  const binary = join(ROOT, project.binary);
  if (!existsSync(binary)) {
    throw new Error(
      `${project.binary} does not exist; build it with: pnpm harness fixture build ${project.binary.split("/").at(-1) ?? ""}`,
    );
  }
  return binary;
}

/** Runs one of the app's commands to its end; throws with its output when it does not exit 0. */
export async function runCommand(
  project: E2eProject,
  args: string[],
  env: Record<string, string>,
  stdin = "",
): Promise<void> {
  const child = spawn(binaryOf(project), args, {
    cwd: join(ROOT, project.appDir),
    env: { ...baseEnvironment(), ...env },
    stdio: ["pipe", "pipe", "pipe"],
  });
  let output = "";
  child.stdout.on("data", (chunk: Buffer) => (output += chunk.toString()));
  child.stderr.on("data", (chunk: Buffer) => (output += chunk.toString()));
  child.stdin.end(stdin);
  const code = await new Promise<number | null>((resolve, reject) => {
    child.on("error", reject);
    child.on("close", resolve);
  });
  if (code !== 0) {
    throw new Error(
      `${project.name}: ${project.binary} ${args.join(" ")} exited with code ${code}:\n${output}`,
    );
  }
}

/** Builds the template of a project with the commands a developer runs. */
async function buildTemplate(project: E2eProject): Promise<void> {
  const directory = projectDirectory(project, "template");
  rmSync(directory, { recursive: true, force: true });
  mkdirSync(join(directory, "assets"), { recursive: true });
  if (e2eDatabase() === "postgres") {
    await createPostgresDatabase(postgresDatabase(project, "template"));
  }
  const env = appEnvironment(project, "template");
  await runCommand(project, ["migrate", "--force"], env);
  if (project.seed === "starter") {
    // The starter kit's own steps (starter-hosting): an administrator, then its demo content.
    // `APP_ENV=production` makes `db:seed` ask for confirmation unless it is forced.
    await runCommand(
      project,
      [
        "oxleaf:user",
        "--email",
        "admin@oxleaf.test",
        "--name",
        "Starter Admin",
        "--password-stdin",
      ],
      env,
      FIXTURE_PASSWORD,
    );
    await runCommand(project, ["db:seed", "--force"], env);
    await runCommand(project, ["oxleaf:fixture:snapshot"], env);
  } else {
    // The load writes the snapshot itself.
    await runCommand(project, ["oxleaf:fixture:load", project.seed], env);
  }
}

/** Resolves true when something accepts a TCP connection on the loopback address and port. */
export function portOpen(port: number): Promise<boolean> {
  return new Promise((resolve) => {
    const socket = connect({ host: "127.0.0.1", port });
    socket.setTimeout(1_000);
    socket.on("connect", () => {
      socket.destroy();
      resolve(true);
    });
    socket.on("error", () => resolve(false));
    socket.on("timeout", () => {
      socket.destroy();
      resolve(false);
    });
  });
}

function sleep(ms: number): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

/** Waits for a child process to exit; kills it when it has not after `ms`. */
export async function stopProcess(child: ChildProcess, ms = 5_000): Promise<void> {
  if (child.exitCode !== null || child.signalCode !== null) return;
  const exited = new Promise<void>((resolve) => child.once("exit", () => resolve()));
  child.kill("SIGTERM");
  const timer = setTimeout(() => child.kill("SIGKILL"), ms);
  await exited;
  clearTimeout(timer);
}

/** Starts the SSR sidecar of an app and waits until it accepts connections (at most 10 s). */
async function startSidecar(project: E2eProject): Promise<ChildProcess> {
  const appDir = join(ROOT, project.appDir);
  const bundle = join(appDir, "bootstrap/ssr/app.js");
  if (!existsSync(bundle)) {
    throw new Error(
      `${project.appDir}/bootstrap/ssr/app.js does not exist; build it with: pnpm harness fixture build starter`,
    );
  }
  if (existsSync(join(appDir, "public/hot"))) {
    throw new Error(
      `${project.appDir}/public/hot exists: the app would render through a Vite dev server; stop it and remove the file`,
    );
  }
  if (await portOpen(SSR_PORT)) {
    throw new Error(
      `port ${SSR_PORT} is in use: another SSR sidecar runs; stop it before the suite starts its own`,
    );
  }
  let output = "";
  const child = spawn("node", ["bootstrap/ssr/app.js"], {
    cwd: appDir,
    env: baseEnvironment(),
    stdio: ["ignore", "pipe", "pipe"],
  });
  child.stdout?.on("data", (chunk: Buffer) => (output += chunk.toString()));
  child.stderr?.on("data", (chunk: Buffer) => (output += chunk.toString()));
  const deadline = Date.now() + 10_000;
  while (!(await portOpen(SSR_PORT))) {
    if (child.exitCode !== null || Date.now() > deadline) {
      await stopProcess(child);
      throw new Error(`the SSR sidecar of ${project.appDir} did not start:\n${output}`);
    }
    await sleep(50);
  }
  return child;
}

/**
 * The projects this run selected: those named by `--project` (with `*` as a wildcard), or every
 * project. Playwright hands global setup the whole configuration, whatever the command line
 * selects, so the selection is read from the command line itself.
 */
export function selectedProjects(argv: readonly string[], names: readonly string[]): string[] {
  const patterns: string[] = [];
  for (let index = 0; index < argv.length; index += 1) {
    const argument = argv[index] ?? "";
    if (argument.startsWith("--project=")) patterns.push(argument.slice("--project=".length));
    else if (argument === "--project") {
      // `--project a b` takes every argument up to the next option.
      for (let next = index + 1; next < argv.length && !argv[next]?.startsWith("-"); next += 1) {
        patterns.push(argv[next] ?? "");
        index = next;
      }
    }
  }
  if (patterns.length === 0) return [...names];
  const matchers = patterns.map(
    (pattern) =>
      new RegExp(
        `^${pattern
          .split("*")
          .map((part) => part.replace(/[.+?^${}()|[\]\\]/g, "\\$&"))
          .join(".*")}$`,
        "i",
      ),
  );
  return names.filter((name) => matchers.some((matcher) => matcher.test(name)));
}

/** Build the same frontend as the release, using dependencies from the workspace. */
function buildReactStarter(project: E2eProject): void {
  const out = join(ROOT, project.appDir);
  const starter = join(ROOT, "fixtures/starter");
  rmSync(out, { recursive: true, force: true });
  const files = [
    "package.json",
    "tsconfig.json",
    "vite.config.ts",
    "vitest.config.ts",
    "public/favicon.svg",
  ];
  for (const entry of readdirSync(join(starter, "resources"), {
    recursive: true,
    withFileTypes: true,
  })) {
    if (entry.isFile())
      files.push(relative(starter, join(entry.parentPath, entry.name)).split(sep).join("/"));
  }
  for (const file of files) copyReactFile(starter, file, out);
  symlinkSync(join(starter, "react/node_modules"), join(out, "node_modules"), "dir");
  for (const script of ["typecheck", "test", "build:ssr"]) {
    execFileSync("npm", ["run", script], { cwd: out, env: baseEnvironment(), stdio: "inherit" });
  }
}

export default async function globalSetup(config: FullConfig): Promise<() => Promise<void>> {
  const database = e2eDatabase();
  const configured = config.projects.map((project) => project.name);
  const selected = selectedProjects(process.argv, configured).map(projectNamed);

  const react = selected.find((project) => project.name === "starter-react");
  if (react) buildReactStarter(react);
  for (const project of selected) await buildTemplate(project);

  const withSidecar = selected.find((project) => project.ssr);
  const sidecar = withSidecar === undefined ? null : await startSidecar(withSidecar);

  return async () => {
    if (sidecar !== null) await stopProcess(sidecar);
    for (const project of selected) {
      rmSync(join(E2E_DIR, project.name), { recursive: true, force: true });
      if (database === "postgres") {
        await dropPostgresDatabase(postgresDatabase(project, "template"));
      }
    }
  };
}
