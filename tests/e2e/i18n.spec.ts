import type { APIRequestContext, Page } from "./fixture.ts";
import { actAs, expect, FIXTURE_PASSWORD, ids, loginAs, statusBadge, test } from "./fixture.ts";

/** The Given of AC-ACCT-01: `ada` switched her admin language to Nederlands. */
async function adaInDutch(page: Page, request: APIRequestContext): Promise<void> {
  await actAs(request, "ada", "account_update", { admin_language: "nl" });
  await loginAs(page, "ada");
}

function row(page: Page, title: string) {
  return page
    .getByRole("table")
    .getByRole("rowgroup")
    .nth(1)
    .getByRole("row")
    .filter({ has: page.getByRole("link", { name: title, exact: true }) });
}

test("AC-I18N-02 the News panel in Dutch", async ({ page }) => {
  await loginAs(page, "tess");
  await page.goto("/admin/sites/demo-nl/panels/news");
  await expect(page.getByRole("heading", { level: 1, name: "Nieuws" })).toBeVisible();

  const headers = page.getByRole("columnheader");
  await expect(headers.nth(1)).toHaveText("Titel");
  await expect(headers.nth(2)).toHaveText("Status");
  await expect(headers.nth(3)).toHaveText("Publicatiedatum");
  await expect(headers.nth(4)).toHaveText("Categorie");
  const hello = row(page, "Hallo Oxleaf");
  await expect(hello).toContainText("Gepubliceerd");
  await expect(hello).toContainText("21 nov 2026, 09:30");
  await expect(page.getByText("1–20 van 25")).toBeVisible();
});

test("AC-I18N-03 the edit screen of a Dutch translator is Dutch", async ({ page }) => {
  await loginAs(page, "tess");
  await page.goto(`/admin/sites/demo-nl/leaves/${ids["leaf.about"]}`);
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Over ons");

  await expect(page.getByRole("button", { name: "Opslaan", exact: true })).toBeVisible();
  await expect(page.getByRole("button", { name: "Voorbeeld", exact: true })).toBeVisible();
  await expect(statusBadge(page, "Gewijzigd")).toBeVisible();
  const blocks = page.getByRole("group", { name: "Blokken", exact: true });
  await expect(blocks.getByRole("button", { name: "Alles inklappen" }).first()).toBeVisible();
  await expect(blocks.getByRole("button", { name: "Blok toevoegen" }).last()).toBeVisible();
});

test("AC-I18N-07 English content in the Dutch admin uses Dutch statuses and dates", async ({
  page,
  request,
}) => {
  await adaInDutch(page, request);
  await page.goto("/admin/sites/demo-en/panels/news");
  await expect(page.getByRole("heading", { level: 1, name: "Nieuws" })).toBeVisible();

  const hello = row(page, "Hello Oxleaf");
  await expect(hello).toContainText("Gewijzigd");
  await expect(hello).toContainText("21 nov 2026, 09:30");
});

test("AC-I18N-09 add buttons interpolate the type without grammatical gender", async ({
  page,
  request,
}) => {
  await adaInDutch(page, request);
  await page.goto("/admin/sites/demo-en/panels/news");
  await expect(page.getByRole("heading", { level: 1, name: "Nieuws" })).toBeVisible();
  const add = page.getByRole("button", { name: "Artikel toevoegen" });
  await expect(add).toBeVisible();
  await expect(page.getByRole("button", { name: /^Nieuw/ })).toHaveCount(0);

  await add.click();
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Artikel toevoegen");

  await page.goto("/admin/sites/demo-en/panels/categories");
  await expect(page.getByRole("heading", { level: 1, name: "Categorieën" })).toBeVisible();
  await expect(page.getByRole("button", { name: "Categorie toevoegen" })).toBeVisible();
  await expect(page.getByRole("button", { name: /^Nieuw/ })).toHaveCount(0);

  await page.goto("/admin/sites/demo-en/panels/pages");
  await expect(page.getByRole("heading", { level: 1, name: "Pagina's" })).toBeVisible();
  await expect(page.getByRole("button", { name: "Pagina toevoegen" })).toBeVisible();
  await expect(page.getByRole("button", { name: /^Nieuw/ })).toHaveCount(0);
});

test("AC-I18N-04 the error summary and field messages are Dutch for a Dutch user", async ({
  page,
}) => {
  await loginAs(page, "tess");
  await page.goto(`/admin/sites/demo-nl/leaves/${ids["leaf.helloOxleaf"]}`);
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Hallo Oxleaf");
  const summary = page.getByRole("textbox", { name: "Samenvatting" });

  await summary.fill("a".repeat(301));
  await page.getByRole("button", { name: "Opslaan", exact: true }).click();

  await expect(
    page.getByRole("heading", { level: 2, name: "1 probleem op te lossen" }),
  ).toBeVisible();
  await expect(summary).toHaveAccessibleDescription(/Gebruik maximaal 300 tekens\./);
});

test("AC-I18N-08 a field without a label shows its humanized handle in Dutch too", async ({
  page,
}) => {
  await loginAs(page, "tess");
  await page.goto(`/admin/sites/demo-nl/leaves/${ids["leaf.settings"]}`);

  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Instellingen");
  await expect(page.getByRole("textbox", { name: "Site name" })).toBeVisible();
});

test("AC-I18N-05 the status card of a Dutch draft is Dutch", async ({ page }) => {
  await loginAs(page, "tess");
  await page.goto(`/admin/sites/demo-nl/leaves/${ids["leaf.spring"]}`);
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Lenteactie");

  await expect(statusBadge(page, "Concept")).toBeVisible();
  await expect(page.getByRole("complementary", { name: "Details" })).toContainText(
    "Niet gepubliceerd op Nederlands",
  );
});

test("AC-I18N-01 a Dutch user signs in to a Dutch admin", async ({ page }) => {
  await page.goto("/admin/login");
  await page.getByLabel("Email").fill("tess@oxleaf.test");
  await page.getByLabel("Password").fill(FIXTURE_PASSWORD);
  await page.getByLabel("Password").press("Enter");
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Pagina's");

  await expect(page.locator("html")).toHaveAttribute("lang", "nl");
  const search = page.getByRole("banner").getByRole("button", { name: /^Zoeken/ });
  await expect(search).toBeVisible();
  await expect(search).toContainText("Zoeken");
  const nav = page.getByRole("navigation", { name: "Hoofdnavigatie" });
  for (const name of [
    "Pagina's",
    "Nieuws",
    "Categorieën",
    "Hoofdmenu",
    "Instellingen",
    "Bestanden",
    "Agenttokens",
  ]) {
    await expect(nav.getByRole("link", { name, exact: true })).toBeVisible();
  }
  for (const name of ["Bibliotheek", "Beheer"]) {
    await expect(nav.getByRole("heading", { name, exact: true })).toBeVisible();
  }
  for (const name of ["Doorverwijzingen", "Prullenbak", "Gebruikers", "Auditlog"]) {
    await expect(nav.getByRole("link", { name, exact: true })).toHaveCount(0);
  }

  await page.getByRole("button", { name: "Gebruikersmenu, Tess Translator" }).click();
  const items = page.getByRole("menu").getByRole("menuitem");
  await expect(items).toHaveText(["Accountinstellingen", "Sneltoetsen", "Uitloggen"]);

  // The header button opens the palette.
  await page.keyboard.press("Escape");
  await search.click();
  await expect(page.getByRole("dialog", { name: "Zoeken", exact: true })).toBeVisible();
});
