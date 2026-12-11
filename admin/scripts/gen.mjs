// `pnpm --filter @oxleaf/admin gen`: regenerates the admin's contract files.
//
// The command `oxleaf:admin:contract` of the fixture app `starter` (built with the cargo feature
// `testing`) reads the UX seed, so this script first loads that seed into a database of its own
// under `target/admin-gen/`: `migrate --force`, then `oxleaf:fixture:load ux`. It then runs the
// command into `tests/fixtures/` with the snapshots and the vectors of `tests/vectors/inputs.json`,
// then the same command of the fixture app `minijinja`, which registers the fixture extension, with
// `--resources-only` (`resources.gen.ext.json`), writes `src/data/contract.gen.ts` with
// `gen-contract-types.mjs`, and removes its database.

import { spawnSync } from "node:child_process";
import { mkdirSync, rmSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const ADMIN = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const ROOT = resolve(ADMIN, "..");
const WORK = join(ROOT, "target", "admin-gen");
const ORIGIN = "http://localhost:8000";

/** The environment of the starter binary: test mode, the UX fixture, SQLite in `WORK`. */
function environment() {
  const env = { ...process.env };
  for (const name of Object.keys(env)) {
    if (name.startsWith("OXLEAF_") || name === "PORT" || name === "SERVER_PORT") delete env[name];
  }
  return {
    ...env,
    APP_ENV: "testing",
    APP_DEBUG: "false",
    APP_KEY: "base64:b3hsZWFmLWZpeGVkLXRlc3Qta2V5LTAxMjM0NTY3ODk=",
    APP_URL: ORIGIN,
    LOG_CHANNEL: "stderr",
    OXLEAF_TEST_MODE: "1",
    OXLEAF_FIXTURE: "ux",
    OXLEAF_ADMIN_URL: ORIGIN,
    OXLEAF_SITE_DEMO_EN_URL: ORIGIN,
    OXLEAF_SITE_DEMO_NL_URL: ORIGIN,
    OXLEAF_SITE_BRAND_B_EN_URL: "http://brand-b.localhost:8000",
    OXLEAF_ASSETS_LOCAL_ROOT: join(WORK, "assets"),
    DB_CONNECTION: "sqlite",
    DATABASE_URL: `sqlite://${join(WORK, "db.sqlite")}?mode=rwc`,
    QUEUE_CONNECTION: "sync",
  };
}

/** Runs a fixture app's binary with `args`; stops the script when it fails. */
function run(app, cargoPackage, args) {
  const result = spawnSync(
    "cargo",
    ["run", "--locked", "--quiet", "-p", cargoPackage, "--features", "testing", "--", ...args],
    {
      cwd: join(ROOT, "fixtures", app),
      env: environment(),
      stdio: ["ignore", "inherit", "inherit"],
    },
  );
  if (result.status !== 0) {
    rmSync(WORK, { recursive: true, force: true });
    console.error(`gen: ${app} ${args.join(" ")} exited with ${String(result.status)}`);
    process.exit(1);
  }
}

/** Runs the starter binary with `args`. */
function starter(args) {
  run("starter", "starter", args);
}

rmSync(WORK, { recursive: true, force: true });
mkdirSync(join(WORK, "assets"), { recursive: true });
starter(["migrate", "--force"]);
starter(["oxleaf:fixture:load", "ux"]);
starter([
  "oxleaf:admin:contract",
  "--out",
  join(ADMIN, "tests", "fixtures"),
  "--snapshots",
  "--vectors",
  join(ADMIN, "tests", "vectors", "inputs.json"),
]);
run("minijinja", "fixture-minijinja", [
  "oxleaf:admin:contract",
  "--out",
  join(ADMIN, "tests", "fixtures"),
  "--resources-only",
]);
rmSync(WORK, { recursive: true, force: true });

const types = spawnSync(process.execPath, [join(ADMIN, "scripts", "gen-contract-types.mjs")], {
  stdio: "inherit",
});
process.exit(types.status ?? 1);
