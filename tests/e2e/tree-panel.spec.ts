import type { Locator, Page } from "./fixture.ts";
import { expect, ids, loginAs, setFault, test } from "./fixture.ts";

const PAGES = "/admin/sites/demo-en/panels/pages";

function tree(page: Page, name = "Pages"): Locator {
  return page.getByRole("tree", { name });
}

function item(page: Page, name: string, treeName = "Pages"): Locator {
  return tree(page, treeName).getByRole("treeitem", { name, exact: true });
}

/** The tree items at one level, in order. */
function level(page: Page, n: number, treeName = "Pages"): Locator {
  return tree(page, treeName).locator(`[role="treeitem"][aria-level="${String(n)}"]`);
}

async function expectNames(items: Locator, names: readonly string[]): Promise<void> {
  await expect(items).toHaveCount(names.length);
  for (const [index, name] of names.entries()) {
    await expect(items.nth(index)).toHaveAccessibleName(name);
  }
}

async function openPages(page: Page, path = PAGES, treeName = "Pages"): Promise<void> {
  await page.goto(path);
  await expect(level(page, 2, treeName).first()).toBeVisible();
}

/** The names of the menu items of the open menu. */
async function menuItems(page: Page): Promise<string[]> {
  const menu = page.getByRole("menu");
  await expect(menu).toBeVisible();
  return (await menu.getByRole("menuitem").allTextContents()).map((text) => text.trim());
}

test("AC-TREE-01 the Pages tree shows Home expanded with its seven children", async ({ page }) => {
  await loginAs(page, "ada");
  await openPages(page);

  await expect(level(page, 1)).toHaveCount(1);
  await expect(level(page, 1)).toHaveAccessibleName(/^Home/);
  await expect(level(page, 1)).toHaveAttribute("aria-expanded", "true");
  await expectNames(level(page, 2), [
    "About us",
    "Services",
    "Contact",
    "Spring campaign",
    "Long page",
    "News",
    "Categories",
  ]);
});

test("AC-TREE-02 a collapsed parent and a branch of a list panel", async ({ page }) => {
  await loginAs(page, "ada");
  await openPages(page);

  await expect(item(page, "About us")).toHaveAttribute("aria-expanded", "false");
  const news = item(page, "News");
  await expect(news).not.toHaveAttribute("aria-expanded");
  await expect(news.getByRole("link", { name: "Open in News" })).toHaveAttribute(
    "href",
    "/admin/sites/demo-en/panels/news",
  );
});

test("AC-TREE-03 ArrowRight expands and enters, ArrowLeft returns to the parent", async ({
  page,
}) => {
  await loginAs(page, "ada");
  await openPages(page);

  const about = item(page, "About us");
  await about.focus();
  await page.keyboard.press("ArrowRight");
  await expect(about).toHaveAttribute("aria-expanded", "true");
  const team = item(page, "Team");
  await expect(team).toBeVisible();
  await expect(team).toHaveAttribute("aria-level", "3");

  await page.keyboard.press("ArrowRight");
  await expect(team).toBeFocused();
  await page.keyboard.press("ArrowLeft");
  await expect(about).toBeFocused();
});

test("AC-TREE-04 the expand state survives a reload", async ({ page }) => {
  await loginAs(page, "ada");
  await openPages(page);
  await item(page, "About us").focus();
  await page.keyboard.press("ArrowRight");
  await expect(item(page, "Team")).toBeVisible();

  await page.reload();

  await expect(item(page, "About us")).toHaveAttribute("aria-expanded", "true");
  await expect(item(page, "Team")).toBeVisible();
});

test("AC-TREE-05 Enter opens the focused item's edit screen", async ({ page }) => {
  await loginAs(page, "ada");
  await openPages(page);

  await item(page, "Services").focus();
  await page.keyboard.press("Enter");

  await expect(page).toHaveURL(new RegExp(`/admin/sites/demo-en/leaves/${ids["leaf.services"]}$`));
});

/**
 * The row of the item named `title` shows its status as text on screen, and the item, named by the
 * title alone, has the type and status as its description. The two are checked apart, so a visually
 * hidden copy (1 px, clipped) of the status cannot stand in for the visible one.
 */
async function expectStatus(page: Page, title: string, status: string): Promise<void> {
  const row = item(page, title);
  const shown = row.getByText(status, { exact: true });
  await expect(shown).toBeVisible();
  expect((await shown.boundingBox())?.width ?? 0, `${title}: ${status}`).toBeGreaterThan(1);
  await expect(row).toHaveAccessibleName(title);
  await expect(row).toHaveAccessibleDescription(`Page ${status}`);
}

test("AC-TREE-06 rows show the status per site and the title of the current site", async ({
  page,
}) => {
  await loginAs(page, "ada");
  await openPages(page);
  await expectStatus(page, "Contact", "Draft");
  await expectStatus(page, "Spring campaign", "Scheduled");
  await expectStatus(page, "Services", "Changed");

  await openPages(page, "/admin/sites/demo-nl/panels/pages");
  await expect(level(page, 2).first()).toHaveAccessibleName("Over ons");
  await expectStatus(page, "Over ons", "Changed");
  await expectStatus(page, "Long page", "Disabled");
});

