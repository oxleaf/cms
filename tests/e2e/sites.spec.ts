import type { Page } from "./fixture.ts";
import {
  agent,
  expect,
  FIXTURE_AGENT_TOKEN,
  ids,
  loginAs,
  setFault,
  statusBadge as badge,
  test,
} from "./fixture.ts";

const leafUrl = (name: string, site = "demo-en") => `/admin/sites/${site}/leaves/${ids[name]}`;

async function openEditor(page: Page, url: string, heading: string): Promise<void> {
  await page.goto(url);
  await expect(page.getByRole("heading", { level: 1 })).toHaveText(heading);
}

/** A toast, in the English or the Dutch admin. */
function toast(page: Page, text: string) {
  return page
    .getByRole("region", { name: /^(Notifications|Meldingen)$/ })
    .getByText(text, { exact: true });
}

function sites(page: Page, name = "Sites") {
  return page.getByRole("complementary").getByRole("list", { name });
}

function row(page: Page, text: string, name = "Sites") {
  return sites(page, name).getByRole("listitem").filter({ hasText: text });
}

async function copyFromSite(page: Page, menu = "More actions", item = "Copy from site…") {
  await page.getByRole("button", { name: menu }).click();
  await page.getByRole("menuitem", { name: item }).click();
}

test("AC-SITE-01 the Sites card lists the group's sites with status, link and switch", async ({
  page,
}) => {
  await loginAs(page, "ada");
  await openEditor(page, leafUrl("leaf.about"), "About us");

  await expect(sites(page).getByRole("listitem")).toHaveCount(2);
  const english = row(page, "English · en");
  await expect(english).toContainText("Published");
  await expect(english).toContainText("Current");
  const dutch = row(page, "Nederlands · nl");
  await expect(dutch).toContainText("Changed");
  await expect(dutch.getByRole("link", { name: "Open Nederlands version" })).toBeVisible();
  await expect(dutch.getByRole("switch", { name: "Enabled on Nederlands" })).toHaveAttribute(
    "aria-checked",
    "true",
  );
});

test("AC-SITE-02 Open Nederlands version goes to the Dutch edit screen", async ({ page }) => {
  await loginAs(page, "ada");
  await openEditor(page, leafUrl("leaf.about"), "About us");

  await row(page, "Nederlands · nl").getByRole("link", { name: "Open Nederlands version" }).click();

  await expect(page).toHaveURL(new RegExp(`/admin/sites/demo-nl/leaves/${ids["leaf.about"]}$`));
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Over ons");
});

test("AC-SITE-03 a leaf not enabled on the site shows the disabled state", async ({ page }) => {
  await loginAs(page, "ada");
  await openEditor(page, leafUrl("leaf.team", "demo-nl"), "Team");

  await expect(badge(page, "Disabled")).toBeVisible();
  await expect(page.getByText("This item isn't enabled on Nederlands.")).toBeVisible();
  await expect(page.getByRole("button", { name: "Enable on Nederlands" })).toBeVisible();
  await expect(page.getByRole("link", { name: "Open English version" })).toBeVisible();
  await expect(page.getByRole("textbox", { name: "Title" })).toHaveCount(0);
});

test("AC-SITE-04 enabling a site as a copy of English starts a draft", async ({ page }) => {
  await loginAs(page, "ada");
  await openEditor(page, leafUrl("leaf.team", "demo-nl"), "Team");

  await page.getByRole("button", { name: "Enable on Nederlands" }).click();
  const dialog = page.getByRole("dialog", { name: "Enable Team on Nederlands" });
  await expect(dialog.getByRole("radio", { name: "A copy of English" })).toBeChecked();
  await dialog.getByRole("button", { name: "Enable", exact: true }).click();

  await expect(toast(page, "Team enabled on Nederlands as a draft.")).toBeVisible();
  await expect(page.getByRole("textbox", { name: "Title" })).toHaveValue("Team");
  await expect(badge(page, "Draft")).toBeVisible();
});

test("AC-SITE-05 disabling a site asks first and answers 404 there; enabling again needs no dialog", async ({
  page,
  request,
}) => {
  await loginAs(page, "paula");
  await openEditor(page, leafUrl("leaf.services"), "Services");
  const toggle = row(page, "Nederlands · nl").getByRole("switch", {
    name: "Enabled on Nederlands",
  });

  await toggle.click();
  const dialog = page.getByRole("alertdialog", { name: "Disable Services on Nederlands?" });
  await expect(dialog).toContainText(
    "Services and its child items will no longer be visible on Nederlands. The content is kept.",
  );
  await dialog.getByRole("button", { name: "Disable" }).click();

  await expect(row(page, "Nederlands · nl")).toContainText("Disabled");
  expect((await request.get("/nl/diensten", { maxRedirects: 0 })).status()).toBe(404);

  await toggle.click();
  await expect(page.getByRole("alertdialog")).toHaveCount(0);
  await expect(row(page, "Nederlands · nl")).toContainText("Published");
  expect((await request.get("/nl/diensten", { maxRedirects: 0 })).status()).toBe(200);
});

