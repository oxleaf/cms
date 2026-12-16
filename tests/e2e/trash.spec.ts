import type { APIRequestContext, Locator, Page } from "./fixture.ts";
import {
  actions,
  agent,
  expect,
  FIXTURE_NOW,
  ids,
  loginAs,
  runScheduler,
  setAppClock,
  statusBadge as badge,
  test,
} from "./fixture.ts";

const TRASH = "/admin/trash";
const PAGES = "/admin/sites/demo-en/panels/pages";
const leafUrl = (name: string, site = "demo-en") =>
  `/admin/sites/${site}/leaves/${ids[name] ?? ""}`;

const HEADERS = ["Item", "Type", "Site group", "Deleted by", "Deleted at", "Purged in"] as const;

function heading(page: Page): Locator {
  return page.getByRole("heading", { level: 1 });
}

function toast(page: Page, text: string): Locator {
  return page.getByRole("region", { name: "Notifications" }).getByText(text, { exact: true });
}

function table(page: Page): Locator {
  return page.getByRole("main").getByRole("table");
}

function bodyRows(page: Page): Locator {
  return table(page).getByRole("rowgroup").nth(1).getByRole("row");
}

/** The texts of the six data cells of a body row. */
async function rowCells(row: Locator): Promise<string[]> {
  const cells = (await row.getByRole("cell").allTextContents()).map((cell) => cell.trim());
  return cells.slice(0, HEADERS.length);
}

/** The body row whose item cell starts with `item`. */
function rowOf(page: Page, item: string): Locator {
  return bodyRows(page).filter({
    has: page.getByRole("button", { name: `Restore ${item}`, exact: true, includeHidden: true }),
  });
}

async function openTrash(page: Page): Promise<void> {
  await page.goto(TRASH);
  await expect(heading(page)).toHaveText("Trash");
}

async function openLeaf(page: Page, url: string, title: string): Promise<void> {
  await page.goto(url);
  await expect(heading(page)).toHaveText(title);
}

/** The status code of a site path; redirects are not followed. */
async function siteStatus(request: APIRequestContext, path: string): Promise<number> {
  return (await request.get(path, { maxRedirects: 0 })).status();
}

function tree(page: Page, name = "Pages"): Locator {
  return page.getByRole("tree", { name });
}

function treeItem(page: Page, name: string, treeName = "Pages"): Locator {
  return tree(page, treeName).getByRole("treeitem", { name, exact: true });
}

function level(page: Page, n: number, treeName = "Pages"): Locator {
  return tree(page, treeName).locator(`[role="treeitem"][aria-level="${String(n)}"]`);
}

async function openPages(page: Page, path = PAGES, treeName = "Pages"): Promise<void> {
  await page.goto(path);
  await expect(level(page, 2, treeName).first()).toBeVisible();
}

/** "More actions" › "Delete" on an edit screen. */
async function deleteFromEditScreen(page: Page): Promise<void> {
  await page.getByRole("button", { name: "More actions" }).click();
  await page.getByRole("menuitem", { name: "Delete" }).click();
}

/** The page "Child" under Long page: Pages tree › "Actions for Long page" › "Add child…". */
async function createChildOfLongPage(page: Page): Promise<void> {
  await openPages(page);
  await page.getByRole("button", { name: "Actions for Long page" }).click();
  await page.getByRole("menuitem", { name: "Add child…" }).click();
  const submenu = page
    .getByRole("menu")
    .filter({ has: page.getByRole("menuitem", { name: "Article" }) });
  await submenu.getByRole("menuitem", { name: "Page", exact: true }).click();
  await expect(page).toHaveURL(/\/admin\/sites\/demo-en\/leaves\/new\?/);
  await page.getByRole("textbox", { name: "Title" }).fill("Child");
  await page.getByRole("button", { name: "Save", exact: true }).click();
  await expect(page).toHaveURL(/\/admin\/sites\/demo-en\/leaves\/[0-9a-f-]{36}$/);
  await expect(heading(page)).toHaveText("Child");
}

