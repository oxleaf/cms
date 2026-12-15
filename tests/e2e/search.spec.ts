import type { Locator, Page } from "./fixture.ts";
import { expect, ids, loginAs, setFault, test } from "./fixture.ts";

const HELLO = `/admin/sites/demo-en/leaves/${ids["leaf.helloOxleaf"]}`;
const ABOUT = `/admin/sites/demo-en/leaves/${ids["leaf.about"]}`;
const SERVICES = `/admin/sites/demo-en/leaves/${ids["leaf.services"]}`;

/** The command palette, by its English or Dutch name. */
function palette(page: Page, name = "Search"): Locator {
  return page.getByRole("dialog", { name, exact: true });
}

function combobox(page: Page, label = "Search content, assets and actions"): Locator {
  return page.getByRole("combobox", { name: label, exact: true });
}

function listbox(page: Page): Locator {
  return page.getByRole("listbox");
}

/** A group of the palette's listbox, by its name. */
function group(page: Page, name: string): Locator {
  return listbox(page).getByRole("group", { name, exact: true });
}

async function open(page: Page, url: string, heading: string): Promise<void> {
  await page.goto(url);
  await expect(page.getByRole("heading", { level: 1 })).toHaveText(heading);
}

/** Opens the palette with Mod+K. */
async function openPalette(page: Page, name = "Search"): Promise<void> {
  await page.keyboard.press("ControlOrMeta+K");
  await expect(palette(page, name)).toBeVisible();
}

/**
 * Types a query and waits until the palette's search for it has answered successfully: the
 * listbox is no longer busy and the palette shows no alert. A failed search ends the busy state
 * too, with the alert "Search is unavailable. Try again.", and lists no content, so a check that
 * an option is absent would otherwise also pass on a search that failed. `name` and `label` are
 * the palette's and the combobox's names, English by default.
 */
async function search(page: Page, query: string, name?: string, label?: string): Promise<void> {
  await combobox(page, label).fill(query);
  await expect(listbox(page)).not.toHaveAttribute("aria-busy", "true");
  await expect(palette(page, name).getByRole("alert")).toHaveCount(0);
}

/** Moves the active option with ArrowDown until `option` is the active one. */
async function arrowTo(page: Page, option: Locator): Promise<void> {
  await expect(option).toBeVisible();
  for (let step = 0; step < 30; step += 1) {
    if ((await option.getAttribute("aria-selected")) === "true") return;
    await page.keyboard.press("ArrowDown");
  }
  await expect(option).toHaveAttribute("aria-selected", "true");
}

test("AC-SEARCH-01 Mod+K opens the palette from inside a field", async ({ page }) => {
  await loginAs(page, "ada");
  await open(page, HELLO, "Hello Oxleaf");
  await page.getByRole("textbox", { name: "Title" }).focus();

  await page.keyboard.press("ControlOrMeta+K");

  await expect(palette(page)).toBeVisible();
  await expect(combobox(page)).toBeFocused();
  // The key went to the palette, not into the field (which the modal hides from the tree).
  await expect(page.getByRole("textbox", { name: "Title", includeHidden: true })).toHaveValue(
    "Hello Oxleaf",
  );
});

test("AC-SEARCH-02 typing lists the matching leaf with its type, path, status and site", async ({
  page,
}) => {
  await loginAs(page, "ada");
  await open(page, "/admin/sites/demo-en/panels/news", "News");
  await openPalette(page);

  await combobox(page).fill("hello");

  const first = group(page, "Content").getByRole("option").first();
  await expect(first).toContainText("Hello Oxleaf", { timeout: 500 });
  await expect(first).toContainText("Article");
  await expect(first).toContainText("/news/hello-oxleaf");
  await expect(first).toContainText("Changed");
  await expect(first).toContainText("English");
});

test("AC-SEARCH-03 Enter opens the active leaf and closes the palette", async ({ page }) => {
  await loginAs(page, "ada");
  await open(page, "/admin/sites/demo-en/panels/news", "News");
  await openPalette(page);
  await combobox(page).fill("hello");
  const first = group(page, "Content").getByRole("option").first();
  await expect(first).toContainText("Hello Oxleaf");
  await expect(first).toHaveAttribute("aria-selected", "true");

  await page.keyboard.press("Enter");

  await expect(palette(page)).toHaveCount(0);
  await expect(page).toHaveURL(new RegExp(`${HELLO}$`));
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Hello Oxleaf");
});

