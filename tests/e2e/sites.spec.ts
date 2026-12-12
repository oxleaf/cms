import type { Page } from "./fixture.ts";
import {
  actAs,
  agent,
  expect,
  FIXTURE_AGENT_TOKEN,
  ids,
  loginAs,
  setFault,
  statusBadge as badge,
  test,
  updateAs,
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

/** "More publish options" › "Publish on sites…", and the dialog it opens. */
async function publishOnSites(page: Page, title: string) {
  await page.getByRole("button", { name: "More publish options" }).click();
  await page.getByRole("menuitem", { name: "Publish on sites…" }).click();
  return page.getByRole("dialog", { name: `Publish ${title} on sites` });
}

/** A row of the dialog's list "Sites". */
function dialogRow(dialog: ReturnType<Page["getByRole"]>, text: string) {
  return dialog
    .getByRole("list", { name: "Sites" })
    .getByRole("listitem")
    .filter({ hasText: text });
}

test("AC-SITE-15 Publish on sites publishes the Dutch changes of About us", async ({
  page,
  request,
  staticHtml,
}) => {
  await loginAs(page, "paula");
  await openEditor(page, leafUrl("leaf.about"), "About us");

  const dialog = await publishOnSites(page, "About us");
  const list = dialog.getByRole("list", { name: "Sites" });
  await expect(list).not.toHaveAttribute("aria-busy", "true");
  await expect(list.getByRole("listitem")).toHaveCount(2);
  const english = dialogRow(dialog, "English · en");
  await expect(english).toContainText("Published");
  await expect(english).toContainText("Nothing to publish");
  const englishBox = english.getByRole("checkbox", { name: "Publish on English" });
  await expect(englishBox).toBeDisabled();
  await expect(englishBox).not.toBeChecked();
  const dutch = dialogRow(dialog, "Nederlands · nl");
  await expect(dutch).toContainText("Changed");
  await expect(dutch).toContainText("Ready");
  await expect(dutch.getByRole("checkbox", { name: "Publish on Nederlands" })).toBeChecked();
  const submit = dialog.getByRole("button", { name: "Publish on 1 site" });
  await expect(submit).toBeEnabled();

  await submit.click();

  await expect(dialog).toHaveCount(0);
  await expect(toast(page, "Published on 1 site.")).toBeVisible();
  await expect(row(page, "Nederlands · nl")).toContainText("Published");
  const response = await request.get("/nl/over-ons");
  expect(response.status()).toBe(200);
  const site = await staticHtml(await response.text());
  await expect(site.locator("blockquote")).toContainText("Snel in gebruik, snel live.");
});

test("AC-SITE-16 a draft with problems and a site without the page are not ready", async ({
  page,
}) => {
  await loginAs(page, "paula");
  await openEditor(page, leafUrl("leaf.releaseNotes"), "Release notes 0.1");

  const dialog = await publishOnSites(page, "Release notes 0.1");
  const english = dialogRow(dialog, "English · en");
  await expect(english).toContainText("Category: This field is required.");
  await expect(english.getByRole("checkbox", { name: "Publish on English" })).toBeDisabled();
  const dutch = dialogRow(dialog, "Nederlands · nl");
  await expect(dutch).toContainText("Not on Nederlands yet");
  const copy = dutch.getByRole("checkbox", { name: "Enable as a copy and publish" });
  await expect(copy).toBeEnabled();
  await expect(copy).not.toBeChecked();
  await expect(dialog.getByRole("button", { name: "Publish on 0 sites" })).toBeDisabled();
});

test("AC-SITE-17 Publish on sites waits for unsaved changes to be saved", async ({ page }) => {
  await loginAs(page, "paula");
  await openEditor(page, leafUrl("leaf.about"), "About us");
  await page.getByRole("textbox", { name: "Title" }).fill("About us, edited");

  const dialog = await publishOnSites(page, "About us");

  const submit = dialog.getByRole("button", { name: "Publish on 1 site" });
  await expect(submit).toBeDisabled();
  await expect(submit).toHaveAccessibleDescription("Save your changes first.");
});

test("AC-SITE-18 Publish on sites works with the keyboard and focus returns to the menu", async ({
  page,
}) => {
  await loginAs(page, "paula");
  await openEditor(page, leafUrl("leaf.services"), "Services");
  const menu = page.getByRole("button", { name: "More publish options" });
  await menu.focus();

  await page.keyboard.press("Enter");
  const item = page.getByRole("menuitem", { name: "Publish on sites…" });
  for (let step = 0; step < 6; step += 1) {
    if (await item.evaluate((element) => element === document.activeElement)) break;
    await page.keyboard.press("ArrowDown");
  }
  await expect(item).toBeFocused();
  await page.keyboard.press("Enter");
  const dialog = page.getByRole("dialog", { name: "Publish Services on sites" });
  const submit = dialog.getByRole("button", { name: "Publish on 1 site" });
  await expect(submit).toBeEnabled();
  for (let step = 0; step < 8; step += 1) {
    if (await submit.evaluate((element) => element === document.activeElement)) break;
    await page.keyboard.press("Tab");
  }
  await expect(submit).toBeFocused();
  await page.keyboard.press("Enter");

  await expect(dialog).toHaveCount(0);
  await expect(toast(page, "Published on 1 site.")).toBeVisible();
  await expect(badge(page, "Published")).toBeVisible();
  await expect(menu).toBeFocused();
});

test("AC-SITE-19 a site saved in the meantime is not published and counts as a problem", async ({
  page,
  request,
}) => {
  await loginAs(page, "paula");
  await openEditor(page, leafUrl("leaf.contact"), "Contact");
  const dialog = await publishOnSites(page, "Contact");
  const dutchBox = dialogRow(dialog, "Nederlands · nl").getByRole("checkbox", {
    name: "Publish on Nederlands",
  });
  await expect(dutchBox).toBeEnabled();
  await dutchBox.click();
  await expect(
    dialogRow(dialog, "English · en").getByRole("checkbox", { name: "Publish on English" }),
  ).toBeChecked();
  await expect(dutchBox).toBeChecked();
  await updateAs(request, "tess", ids["leaf.contact"] ?? "", "demo-nl", () => ({
    title: "Contact NL",
  }));

  await dialog.getByRole("button", { name: "Publish on 2 sites" }).click();

  await expect(toast(page, "Published on 1 of 2 sites. 1 has problems.")).toBeVisible();
  await expect(row(page, "English · en")).toContainText("Published");
  await expect(row(page, "Nederlands · nl")).toContainText("Draft");
});

test(
  "AC-SITE-20 the Sites card shows which site follows and how many texts are not translated",
  { tag: "@follow" },
  async ({ page }) => {
    await loginAs(page, "ada");
    await openEditor(page, leafUrl("leaf.about"), "About us");

    await expect(row(page, "Nederlands · nl")).toContainText("Follows English");
    await expect(row(page, "English · en").getByText(/^Follows/)).toHaveCount(0);

    await row(page, "Nederlands · nl")
      .getByRole("link", { name: "Open Nederlands version" })
      .click();

    await expect(page.getByRole("heading", { level: 1 })).toHaveText("Over ons");
    const dutch = row(page, "Nederlands · nl");
    await expect(dutch).toContainText("Current");
    await expect(dutch).toContainText("Follows English");
    await expect(dutch).toContainText("1 text not translated");
    const quote = page.getByRole("group", { name: /^Quote:/ });
    await expect(quote.getByRole("textbox", { name: "Author" })).toHaveAccessibleDescription(
      /Not translated/,
    );
    await expect(quote.getByRole("textbox", { name: "Quote" })).not.toHaveAccessibleDescription(
      /Not translated/,
    );
  },
);

/** AC-SITE-21's steps: `paula` adds a Text block "New paragraph." to About us (`demo-en`) and saves. */
async function addParagraph(page: Page): Promise<void> {
  await loginAs(page, "paula");
  await openEditor(page, leafUrl("leaf.about"), "About us");
  const blocks = page.getByRole("group", { name: "Blocks" });
  await blocks.getByRole("button", { name: "Add block", exact: true }).first().click();
  await page
    .getByRole("dialog", { name: "Add block" })
    .getByRole("option", { name: /^Text/ })
    .click();
  const added = page.getByRole("group", { name: /^Text: / }).last();
  await expect(added.getByRole("textbox", { name: "Body" })).toBeFocused();
  await page.keyboard.type("New paragraph.");
  await expect(page.getByRole("group", { name: "Text: New paragraph." })).toBeVisible();
  await page.getByRole("button", { name: "Save", exact: true }).click();
  await expect(toast(page, "Changes saved")).toBeVisible();
}

test(
  "AC-SITE-21 a block added on English arrives on Nederlands, not translated",
  { tag: "@follow" },
  async ({ page }) => {
    await addParagraph(page);

    await row(page, "Nederlands · nl")
      .getByRole("link", { name: "Open Nederlands version" })
      .click();

    await expect(page.getByRole("heading", { level: 1 })).toHaveText("Over ons");
    await expect(page.getByText("6 of 80", { exact: true })).toBeVisible();
    const added = page.getByRole("group", { name: /^Text: New paragraph\./ });
    await expect(added).toHaveCount(1);
    const cta = page.getByRole("group", { name: /^Call to action:/ });
    await expect(async () => {
      const ctaBox = await cta.boundingBox();
      const addedBox = await added.boundingBox();
      expect((addedBox?.y ?? 0) > (ctaBox?.y ?? 0)).toBe(true);
    }).toPass({ timeout: 5000 });
    await expect(added.getByText("Not translated").first()).toBeVisible();
    await expect(added.getByRole("textbox", { name: "Body" })).toHaveAccessibleDescription(
      /Not translated/,
    );
    await expect(badge(page, "Changed")).toBeVisible();
    await expect(row(page, "Nederlands · nl")).toContainText("2 texts not translated");
  },
);

test(
  "AC-SITE-22 a translated text loses its marker at once and after a save",
  { tag: "@follow" },
  async ({ page }) => {
    await addParagraph(page);
    await loginAs(page, "tess");
    await openEditor(page, leafUrl("leaf.about", "demo-nl"), "Over ons");
    const block = page.getByRole("group", { name: /^Tekst: New paragraph\./ });
    const body = block.getByRole("textbox", { name: "Body" });
    await expect(body).toHaveAccessibleDescription(/Niet vertaald/);

    await body.click();
    await page.keyboard.press("ControlOrMeta+A");
    await page.keyboard.type("Nieuwe alinea.");

    // The block's summary is its text, so its group now has the new name.
    const typed = page
      .getByRole("group", { name: /^Tekst: Nieuwe alinea\./ })
      .getByRole("textbox", { name: "Body" });
    await expect(typed).toBeVisible();
    await expect(typed).not.toHaveAccessibleDescription(/Niet vertaald/);
    await page.getByRole("button", { name: "Opslaan", exact: true }).click();
    await expect(toast(page, "Wijzigingen opgeslagen")).toBeVisible();
    await page.reload();
    await expect(page.getByRole("heading", { level: 1 })).toHaveText("Over ons");
    await expect(row(page, "Nederlands · nl")).toContainText("1 tekst niet vertaald");
    const translated = page.getByRole("group", { name: /^Tekst: Nieuwe alinea\./ });
    await expect(translated).toBeVisible();
    await expect(translated.getByText("Niet vertaald")).toHaveCount(0);
  },
);

test(
  "AC-SITE-23 a value that differs can take the English version",
  { tag: "@follow" },
  async ({ page, request }) => {
    await updateAs(request, "tess", ids["leaf.about"] ?? "", "demo-nl", (fields) => ({
      blocks: (fields["blocks"] as Record<string, unknown>[]).map((block) =>
        block["_uid"] === ids["uid.aboutHero"] ? { ...block, image: ids["asset.teamAda"] } : block,
      ),
    }));
    await loginAs(page, "ada");
    await openEditor(page, leafUrl("leaf.about", "demo-nl"), "Over ons");
    const hero = page.getByRole("group", { name: /^Hero:/ });
    const image = hero.getByRole("group", { name: "Image" });
    await expect(image.getByText("Differs from English")).toBeVisible();
    await expect(hero.getByText("Differs from English")).toHaveCount(2);

    await image.getByRole("button", { name: "Use English version" }).click();

    await expect(image.getByText("Differs from English")).toHaveCount(0);
    await expect(page.getByRole("status").filter({ hasText: "Unsaved changes" })).toBeVisible();
    await page.getByRole("button", { name: "Save", exact: true }).click();
    await expect(toast(page, "Changes saved")).toBeVisible();
    await page.reload();
    await expect(page.getByRole("heading", { level: 1 })).toHaveText("Over ons");
    await expect(page.getByRole("group", { name: /^Hero:/ })).toBeVisible();
    await expect(
      page.getByRole("group", { name: /^Hero:/ }).getByText("Differs from English"),
    ).toHaveCount(0);
  },
);

test(
  "AC-SITE-24 a save that Nederlands cannot take says so in a toast that stays",
  { tag: "@follow" },
  async ({ page, request }) => {
    const extra = [1, 2, 3, 4].map((n) => ({
      _uid: `00000000-0000-4000-8000-00000000000${n}`,
      label: `Extra ${n}`,
      link: null,
    }));
    await updateAs(request, "tess", ids["leaf.mainMenu"] ?? "", "demo-nl", (fields) => ({
      items: [...(fields["items"] as unknown[]), ...extra],
    }));
    await loginAs(page, "ada");
    await openEditor(page, leafUrl("leaf.mainMenu"), "Main menu");

    await page.getByRole("button", { name: "Add menu item" }).click();
    const label = page.getByRole("textbox", { name: "Label" }).last();
    await expect(label).toBeFocused();
    await label.fill("Blog");
    await page.getByRole("button", { name: "Save", exact: true }).click();

    const message = "Changes saved. Nederlands could not follow: Items: Maximum of 8 reached.";
    await expect(toast(page, message)).toBeVisible();
    // It stays: an alert that waits for "Dismiss", not a status that goes after 5 seconds.
    const stays = page
      .getByRole("region", { name: "Notifications" })
      .getByRole("alert")
      .filter({ hasText: message });
    await expect(stays).toBeVisible();
    await expect(stays.getByRole("button", { name: "Dismiss" })).toBeVisible();
    await page.goto(`${leafUrl("leaf.mainMenu", "demo-nl")}/revisions`);
    const first = page.getByRole("list", { name: "Revisions" }).getByRole("listitem").first();
    await expect(first).toContainText("Tess Translator");
  },
);

test(
  "AC-SITE-25 the History of Nederlands shows the save that reached it from English",
  { tag: "@follow" },
  async ({ page }) => {
    await addParagraph(page);
    await loginAs(page, "ada");

    await page.goto(`${leafUrl("leaf.about", "demo-nl")}/revisions`);

    const first = page.getByRole("list", { name: "Revisions" }).getByRole("listitem").first();
    await expect(first).toContainText("#4 · Updated from English");
    await expect(first).toContainText("Paula Publisher");
    await expect(first).toContainText("Draft");
  },
);

test(
  "AC-SITE-26 texts that are not translated do not block publishing on both sites",
  { tag: "@follow" },
  async ({ page }) => {
    await addParagraph(page);
    await openEditor(page, leafUrl("leaf.about", "demo-nl"), "Over ons");

    const dialog = await publishOnSites(page, "Over ons");
    const dutch = dialogRow(dialog, "Nederlands · nl");
    await expect(dutch).toContainText("Changed");
    await expect(dutch).toContainText("Ready");
    await expect(dutch).toContainText("2 texts not translated");
    await expect(dutch.getByRole("checkbox", { name: "Publish on Nederlands" })).toBeChecked();
    const english = dialogRow(dialog, "English · en");
    await expect(english).toContainText("Changed");
    await expect(english).toContainText("Ready");
    await expect(english.getByRole("checkbox", { name: "Publish on English" })).toBeChecked();

    await dialog.getByRole("button", { name: "Publish on 2 sites" }).click();

    await expect(toast(page, "Published on 2 sites.")).toBeVisible();
    await expect(badge(page, "Published")).toBeVisible();
  },
);

test("AC-SITE-27 Enable as a copy and publish brings Team to Nederlands in one step", async ({
  page,
  request,
  staticHtml,
}) => {
  await loginAs(page, "paula");
  await openEditor(page, leafUrl("leaf.team"), "Team");

  const dialog = await publishOnSites(page, "Team");
  await dialogRow(dialog, "Nederlands · nl")
    .getByRole("checkbox", { name: "Enable as a copy and publish" })
    .click();
  await dialog.getByRole("button", { name: "Publish on 1 site" }).click();

  await expect(toast(page, "Published on 1 site.")).toBeVisible();
  const dutch = row(page, "Nederlands · nl");
  await expect(dutch).toContainText("Published");
  await expect(dutch.getByRole("switch", { name: "Enabled on Nederlands" })).toHaveAttribute(
    "aria-checked",
    "true",
  );
  const response = await request.get("/nl/over-ons/team");
  expect(response.status()).toBe(200);
  const site = await staticHtml(await response.text());
  await expect(site.getByRole("heading", { level: 1 })).toHaveText("Team");
});

test("AC-SITE-28 a copy that cannot be published stays enabled as a draft", async ({ page }) => {
  await loginAs(page, "paula");
  await openEditor(page, leafUrl("leaf.releaseNotes"), "Release notes 0.1");

  const dialog = await publishOnSites(page, "Release notes 0.1");
  await dialogRow(dialog, "Nederlands · nl")
    .getByRole("checkbox", { name: "Enable as a copy and publish" })
    .click();
  await dialog.getByRole("button", { name: "Publish on 1 site" }).click();

  await expect(toast(page, "Published on 0 of 1 sites. 1 has problems.")).toBeVisible();
  const dutch = row(page, "Nederlands · nl");
  await expect(dutch).toContainText("Draft");
  await expect(dutch.getByRole("switch", { name: "Enabled on Nederlands" })).toHaveAttribute(
    "aria-checked",
    "true",
  );
});