/** Moves Long page to the trash from its edit screen, confirming its one child item. */
async function trashLongPage(page: Page, withChild: boolean): Promise<void> {
  await openLeaf(page, leafUrl("leaf.longPage"), "Long page");
  await deleteFromEditScreen(page);
  const dialog = page.getByRole("alertdialog", { name: "Move Long page to the trash?" });
  if (withChild) {
    await dialog
      .getByRole("checkbox", { name: "I understand that 1 child item is moved to the trash too." })
      .check();
  } else {
    await expect(dialog.getByRole("checkbox")).toHaveCount(0);
  }
  await dialog.getByRole("button", { name: "Move to trash" }).click();
  await expect(toast(page, "Long page moved to the trash")).toBeVisible();
}

test("AC-TRASH-01 the trash lists the two seeded items newest first", async ({ page }) => {
  await page.clock.setFixedTime(FIXTURE_NOW);
  await loginAs(page, "ada");
  await openTrash(page);

  await expect(
    page.getByText("Items in the trash are removed permanently 30 days after they were deleted.", {
      exact: true,
    }),
  ).toBeVisible();
  await expect(page.getByRole("button", { name: "Empty trash" })).toBeVisible();
  const headers = table(page).getByRole("columnheader");
  await expect(headers).toHaveCount(7);
  expect((await headers.allTextContents()).map((h) => h.trim())).toEqual([...HEADERS, "Actions"]);
  const last = headers.last();
  await expect(last).toHaveAccessibleName("Actions");
  // The header cell stays in the table's layout; only its text is visually hidden.
  const box = await last.locator("span").first().boundingBox();
  expect(box === null || (box.width <= 1 && box.height <= 1)).toBe(true);

  await expect(bodyRows(page)).toHaveCount(2);
  expect(await rowCells(bodyRows(page).nth(0))).toEqual([
    "old-banner.jpg",
    "Asset",
    "All site groups",
    "Ada Admin",
    "20 Nov 2026, 11:00",
    "18 days",
  ]);
  expect(await rowCells(bodyRows(page).nth(1))).toEqual([
    "Old promo",
    "Article",
    "Oxleaf Demo",
    "Paula Publisher",
    "12 Nov 2026, 11:00",
    "10 days",
  ]);
});

/** AC-TRASH-02's steps: Paula moves Services to the trash from its edit screen. */
async function trashServices(page: Page): Promise<void> {
  await openLeaf(page, leafUrl("leaf.services"), "Services");
  await deleteFromEditScreen(page);
  const dialog = page.getByRole("alertdialog", { name: "Move Services to the trash?" });
  await expect(dialog).toContainText(
    "This moves Services to the trash on all sites in Oxleaf Demo. You can restore it for 30 days.",
  );
  await expect(dialog.getByRole("button", { name: "Cancel" })).toBeFocused();
  await dialog.getByRole("button", { name: "Move to trash" }).click();
  await expect(page).toHaveURL(/\/admin\/sites\/demo-en\/panels\/pages$/);
  await expect(toast(page, "Services moved to the trash")).toBeVisible();
}

test("AC-TRASH-02 a deleted page leaves the site and the tree and lands in the trash", async ({
  page,
  request,
}) => {
  await page.clock.setFixedTime(FIXTURE_NOW);
  await loginAs(page, "paula");
  await trashServices(page);

  await expect(level(page, 2).first()).toBeVisible();
  await expect(treeItem(page, "Services")).toHaveCount(0);
  expect(await siteStatus(request, "/services")).toBe(404);
  expect(await siteStatus(request, "/nl/diensten")).toBe(404);
  const response = await page.goto(leafUrl("leaf.services"));
  expect(response?.status()).toBe(404);
  await expect(heading(page)).toHaveText("Page not found");

  await openTrash(page);
  expect(await rowCells(bodyRows(page).first())).toEqual([
    "Services",
    "Page",
    "Oxleaf Demo",
    "Paula Publisher",
    "1 Dec 2026, 13:00",
    "30 days",
  ]);
});