test("AC-SEARCH-04 a draft is found with its status Draft", async ({ page }) => {
  await loginAs(page, "ada");
  await open(page, "/admin/sites/demo-en/panels/news", "News");
  await openPalette(page);

  await combobox(page).fill("release");

  const option = group(page, "Content")
    .getByRole("option")
    .filter({ hasText: "Release notes 0.1" });
  await expect(option).toHaveCount(1);
  await expect(option).toContainText("Draft");
});

test("AC-SEARCH-05 an asset is found by its file name and opens its detail", async ({ page }) => {
  await loginAs(page, "ada");
  await open(page, "/admin/sites/demo-en/panels/news", "News");
  await openPalette(page);

  await search(page, "mountains");
  const option = group(page, "Assets")
    .getByRole("option")
    .filter({ hasText: "hero-mountains.jpg" });
  await expect(option).toHaveCount(1);
  await expect(option).toContainText("images");

  await arrowTo(page, option);
  await page.keyboard.press("Enter");
  await expect(page).toHaveURL(new RegExp(`/admin/assets/${ids["asset.heroMountains"] ?? ""}$`));
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("hero-mountains.jpg");
});

test("AC-SEARCH-06 an action adds an article under the list panel's parent", async ({ page }) => {
  await loginAs(page, "ada");
  await open(page, "/admin/sites/demo-en/panels/pages", "Pages");
  await openPalette(page);

  await search(page, "add art");
  const option = group(page, "Actions").getByRole("option", { name: "Add article", exact: true });
  await expect(option).toBeVisible();

  await arrowTo(page, option);
  await page.keyboard.press("Enter");
  await expect(page).toHaveURL(
    new RegExp(`/admin/sites/demo-en/leaves/new\\?type=article&parent=${ids["leaf.news"] ?? ""}$`),
  );
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Add article");
});

test("AC-SEARCH-07 the scope All my sites adds the other sites' leaves", async ({ page }) => {
  await loginAs(page, "ada");
  await open(page, "/admin/sites/demo-en/panels/pages", "Pages");
  await openPalette(page);
  await expect(page.getByRole("radio", { name: "This site", exact: true })).toBeChecked();

  await search(page, "brand");
  // The search answered: the action of the other site matches "brand".
  await expect(
    group(page, "Actions").getByRole("option", { name: "Switch to Brand B", exact: true }),
  ).toBeVisible();
  await expect(listbox(page).getByRole("option").filter({ hasText: "About Brand B" })).toHaveCount(
    0,
  );

  await page.getByRole("radio", { name: "All my sites", exact: true }).click();
  await expect(listbox(page)).not.toHaveAttribute("aria-busy", "true");
  const option = group(page, "Content").getByRole("option").filter({ hasText: "About Brand B" });
  await expect(option).toHaveCount(1);
  await expect(option).toContainText("Brand B");
});

test("AC-SEARCH-08 a user never finds a site she may not access", async ({ page }) => {
  await loginAs(page, "tess");
  await open(page, "/admin/sites/demo-nl/panels/news", "Nieuws");
  await openPalette(page, "Zoeken");
  const actions = group(page, "Acties");
  // The switch actions are there for the sites she may access.
  await expect(
    actions.getByRole("option", { name: "Wissel naar English", exact: true }),
  ).toBeVisible();

  await page.getByRole("radio", { name: "Al mijn sites", exact: true }).click();
  await search(page, "brand", "Zoeken", "Zoek content, bestanden en acties");

  // The search answered, and found nothing on her sites.
  await expect(page.getByText("Geen resultaten voor “brand”", { exact: true })).toBeVisible();
  await expect(listbox(page).getByRole("option").filter({ hasText: "Brand B" })).toHaveCount(0);
  await expect(
    listbox(page).getByRole("option", { name: "Wissel naar Brand B", exact: true }),
  ).toHaveCount(0);
});

test("AC-SEARCH-09 an editor finds no way to the users or the audit log", async ({ page }) => {
  // Ada, who manages users, is offered both screens.
  await loginAs(page, "ada");
  await open(page, "/admin/sites/demo-en/panels/pages", "Pages");
  await openPalette(page);
  await search(page, "users");
  await expect(
    group(page, "Panels").getByRole("option", { name: "Users", exact: true }),
  ).toBeVisible();
  await search(page, "audit");
  await expect(
    group(page, "Panels").getByRole("option", { name: "Audit log", exact: true }),
  ).toBeVisible();

  await loginAs(page, "eddie");
  await open(page, "/admin/sites/demo-en/panels/pages", "Pages");
  await openPalette(page);
  for (const query of ["users", "audit"]) {
    await search(page, query);
    for (const name of ["Panels", "Actions"]) {
      await expect(
        group(page, name)
          .getByRole("option")
          .filter({ hasText: /^(Users|Audit log)$/ }),
      ).toHaveCount(0);
    }
    await expect(listbox(page).getByRole("option", { name: "Users", exact: true })).toHaveCount(0);
    await expect(listbox(page).getByRole("option", { name: "Audit log", exact: true })).toHaveCount(
      0,
    );
  }
});

