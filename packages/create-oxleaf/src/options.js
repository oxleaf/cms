export const help = `Usage: npm create oxleaf@latest my-site -- [options]

  --frontend vue|react     Frontend (default vue)
  --db sqlite|postgres     Database (default sqlite). For postgres, set
                           OXLEAF_DATABASE_URL to an empty database.
  --languages en,nl|en|nl  Sites to create (default en,nl)
  --email <email>          First administrator's email address
  --name <name>            First administrator's name
  --password-stdin         Let oxleaf:user read the password from standard input
  --invite                 Write a private invitation file instead of a password
  --demo, --no-demo        Seed demo content (requires an active administrator)
  --no-start               Finish after setup without starting the server
  -y, --yes                Accept defaults, without prompts or a server
  --json                   Run without prompts and print a JSON summary
  -h, --help               Show this help

Unattended setup defaults to an invitation and no demo. With --password-stdin
it creates an active administrator and includes demo content by default.`;

export const options = {
  frontend: { type: "string" },
  db: { type: "string" },
  languages: { type: "string" },
  email: { type: "string" },
  name: { type: "string" },
  "password-stdin": { type: "boolean" },
  invite: { type: "boolean" },
  demo: { type: "boolean" },
  "no-demo": { type: "boolean" },
  "no-start": { type: "boolean" },
  yes: { type: "boolean", short: "y" },
  json: { type: "boolean" },
  help: { type: "boolean", short: "h" },
};

export async function settings(flags, args, input) {
  async function ask(value, label, fallback, allowed) {
    if (value === undefined && input) {
      value = allowed
        ? await input.select(label, allowed, fallback)
        : await input.question(label, fallback);
    }
    value ??= fallback;
    if (allowed && !allowed.includes(value)) {
      throw new Error(`${label} must be one of ${allowed.join(", ")}.`);
    }
    if (!value.trim() || /[\r\n\0]/.test(value)) throw new Error(`Invalid ${label}.`);
    return value;
  }

  if (args.length > 1) throw new Error("Provide one project name.");
  const project = await ask(args[0], "Project name", "my-site");
  if (!/^[a-zA-Z0-9][a-zA-Z0-9_-]*$/.test(project)) {
    throw new Error("Use a new project name with letters, digits, hyphens or underscores.");
  }
  if (flags["password-stdin"] && flags.invite)
    throw new Error("Choose --password-stdin or --invite.");
  if (flags.demo && flags["no-demo"]) throw new Error("Choose --demo or --no-demo.");

  const frontend = await ask(flags.frontend, "Frontend", "vue", ["vue", "react"]);
  const db = await ask(flags.db, "Database", "sqlite", ["sqlite", "postgres"]);
  const languages = await ask(flags.languages, "Languages", "en,nl", ["en,nl", "en", "nl"]);
  const email = await ask(flags.email, "Administrator email", "admin@example.test");
  const name = await ask(flags.name, "Administrator name", "Admin");
  const passwordStdin = flags["password-stdin"] ?? false;
  const invite =
    flags.invite ||
    (!passwordStdin &&
      (await ask(undefined, "Account", input ? "password" : "invite", ["password", "invite"])) ===
        "invite");
  const demo =
    flags.demo ||
    (!flags["no-demo"] &&
      !invite &&
      (await ask(undefined, "Demo content", "yes", ["yes", "no"])) === "yes");
  if (invite && demo)
    throw new Error(
      "Demo content requires an active administrator. Use --password-stdin or run db:seed after accepting the invitation.",
    );

  return {
    project,
    frontend,
    db,
    languages,
    email,
    name,
    passwordStdin,
    invite,
    demo,
    json: !!flags.json,
  };
}
