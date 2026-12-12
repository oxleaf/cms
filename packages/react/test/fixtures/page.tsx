// The test page of the frontend fixtures, in its React form.

import { OxleafBlocks, useLayoutLeaf, useLeaf, type Block, type LinkValue } from "@oxleaf/react";
import { OxleafLink } from "@oxleaf/react/inertia";

interface MenuItem {
  _uid: string;
  label: string;
  link: LinkValue | null;
}

/** The page `Page`: the main menu, the leaf's title and its blocks. */
export function Page() {
  const leaf = useLeaf();
  const menu = useLayoutLeaf("menu");
  const items = ((menu?.fields as { items?: MenuItem[] } | undefined)?.items ?? []) as MenuItem[];
  return (
    <main>
      <nav aria-label="Main menu">
        {items.map((item) => (
          <OxleafLink key={item._uid} link={item.link}>
            {item.label}
          </OxleafLink>
        ))}
      </nav>
      <h1>{leaf.leaf.title}</h1>
      <OxleafBlocks blocks={leaf.fields["blocks"] as Block[]} />
    </main>
  );
}
