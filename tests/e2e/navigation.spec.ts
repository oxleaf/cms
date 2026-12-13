import type { Locator, Page } from "./fixture.ts";
import { expect, FIXTURE_PASSWORD, ids, loginAs, test } from "./fixture.ts";

function heading(page: Page): Locator {
  return page.getByRole("heading", { level: 1 });
}

function sidebar(page: Page): Locator {
  return page.getByRole("navigation", { name: "Main" });
}

function switcher(page: Page): Locator {
  return page.getByRole("button", { name: /^Switch site, current:/ });
}

function breadcrumbs(page: Page): Locator {
  return page.getByRole("navigation", { name: "Breadcrumbs" });
}

/** The path and query of the page's URL. */
function pathAndQuery(page: Page): string {
  const url = new URL(page.url());
  return url.pathname + url.search;
}

test("AC-NAV-01 /admin opens the first panel of the last used site", async ({ page }) => {
  await loginAs(page, "ada");
  await page.goto("/admin");

  await expect(page).toHaveURL(/\/admin\/sites\/demo-en\/panels\/pages$/);
  await expect(heading(page)).toHaveText("Pages");
  await expect(page).toHaveTitle("Pages · English · Oxleaf");
});

test("AC-NAV-04 switching to another site of the group keeps the panel", async ({ page }) => {
  await loginAs(page, "ada");
  await page.goto("/admin/sites/demo-en/panels/news");
  await expect(heading(page)).toHaveText("News");

  await switcher(page).click();
  await page.getByRole("menuitemradio", { name: "Nederlands · nl" }).click();

  await expect(page).toHaveURL(/\/admin\/sites\/demo-nl\/panels\/news$/);
  await expect(switcher(page)).toHaveAccessibleName(/Oxleaf Demo – Nederlands/);
  await expect(heading(page)).toHaveText("News");
});

