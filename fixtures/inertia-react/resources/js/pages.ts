// Resolves an Inertia component name, such as `Article`, to `pages/Article.tsx`. Each page is a
// chunk of its own, which the root view preloads for the page it renders.
import type { ComponentType } from "react";

const pages = import.meta.glob<ComponentType>("./pages/**/*.tsx", { import: "default" });

export async function resolvePage(name: string): Promise<ComponentType> {
  const page = pages[`./pages/${name}.tsx`];
  if (page === undefined) {
    throw new Error(`The site has no page component ${name}`);
  }
  return page();
}
