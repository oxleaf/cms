// Release exports and browser tests both apply this frontend to the same starter files.
import { copyFileSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";

const overrides = new Set(["resources/js/pages.ts", "resources/views/app.html", "vite.config.ts"]);
const descriptions = new Set([
  ".agents/skills/oxleaf-content/SKILL.md",
  "AGENTS.md",
  "README.md",
  "Cargo.toml",
  "src/lib.rs",
]);

/** Every Vue component must have a React counterpart, including any new page or block. */
function reactPath(input: string): string {
  if (input.endsWith(".vue")) return input.slice(0, -4) + ".tsx";
  if (input === "resources/js/app.ts" || input === "resources/js/ssr.ts") return input + "x";
  return input;
}

/** Copy one shared file or its React counterpart. Return its relative path in the new site. */
export function copyReactFile(starter: string, input: string, out: string): string | null {
  if (input === "resources/js/env.d.ts" || input.startsWith(".agents/skills/oxleaf-vue-site/")) {
    return null;
  }
  const path = reactPath(input);
  const target = join(out, path);
  const source = join(starter, input);
  const replacement = join(starter, "react", path);
  mkdirSync(dirname(target), { recursive: true });

  if (path !== input || overrides.has(path)) {
    copyFileSync(replacement, target);
  } else if (path === "package.json") {
    const manifest = JSON.parse(readFileSync(source, "utf8"));
    const { dependencies, devDependencies } = JSON.parse(readFileSync(replacement, "utf8"));
    writeFileSync(
      target,
      JSON.stringify({ ...manifest, dependencies, devDependencies }, null, 2) + "\n",
    );
  } else if (path === "tsconfig.json") {
    const config = JSON.parse(readFileSync(source, "utf8"));
    delete config.compilerOptions.paths;
    config.compilerOptions.jsx = "react-jsx";
    config.include.push("resources/js/**/*.tsx");
    writeFileSync(target, JSON.stringify(config, null, 2) + "\n");
  } else if (path === "resources/js/blocks.ts") {
    writeFileSync(target, readFileSync(source, "utf8").replaceAll('.vue"', '"'));
  } else if (descriptions.has(path)) {
    const text = readFileSync(source, "utf8")
      .replaceAll("Vue", "React")
      .replace(/^- `oxleaf-vue-site` .*\n/m, "")
      .replace(
        "## Oxleaf\n",
        "## Oxleaf\n\nFor typed React pages, follow `resources/js/pages/Article.tsx`. Spread `{...attrs}` on the block root as in `resources/js/blocks/Hero.tsx` so live preview can select it.\n",
      )
      .replace(
        "follow `oxleaf-vue-site`",
        "check `resources/js/pages/Article.tsx` and `resources/js/blocks/Hero.tsx`",
      );
    writeFileSync(target, text);
  } else {
    copyFileSync(source, target);
  }
  return path;
}
