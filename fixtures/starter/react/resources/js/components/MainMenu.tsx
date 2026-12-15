import { useLayoutLeaf } from "@oxleaf/react";
import { OxleafLink } from "@oxleaf/react/inertia";

export default function MainMenu() {
  const menu = useLayoutLeaf<"menu">("main_menu");

  return (
    <nav aria-label="Main menu">
      <ul className="flex flex-wrap gap-4">
        {menu?.fields.items.map(
          (item) =>
            item.link && (
              <li key={item._uid}>
                <OxleafLink link={item.link} className="hover:text-rust">
                  {item.label}
                </OxleafLink>
              </li>
            ),
        )}
      </ul>
    </nav>
  );
}