test("AC-NAV-05 switching the site on an edit screen opens the same leaf and keeps the tab", async ({
  page,
}) => {
  await loginAs(page, "ada");
  await page.goto(`/admin/sites/demo-en/leaves/${ids["leaf.about"]}?tab=seo`);
  await expect(heading(page)).toHaveText("About us");

  await switcher(page).click();
  await page.getByRole("menuitemradio", { name: "Nederlands · nl" }).click();

  await expect(page).toHaveURL(/\/admin\/sites\/demo-nl\/leaves\//);
  expect(pathAndQuery(page)).toBe(`/admin/sites/demo-nl/leaves/${ids["leaf.about"]}?tab=seo`);
  await expect(heading(page)).toHaveText("Over ons");
});

test("AC-NAV-06 switching to a site of another group opens its first panel and its panels", async ({
  page,
}) => {
  await loginAs(page, "ada");
  await page.goto("/admin/sites/demo-en/panels/news");
  await expect(heading(page)).toHaveText("News");

  await switcher(page).click();
  await page.getByRole("menuitemradio", { name: "Brand B · en" }).click();

  await expect(page).toHaveURL(/\/admin\/sites\/brand-b-en\/panels\/pages$/);
  await expect(heading(page)).toHaveText("Pages");
  const links = sidebar(page).getByRole("link");
  await expect(links.filter({ hasText: "Assets" })).toHaveCount(1);
  const names = await links.evaluateAll((elements) =>
    elements.map((element) => element.getAttribute("aria-label") ?? element.textContent?.trim()),
  );
  expect(names.slice(0, names.indexOf("Assets"))).toEqual(["Pages", "News", "Settings"]);
});

test("AC-NAV-07 the site switcher lists only the sites the user may access", async ({ page }) => {
  await loginAs(page, "tess");
  await page.goto("/admin");
  await expect(heading(page)).toHaveText("Pagina's");

  await page.getByRole("button", { name: /^Wissel van site, huidige:/ }).click();

  const items = page.getByRole("menuitemradio");
  await expect(items).toHaveCount(2);
  await expect(items.nth(0)).toHaveAccessibleName("English · en");
  await expect(items.nth(1)).toHaveAccessibleName("Nederlands · nl");
  const group = page.getByRole("group", { name: "Oxleaf Demo" });
  await expect(group.getByRole("menuitemradio")).toHaveCount(2);
  await expect(page.getByRole("menu").getByText("Brand B")).toHaveCount(0);
});

test("AC-NAV-08 a panel of a site the user may not access is denied with 403", async ({ page }) => {
  await loginAs(page, "bob");
  const response = await page.goto("/admin/sites/demo-en/panels/pages");

  expect(response?.status()).toBe(403);
  await expect(heading(page)).toHaveText("You don't have access to this page");
});

test("AC-NAV-09 a deep link without a session returns there after sign-in", async ({ page }) => {
  const target = `/admin/sites/demo-en/leaves/${ids["leaf.about"]}?tab=seo`;
  await page.goto(target);

  await expect(page).toHaveURL(/\/admin\/login\?redirect=/);
  expect(pathAndQuery(page)).toBe(
    `/admin/login?redirect=%2Fadmin%2Fsites%2Fdemo-en%2Fleaves%2F${ids["leaf.about"]}%3Ftab%3Dseo`,
  );
  await page.getByLabel("Email").fill("ada@oxleaf.test");
  await page.getByLabel("Password").fill(FIXTURE_PASSWORD);
  await page.getByLabel("Password").press("Enter");

  await expect(page).toHaveURL(/\/admin\/sites\/demo-en\/leaves\//);
  expect(pathAndQuery(page)).toBe(target);
});

test("AC-NAV-10 an unknown admin path shows the not-found screen with 404", async ({ page }) => {
  await loginAs(page, "ada");
  const response = await page.goto("/admin/does-not-exist");

  expect(response?.status()).toBe(404);
  await expect(heading(page)).toHaveText("Page not found");
  await expect(page.getByRole("link", { name: "Go to the admin home" })).toHaveAttribute(
    "href",
    "/admin",
  );
});

test("AC-NAV-11 a leaf's breadcrumbs lead from its tree panel through its ancestors", async ({
  page,
}) => {
  await loginAs(page, "ada");
  await page.goto(`/admin/sites/demo-en/leaves/${ids["leaf.team"]}`);
  await expect(heading(page)).toHaveText("Team");

  const nav = breadcrumbs(page);
  await expect(nav.getByRole("listitem")).toHaveText(["Pages", "Home", "About us", "Team"]);
  for (const name of ["Pages", "Home", "About us"]) {
    await expect(nav.getByRole("link", { name, exact: true })).toBeVisible();
  }
  await expect(nav.getByRole("link", { name: "Team", exact: true })).toHaveCount(0);
  await expect(nav.getByText("Team", { exact: true })).toHaveAttribute("aria-current", "page");
});

test("AC-NAV-12 an article's sidebar link and breadcrumbs name its list panel", async ({
  page,
}) => {
  await loginAs(page, "ada");
  await page.goto(`/admin/sites/demo-en/leaves/${ids["leaf.helloOxleaf"]}`);
  await expect(heading(page)).toHaveText("Hello Oxleaf");

  await expect(sidebar(page).getByRole("link", { name: "News", exact: true })).toHaveAttribute(
    "aria-current",
    "true",
  );
  await expect(breadcrumbs(page).getByRole("listitem")).toHaveText(["News", "Hello Oxleaf"]);
});

test("AC-NAV-13 the panel breadcrumb returns to the list's last query", async ({ page }) => {
  await loginAs(page, "ada");
  await page.goto("/admin/sites/demo-en/panels/news?page=2");
  await expect(page.getByText("21–25 of 25")).toBeVisible();

  await page.getByRole("link", { name: "Winter sale", exact: true }).click();
  await expect(heading(page)).toHaveText("Winter sale");
  await breadcrumbs(page).getByRole("link", { name: "News", exact: true }).click();

  await expect(heading(page)).toHaveText("News");
  expect(pathAndQuery(page)).toBe("/admin/sites/demo-en/panels/news?page=2");
});

test("AC-NAV-14 after an in-app navigation focus is on the h1 and the title is announced", async ({
  page,
}) => {
  await loginAs(page, "ada");
  await page.goto("/admin/sites/demo-en/panels/pages");
  await expect(heading(page)).toHaveText("Pages");

  await sidebar(page).getByRole("link", { name: "News", exact: true }).focus();
  await page.keyboard.press("Enter");

  const h1 = page.getByRole("heading", { level: 1, name: "News" });
  await expect(h1).toBeFocused();
  await expect(page.getByRole("status").filter({ hasText: "News · English · Oxleaf" })).toHaveCount(
    1,
  );
});

test("AC-NAV-15 the first Tab reaches the skip link, which moves focus to main", async ({
  page,
}) => {
  await loginAs(page, "ada");
  await page.goto("/admin/sites/demo-en/panels/news");
  await expect(heading(page)).toHaveText("News");

  await page.keyboard.press("Tab");
  await expect(page.getByRole("link", { name: "Skip to main content" })).toBeFocused();
  await page.keyboard.press("Enter");

  await expect
    .poll(() => page.evaluate(() => document.activeElement?.closest("main") !== null))
    .toBe(true);
});

test("AC-NAV-16 the collapsed sidebar stays collapsed after a reload", async ({ page }) => {
  await loginAs(page, "ada");
  await page.goto("/admin/sites/demo-en/panels/pages");
  await expect(heading(page)).toHaveText("Pages");

  const stored = page.waitForResponse(
    (response) =>
      response.url().endsWith("/admin/api/session/ui-state") && response.status() === 200,
  );
  await page.getByRole("button", { name: "Collapse sidebar" }).click();
  await stored;
  await page.reload();

  const expand = page.getByRole("button", { name: "Expand sidebar" });
  await expect(expand).toBeVisible();
  await expect(expand).toHaveAttribute("aria-expanded", "false");
  const pages = sidebar(page).getByRole("link", { name: "Pages", exact: true });
  await expect(pages).toBeVisible();
  await expect(pages).toHaveAccessibleName("Pages");
});

test("AC-NAV-18 browser back returns to the previous panel", async ({ page }) => {
  await loginAs(page, "ada");
  await page.goto("/admin/sites/demo-en/panels/pages");
  await expect(heading(page)).toHaveText("Pages");
  await sidebar(page).getByRole("link", { name: "News", exact: true }).click();
  await expect(heading(page)).toHaveText("News");

  await page.goBack();

  await expect(page).toHaveURL(/\/admin\/sites\/demo-en\/panels\/pages$/);
  await expect(heading(page)).toHaveText("Pages");
});

test("AC-NAV-19 a single panel opens its leaf and marks its sidebar link", async ({ page }) => {
  await loginAs(page, "ada");
  await page.goto("/admin/sites/demo-en/panels/settings");

  await expect(page).toHaveURL(new RegExp(`/admin/sites/demo-en/leaves/${ids["leaf.settings"]}$`));
  await expect(heading(page)).toHaveText("Settings");
  await expect(sidebar(page).getByRole("link", { name: "Settings", exact: true })).toHaveAttribute(
    "aria-current",
    "true",
  );
});

test("AC-NAV-20 the site switcher works with the keyboard alone", async ({ page }) => {
  await loginAs(page, "ada");
  await page.goto("/admin/sites/demo-en/panels/news");
  await expect(heading(page)).toHaveText("News");

  await switcher(page).focus();
  await page.keyboard.press("Enter");
  const target = page.getByRole("menuitemradio", { name: "Nederlands · nl" });
  await expect(page.getByRole("menu")).toBeVisible();
  for (let presses = 0; presses < 6; presses += 1) {
    if (await target.evaluate((element) => element === document.activeElement)) break;
    await page.keyboard.press("ArrowDown");
  }
  await expect(target).toBeFocused();
  await page.keyboard.press("Enter");

  await expect(page).toHaveURL(/\/admin\/sites\/demo-nl\/panels\/news$/);
  await expect(page.getByRole("heading", { level: 1, name: "News" })).toBeFocused();
});

test("AC-NAV-21 an unknown leaf, asset or site shows the not-found screen with 404", async ({
  page,
}) => {
  await loginAs(page, "ada");
  for (const path of [
    "/admin/sites/demo-en/leaves/00000000-0000-0000-0000-000000000000",
    "/admin/assets/00000000-0000-0000-0000-000000000000",
    "/admin/sites/no-such-site/panels/pages",
  ]) {
    const response = await page.goto(path);
    expect(response?.status(), path).toBe(404);
    await expect(heading(page), path).toHaveText("Page not found");
  }
});

test("AC-NAV-02 an administrator's sidebar lists the panels and every management link", async ({
  page,
}) => {
  await loginAs(page, "ada");
  await page.goto("/admin/sites/demo-en/panels/pages");
  await expect(heading(page)).toHaveText("Pages");

  const links = sidebar(page).getByRole("link");
  await expect(links).toHaveText([
    "Pages",
    "News",
    "Categories",
    "Main menu",
    "Settings",
    "Assets",
    "Trash",
    "Users",
    "Agent tokens",
    "Redirects",
    "Audit log",
  ]);
  const order = await sidebar(page).evaluate((nav) =>
    [...nav.querySelectorAll("h2, a")].map((element) =>
      element.tagName === "H2" ? `# ${element.textContent ?? ""}` : (element.textContent ?? ""),
    ),
  );
  // Each heading sits right before the first link of its group.
  expect(order.indexOf("# Content")).toBe(order.indexOf("Pages") - 1);
  expect(order.indexOf("# Data")).toBe(order.indexOf("Categories") - 1);
  expect(order.indexOf("# Library")).toBe(order.indexOf("Assets") - 1);
  expect(order.indexOf("# Admin")).toBe(order.indexOf("Users") - 1);
  await expect(sidebar(page).getByRole("link", { name: "Pages" })).toHaveAttribute(
    "aria-current",
    "page",
  );
});

test("AC-NAV-03 an editor's sidebar has no Trash, Users or Audit log", async ({ page }) => {
  await loginAs(page, "eddie");
  await page.goto("/admin/sites/demo-en/panels/pages");
  await expect(heading(page)).toHaveText("Pages");

  await expect(sidebar(page).getByRole("link")).toHaveText([
    "Pages",
    "News",
    "Categories",
    "Main menu",
    "Settings",
    "Assets",
    "Agent tokens",
    "Redirects",
  ]);
  for (const name of ["Trash", "Users", "Audit log"]) {
    await expect(sidebar(page).getByRole("link", { name })).toHaveCount(0);
  }
});

test("AC-NAV-22 a panel-limited editor lands on her panel and is denied the others", async ({
  page,
}) => {
  await loginAs(page, "nora");
  await page.goto("/admin");

  await expect(page).toHaveURL(/\/admin\/sites\/demo-en\/panels\/news$/);
  await expect(heading(page)).toHaveText("News");
  for (const name of ["News", "Assets", "Agent tokens", "Redirects"]) {
    await expect(sidebar(page).getByRole("link", { name, exact: true })).toBeVisible();
  }
  for (const name of ["Pages", "Categories", "Main menu", "Settings", "Trash"]) {
    await expect(sidebar(page).getByRole("link", { name, exact: true })).toHaveCount(0);
  }

  const response = await page.goto("/admin/sites/demo-en/panels/pages");
  expect(response?.status()).toBe(403);
  await expect(heading(page)).toHaveText("You don't have access to this page");
});

test("AC-PERM-01 the permission-denied screen keeps the sidebar and links home", async ({
  page,
}) => {
  await loginAs(page, "eddie");
  await page.goto("/admin/audit");

  await expect(heading(page)).toHaveText("You don't have access to this page");
  await expect(page.getByRole("link", { name: "Go to the admin home" })).toHaveAttribute(
    "href",
    "/admin",
  );
  await expect(sidebar(page)).toBeVisible();
  await expect(sidebar(page).getByRole("link", { name: "Pages" })).toBeVisible();
});

test("AC-NAV-17 the user menu at the bottom of the sidebar holds the account, shortcuts and sign out", async ({
  page,
}) => {
  await loginAs(page, "ada");
  await page.goto("/admin/sites/demo-en/panels/pages");
  await expect(heading(page)).toHaveText("Pages");

  await expect(
    page.getByRole("banner").getByRole("button", { name: "User menu, Ada Admin" }),
  ).toHaveCount(0);
  await sidebar(page).getByRole("button", { name: "User menu, Ada Admin" }).click();

  await expect(page.getByRole("menu").getByRole("menuitem")).toHaveText([
    "Account settings",
    "Keyboard shortcuts",
    "Sign out",
  ]);
  await page.getByRole("menuitem", { name: "Keyboard shortcuts" }).click();
  await expect(page.getByRole("dialog", { name: "Keyboard shortcuts", exact: true })).toBeVisible();
});