test("AC-TRASH-03 restoring a page brings back its sites, state and history", async ({
  page,
  request,
  staticHtml,
}) => {
  await page.clock.setFixedTime(FIXTURE_NOW);
  await loginAs(page, "paula");
  await trashServices(page);

  await openTrash(page);
  await page.getByRole("button", { name: "Restore Services" }).click();
  await expect(toast(page, "Services restored")).toBeVisible();
  await expect(rowOf(page, "Services")).toHaveCount(0);

  const live = await request.get("/services");
  expect(live.status()).toBe(200);
  const site = await staticHtml(await live.text());
  await expect(site.getByRole("heading", { level: 1 })).toHaveText("Services");
  await expect(site.getByText("We build websites.")).toBeVisible();
  expect(await siteStatus(request, "/nl/diensten")).toBe(200);

  await openPages(page);
  const names = await level(page, 2).evaluateAll((items) =>
    items.map((element) => {
      const id = element.getAttribute("aria-labelledby") ?? "";
      return document.getElementById(id)?.textContent ?? "";
    }),
  );
  expect(names.slice(0, 3)).toEqual(["About us", "Services", "Contact"]);
  await expect(treeItem(page, "Services")).toContainText("Changed");

  await openPages(page, "/admin/sites/demo-nl/panels/pages");
  await expect(treeItem(page, "Diensten")).toContainText("Published");

  await page.goto(`${leafUrl("leaf.services")}/revisions`);
  await expect(heading(page)).toHaveText("History of Services");
  await expect(page.getByRole("list", { name: "Revisions" }).getByRole("listitem")).toHaveCount(3);
});

test("AC-TRASH-04 a restored article answers again and its missing image blocks publishing", async ({
  page,
  request,
}) => {
  await loginAs(page, "ada");
  await openTrash(page);

  await page.getByRole("button", { name: "Restore Old promo" }).click();
  await expect(toast(page, "Old promo restored")).toBeVisible();
  expect(await siteStatus(request, "/news/old-promo")).toBe(200);

  await openLeaf(page, leafUrl("leaf.oldPromo"), "Old promo");
  await expect(badge(page, "Published")).toBeVisible();
  const hero = page.getByRole("group", { name: "Hero image" });
  await expect(hero.getByText("Missing item")).toBeVisible();
  await expect(hero.getByText("old-banner.jpg")).toHaveCount(0);

  await page.getByRole("textbox", { name: "Summary" }).fill("Back again.");
  await page.keyboard.press("ControlOrMeta+s");
  await expect(toast(page, "Changes saved")).toBeVisible();
  await expect(badge(page, "Changed")).toBeVisible();

  await page.getByRole("button", { name: "Publish", exact: true }).click();
  await expect(
    page.getByRole("heading", { level: 2, name: "Fix 1 problem before publishing" }),
  ).toBeVisible();
  await expect(
    page.getByRole("link", { name: "Hero image: Remove the missing item or choose another." }),
  ).toBeVisible();
  await expect(badge(page, "Changed")).toBeVisible();
  await expect(toast(page, "Published on English")).toHaveCount(0);

  await hero.getByRole("button", { name: "Remove" }).click();
  await page.getByRole("button", { name: "Save and publish" }).click();
  await expect(toast(page, "Published on English")).toBeVisible();
  await expect(badge(page, "Published")).toBeVisible();
});

test("AC-TRASH-05 references from trashed items don't block a delete", async ({ page }) => {
  await loginAs(page, "paula");
  await openLeaf(page, leafUrl("leaf.catCommunity"), "Community");

  await deleteFromEditScreen(page);
  const dialog = page.getByRole("alertdialog", { name: "Move Community to the trash?" });
  await expect(dialog).toBeVisible();
  await expect(page.getByRole("alertdialog", { name: "Community can't be deleted" })).toHaveCount(
    0,
  );
  await dialog.getByRole("button", { name: "Move to trash" }).click();
  await expect(page).toHaveURL(/\/admin\/sites\/demo-en\/panels\/categories$/);
  const rows = page
    .getByRole("main")
    .getByRole("table")
    .getByRole("rowgroup")
    .nth(1)
    .getByRole("row");
  await expect(rows).toHaveCount(2);
  await expect(rows.getByRole("link")).toHaveText(["Engineering", "Product"]);

  await openTrash(page);
  await page.getByRole("button", { name: "Restore Old promo" }).click();
  await expect(toast(page, "Old promo restored")).toBeVisible();
  await openLeaf(page, leafUrl("leaf.oldPromo"), "Old promo");
  await expect(
    page.getByRole("group", { name: "Category" }).getByText("Missing item"),
  ).toBeVisible();
  await expect(
    page.getByRole("group", { name: "Hero image" }).getByText("Missing item"),
  ).toBeVisible();
});