test("AC-SITE-06 an editor sees statuses and links but no switch", async ({ page }) => {
  await loginAs(page, "eddie");
  await openEditor(page, leafUrl("leaf.about"), "About us");

  await expect(row(page, "Nederlands · nl")).toContainText("Changed");
  await expect(row(page, "Nederlands · nl").getByRole("link")).toBeVisible();
  await expect(sites(page).getByRole("switch")).toHaveCount(0);
});

test("AC-SITE-07 a translator sees both sites and no switches", async ({ page }) => {
  await loginAs(page, "tess");
  await openEditor(page, leafUrl("leaf.helloOxleaf", "demo-nl"), "Hallo Oxleaf");

  const list = sites(page, "Sites");
  await expect(list.getByRole("listitem")).toHaveCount(2);
  await expect(list.getByRole("listitem").nth(0)).toContainText("English · en");
  await expect(list.getByRole("listitem").nth(1)).toContainText("Nederlands · nl");
  await expect(list.getByRole("switch")).toHaveCount(0);
});

test("AC-SITE-08 copying only empty fields when everything is filled copies nothing", async ({
  page,
}) => {
  await loginAs(page, "tess");
  await openEditor(page, leafUrl("leaf.about", "demo-nl"), "Over ons");

  await copyFromSite(page, "Meer acties", "Kopiëren van site…");
  const dialog = page.getByRole("dialog", { name: "Content kopiëren van een andere site" });
  await expect(dialog.getByRole("combobox", { name: "Bronsite" })).toHaveText(/English/);
  await expect(
    dialog.getByRole("radio", { name: "Alleen velden die hier leeg zijn" }),
  ).toBeChecked();
  await dialog.getByRole("button", { name: "Kopiëren", exact: true }).click();

  await expect(
    dialog.getByText(
      "0 velden gekopieerd en 0 blokken toegevoegd van English. Er is niets gepubliceerd.",
    ),
  ).toBeVisible();
  await dialog.getByRole("button", { name: "Sluiten" }).click();
  await expect(badge(page, "Gewijzigd")).toBeVisible();
});

test("AC-SITE-09 copying only empty fields adds back a block that exists only in the source", async ({
  page,
}) => {
  await loginAs(page, "tess");
  await openEditor(page, leafUrl("leaf.about", "demo-nl"), "Over ons");
  const quote = page.getByRole("group", { name: /^Citaat:/ });
  await quote.getByRole("button", { name: "Acties voor Citaat" }).click();
  await page.getByRole("menuitem", { name: "Verwijderen" }).click();
  await expect(page.getByRole("group", { name: /^Citaat:/ })).toHaveCount(0);
  await page.getByRole("button", { name: "Opslaan", exact: true }).click();
  await expect(toast(page, "Wijzigingen opgeslagen")).toBeVisible();

  await copyFromSite(page, "Meer acties", "Kopiëren van site…");
  const dialog = page.getByRole("dialog", { name: "Content kopiëren van een andere site" });
  await dialog.getByRole("button", { name: "Kopiëren", exact: true }).click();
  await expect(
    dialog.getByText(
      "0 velden gekopieerd en 1 blok toegevoegd van English. Er is niets gepubliceerd.",
    ),
  ).toBeVisible();
  await dialog.getByRole("button", { name: "Sluiten" }).click();

  // Position 4 of the top-level blocks: after Kolommen (3) and before Call-to-action (5).
  const quoteGroup = page.getByRole("group", { name: /^Citaat:/ });
  await expect(quoteGroup).toHaveAccessibleName("Citaat: Fast to run, fast to ship.");
  await expect(async () => {
    const tops: number[] = [];
    for (const name of [/^Hero:/, /^Kolommen:/, /^Citaat:/, /^Call-to-action:/]) {
      const box = await page.getByRole("group", { name }).first().boundingBox();
      expect(box, String(name)).not.toBeNull();
      tops.push(box?.y ?? 0);
    }
    for (let index = 1; index < tops.length; index += 1) {
      expect(tops[index]).toBeGreaterThan(tops[index - 1] ?? 0);
    }
  }).toPass({ timeout: 5000 });
  // The copy is the user's own write: the form takes it without the toast of someone else's save.
  await expect(
    page
      .getByRole("region", { name: "Meldingen" })
      .getByText(/^(Bijgewerkt met wijzigingen van|Updated with changes by) /),
  ).toHaveCount(0);
  await page.goto(`${leafUrl("leaf.about", "demo-nl")}/revisions`);
  const first = page.getByRole("list", { name: "Revisies" }).getByRole("listitem").first();
  await expect(first).toContainText("#5 · Gekopieerd van English");
  await expect(first).toContainText("Tess Translator");
});

