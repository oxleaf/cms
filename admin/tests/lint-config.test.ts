// The admin's lint configuration as Oxlint resolves it (admin-architecture.md 2.1 and 2.3): every
// rule of the strict type-checked set is an error, and the import rules refuse the subpaths of the
// packages they restrict, not only the bare specifier.

import { execFileSync, spawnSync } from "node:child_process";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { join, relative } from "node:path";
import { fileURLToPath } from "node:url";
import { expect, test } from "vitest";

const ADMIN = fileURLToPath(new URL("..", import.meta.url));
const OXLINT = join(ADMIN, "node_modules/.bin/oxlint");

/**
 * The rules of typescript-eslint 8.75.0's `strict-type-checked` config, with the four core rules
 * its `eslint-recommended` part turns on, under their Oxlint names.
 */
const STRICT_TYPE_CHECKED = [
  "typescript/await-thenable",
  "typescript/ban-ts-comment",
  "no-array-constructor",
  "typescript/no-array-delete",
  "typescript/no-base-to-string",
  "typescript/no-confusing-void-expression",
  "typescript/no-deprecated",
  "typescript/no-duplicate-enum-values",
  "typescript/no-duplicate-type-constituents",
  "typescript/no-dynamic-delete",
  "typescript/no-empty-object-type",
  "typescript/no-explicit-any",
  "typescript/no-extra-non-null-assertion",
  "typescript/no-extraneous-class",
  "typescript/no-floating-promises",
  "typescript/no-for-in-array",
  "typescript/no-generated-empty-object-type",
  "typescript/no-implied-eval",
  "typescript/no-invalid-void-type",
  "typescript/no-meaningless-void-operator",
  "typescript/no-misused-new",
  "typescript/no-misused-promises",
  "typescript/no-misused-spread",
  "typescript/no-mixed-enums",
  "typescript/no-namespace",
  "typescript/no-non-null-asserted-nullish-coalescing",
  "typescript/no-non-null-asserted-optional-chain",
  "typescript/no-non-null-assertion",
  "typescript/no-redundant-type-constituents",
  "typescript/no-require-imports",
  "typescript/no-this-alias",
  "typescript/no-unnecessary-boolean-literal-compare",
  "typescript/no-unnecessary-condition",
  "typescript/no-unnecessary-template-expression",
  "typescript/no-unnecessary-type-arguments",
  "typescript/no-unnecessary-type-assertion",
  "typescript/no-unnecessary-type-constraint",
  "typescript/no-unnecessary-type-conversion",
  "typescript/no-unnecessary-type-parameters",
  "typescript/no-unsafe-argument",
  "typescript/no-unsafe-assignment",
  "typescript/no-unsafe-call",
  "typescript/no-unsafe-class-instance-assignment",
  "typescript/no-unsafe-declaration-merging",
  "typescript/no-unsafe-enum-assignment",
  "typescript/no-unsafe-enum-comparison",
  "typescript/no-unsafe-function-type",
  "typescript/no-unsafe-member-access",
  "typescript/no-unsafe-return",
  "typescript/no-unsafe-unary-minus",
  "no-unused-expressions",
  "no-unused-vars",
  "no-useless-constructor",
  "typescript/no-useless-default-assignment",
  "typescript/no-wrapper-object-types",
  "typescript/only-throw-error",
  "typescript/prefer-as-const",
  "typescript/prefer-literal-enum-member",
  "typescript/prefer-namespace-keyword",
  "typescript/prefer-promise-reject-errors",
  "typescript/prefer-reduce-type-parameter",
  "typescript/prefer-return-this-type",
  "typescript/related-getter-setter-pairs",
  "typescript/require-await",
  "typescript/restrict-plus-operands",
  "typescript/restrict-template-expressions",
  "typescript/return-await",
  "typescript/triple-slash-reference",
  "typescript/unbound-method",
  "typescript/unified-signatures",
  "typescript/use-unknown-in-catch-callback-variable",
  "no-var",
  "prefer-const",
  "prefer-rest-params",
  "prefer-spread",
];

/** The options the strict config sets, which the resolved rule must carry. */
const STRICT_OPTIONS: Record<string, unknown> = {
  "typescript/ban-ts-comment": { minimumDescriptionLength: 10 },
  "typescript/restrict-plus-operands": {
    allowAny: false,
    allowBoolean: false,
    allowNullish: false,
    allowNumberAndString: false,
    allowRegExp: false,
  },
  "typescript/restrict-template-expressions": {
    allowAny: false,
    allowBoolean: false,
    allowNever: false,
    allowNullish: false,
    allowNumber: false,
    allowRegExp: false,
  },
  "typescript/return-await": "error-handling-correctness-only",
};

