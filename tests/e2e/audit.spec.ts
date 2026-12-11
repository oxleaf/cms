import type { Locator, Page } from "./fixture.ts";
import { expect, ids, loginAs, test } from "./fixture.ts";

const AUDIT = "/admin/audit";
const leafUrl = (name: string, site = "demo-en") =>
  `/admin/sites/${site}/leaves/${ids[name] ?? ""}`;

function heading(page: Page): Locator {
  return page.getByRole("heading", { level: 1 });
}

function toast(page: Page, text: string): Locator {
  return page
    .getByRole("region", { name: /^(Notifications|Meldingen)$/ })
    .getByText(text, { exact: true });
}

function table(page: Page): Locator {
  return page.getByRole("main").getByRole("table");
}

function bodyRows(page: Page): Locator {
  return table(page).getByRole("rowgroup").nth(1).getByRole("row");
}

/** The texts of a row's cells, by column header. */
async function rowTexts(page: Page, row: Locator): Promise<Record<string, string>> {
  const headers = (await table(page).getByRole("columnheader").allTextContents()).map((h) =>
    h.trim(),
  );
  const cells = (await row.getByRole("cell").allTextContents()).map((c) => c.trim());
  return Object.fromEntries(headers.map((header, index) => [header, cells[index] ?? ""]));
}

async function openAudit(page: Page, query = ""): Promise<void> {
  await page.goto(`${AUDIT}${query}`);
  await expect(heading(page)).toHaveText("Audit log");
}

/** The row of the newest entry, read once the table is there. */
async function newest(page: Page): Promise<Record<string, string>> {
  await expect(bodyRows(page).first()).toBeVisible();
  return rowTexts(page, bodyRows(page).first());
}

/** Chooses an option of the filter select or combobox named `label`. */
async function chooseFilter(page: Page, label: string, option: string): Promise<void> {
  const control = page.getByRole("main").getByRole("combobox", { name: label });
  await control.click();
  const tag = await control.evaluate((element) => element.tagName);
  if (tag === "INPUT") await control.fill(option.slice(0, 5));
  await page.getByRole("option", { name: option, exact: true }).click();
}

/** The row of the fixture's entry 8: Eddie Editor updated Services. */
function entry8(page: Page): Locator {
  return bodyRows(page)
    .filter({ hasText: "Eddie Editor" })
    .filter({ hasText: "Services" })
    .filter({ hasText: "Updated" });
}

/** The row of the fixture's entry 7: the content agent updated Hello Oxleaf. */
function entry7(page: Page): Locator {
  return bodyRows(page).filter({ hasText: "Content agent (Paula Publisher)" });
}

test("AC-AUDIT-01 the audit log lists the ten entries newest first", async ({ page }) => {
  await loginAs(page, "ada");
  await openAudit(page);

  await expect(bodyRows(page)).toHaveCount(10);
  const first = await newest(page);
  expect(first["Time"]).toBe("30 Nov 2026, 17:00");
  expect(first["Actor"]).toBe("Ada Admin");
  expect(first["Source"]).toBe("CLI");
  expect(first["Action"]).toBe("Invited user");
  expect(first["Item"]).toBe("Ivy Invited");
});

test("AC-AUDIT-02 Agents shows only the token's entries", async ({ page }) => {
  await loginAs(page, "ada");
  await openAudit(page);

  await page
    .getByRole("radiogroup", { name: "Actor type" })
    .getByRole("radio", { name: "Agents" })
    .check();

  await expect(page).toHaveURL(/[?&]actor_type=agent(&|$)/);
  await expect(bodyRows(page)).toHaveCount(1);
  const row = await rowTexts(page, bodyRows(page).first());
  expect(row["Actor"]).toContain("Content agent (Paula Publisher)");
  expect(row["Source"]).toBe("MCP");
  expect(row["Action"]).toBe("Updated");
  expect(row["Item"]).toBe("Hello Oxleaf");
  expect(row["Site"]).toBe("English");
});

test("AC-AUDIT-03 choosing a person shows that person's own entries", async ({ page }) => {
  await loginAs(page, "ada");
  await openAudit(page);

  await chooseFilter(page, "Actor", "Paula Publisher");

  await expect(bodyRows(page)).toHaveCount(4);
  const rows = await bodyRows(page).all();
  const seen = [];
  for (const row of rows) seen.push(await rowTexts(page, row));
  expect(seen.map((row) => row["Actor"])).toEqual(Array(4).fill("Paula Publisher"));
  expect(seen.map((row) => row["Action"])).toEqual([
    "Scheduled publish",
    "Created token",
    "Published",
    "Published",
  ]);
});