test("AC-SITE-10 Copy is disabled while the form has unsaved changes", async ({ page }) => {
  await loginAs(page, "tess");
  await openEditor(page, leafUrl("leaf.about", "demo-nl"), "Over ons");
  await page.getByRole("textbox", { name: "Titel" }).fill("Over ons, bewerkt");

  await copyFromSite(page, "Meer acties", "Kopiëren van site…");

  const copy = page
    .getByRole("dialog", { name: "Content kopiëren van een andere site" })
    .getByRole("button", { name: "Kopiëren", exact: true });
  await expect(copy).toBeDisabled();
  await expect(copy).toHaveAccessibleDescription("Sla eerst je wijzigingen op.");
});

test("AC-SITE-11 copying all translatable fields replaces the content here only", async ({
  page,
}) => {
  await loginAs(page, "ada");
  await openEditor(page, leafUrl("leaf.about", "demo-nl"), "Over ons");

  await copyFromSite(page);
  const dialog = page.getByRole("dialog", { name: "Copy content from another site" });
  await dialog
    .getByRole("radio", { name: "All translatable fields (replaces content here)" })
    .check();
  await dialog.getByRole("button", { name: "Copy", exact: true }).click();
  await expect(
    dialog.getByText(/^Copied \d+ fields? and added \d+ blocks? from English\./),
  ).toBeVisible();
  await dialog.getByRole("button", { name: "Close" }).click();

  await expect(
    page
      .getByRole("group", { name: /^Hero:/ })
      .getByRole("textbox", { name: "Heading", exact: true }),
  ).toHaveValue("About Oxleaf");
  await expect(badge(page, "Changed")).toBeVisible();
  await row(page, "English · en").getByRole("link", { name: "Open English version" }).click();
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("About us");
  await expect(badge(page, "Published")).toBeVisible();
});

test("AC-SITE-12 an agent's save reaches an open clean form through the poll", async ({
  page,
  baseURL,
}) => {
  await loginAs(page, "ada");
  await openEditor(page, leafUrl("leaf.helloOxleaf"), "Hello Oxleaf");
  const mcp = agent(FIXTURE_AGENT_TOKEN, baseURL ?? "");
  const read = await mcp.call("leaf_get", { leaf: ids["leaf.helloOxleaf"], site: "demo-en" });
  const doc = (
    read.result as { structuredContent: { version: number; fields: Record<string, unknown> } }
  ).structuredContent;

  const result = await mcp.call("UpdateLeaf", {
    leaf: ids["leaf.helloOxleaf"],
    site: "demo-en",
    base_version: doc.version,
    fields: { ...doc.fields, summary: "Agent edit" },
  });
  expect(result.isError).toBe(false);

  await expect(toast(page, "Updated with changes by Content agent (Paula Publisher).")).toBeVisible(
    { timeout: 3000 },
  );
  await expect(page.getByRole("textbox", { name: "Summary" })).toHaveValue("Agent edit");
});

test("AC-SITE-13 a failed copy says nothing changed and offers Try again", async ({
  page,
  request,
}) => {
  await loginAs(page, "ada");
  await openEditor(page, leafUrl("leaf.about", "demo-nl"), "Over ons");
  await setFault(request, { target: "translate", status: 500 });

  await copyFromSite(page);
  const dialog = page.getByRole("dialog", { name: "Copy content from another site" });
  await dialog
    .getByRole("radio", { name: "All translatable fields (replaces content here)" })
    .check();
  await dialog.getByRole("button", { name: "Copy", exact: true }).click();

  await expect(dialog.getByText("Copy failed. Nothing was changed.")).toBeVisible();
  await expect(dialog.getByRole("button", { name: "Try again" })).toBeVisible();
  await dialog.getByRole("button", { name: "Close" }).click();
  await expect(
    page
      .getByRole("group", { name: /^Hero:/ })
      .getByRole("textbox", { name: "Heading", exact: true }),
  ).toHaveValue("Over Oxleaf");
  await page.goto(`${leafUrl("leaf.about", "demo-nl")}/revisions`);
  await expect(page.getByRole("list", { name: "Revisions" }).getByRole("listitem")).toHaveCount(3);
});

test("AC-SITE-14 disabling a site works with the keyboard and focus returns to the switch", async ({
  page,
}) => {
  await loginAs(page, "paula");
  await openEditor(page, leafUrl("leaf.services"), "Services");
  const toggle = row(page, "Nederlands · nl").getByRole("switch", {
    name: "Enabled on Nederlands",
  });
  await toggle.focus();

  await page.keyboard.press("Space");
  const dialog = page.getByRole("alertdialog", { name: "Disable Services on Nederlands?" });
  await expect(dialog.getByRole("button", { name: "Cancel" })).toBeFocused();
  const disable = dialog.getByRole("button", { name: "Disable" });
  for (let i = 0; i < 5; i += 1) {
    if (await disable.evaluate((element) => element === document.activeElement)) break;
    await page.keyboard.press("Tab");
  }
  await expect(disable).toBeFocused();
  await page.keyboard.press("Enter");

  await expect(toggle).toHaveAttribute("aria-checked", "false");
  await expect(toggle).toBeFocused();
});
