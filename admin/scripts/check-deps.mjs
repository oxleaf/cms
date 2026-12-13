// Checks the admin's dependencies: every runtime dependency is on the allow-list; there is no peer
// or optional dependency; and no denied package appears anywhere. Exits 1 and names each offending
// package. Reads `admin/package.json`, or the file its first argument names.

import { readFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const path =
  process.argv[2] ?? join(resolve(dirname(fileURLToPath(import.meta.url)), ".."), "package.json");
const pkg = JSON.parse(readFileSync(path, "utf8"));

/** The runtime dependencies the admin may have, by name or by scope (`@tiptap/*`). */
const ALLOWED = [
  "react",
  "react-dom",
  "@base-ui/react",
  "@tanstack/react-form",
  "@tanstack/react-router",
  "@tanstack/react-query",
  "@inertiajs/react",
  "@tiptap/*",
  "@oxleaf/core",
  "intl-messageformat",
  "@dnd-kit/core",
  "@dnd-kit/sortable",
  "@dnd-kit/utilities",
  "diff",
  "lucide-react",
  "clsx",
  "@fontsource-variable/geist",
  "@fontsource-variable/geist-mono",
];
/** The scopes a development dependency may have beside those of the allow-list. */
const TOOL_SCOPES = [
  "@types",
  "@vitejs",
  "@tailwindcss",
  "@vitest",
  "@testing-library",
  "@eslint",
  "@typescript-eslint",
  "@axe-core",
  "@playwright",
];
const DENIED = [
  "next",
  "@next/*",
  "storybook",
  "@storybook/*",
  "socket.io-client",
  "pusher-js",
  "laravel-echo",
  "axios",
  "moment",
  "lodash",
  "@mui/*",
  "@radix-ui/*",
  "@headlessui/*",
  "antd",
  "@chakra-ui/*",
];

function matches(name, pattern) {
  return pattern.endsWith("/*") ? name.startsWith(pattern.slice(0, -1)) : name === pattern;
}

const scopeOf = (name) => (name.startsWith("@") ? name.split("/")[0] : null);
const allowedScopes = new Set(ALLOWED.map(scopeOf).filter((scope) => scope !== null));
const problems = [];
const dependencies = Object.keys(pkg.dependencies ?? {});
const development = Object.keys(pkg.devDependencies ?? {});

for (const name of dependencies) {
  if (!ALLOWED.some((pattern) => matches(name, pattern)))
    problems.push(`${name}: not an allowed runtime dependency`);
}
for (const field of ["peerDependencies", "optionalDependencies"]) {
  for (const name of Object.keys(pkg[field] ?? {}))
    problems.push(`${name}: the admin has no ${field}`);
}
for (const name of [...dependencies, ...development]) {
  if (DENIED.some((pattern) => matches(name, pattern))) {
    problems.push(`${name}: a denied package`);
    continue;
  }
  const scope = scopeOf(name);
  if (scope !== null && !allowedScopes.has(scope) && !TOOL_SCOPES.includes(scope)) {
    problems.push(`${name}: the scope ${scope} is not allowed`);
  }
}

if (problems.length > 0) {
  for (const problem of problems) console.error(problem);
  process.exit(1);
}
console.log(
  `admin dependencies: ${String(dependencies.length)} runtime, ${String(development.length)} development, all allowed`,
);