test("AC-TRASH-06 a leaf used outside its subtree can't be deleted", async ({ page }) => {
  await loginAs(page, "paula");
  await openLeaf(page, leafUrl("leaf.news"), "News");

  await deleteFromEditScreen(page);
  const dialog = page.getByRole("alertdialog", { name: "News can't be deleted" });
  await expect(dialog).toBeVisible();
  await expect(dialog.getByText("It's used in 2 places. Remove it there first.")).toBeVisible();
  await expect(dialog.getByRole("link")).toHaveText([
    "Main menu · English · Items › Link",
    "Hoofdmenu · Nederlands · Items › Link",
  ]);
  await expect(dialog.getByRole("button")).toHaveText(["Close"]);
});

test("AC-TRASH-07 an agent trashes and restores but never empties the trash", async ({
  page,
  request,
  baseURL,
}) => {
  await loginAs(page, "ada");
  await page.goto("/admin/account/tokens");
  await expect(heading(page)).toHaveText("Agent tokens");
  await page.getByRole("button", { name: "Create token" }).click();
  const dialog = page.getByRole("dialog", { name: "Create token" });
  await dialog.getByRole("textbox", { name: "Name" }).fill("Cleanup bot");
  const boxes = dialog.getByRole("table", { name: "Scopes" }).getByRole("checkbox");
  for (const box of await boxes.all()) await box.check();
  for (const box of await boxes.all()) await expect(box).toBeChecked();
  await dialog.getByRole("button", { name: "Create", exact: true }).click();
  const field = dialog.getByRole("textbox", { name: "Token" });
  await expect(field).toHaveValue(/^oxl_/);
  const secret = await field.inputValue();
  await dialog.getByRole("button", { name: "Done" }).click();

  const bot = agent(secret, baseURL ?? "");
  const dispatchedBefore = (await actions(request)).length;
  const emptied = await bot.call("EmptyTrash", {});
  expect(emptied.isError).toBe(true);
  expect(await actions(request)).toHaveLength(dispatchedBefore);
  await openTrash(page);
  await expect(rowOf(page, "Old promo")).toHaveCount(1);
  await expect(rowOf(page, "old-banner.jpg")).toHaveCount(1);

  const trashed = await bot.call("DeleteLeaf", { leaf: ids["leaf.generated05"] });
  expect(trashed.isError, JSON.stringify(trashed.error)).toBe(false);
  expect(await siteStatus(request, "/news/generated-article-05")).toBe(404);
  await openTrash(page);
  const row = rowOf(page, "Generated article 05");
  await expect(row).toHaveCount(1);
  expect((await rowCells(row))[3]).toContain("Cleanup bot (Ada Admin)");

  const restored = await bot.call("RestoreLeaf", { leaf: ids["leaf.generated05"] });
  expect(restored.isError, JSON.stringify(restored.error)).toBe(false);
  expect(await siteStatus(request, "/news/generated-article-05")).toBe(200);
});

test("AC-TRASH-08 the trash lists only what the user may restore", async ({ page }) => {
  await loginAs(page, "paula");
  await openTrash(page);
  await expect(bodyRows(page)).toHaveCount(2);
  await expect(page.getByRole("button", { name: "Restore old-banner.jpg" })).toBeVisible();
  await expect(page.getByRole("button", { name: "Restore Old promo" })).toBeVisible();
  await expect(page.getByRole("button", { name: "Empty trash" })).toHaveCount(0);

  await loginAs(page, "bob");
  await openTrash(page);
  await expect(bodyRows(page)).toHaveCount(1);
  expect((await rowCells(bodyRows(page).first()))[0]).toBe("old-banner.jpg");
  await expect(page.getByRole("button", { name: "Empty trash" })).toHaveCount(0);
});

test("AC-TRASH-09 an editor has no Trash link and is denied the trash", async ({ page }) => {
  await loginAs(page, "eddie");
  await openPages(page);
  await expect(
    page.getByRole("navigation", { name: "Main" }).getByRole("link", { name: "Trash" }),
  ).toHaveCount(0);

  const response = await page.goto(TRASH);
  expect(response?.status()).toBe(403);
  await expect(heading(page)).toHaveText("You don't have access to this page");
});

