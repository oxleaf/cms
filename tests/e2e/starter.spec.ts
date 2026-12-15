// The same demo content in the Vue and React starters.

import { expect, FIXTURE_PASSWORD, test } from "./fixture.ts";

/** The ten paths of the demo content on each site, with the leaf's title there. */
const PAGES: Record<"en" | "nl", Array<[path: string, title: string]>> = {
  en: [
    ["/", "Welcome to Oxleaf"],
    ["/about", "About"],
    ["/news", "News"],
    ["/categories", "Categories"],
    ["/categories/updates", "Updates"],
    ["/categories/guides", "Guides"],
    ["/news/hello-world", "Hello world"],
    ["/news/editing-content", "Editing content"],
    ["/news/going-live", "Going live"],
    ["/contact", "Contact"],
  ],
  nl: [
    ["/nl/", "Welkom bij Oxleaf"],
    ["/nl/over-ons", "Over ons"],
    ["/nl/nieuws", "Nieuws"],
    ["/nl/categorieen", "Categorieën"],
    ["/nl/categorieen/updates", "Updates"],
    ["/nl/categorieen/gidsen", "Gidsen"],
    ["/nl/nieuws/hallo-wereld", "Hallo wereld"],
    ["/nl/nieuws/inhoud-bewerken", "Inhoud bewerken"],
    ["/nl/nieuws/live-gaan", "Live gaan"],
    ["/nl/contact", "Contact"],
  ],
};

test("AC-STARTER-14 the home pages are rendered on the server", async ({ request, staticHtml }) => {
  for (const [path, title] of [
    ["/", "Welcome to Oxleaf"],
    ["/nl/", "Welkom bij Oxleaf"],
  ]) {
    const response = await request.get(path);

    expect(response.status(), path).toBe(200);
    const page = await staticHtml(await response.text());
    await expect(page.locator("h1"), path).toHaveText(title);
    const menu = page.locator('nav[aria-label="Main menu"]');
    await expect(menu, path).toHaveCount(1);
    await expect(menu.getByRole("link"), path).toHaveCount(4);
    await expect(page.locator("[data-oxleaf-block]"), path).toHaveCount(3);
  }
});

test("AC-STARTER-15 every page of the demo content renders in the browser", async ({ page }) => {
  const problems: string[] = [];
  page.on("console", (message) => {
    if (message.type() === "error")
      problems.push(`console error on ${page.url()}: ${message.text()}`);
  });
  page.on("pageerror", (error) => problems.push(`page error on ${page.url()}: ${error.message}`));
  page.on("requestfailed", (request) =>
    problems.push(`failed request ${request.url()}: ${request.failure()?.errorText ?? ""}`),
  );
  page.on("response", (response) => {
    if (response.status() >= 400) {
      problems.push(`request ${response.url()} answered ${response.status()}`);
    }
  });

  for (const [path, title] of [...PAGES.en, ...PAGES.nl]) {
    const response = await page.goto(path);

    expect(response?.status(), path).toBe(200);
    await expect(page.locator("h1"), path).toHaveCount(1);
    await expect(page.locator("h1"), path).toHaveText(title);
    await page.waitForLoadState("networkidle");
  }
  expect(problems).toEqual([]);
});

test("AC-STARTER-16 a category lists its articles, newest first", async ({ page }) => {
  // Keep the real page and visit, with the production policy for styles.
  await page.route("**/categories/guides", async (route) => {
    const response = await route.fetch();
    await route.fulfill({
      response,
      headers: { ...response.headers(), "content-security-policy": "style-src 'self'" },
    });
  });
  await page.goto("/categories/guides");
  await page.waitForLoadState("networkidle");

  const guides = page.getByRole("main").getByRole("link");
  await expect(guides).toHaveCount(2);
  await expect(guides).toHaveText([/Going live/, /Editing content/]);

  // Hold the article until Inertia displays its progress popover.
  const visit = Promise.withResolvers<void>();
  await page.route("**/news/going-live", async (route) => {
    await visit.promise;
    await route.continue();
  });
  try {
    await guides.first().click();
    await expect(page.locator("#nprogress")).toHaveCSS("border-top-width", "0px");
    await expect(page.locator("#nprogress .bar")).toHaveCSS("height", "2px");
    await expect(page.locator("style").filter({ hasText: "#nprogress" })).toHaveCount(0);
  } finally {
    visit.resolve();
  }

  await expect(page.locator("h1")).toHaveText("Going live");
  await expect(page.locator('[data-oxleaf-field="summary"]')).toHaveCount(1);
  await expect(page.locator('[data-oxleaf-field="body"]')).toHaveCount(1);

  await page.goto("/categories/updates");

  await expect(page.getByRole("main").getByRole("link")).toHaveCount(1);
});

test("AC-STARTER-17 the language switch and the not-found page", async ({ page }) => {
  await page.goto("/about");

  await page.getByRole("link", { name: "Nederlands" }).click();

  await expect(page).toHaveURL((url) => url.pathname === "/nl/over-ons");
  await expect(page.locator("h1")).toHaveText("Over ons");

  const response = await page.goto("/nl/nope");

  expect(response?.status()).toBe(404);
  await expect(page.locator("h1")).toHaveText("Pagina niet gevonden");
  await expect(page.getByRole("main").getByRole("link")).toHaveText("Terug naar de startpagina");
  await expect(page.locator('nav[aria-label="Main menu"]')).toHaveCount(1);
});

test("AC-STARTER-18 the administrator signs in and sees the starter kit's panels", async ({
  page,
}) => {
  await page.goto("/admin/login");
  await page.getByLabel("Email").fill("admin@oxleaf.test");
  await page.getByLabel("Password").fill(FIXTURE_PASSWORD);
  await page.getByLabel("Password").press("Enter");
  await expect(page).toHaveURL(/\/admin\/sites\//);

  await page.goto("/admin/sites/en/panels/pages");

  const tree = page.getByRole("tree", { name: "Pages" });
  await expect(
    tree.getByRole("treeitem", { name: "Welcome to Oxleaf", exact: true }),
  ).toBeVisible();
  const sidebar = page.getByRole("navigation", { name: "Main" });
  for (const name of ["Pages", "News", "Categories", "Main menu", "Settings"]) {
    await expect(sidebar.getByRole("link", { name, exact: true })).toBeVisible();
  }
});