interface ImportRule {
  paths?: { name: string }[];
  patterns?: { group: string[] }[];
}

interface PrintedConfig {
  rules: Record<string, unknown>;
  overrides: { files: string[]; rules: Record<string, unknown> | null }[];
}

function printedConfig(): PrintedConfig {
  return JSON.parse(
    execFileSync(OXLINT, ["--print-config"], { cwd: ADMIN, encoding: "utf8" }),
  ) as PrintedConfig;
}

/** What is wrong with the resolved setting of a strict rule; empty when it is a full error. */
function strictProblems(rule: string, value: unknown, where: string): string[] {
  const parts: readonly unknown[] = Array.isArray(value) ? value : [value];
  const [level, options] = parts;
  const problems: string[] = [];
  if (level !== "deny")
    problems.push(`${where}: ${rule} is ${value === undefined ? "unset" : JSON.stringify(value)}`);
  const expected = STRICT_OPTIONS[rule];
  if (typeof expected === "string" && options !== expected)
    problems.push(`${where}: ${rule} lacks the option ${expected}`);
  if (typeof expected === "object" && expected !== null) {
    const actual = (typeof options === "object" && options !== null ? options : {}) as Record<
      string,
      unknown
    >;
    for (const [key, setting] of Object.entries(expected)) {
      if (actual[key] !== setting)
        problems.push(`${where}: ${rule} lacks ${key}: ${JSON.stringify(setting)}`);
    }
  }
  return problems;
}

test("the lint configuration enables every strict type-checked rule as an error", () => {
  const config = printedConfig();
  const problems = STRICT_TYPE_CHECKED.flatMap((rule) =>
    strictProblems(rule, config.rules[rule], "rules"),
  );
  for (const override of config.overrides) {
    for (const [rule, value] of Object.entries(override.rules ?? {})) {
      if (STRICT_TYPE_CHECKED.includes(rule))
        problems.push(...strictProblems(rule, value, `override ${override.files.join(", ")}`));
    }
  }
  expect(problems).toEqual([]);
});

test("every import rule that restricts a package also restricts its subpaths", () => {
  const config = printedConfig();
  const rules = [
    ["rules", config.rules["no-restricted-imports"]],
    ...config.overrides.map((override) => [
      `override ${override.files.join(", ")}`,
      override.rules?.["no-restricted-imports"],
    ]),
  ];
  const problems: string[] = [];
  for (const [where, value] of rules) {
    if (!Array.isArray(value)) continue;
    const rule = (value[1] ?? {}) as ImportRule;
    const groups = new Set((rule.patterns ?? []).flatMap((pattern) => pattern.group));
    for (const { name } of rule.paths ?? []) {
      if (!groups.has(`${name}/**`)) problems.push(`${String(where)}: ${name}/** is not refused`);
    }
  }
  expect(problems).toEqual([]);
});

test("the import rules refuse subpath imports of TanStack, Inertia and Tiptap outside their directories", () => {
  const specifiers = [
    "@tanstack/react-router/ssr/client",
    "@tanstack/react-query/build/modern",
    "@tanstack/react-form/nextjs",
    "@inertiajs/react/server",
    "@tiptap/pm/state",
  ];
  // A directory of its own beside src/ that no override names, so the base rule applies. Not below
  // src/: other tests of the same run walk src/ and would meet it half removed. Git, and with it
  // Prettier, ignores the directory, and lint and typecheck only read src/ and tests/, so a probe
  // left by a killed run breaks nothing.
  const dir = mkdtempSync(join(ADMIN, ".lint-probe-"));
  try {
    const file = join(dir, "probe.ts");
    writeFileSync(
      file,
      `${specifiers.map((specifier, index) => `import * as m${String(index)} from "${specifier}";\n`).join("")}\nexport const probe = [${specifiers.map((_, index) => `m${String(index)}`).join(", ")}];\n`,
    );
    const result = spawnSync(OXLINT, ["--type-aware", "--deny-warnings", relative(ADMIN, file)], {
      cwd: ADMIN,
      encoding: "utf8",
    });
    const output = `${result.stdout}\n${result.stderr}`;
    expect(result.status).toBe(1);
    for (const specifier of specifiers)
      expect(output).toContain(`'${specifier}' import is restricted`);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});