test("AC-TRASH-10 the scheduler purges an item 30 days after it was deleted", async ({
  page,
  request,
}) => {
  await setAppClock(request, "2026-12-12T09:30:00Z");
  await page.clock.setFixedTime("2026-12-12T09:30:00Z");
  await loginAs(page, "ada");
  await openTrash(page);
  expect((await rowCells(rowOf(page, "Old promo")))[5]).toBe("less than a day");

  await setAppClock(request, "2026-12-12T10:00:01Z");
  await page.clock.setFixedTime("2026-12-12T10:00:01Z");
  await runScheduler(request);
  await page.reload();
  await expect(heading(page)).toHaveText("Trash");
  await expect(bodyRows(page)).toHaveCount(1);
  const only = await rowCells(bodyRows(page).first());
  expect(only[0]).toBe("old-banner.jpg");
  expect(only[5]).toBe("7 days");

  await page.goto("/admin/audit");
  await expect(heading(page)).toHaveText("Audit log");
  const action = page.getByRole("main").getByRole("combobox", { name: "Action" });
  await action.click();
  await page.getByRole("option", { name: "Purged", exact: true }).click();
  const audit = page.getByRole("main").getByRole("table");
  const rows = audit.getByRole("rowgroup").nth(1).getByRole("row");
  await expect(rows).toHaveCount(1);
  const headers = (await audit.getByRole("columnheader").allTextContents()).map((h) => h.trim());
  const cells = (await rows.first().getByRole("cell").allTextContents()).map((c) => c.trim());
  const cell = (name: string) => cells[headers.indexOf(name)];
  expect(cell("Item")).toBe("Old promo");
  expect(cell("Source")).toBe("Scheduler");
  expect(cell("Actor")).toBe("Paula Publisher");
  expect(await siteStatus(request, "/news/old-promo")).toBe(404);
});