test("AC-SEARCH-10 a query without results says so", async ({ page }) => {
  await loginAs(page, "ada");
  await open(page, "/admin/sites/demo-en/panels/pages", "Pages");
  await openPalette(page);

  await combobox(page).fill("zzzz");

  await expect(page.getByText("No results for “zzzz”", { exact: true })).toBeVisible();
  await expect(listbox(page).getByRole("option")).toHaveCount(0);
});

test("AC-SEARCH-11 the empty palette lists the recently opened leaves, newest first", async ({
  page,
}) => {
  await loginAs(page, "ada");
  await open(page, ABOUT, "About us");
  await open(page, SERVICES, "Services");

  await openPalette(page);

  const recent = group(page, "Recent").getByRole("option");
  await expect(recent.nth(0)).toContainText("Services");
  await expect(recent.nth(1)).toContainText("About us");
});

test("AC-SEARCH-12 Escape closes the palette and returns focus to the Search button", async ({
  page,
}) => {
  await loginAs(page, "ada");
  await open(page, "/admin/sites/demo-en/panels/pages", "Pages");
  const button = page.getByRole("banner").getByRole("button", { name: /^Search/ });
  await button.click();
  await expect(palette(page)).toBeVisible();
  await expect(combobox(page)).toBeFocused();

  await page.keyboard.press("Escape");

  await expect(palette(page)).toHaveCount(0);
  await expect(button).toBeFocused();
});

test("AC-SEARCH-13 Mod+Enter opens the active leaf in a new page", async ({ page }) => {
  await loginAs(page, "ada");
  await open(page, "/admin/sites/demo-en/panels/news", "News");
  await openPalette(page);
  await combobox(page).fill("hello");
  const first = group(page, "Content").getByRole("option").first();
  await expect(first).toContainText("Hello Oxleaf");
  await expect(first).toHaveAttribute("aria-selected", "true");

  const opened = page.context().waitForEvent("page");
  await page.keyboard.press("ControlOrMeta+Enter");
  const tab = await opened;

  await expect(tab).toHaveURL(new RegExp(`${HELLO}$`));
  await expect(page).toHaveURL(/\/admin\/sites\/demo-en\/panels\/news$/);
});

test("AC-SEARCH-14 a failed search says the search is unavailable", async ({ page, request }) => {
  await loginAs(page, "ada");
  await open(page, "/admin/sites/demo-en/panels/news", "News");
  await setFault(request, { target: "search", status: 500 });
  await openPalette(page);

  await combobox(page).fill("hello");

  await expect(page.getByText("Search is unavailable. Try again.", { exact: true })).toBeVisible();
  await expect(group(page, "Content").getByRole("option")).toHaveCount(0);
});

test("AC-SEARCH-15 a panel-limited editor finds only the leaves of her panels", async ({
  page,
}) => {
  await loginAs(page, "nora");
  await open(page, "/admin/sites/demo-en/panels/news", "News");
  await openPalette(page);
  await expect(page.getByRole("radio", { name: "This site", exact: true })).toBeChecked();

  await search(page, "about");
  await expect(listbox(page).getByRole("option").filter({ hasText: "About us" })).toHaveCount(0);

  await search(page, "hello");
  await expect(
    group(page, "Content").getByRole("option").filter({ hasText: "Hello Oxleaf" }),
  ).toHaveCount(1);
});

test("AC-I18N-06 the palette of a Dutch user is Dutch", async ({ page }) => {
  await loginAs(page, "tess");
  await open(page, "/admin/sites/demo-nl/panels/news", "Nieuws");
  await openPalette(page, "Zoeken");

  const input = combobox(page, "Zoek content, bestanden en acties");
  await expect(input).toBeFocused();
  await input.fill("hallo");

  const option = group(page, "Content").getByRole("option").filter({ hasText: "Hallo Oxleaf" });
  await expect(option).toHaveCount(1);
  await expect(option).toContainText("Artikel");
  await expect(option).toContainText("Gepubliceerd");
});
