#!/usr/bin/env node

import { parseArgs } from "node:util";
import { help, options, settings } from "../src/options.js";
import { createSite, run } from "../src/create.js";
import { Cancelled, interactive, prompts } from "../src/terminal.js";

async function main() {
  const [major, minor] = process.versions.node.split(".").map(Number);
  if (major < 22 || (major === 22 && minor < 12)) {
    throw new Error("Use Node.js 22.12 or newer.");
  }
  let parsed;
  try {
    parsed = parseArgs({ options, allowPositionals: true });
  } catch {
    // The parser's message may include an unrecognized argument containing a secret.
    throw new Error("Invalid arguments. Run create-oxleaf --help to see the available options.");
  }
  const { values, positionals } = parsed;
  if (values.help) {
    console.log(help);
    return;
  }
  const input = interactive(values) ? prompts() : null;
  const config = await settings(values, positionals, input);

  const result = await createSite(config, { progress: input?.progress });
  if (values.json) {
    console.log(JSON.stringify(result));
    return;
  }

  console.log(`Created ${result.directory}`);
  console.log(`Site   ${result.site}`);
  console.log(`Admin  ${result.admin}`);
  console.log(`MCP    ${result.mcp}`);
  if (result.invitation_file) {
    console.log(
      `Open the private link in ${result.invitation_file} and delete the file after accepting.`,
    );
    console.log("For demo content, run cargo run -- db:seed after accepting.");
  }
  if (input && !values["no-start"]) {
    run("cargo", ["run", "--quiet"], { cwd: result.directory, foreground: true });
  } else {
    console.log(`Start with cd ${config.project} && cargo run`);
  }
}

main().catch((error) => {
  const message = error.message;
  console.error(process.argv.includes("--json") ? JSON.stringify({ error: message }) : message);
  process.exitCode = error instanceof Cancelled ? 130 : 1;
});
