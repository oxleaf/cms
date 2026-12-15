import { createHash } from "node:crypto";
import { execFileSync, spawnSync } from "node:child_process";
import {
  copyFileSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  statSync,
  symlinkSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { PassThrough } from "node:stream";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { createSite } from "../src/create.js";
import { settings } from "../src/options.js";
import { Cancelled, interactive, prompts } from "../src/terminal.js";

let root;
beforeEach(() => {
  root = mkdtempSync(join(tmpdir(), "create-oxleaf-"));
});
afterEach(() => {
  vi.unstubAllEnvs();
  rmSync(root, { recursive: true, force: true });
});

async function config(flags = {}) {
  const values = await settings({ json: true, ...flags }, ["my-site"], null);
  return { ...values, project: join(root, values.project) };
}

function fixture() {
  const load = vi.fn(async () => Buffer.from("pinned starter"));
  const execute = vi.fn((command, args, { cwd, input } = {}) => {
    if (args[0] === "--version") return "1";
    if (command === "tar") {
      expect(input.toString()).toBe("pinned starter");
      for (const dir of ["src", "storage/app", "database"]) {
        mkdirSync(join(cwd, dir), { recursive: true });
      }
      writeFileSync(
        join(cwd, ".env.example"),
        [
          "APP_KEY=",
          "OXLEAF_SITE_EN_URL=http://localhost:8000",
          "OXLEAF_SITE_NL_URL=http://localhost:8000",
          "DB_CONNECTION=sqlite",
          "DATABASE_URL=sqlite://storage/app/database.sqlite?mode=rwc",
        ].join("\n"),
      );
      writeFileSync(join(cwd, "Cargo.toml"), 'features = ["database-postgres"]');
      writeFileSync(join(cwd, "src/oxleaf.rs"), 'pub(crate) const SITES: &[&str] = &["en", "nl"];');
    }
    if (args.includes("oxleaf:schema:snapshot")) {
      writeFileSync(join(cwd, args.at(-1)), "fresh schema");
    }
    if (args.includes("--invite")) return JSON.stringify({ invitation_url: "private-invitation" });
    return "";
  });
  return { load, execute };
}

test("unattended React setup keeps the invitation out of its result", async () => {
  const options = await config({ frontend: "react", "no-demo": true });
  const commands = fixture();
  const progress = vi.fn();
  const result = await createSite(options, { ...commands, progress });
  expect(progress).not.toHaveBeenCalled();
  expect(commands.load).toHaveBeenCalledWith("react");
  expect(JSON.stringify(result)).not.toContain("private-invitation");
  expect(readFileSync(result.invitation_file, "utf8")).toBe("private-invitation\n");
  if (process.platform !== "win32")
    expect(statSync(result.invitation_file).mode & 0o777).toBe(0o600);
  expect(readFileSync(join(result.directory, "Cargo.toml"), "utf8")).toContain("database-sqlite");
  const calls = commands.execute.mock.calls
    .filter(([cmd]) => cmd === "cargo")
    .map(([, args]) => args);
  expect(calls.slice(1).map((args) => args[3])).toEqual(["key:generate", "migrate", "oxleaf:user"]);
  expect(calls.at(-1)).toContain("--invite");
});

test("Dutch-only Postgres setup refreshes generated files before an active user seeds the site", async () => {
  vi.stubEnv("OXLEAF_DATABASE_URL", "postgres://test@localhost/fresh");
  const options = await config({ db: "postgres", languages: "nl", "password-stdin": true });
  const commands = fixture();
  const result = await createSite(options, commands);
  const read = (file) => readFileSync(join(result.directory, file), "utf8");
  expect(read(".env")).toContain(
    "DB_CONNECTION=postgres\nDATABASE_URL=postgres://test@localhost/fresh",
  );
  expect(read(".env")).not.toContain("OXLEAF_SITE_EN_URL");
  expect(read(".env.example")).not.toContain("postgres://");
  expect(read("src/oxleaf.rs")).toContain('&["nl"]');
  expect(read("database/oxleaf-schema.json")).toBe("fresh schema");
  expect(result).toMatchObject({ frontend: "vue", languages: ["nl"], demo: true });
  expect(JSON.stringify(result)).not.toContain("postgres://");
  const calls = commands.execute.mock.calls.filter(([cmd]) => cmd === "cargo").slice(1);
  expect(calls.map(([, args]) => args[3])).toEqual([
    "key:generate",
    "oxleaf:schema:snapshot",
    "oxleaf:types",
    "migrate",
    "oxleaf:user",
    "db:seed",
  ]);
  const user = calls.find(([, args]) => args.includes("oxleaf:user"));
  expect(user[1]).toContain("--password-stdin");
  expect(user[1]).toContain("nl");
  expect(user[2].stdin).toBe(true);
});

test("an existing project and an invalid database stop before extraction", async () => {
  const options = await config();
  const commands = fixture();
  mkdirSync(options.project);
  await expect(createSite(options, commands)).rejects.toThrow("already exists");
  vi.stubEnv("OXLEAF_DATABASE_URL", "postgres://localhost/site\nAPP_KEY=injected");
  await expect(
    createSite({ ...options, project: join(root, "new"), db: "postgres" }, commands),
  ).rejects.toThrow("OXLEAF_DATABASE_URL");
  expect(commands.load).not.toHaveBeenCalled();
  expect(commands.execute).not.toHaveBeenCalled();
});

test("a dangling symlink never becomes the destination", async () => {
  const options = await config();
  const commands = fixture();
  const target = join(root, "absent");
  symlinkSync(target, options.project, process.platform === "win32" ? "junction" : "dir");
  await expect(createSite(options, commands)).rejects.toThrow("already exists");
  expect(commands.load).not.toHaveBeenCalled();
  expect(commands.execute).not.toHaveBeenCalled();
  expect(existsSync(target)).toBe(false);
});

test("a parser failure never echoes an accidental password in JSON", () => {
  const result = spawnSync(
    process.execPath,
    ["bin/create-oxleaf.js", "my-site", "--json", "--password=never-print-me"],
    { encoding: "utf8" },
  );
  expect(result.status).toBe(1);
  expect(result.stdout).toBe("");
  expect(JSON.parse(result.stderr).error).toMatch(/Invalid arguments/);
  expect(result.stderr).not.toContain("never-print-me");
});

test.each([
  [{ frontend: "minijinja" }, ["site"]],
  [{ languages: "fr" }, ["site"]],
  [{ db: "mysql" }, ["site"]],
  [{ demo: true, invite: true }, ["site"]],
  [{ "password-stdin": true, invite: true }, ["site"]],
  [{}, ["../existing"]],
])("rejects unsupported settings %j %j", async (flags, args) => {
  await expect(settings(flags, args, null)).rejects.toThrow();
});

test("the interactive path asks for the account and demo content", async () => {
  const answers = ["my-site", "react", "sqlite", "en", "me@example.test", "Jo", "password", "yes"];
  const values = await settings({}, [], {
    question: async () => answers.shift(),
    select: async () => answers.shift(),
  });
  expect(values).toMatchObject({
    project: "my-site",
    frontend: "react",
    languages: "en",
    email: "me@example.test",
    name: "Jo",
    invite: false,
    demo: true,
  });
  expect(answers).toHaveLength(0);
});

test("the installer accepts only a matching, version-pinned archive", () => {
  mkdirSync(join(root, "src"));
  copyFileSync("src/create.js", join(root, "src/create.js"));
  copyFileSync("package.json", join(root, "package.json"));
  const { version } = JSON.parse(readFileSync("package.json", "utf8"));
  const vue = createHash("sha256").update("release").digest("hex");
  writeFileSync(join(root, "starters.json"), JSON.stringify({ version, vue }));
  const file = join(root, "starter-vue.tar.gz");
  const read = () =>
    execFileSync(
      process.execPath,
      [
        "--input-type=module",
        "-e",
        'import {archive} from "./src/create.js"; process.stdout.write(await archive("vue"));',
      ],
      {
        cwd: root,
        env: { ...process.env, OXLEAF_STARTER_DIR: root },
        encoding: "utf8",
        stdio: "pipe",
      },
    );
  writeFileSync(file, "release");
  expect(read()).toBe("release");
  writeFileSync(file, "tampered");
  expect(read).toThrow("Checksum mismatch");
});

test("prompts need a terminal and never run in automation or with password input", () => {
  const tty = { isTTY: true };
  expect(interactive({}, tty, tty, {})).toBe(true);
  for (const flags of [{ yes: true }, { json: true }, { "password-stdin": true }]) {
    expect(interactive(flags, tty, tty, {})).toBe(false);
  }
  expect(interactive({}, tty, tty, { CI: "true" })).toBe(false);
  expect(interactive({}, {}, tty, {})).toBe(false);
  expect(interactive({}, tty, {}, {})).toBe(false);
});

function terminal(columns, env = {}) {
  const input = new PassThrough();
  input.isRaw = false;
  input.setRawMode = (mode) => {
    input.isRaw = mode;
  };
  let output = "";
  const screen = new PassThrough();
  screen.columns = columns;
  screen.hasColors = () => true;
  screen.on("data", (chunk) => {
    output += chunk;
  });
  const ui = prompts(input, screen, env);
  return { input, ui, output: () => output };
}

test("the mark uses the Oxleaf palette when the terminal supports it", () => {
  const full = terminal(80).output();
  expect(full).toContain("38;2;169;72;30");
  expect(full).toContain("38;2;63;143;127");
  expect(full).toContain("████");
  const compact = terminal(40).output();
  expect(compact).toContain("Oxleaf");
  expect(compact).not.toContain("█");
  const plain = terminal(80, { TERM: "dumb" }).output();
  expect(plain).toContain("####");
  expect(plain).toMatch(/^[ -~\n]+$/);
});

test("arrow keys select a frontend, leave raw mode and return to normal input", async () => {
  const { input, ui, output } = terminal(80, { NO_COLOR: "1" });
  const result = ui.select("Frontend", ["vue", "react"], "vue");
  expect(input.isRaw).toBe(true);
  input.write("\x1b[C\r");
  expect(await result).toBe("react");
  expect(output()).toContain("[React]");
  expect(output()).not.toContain("\x1b");
  expect(input.isRaw).toBe(false);
  const name = ui.question("Project name", "my-site");
  input.write("spring\r");
  expect(await name).toBe("spring");
  input.destroy();
});

test("cancelling a selection restores the terminal before setup", async () => {
  const { input, ui } = terminal(80);
  const result = ui.select("Database", ["sqlite", "postgres"], "sqlite");
  input.write("\x03");
  await expect(result).rejects.toBeInstanceOf(Cancelled);
  expect(input.isRaw).toBe(false);
  expect(input.listenerCount("keypress")).toBe(0);
  input.destroy();
});

test("narrow terminals offer typed choices with the same defaults", async () => {
  const { input, ui, output } = terminal(40, { TERM: "dumb" });
  const result = ui.select("Database", ["sqlite", "postgres"], "sqlite");
  input.write("\n");
  expect(await result).toBe("sqlite");
  expect(output()).toContain("sqlite/postgres");
  input.destroy();
});
