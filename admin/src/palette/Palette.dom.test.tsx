import { cleanup, render, screen, within } from "@testing-library/react";
import { afterEach, beforeAll, expect, test } from "vitest";
import { createDataStub } from "../../tests/stubs/data";
import { FormProviders } from "../../tests/stubs/providers";
import { uxSchema } from "../../tests/ux";
import type { SchemaDescription } from "../data/schema";
import { createSessionStore } from "../data/session";
import { setMessages, t } from "../i18n";
import english from "../i18n/locales/en.json";
import Palette from "./Palette";

beforeAll(() => {
  setMessages("en", english);
});

afterEach(() => {
  cleanup();
});

/** The UX schema with a third group "Brand C" whose sites share their names with Oxleaf Demo's. */
function schemaWithBrandC(): SchemaDescription {
  const [demo, brandB] = uxSchema.site_groups;
  if (demo === undefined || brandB === undefined) throw new Error("the UX schema has two groups");
  const brandC = {
    ...brandB,
    handle: "brand-c",
    name: "Brand C",
    sites: demo.sites.map((site) => ({ ...site, handle: site.handle.replace("demo", "brand-c") })),
  };
  return { ...uxSchema, site_groups: [...uxSchema.site_groups, brandC] };
}

function siteAccess(site: string, group: string) {
  return { site, site_group: group, capabilities: [], leaf_actions: ["view" as const], panels: [] };
}

test("every accessible site has its switch action; a shared site name carries its group", async () => {
  const session = createSessionStore({
    user: {
      id: "u-ada",
      name: "Ada Admin",
      email: "ada@oxleaf.test",
      admin_language: "en",
      theme: "system",
    },
    ui_state: { last_site: "demo-en", sidebar_collapsed: false, recent_leaves: [] },
    access: {
      capabilities: [],
      sites: [
        siteAccess("demo-en", "demo"),
        siteAccess("demo-nl", "demo"),
        siteAccess("brand-b-en", "brand-b"),
        siteAccess("brand-c-en", "brand-c"),
        siteAccess("brand-c-nl", "brand-c"),
      ],
    },
  });
  const data = createDataStub({
    session_get: () => Promise.resolve({ ui_state: { recent_leaves: [] } }),
  });
  render(
    <FormProviders data={data} schema={schemaWithBrandC()} session={session}>
      <Palette open onClose={() => {}} finalFocus={() => true} onShortcuts={() => {}} />
    </FormProviders>,
  );

  const actions = await screen.findByRole("group", { name: t("search.actions") });
  const switches = within(actions)
    .getAllByRole("option")
    .map((option) => option.textContent)
    .filter((label) => label.startsWith("Switch to "));
  // English is the current site's name too, so Brand C's English is named with its group.
  expect(switches).toEqual([
    "Switch to Oxleaf Demo – Nederlands",
    "Switch to Brand B",
    "Switch to Brand C – English",
    "Switch to Brand C – Nederlands",
  ]);
});