test("AC-TREE-07 Move up reorders siblings and the order is kept", async ({ page }) => {
  await loginAs(page, "paula");
  await openPages(page);

  await item(page, "Contact").focus();
  await page.keyboard.press("Shift+F10");
  await page.getByRole("menuitem", { name: "Move up" }).click();

  await expect(page.getByRole("status").filter({ hasText: "Order saved." })).toBeVisible();
  const order = [
    "About us",
    "Contact",
    "Services",
    "Spring campaign",
    "Long page",
    "News",
    "Categories",
  ];
  await expectNames(level(page, 2), order);
  await page.reload();
  await expectNames(level(page, 2), order);
});

test("AC-TREE-08 searching the tree shows the matches with their ancestors", async ({ page }) => {
  await loginAs(page, "ada");
  await openPages(page);

  await page.getByRole("searchbox", { name: "Search Pages" }).fill("team");

  await expect(page.getByText("1 match", { exact: true })).toBeVisible();
  await expectNames(tree(page).getByRole("treeitem"), ["Home", "About us", "Team"]);
});

test("AC-TREE-09 Add child lists the allowed types and opens the create screen", async ({
  page,
}) => {
  await loginAs(page, "ada");
  await openPages(page);

  await page.getByRole("button", { name: "Actions for About us" }).click();
  await page.getByRole("menuitem", { name: "Add child…" }).click();
  const submenu = page
    .getByRole("menu")
    .filter({ has: page.getByRole("menuitem", { name: "Article" }) });
  await expect(submenu.getByRole("menuitem")).toHaveText(["Page", "Article", "Category"]);
  await submenu.getByRole("menuitem", { name: "Page", exact: true }).click();

  await expect(page).toHaveURL(/\/admin\/sites\/demo-en\/leaves\/new\?/);
  const url = new URL(page.url());
  expect(url.searchParams.get("type")).toBe("page");
  expect(url.searchParams.get("parent")).toBe(ids["leaf.about"]);
});

test("AC-TREE-10 an editor's actions menu has no move or delete", async ({ page }) => {
  await loginAs(page, "eddie");
  await openPages(page);

  await page.getByRole("button", { name: "Actions for Services" }).click();

  const items = await menuItems(page);
  expect(items).toContain("Open");
  expect(items).toContain("Add child…");
  for (const absent of ["Move…", "Move up", "Move down", "Delete"])
    expect(items).not.toContain(absent);
});

test("AC-TREE-11 a translator's actions menu only opens the item", async ({ page }) => {
  await loginAs(page, "tess");
  await openPages(page, "/admin/sites/demo-nl/panels/pages", "Pagina's");

  await page.getByRole("button", { name: "Acties voor Diensten" }).click();

  expect(await menuItems(page)).toEqual(["Openen"]);
});

test("AC-TREE-12 an item loading its children is busy until they appear", async ({
  page,
  request,
}) => {
  await loginAs(page, "ada");
  await openPages(page);
  await setFault(request, { target: "tree.children", delayMs: 1000 });

  const about = item(page, "About us");
  await about.focus();
  await page.keyboard.press("ArrowRight");

  await expect(about).toHaveAttribute("aria-busy", "true");
  await expect(item(page, "Team")).toBeVisible({ timeout: 3000 });
  await expect(about).not.toHaveAttribute("aria-busy");
});

test("AC-TREE-13 deleting the last children shows the empty subtree", async ({ page }) => {
  await loginAs(page, "bob");
  await openPages(page, "/admin/sites/brand-b-en/panels/pages");

  for (const title of ["About Brand B", "News"]) {
    await page.getByRole("button", { name: `Actions for ${title}` }).click();
    await page.getByRole("menuitem", { name: "Delete" }).click();
    await page.getByRole("alertdialog").getByRole("button", { name: "Move to trash" }).click();
    await expect(item(page, title)).toHaveCount(0);
  }

  await expectNames(tree(page).getByRole("treeitem"), ["Brand B home"]);
  await expect(page.getByText("No pages yet")).toBeVisible();
  await expect(page.getByRole("button", { name: "Add page" })).toBeVisible();
});

test("AC-TREE-14 End and Home move focus with one item in the tab order", async ({ page }) => {
  await loginAs(page, "ada");
  await openPages(page);
  const tabbable = tree(page).locator('[role="treeitem"][tabindex="0"]');

  await item(page, "About us").focus();
  await page.keyboard.press("End");
  await expect(item(page, "Categories")).toBeFocused();
  await expect(tabbable).toHaveCount(1);

  await page.keyboard.press("Home");
  await expect(item(page, "Home")).toBeFocused();
  await expect(tabbable).toHaveCount(1);
});
