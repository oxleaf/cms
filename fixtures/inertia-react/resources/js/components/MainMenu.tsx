import { useLayoutLeaf } from "@oxleaf/react";
import { OxleafLink } from "@oxleaf/react/inertia";

import type { MenuFields } from "../types";

/** The main menu: one link per item whose link resolves (a link to a draft does not). */
export default function MainMenu() {
  const menu = useLayoutLeaf("main_menu");
  const items = ((menu?.fields as MenuFields | undefined)?.items ?? []).filter(
    (item) => item.link !== null,
  );
  return (
    <nav aria-label="Main menu">
      <ul>
        {items.map((item) => (
          <li key={item._uid}>
            <OxleafLink link={item.link}>{item.label}</OxleafLink>
          </li>
        ))}
      </ul>
    </nav>
  );
}