test("AC-AUDIT-04 the Action filter keeps one action", async ({ page }) => {
  await loginAs(page, "ada");
  await openAudit(page);

  await chooseFilter(page, "Action", "Published");

  await expect(bodyRows(page)).toHaveCount(2);
  for (const row of await bodyRows(page).all()) {
    const texts = await rowTexts(page, row);
    expect(texts["Actor"]).toBe("Paula Publisher");
    expect(texts["Action"]).toBe("Published");
  }
});

test("AC-AUDIT-05 a leaf's Activity opens the audit log filtered by the leaf", async ({ page }) => {
  await loginAs(page, "ada");
  await page.goto(leafUrl("leaf.services"));
  await expect(heading(page)).toHaveText("Services");

  await page.getByRole("button", { name: "More actions" }).click();
  await page.getByRole("menuitem", { name: "Activity" }).click();

  await expect(heading(page)).toHaveText("Audit log");
  const url = new URL(page.url());
  expect(url.pathname + url.search).toBe(`${AUDIT}?leaf=${ids["leaf.services"] ?? ""}`);
  await expect(bodyRows(page)).toHaveCount(3);
  const actions = [];
  for (const row of await bodyRows(page).all()) actions.push((await rowTexts(page, row))["Action"]);
  expect([...actions].sort()).toEqual(["Created", "Published", "Updated"]);
});

test("AC-AUDIT-06 From and To keep the entries of those days", async ({ page }) => {
  await loginAs(page, "ada");
  await openAudit(page);

  await page.getByRole("textbox", { name: "From" }).fill("2026-11-27");
  await expect(page).toHaveURL(/[?&]from=/);
  await page.getByRole("textbox", { name: "To" }).fill("2026-11-28");
  await expect(page).toHaveURL(/[?&]to=/);

  await expect(bodyRows(page)).toHaveCount(2);
  await expect(entry8(page)).toHaveCount(1);
  await expect(entry7(page)).toHaveCount(1);
});

test("AC-AUDIT-07 an entry's details list the changed fields and link the compare view", async ({
  page,
}) => {
  await loginAs(page, "ada");
  await openAudit(page);

  await entry8(page)
    .getByRole("button", { name: /^Details/ })
    .click();

  const panel = page.getByRole("dialog", { name: "Audit entry" });
  await expect(panel).toBeVisible();
  await expect(panel.getByText("Blocks", { exact: true })).toBeVisible();
  await expect(panel.getByRole("link", { name: "Compare with previous revision" })).toHaveAttribute(
    "href",
    `/admin/sites/demo-en/leaves/${ids["leaf.services"] ?? ""}/revisions/3?compare=2`,
  );
});

test("AC-AUDIT-08 a save in the admin is logged under the person with source Admin", async ({
  page,
}) => {
  await loginAs(page, "ada");
  await page.goto(leafUrl("leaf.contact"));
  await expect(heading(page)).toHaveText("Contact");
  await page.getByRole("tab", { name: "SEO" }).click();
  await page.getByRole("textbox", { name: "Meta title" }).fill("Contact us");
  await page.getByRole("button", { name: "Save", exact: true }).click();
  await expect(toast(page, "Changes saved")).toBeVisible();

  await openAudit(page);
  await expect(bodyRows(page)).toHaveCount(11);
  const first = await newest(page);
  expect(first["Actor"]).toBe("Ada Admin");
  expect(first["Source"]).toBe("Admin");
  expect(first["Action"]).toBe("Updated");
  expect(first["Item"]).toBe("Contact");
  expect(first["Site"]).toBe("English");
});

test("AC-AUDIT-09 a publisher is denied the audit log", async ({ page }) => {
  await loginAs(page, "paula");
  const response = await page.goto(AUDIT);

  expect(response?.status()).toBe(403);
  await expect(heading(page)).toHaveText("You don't have access to this page");
});

test("AC-AUDIT-10 a filter without matches offers Clear filters", async ({ page }) => {
  await loginAs(page, "ada");
  await openAudit(page);

  await chooseFilter(page, "Action", "Emptied trash");

  await expect(page.getByText("No entries match these filters.", { exact: true })).toBeVisible();
  await page.getByRole("button", { name: "Clear filters" }).click();
  await expect(bodyRows(page)).toHaveCount(10);
});

test("AC-AUDIT-11 entries can't be edited or deleted", async ({ page }) => {
  await loginAs(page, "ada");
  await openAudit(page);

  await entry7(page)
    .getByRole("button", { name: /^Details/ })
    .click();
  const panel = page.getByRole("dialog", { name: "Audit entry" });
  await expect(panel).toBeVisible();

  for (const name of ["Edit", "Delete"]) {
    await expect(table(page).getByRole("button", { name, includeHidden: true })).toHaveCount(0);
    await expect(table(page).getByRole("link", { name, includeHidden: true })).toHaveCount(0);
    await expect(panel.getByRole("button", { name })).toHaveCount(0);
    await expect(panel.getByRole("link", { name })).toHaveCount(0);
  }
});

