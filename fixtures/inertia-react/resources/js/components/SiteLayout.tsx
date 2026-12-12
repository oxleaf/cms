import type { ReactNode } from "react";

import MainMenu from "./MainMenu";

/** Every page's frame: the main menu above the page's content. */
export default function SiteLayout({ children }: { children: ReactNode }) {
  return (
    <>
      <header>
        <MainMenu />
      </header>
      <main>{children}</main>
    </>
  );
}
