import type { Alternate } from "@oxleaf/core";
import { useLayoutLeaf, useSite, useStrings } from "@oxleaf/react";
import { OxleafLink } from "@oxleaf/react/inertia";
import type { ReactNode } from "react";

import MainMenu from "./MainMenu";

const networks = {
  mastodon: "Mastodon",
  linkedin: "LinkedIn",
  github: "GitHub",
};

interface LayoutProps {
  alternates?: Alternate[];
  children: ReactNode;
}

export default function SiteLayout({ alternates = [], children }: LayoutProps) {
  const site = useSite();
  const settings = useLayoutLeaf<"settings">("settings")?.fields;
  const t = useStrings();
  const home = new URL(site.url).pathname;
  const otherSites = alternates.filter((alternate) => !alternate.current);

  return (
    <div className="flex min-h-screen flex-col bg-paper text-ink">
      <header className="border-b border-ink/10">
        <div className="mx-auto flex max-w-4xl flex-wrap items-center justify-between gap-4 px-4 py-4">
          <OxleafLink href={home} className="text-lg font-semibold">
            {settings?.site_name ?? site.name}
          </OxleafLink>
          <MainMenu />
          {otherSites.length > 0 && (
            <div className="text-sm">
              <span className="sr-only">{t("language.switch")}</span>
              {otherSites.map((alternate) => (
                <a
                  key={alternate.site}
                  href={alternate.url}
                  hrefLang={alternate.locale}
                  lang={alternate.locale}
                  className="underline"
                >
                  {alternate.name}
                </a>
              ))}
            </div>
          )}
        </div>
      </header>

      <main className="mx-auto w-full max-w-4xl flex-1 px-4 py-10">{children}</main>

      <footer className="border-t border-ink/10 text-sm">
        <div className="mx-auto flex max-w-4xl flex-wrap gap-4 px-4 py-6">
          {settings?.contact_email && (
            <a href={`mailto:${settings.contact_email}`}>{settings.contact_email}</a>
          )}
          {settings?.social_links.map(
            (social) =>
              social.link &&
              social.network && (
                <OxleafLink key={social._uid} link={social.link}>
                  {networks[social.network]}
                </OxleafLink>
              ),
          )}
        </div>
      </footer>
    </div>
  );
}
