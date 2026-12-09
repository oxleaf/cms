// Resolves an Inertia component name, such as `Article`, to `pages/Article.vue`. Each page is a
// chunk of its own, which the root view preloads for the page it renders. The client entry and the
// SSR entry share it.
import type { DefineComponent } from "vue";

const pages = import.meta.glob<DefineComponent>("./pages/**/*.vue", { import: "default" });

export async function resolvePage(name: string): Promise<DefineComponent> {
  const page = pages[`./pages/${name}.vue`];
  if (page === undefined) {
    throw new Error(`The site has no page component ${name}`);
  }
  return page();
}