test("AC-AUDIT-12 copying from another site is logged as Translated", async ({ page }) => {
  await loginAs(page, "tess");
  await page.goto(leafUrl("leaf.about", "demo-nl"));
  await expect(heading(page)).toHaveText("Over ons");
  const quote = page.getByRole("group", { name: /^Citaat:/ });
  await quote.getByRole("button", { name: "Acties voor Citaat" }).click();
  await page.getByRole("menuitem", { name: "Verwijderen" }).click();
  await expect(page.getByRole("group", { name: /^Citaat:/ })).toHaveCount(0);
  await page.getByRole("button", { name: "Opslaan", exact: true }).click();
  await expect(toast(page, "Wijzigingen opgeslagen")).toBeVisible();
  await page.getByRole("button", { name: "Meer acties" }).click();
  await page.getByRole("menuitem", { name: "Kopiëren van site…" }).click();
  const dialog = page.getByRole("dialog", { name: "Content kopiëren van een andere site" });
  await dialog.getByRole("button", { name: "Kopiëren", exact: true }).click();
  await expect(
    dialog.getByText(
      "0 velden gekopieerd en 1 blok toegevoegd van English. Er is niets gepubliceerd.",
    ),
  ).toBeVisible();

  await loginAs(page, "ada");
  await openAudit(page);
  const first = await newest(page);
  expect(first["Actor"]).toBe("Tess Translator");
  expect(first["Source"]).toBe("Admin");
  expect(first["Action"]).toBe("Translated");
  expect(first["Item"]).toBe("Over ons");
  expect(first["Site"]).toBe("Nederlands");
});

test("AC-AUDIT-13 a move is logged as Moved", async ({ page }) => {
  await loginAs(page, "paula");
  await page.goto("/admin/sites/demo-en/panels/pages");
  const tree = page.getByRole("tree", { name: "Pages" });
  await tree.getByRole("treeitem", { name: "About us", exact: true }).focus();
  await page.keyboard.press("ArrowRight");
  await expect(tree.getByRole("treeitem", { name: "Team", exact: true })).toBeVisible();
  await page.getByRole("button", { name: "Actions for Team" }).click();
  await page.getByRole("menuitem", { name: "Move…" }).click();
  const dialog = page.getByRole("dialog", { name: "Move Team" });
  await dialog.getByRole("combobox", { name: "New parent" }).fill("Home");
  await page.getByRole("option", { name: /^Home\b/ }).click();
  await dialog.getByRole("button", { name: "Continue" }).click();
  await expect(dialog.getByRole("listitem")).toHaveText(["English: /about/team → /team"]);
  await dialog.getByRole("button", { name: "Move", exact: true }).click();
  await expect(toast(page, "Team moved. 1 redirect created.")).toBeVisible();

  await loginAs(page, "ada");
  await openAudit(page);
  const first = await newest(page);
  expect(first["Actor"]).toBe("Paula Publisher");
  expect(first["Source"]).toBe("Admin");
  expect(first["Action"]).toBe("Moved");
  expect(first["Item"]).toBe("Team");
});

test("AC-AUDIT-14 a new redirect is logged as Created redirect", async ({ page }) => {
  await loginAs(page, "ada");
  await page.goto("/admin/sites/demo-en/redirects");
  await expect(heading(page)).toHaveText("Redirects");
  await page.getByRole("button", { name: "New redirect" }).click();
  const dialog = page.getByRole("dialog", { name: "New redirect" });
  await dialog.getByRole("textbox", { name: "From" }).fill("/promo");
  await dialog.getByRole("button", { name: "Choose page" }).click();
  const picker = page.getByRole("dialog", { name: "Choose page" });
  await picker.getByRole("searchbox", { name: "Search" }).fill("Spring");
  await picker.getByRole("option", { name: /Spring campaign/ }).click();
  await dialog.getByRole("combobox", { name: "Type" }).click();
  await page.getByRole("option", { name: "302 Temporary", exact: true }).click();
  await dialog.getByRole("button", { name: "Save", exact: true }).click();
  await expect(toast(page, "Redirect created")).toBeVisible();

  await openAudit(page);
  const first = await newest(page);
  expect(first["Actor"]).toBe("Ada Admin");
  expect(first["Action"]).toBe("Created redirect");
  expect(first["Item"]).toBe("/promo");
  expect(first["Site"]).toBe("English");
});