test("AC-TRASH-12 a restored asset gets its folder, its alt text and its URL back", async ({
  page,
  request,
  context,
}) => {
  await context.grantPermissions(["clipboard-read", "clipboard-write"]);
  await loginAs(page, "ada");
  await page.goto(`/admin/assets/${ids["asset.unusedBanner"] ?? ""}`);
  await expect(heading(page)).toHaveText("unused-banner.webp");
  await page.getByRole("button", { name: "Copy URL" }).click();
  const url = await page.evaluate(() => navigator.clipboard.readText());
  expect(url).toMatch(/^https?:\/\//);
  expect((await request.get(url)).status()).toBe(200);

  await page.getByRole("button", { name: "Delete asset" }).click();
  await page
    .getByRole("alertdialog", { name: "Move unused-banner.webp to the trash?" })
    .getByRole("button", { name: "Move to trash" })
    .click();
  await expect(page).toHaveURL(/\/admin\/assets\?folder=images$/);
  await expect(toast(page, "unused-banner.webp moved to the trash")).toBeVisible();
  expect((await request.get(url)).status()).toBe(404);

  await openTrash(page);
  await page.getByRole("button", { name: "Restore unused-banner.webp" }).click();
  await expect(toast(page, "unused-banner.webp restored")).toBeVisible();

  await page.goto("/admin/assets?folder=images");
  await expect(heading(page)).toHaveText("Assets");
  const card = page.getByRole("main").getByRole("link", { name: /unused-banner\.webp/ });
  await expect(card).toBeVisible();
  await page.goto(`/admin/assets/${ids["asset.unusedBanner"] ?? ""}`);
  await expect(page.getByRole("textbox", { name: "English (Oxleaf Demo)" })).toHaveValue("Banner");
  expect((await request.get(url)).status()).toBe(200);
});

test("AC-TRASH-13 Empty trash removes every item after a confirmation", async ({ page }) => {
  await loginAs(page, "ada");
  await openTrash(page);

  await page.getByRole("button", { name: "Empty trash" }).click();
  const dialog = page.getByRole("alertdialog", { name: "Empty the trash?" });
  await expect(dialog).toContainText(
    "2 items are removed permanently, with their files and revisions. This can't be undone.",
  );
  await expect(dialog.getByRole("button", { name: "Cancel" })).toBeFocused();
  await dialog.getByRole("button", { name: "Empty trash" }).click();

  await expect(toast(page, "Trash emptied")).toBeVisible();
  await expect(
    page
      .getByRole("main")
      .getByRole("paragraph")
      .filter({ hasText: /^The trash is empty\.$/ }),
  ).toBeVisible();
  await expect(table(page)).toHaveCount(0);
  await expect(page.getByRole("button", { name: "Empty trash" })).toBeDisabled();

  await page.goto("/admin/audit");
  await expect(heading(page)).toHaveText("Audit log");
  const audit = page.getByRole("main").getByRole("table");
  const headers = (await audit.getByRole("columnheader").allTextContents()).map((h) => h.trim());
  const first = audit.getByRole("rowgroup").nth(1).getByRole("row").first();
  const cells = (await first.getByRole("cell").allTextContents()).map((c) => c.trim());
  const cell = (name: string) => cells[headers.indexOf(name)];
  expect(cell("Actor")).toBe("Ada Admin");
  expect(cell("Action")).toBe("Emptied trash");
  expect(cell("Item")).toBe("2 items");
});

test("AC-TRASH-15 a page goes to the trash with its child and comes back with it", async ({
  page,
  request,
}) => {
  await loginAs(page, "paula");
  await createChildOfLongPage(page);
  await trashLongPage(page, true);

  await openTrash(page);
  const row = rowOf(page, "Long page");
  await expect(row.getByRole("cell").first()).toHaveText(/^Long page\s*and 1 child item$/);
  expect(await siteStatus(request, "/long-page")).toBe(404);

  await page.getByRole("button", { name: "Restore Long page" }).click();
  await expect(toast(page, "Long page restored")).toBeVisible();
  expect(await siteStatus(request, "/long-page")).toBe(200);

  await openPages(page);
  const names = await level(page, 2).evaluateAll((items) =>
    items.map((element) => {
      const id = element.getAttribute("aria-labelledby") ?? "";
      return document.getElementById(id)?.textContent ?? "";
    }),
  );
  const at = names.indexOf("Long page");
  expect(names[at - 1]).toBe("Spring campaign");
  expect(names[at + 1]).toBe("News");
  await treeItem(page, "Long page").focus();
  await page.keyboard.press("ArrowRight");
  const child = treeItem(page, "Child");
  await expect(child).toHaveAttribute("aria-level", "3");
  await expect(child).toContainText("Draft");

  await openPages(page, "/admin/sites/demo-nl/panels/pages");
  await expect(treeItem(page, "Long page")).toContainText("Disabled");
});

test("AC-TRASH-16 a child in the trash waits for its parent's restore", async ({ page }) => {
  await loginAs(page, "paula");
  await createChildOfLongPage(page);
  await openPages(page);
  await treeItem(page, "Long page").focus();
  await page.keyboard.press("ArrowRight");
  await page.getByRole("button", { name: "Actions for Child" }).click();
  await page.getByRole("menuitem", { name: "Delete" }).click();
  await page
    .getByRole("alertdialog", { name: "Move Child to the trash?" })
    .getByRole("button", { name: "Move to trash" })
    .click();
  await expect(toast(page, "Child moved to the trash")).toBeVisible();
  await trashLongPage(page, false);

  await openTrash(page);
  const restoreChild = page.getByRole("button", { name: "Restore Child" });
  await expect(restoreChild).toBeDisabled();
  await expect(restoreChild).toHaveAccessibleDescription("Restore Long page first.");

  await page.getByRole("button", { name: "Restore Long page" }).click();
  await expect(toast(page, "Long page restored")).toBeVisible();
  await expect(restoreChild).toBeEnabled();
  await restoreChild.click();
  await expect(toast(page, "Child restored")).toBeVisible();

  await openPages(page);
  await treeItem(page, "Long page").focus();
  await page.keyboard.press("ArrowRight");
  await expect(treeItem(page, "Child")).toHaveAttribute("aria-level", "3");
});

test("AC-TRASH-17 an item is restored with the keyboard alone", async ({ page }) => {
  await loginAs(page, "ada");
  await openTrash(page);

  const restore = page.getByRole("button", { name: "Restore Old promo" });
  for (let step = 0; step < 40; step += 1) {
    if (await restore.evaluate((element) => element === document.activeElement)) break;
    await page.keyboard.press("Tab");
  }
  await expect(restore).toBeFocused();
  await page.keyboard.press("Enter");

  await expect(toast(page, "Old promo restored")).toBeVisible();
  await expect(bodyRows(page)).toHaveCount(1);
  await expect(page.getByRole("button", { name: "Restore old-banner.jpg" })).toBeFocused();
});

test("AC-TRASH-18 the trash filters by kind, site group and text", async ({ page }) => {
  await loginAs(page, "ada");
  await openTrash(page);

  const show = page.getByRole("radiogroup", { name: "Show" });
  await show.getByRole("radio", { name: "Assets" }).check();
  await expect(page).toHaveURL(/[?&]kind=asset(&|$)/);
  await expect(bodyRows(page)).toHaveCount(1);
  expect((await rowCells(bodyRows(page).first()))[0]).toBe("old-banner.jpg");

  await show.getByRole("radio", { name: "All" }).check();
  const group = page.getByRole("main").getByRole("combobox", { name: "Site group" });
  await group.click();
  await page.getByRole("option", { name: "Brand B", exact: true }).click();
  await expect(page.getByText("No items match these filters.", { exact: true })).toBeVisible();
  await page.getByRole("button", { name: "Clear filters" }).click();
  await expect(bodyRows(page)).toHaveCount(2);

  await page.getByRole("searchbox", { name: "Search trash" }).fill("promo");
  await expect(page).toHaveURL(/[?&]q=promo(&|$)/);
  await expect(bodyRows(page)).toHaveCount(1);
  expect((await rowCells(bodyRows(page).first()))[0]).toBe("Old promo");
});

test("AC-TRASH-19 Empty trash counts the whole trash, whatever the filters show", async ({
  page,
}) => {
  const removed =
    "2 items are removed permanently, with their files and revisions. This can't be undone.";
  const empty = page.getByRole("button", { name: "Empty trash" });
  const dialog = page.getByRole("alertdialog", { name: "Empty the trash?" });
  await loginAs(page, "ada");
  await page.goto(`${TRASH}?kind=asset`);
  await expect(heading(page)).toHaveText("Trash");
  await expect(bodyRows(page)).toHaveCount(1);
  expect((await rowCells(bodyRows(page).first()))[0]).toBe("old-banner.jpg");

  await empty.click();
  await expect(dialog).toContainText(removed);
  await dialog.getByRole("button", { name: "Cancel" }).click();
  await expect(dialog).toHaveCount(0);

  await page.getByRole("radiogroup", { name: "Show" }).getByRole("radio", { name: "All" }).check();
  await page.getByRole("searchbox", { name: "Search trash" }).fill("no such item");
  await expect(page).toHaveURL(/[?&]q=no(\+|%20)such(\+|%20)item(&|$)/);
  await expect(page.getByText("No items match these filters.", { exact: true })).toBeVisible();
  await empty.click();
  await expect(dialog).toContainText(removed);
  await dialog.getByRole("button", { name: "Cancel" }).click();
  await expect(dialog).toHaveCount(0);

  await page.getByRole("button", { name: "Clear filters" }).click();
  await expect(bodyRows(page)).toHaveCount(2);
  await page.getByRole("button", { name: "Restore old-banner.jpg", exact: true }).click();
  await expect(toast(page, "old-banner.jpg restored")).toBeVisible();
  await page.getByRole("button", { name: "Restore Old promo", exact: true }).click();
  await expect(toast(page, "Old promo restored")).toBeVisible();

  await expect(
    page
      .getByRole("main")
      .getByRole("paragraph")
      .filter({ hasText: /^The trash is empty\.$/ }),
  ).toBeVisible();
  await expect(empty).toBeDisabled();
  await expect(empty).toHaveAccessibleDescription("The trash is empty.");
});

/**
 * Opens the command palette with Mod+K, types a query and waits until the search has answered
 * successfully: the listbox is no longer busy and the palette shows no alert. A failed search ends
 * the busy state too, with the alert "Search is unavailable. Try again.", and lists no content.
 */
async function paletteSearch(page: Page, query: string): Promise<Locator> {
  await page.keyboard.press("ControlOrMeta+K");
  const palette = page.getByRole("dialog", { name: "Search", exact: true });
  await expect(palette).toBeVisible();
  await palette.getByRole("combobox", { name: "Search content, assets and actions" }).fill(query);
  await expect(palette.getByRole("listbox")).not.toHaveAttribute("aria-busy", "true");
  await expect(palette.getByRole("alert")).toHaveCount(0);
  return palette;
}

test("AC-TRASH-11 a trashed asset is absent from the library, the pickers and the palette", async ({
  page,
}) => {
  await loginAs(page, "ada");
  await page.goto("/admin/assets");
  await expect(heading(page)).toHaveText("Assets");
  const grid = page.getByRole("list", { name: "Assets", exact: true });
  await expect(grid.getByRole("listitem")).toHaveCount(5);
  await expect(grid.getByRole("link", { name: "old-banner.jpg", exact: true })).toHaveCount(0);
  await page.getByRole("searchbox", { name: "Search assets" }).fill("old-banner");
  await expect(page.getByText("No assets match these filters.", { exact: true })).toBeVisible();

  await page.goto(leafUrl("leaf.helloOxleaf"));
  await expect(heading(page)).toHaveText("Hello Oxleaf");
  await page
    .getByRole("group", { name: "Hero image", exact: true })
    .getByRole("button", { name: "Replace" })
    .click();
  const picker = page.getByRole("dialog", { name: "Choose hero image" });
  await expect(picker.getByRole("option", { name: "office.png" })).toBeVisible();
  await expect(picker.getByRole("option", { name: "old-banner.jpg" })).toHaveCount(0);
  await page.keyboard.press("Escape");
  await expect(picker).toHaveCount(0);

  const palette = await paletteSearch(page, "old-banner");
  await expect(palette.getByText("No results for “old-banner”", { exact: true })).toBeVisible();
  await page.keyboard.press("Escape");

  const response = await page.goto(`/admin/assets/${ids["asset.oldBanner"] ?? ""}`);
  expect(response?.status()).toBe(404);
  await expect(heading(page)).toHaveText("Page not found");
});

test("AC-TRASH-14 a trashed leaf is absent from the palette, the pickers, the panel and the site", async ({
  page,
}) => {
  await loginAs(page, "ada");
  await page.goto(leafUrl("leaf.helloOxleaf"));
  await expect(heading(page)).toHaveText("Hello Oxleaf");

  const palette = await paletteSearch(page, "old promo");
  // The search answered, and found nothing.
  await expect(palette.getByText("No results for “old promo”", { exact: true })).toBeVisible();
  await expect(
    palette.getByRole("group", { name: "Content", exact: true }).getByRole("option", {
      name: /Old promo/,
    }),
  ).toHaveCount(0);
  await expect(palette.getByRole("option").filter({ hasText: "Old promo" })).toHaveCount(0);
  await page.keyboard.press("Escape");
  await expect(palette).toHaveCount(0);

  await page
    .getByRole("group", { name: "Related articles", exact: true })
    .getByRole("button", { name: "Add article" })
    .click();
  const picker = page.getByRole("dialog", { name: "Choose article" });
  const unfiltered = picker.getByRole("option", { name: "Generated article 01" });
  await expect(unfiltered).toBeVisible();
  await picker.getByRole("searchbox", { name: "Search" }).fill("old");
  // The search answered: the unfiltered list's first article is gone.
  await expect(unfiltered).toHaveCount(0);
  await expect(picker.getByRole("option", { name: "Old promo" })).toHaveCount(0);
  await page.keyboard.press("Escape");

  await page.goto("/admin/sites/demo-en/panels/news");
  await expect(heading(page)).toHaveText("News");
  await page.getByRole("searchbox", { name: "Search News" }).fill("old");
  await expect(page.getByText("No articles match these filters.", { exact: true })).toBeVisible();

  const response = await page.goto(leafUrl("leaf.oldPromo"));
  expect(response?.status()).toBe(404);
  await expect(heading(page)).toHaveText("Page not found");
  expect((await page.request.get("/news/old-promo")).status()).toBe(404);
});
