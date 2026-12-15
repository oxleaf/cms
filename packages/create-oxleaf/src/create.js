import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { existsSync, lstatSync, mkdirSync, readFileSync, renameSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";

const { version } = JSON.parse(readFileSync(new URL("../package.json", import.meta.url), "utf8"));

/** Use the new project's .env even if the caller has another project in their shell. */
function environment() {
  const env = { ...process.env };
  for (const key of Object.keys(env)) {
    if (/^(APP_|DB_|DATABASE_URL$|OXLEAF_|MAIL_|QUEUE_|CACHE_|SESSION_|INERTIA_)/i.test(key))
      delete env[key];
  }
  return env;
}

/** Never echo command arguments, captured output or the contents of stdin on failure. */
export function run(command, args, { cwd, input, stdin, foreground, step = command } = {}) {
  const result = spawnSync(command, args, {
    cwd,
    input,
    env: environment(),
    shell: process.platform === "win32" && command === "npm",
    stdio: foreground ? "inherit" : [stdin ? "inherit" : "pipe", "pipe", "pipe"],
  });
  if (result.error?.code === "ENOENT") {
    throw new Error(
      command === "cargo"
        ? "Install Rust and Cargo from https://rustup.rs."
        : `Install ${command} before creating an Oxleaf site.`,
    );
  }
  if (result.status !== 0) {
    throw new Error(
      `${step} failed${cwd ? ` in ${cwd}` : ""}. Check the starter README to resume.`,
    );
  }
  return result.stdout?.toString("utf8");
}

function postgresUrl() {
  const value = process.env.OXLEAF_DATABASE_URL;
  const url = value && URL.parse(value);
  if (
    !url ||
    !["postgres:", "postgresql:"].includes(url.protocol) ||
    !url.hostname ||
    url.pathname.length < 2 ||
    /[\s"'$#\\]/.test(value)
  ) {
    throw new Error(
      "Set OXLEAF_DATABASE_URL to a Postgres URL for an empty database. Percent-encode special characters.",
    );
  }
  return value;
}

/** The npm release pins the exact bytes of both frontend archives. */
export async function archive(frontend) {
  const manifest = new URL("../starters.json", import.meta.url);
  if (!existsSync(manifest))
    throw new Error("Use the release package of create-oxleaf with its starter checksums.");
  const pins = JSON.parse(readFileSync(manifest, "utf8"));
  if (pins.version !== version)
    throw new Error("The installer and its starter checksums have different versions.");
  const name = `starter-${frontend}.tar.gz`;
  let bytes;
  if (process.env.OXLEAF_STARTER_DIR) {
    bytes = readFileSync(join(process.env.OXLEAF_STARTER_DIR, name));
  } else {
    const url = `https://github.com/oxleaf/starter/releases/download/v${version}/${name}`;
    const response = await fetch(url, { signal: AbortSignal.timeout(60000) });
    if (!response.ok) throw new Error(`Could not download ${url} (HTTP ${response.status}).`);
    bytes = Buffer.from(await response.arrayBuffer());
  }
  if (createHash("sha256").update(bytes).digest("hex") !== pins[frontend]) {
    throw new Error(`Checksum mismatch for ${name}. Nothing was extracted.`);
  }
  return bytes;
}

function replace(text, match, replacement) {
  if (!text.includes(match)) throw new Error("The starter layout does not match the installer.");
  return text.replace(match, () => replacement);
}

function configure(directory, languages, databaseUrl) {
  const read = (file) => readFileSync(join(directory, file), "utf8");
  const write = (file, text) => writeFileSync(join(directory, file), text);
  let env = read(".env.example");
  if (databaseUrl) {
    env = replace(env, "DB_CONNECTION=sqlite", "DB_CONNECTION=postgres");
    env = replace(
      env,
      "DATABASE_URL=sqlite://storage/app/database.sqlite?mode=rwc",
      `DATABASE_URL=${databaseUrl}`,
    );
  } else {
    write("Cargo.toml", replace(read("Cargo.toml"), '"database-postgres"', '"database-sqlite"'));
  }
  if (languages !== "en,nl") {
    const source = "src/oxleaf.rs";
    write(
      source,
      replace(
        read(source),
        'const SITES: &[&str] = &["en", "nl"];',
        `const SITES: &[&str] = &["${languages}"];`,
      ),
    );
    const other = languages === "en" ? "NL" : "EN";
    const site = new RegExp(`^OXLEAF_SITE_${other}_URL=.*\\n`, "m");
    env = env.replace(site, "");
    write(".env.example", read(".env.example").replace(site, ""));
  }
  writeFileSync(join(directory, ".env"), env, { flag: "wx", mode: 0o600 });
}

export async function createSite(
  config,
  { execute = run, load = archive, progress = console.error } = {},
) {
  const { project, frontend, db, languages, email, name, invite, passwordStdin, demo } = config;
  const directory = resolve(project);
  // lstat also catches a dangling symlink. The exclusive mkdir below handles a concurrent creator.
  if (lstatSync(directory, { throwIfNoEntry: false })) {
    throw new Error(`${project} already exists. Choose a new directory.`);
  }
  const databaseUrl = db === "postgres" ? postgresUrl() : null;
  for (const command of ["cargo", "npm", "tar"]) execute(command, ["--version"]);
  const step = (message) => {
    if (!config.json) progress(message);
  };
  step(`Preparing Oxleaf ${version} with ${frontend} and ${db}…`);
  const input = await load(frontend);

  mkdirSync(directory, { mode: 0o700 });
  const cwd = directory;
  execute("tar", ["-xzf", "-"], { cwd, input });
  configure(directory, languages, databaseUrl);
  const npm = (args) => execute("npm", args, { cwd, step: `npm ${args.slice(0, 2).join(" ")}` });
  const cargo = (command, args = [], options = {}) =>
    execute("cargo", ["run", "--quiet", "--", command, ...args], {
      cwd,
      step: command,
      ...options,
    });

  step("Installing frontend packages…");
  npm(["install", "--no-audit", "--no-fund", "--ignore-scripts"]);
  step("Compiling the application…");
  cargo("key:generate");
  if (languages !== "en,nl") {
    const path = "database/initial-schema.json";
    cargo("oxleaf:schema:snapshot", ["--path", path]);
    renameSync(join(cwd, path), join(cwd, "database/oxleaf-schema.json"));
    cargo("oxleaf:types");
  }
  step("Building the site…");
  npm(["run", "build"]);
  step("Migrating the database…");
  cargo("migrate");
  step("Creating the first administrator…");
  const user = ["--email", email, "--name", name, "--language", languages === "nl" ? "nl" : "en"];
  let invitationFile;
  if (invite) {
    const result = cargo("oxleaf:user", [...user, "--invite", "--json"]);
    let link;
    try {
      link = JSON.parse(result).invitation_url;
    } catch {
      throw new Error("The application returned an invalid invitation.");
    }
    if (!link) throw new Error("The application did not produce an invitation.");
    invitationFile = join(cwd, "storage/app/first-invitation.txt");
    writeFileSync(invitationFile, link + "\n", { flag: "wx", mode: 0o600 });
  } else if (passwordStdin) {
    cargo("oxleaf:user", [...user, "--password-stdin"], { stdin: true });
  } else {
    cargo("oxleaf:user", user, { foreground: true });
  }
  if (demo) {
    step("Adding demo content…");
    cargo("db:seed");
  }

  const site = "http://localhost:8000";
  return {
    directory,
    frontend,
    db,
    languages: languages.split(","),
    demo,
    site: site + "/",
    admin: site + "/admin",
    mcp: site + "/mcp",
    invitation_file: invitationFile,
  };
}
