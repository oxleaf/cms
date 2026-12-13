import type { APIRequestContext, Browser, BrowserContext, Locator, Page } from "./fixture.ts";
import { actAs, expect, ids, loginAs, test } from "./fixture.ts";

const VARIANTS = "/admin/shop/variants";

function sidebar(page: Page): Locator {
  return page.getByRole("navigation", { name: "Main" });
}

function toast(page: Page, text: string): Locator {
  return page.getByRole("region", { name: "Notifications" }).getByText(text, { exact: true });
}

/** The body rows of the page's table. */
function bodyRows(page: Page): Locator {
  return page.getByRole("table").getByRole("rowgroup").nth(1).getByRole("row");
}

/** `ada` creates a variant of Hello Oxleaf through the admin's transport; resolves with its id. */
async function variantOfHello(
  request: APIRequestContext,
  sku: string,
  label: string,
): Promise<string> {
  const created = (await actAs(request, "ada", "shop_variant_create", {
    leaf: ids["leaf.helloOxleaf"],
    sku,
    label,
    price: 1999,
  })) as { id: string };
  return created.id;
}

/** Fills and submits the dialog "Add variant" of the index. */
async function addVariant(page: Page, sku: string): Promise<Locator> {
  await page.getByRole("button", { name: "Add variant" }).click();
  const dialog = page.getByRole("dialog", { name: "Add variant" });
  await dialog.getByRole("button", { name: "Choose article" }).click();
  const picker = page.getByRole("dialog", { name: "Choose article" });
  await picker.getByRole("searchbox", { name: "Search" }).fill("Hello");
  await picker.getByRole("option", { name: /Hello Oxleaf/ }).click();
  await expect(picker).toHaveCount(0);
  await dialog.getByRole("textbox", { name: /^SKU/ }).fill(sku);
  await dialog.getByRole("textbox", { name: /^Label/ }).fill("Red");
  await dialog.getByRole("spinbutton", { name: /^Price/ }).fill("1999");
  await dialog.getByRole("button", { name: "Create" }).click();
  return dialog;
}

/** A second browser context like the test's own: the same app, locale and time zone. */
async function secondContext(
  browser: Browser,
  baseURL: string | undefined,
): Promise<BrowserContext> {
  return browser.newContext({
    baseURL: baseURL ?? "",
    locale: "en-GB",
    timezoneId: "Europe/Amsterdam",
    viewport: { width: 1440, height: 900 },
  });
}

test(
  "AC-AEXT-07 the shop's group sits between the panels and the management links",
  { tag: "@extension" },
  async ({ page }) => {
    await loginAs(page, "ada");
    await page.goto("/admin/sites/demo-en/panels/pages");
    await expect(page.getByRole("heading", { level: 1 })).toHaveText("Pages");

    await expect(sidebar(page).getByRole("link")).toHaveText([
      "Pages",
      "News",
      "Categories",
      "Main menu",
      "Settings",
      "Variants",
      "Assets",
      "Trash",
      "Users",
      "Agent tokens",
      "Redirects",
      "Audit log",
    ]);
    const shop = sidebar(page).getByRole("heading", { name: "Shop", exact: true });
    await expect(shop).toBeVisible();
    await expect(
      shop.locator("xpath=following-sibling::*[1]").getByRole("link").first(),
    ).toHaveText("Variants");

    await page.context().clearCookies();
    await loginAs(page, "eddie");
    await page.goto("/admin/sites/demo-en/panels/pages");
    await expect(page.getByRole("heading", { level: 1 })).toHaveText("Pages");
    await expect(sidebar(page).getByRole("heading", { name: "Shop", exact: true })).toHaveCount(0);
    await expect(sidebar(page).getByRole("link", { name: "Variants" })).toHaveCount(0);
  },
);

test(
  "AC-AEXT-08 the shop's group and screen in Dutch",
  { tag: ["@extension", "@nl"] },
  async ({ page, request }) => {
    await actAs(request, "ada", "account_update", { admin_language: "nl" });
    await loginAs(page, "ada");
    await page.goto(VARIANTS);

    await expect(page.getByRole("heading", { level: 1 })).toHaveText("Varianten");
    // The sidebar's own name is Dutch too.
    const dutchSidebar = page.getByRole("navigation", { name: "Hoofdnavigatie" });
    await expect(dutchSidebar.getByRole("heading", { name: "Winkel", exact: true })).toBeVisible();
    await expect(dutchSidebar.getByRole("link", { name: "Varianten" })).toHaveAttribute(
      "aria-current",
      "page",
    );
  },
);

test(
  "AC-AEXT-16 a variant is created in the dialog and a taken SKU is refused at its field",
  { tag: "@extension" },
  async ({ page }) => {
    await loginAs(page, "ada");
    await page.goto(VARIANTS);
    await expect(page.getByText("No variants yet.")).toBeVisible();

    const first = await addVariant(page, "HO-RED");
    await expect(toast(page, "Variant created")).toBeVisible();
    await expect(first).toHaveCount(0);
    await expect(bodyRows(page)).toHaveCount(1);
    const row = bodyRows(page).first();
    for (const text of ["HO-RED", "Red", "1,999", "Active"]) await expect(row).toContainText(text);

    const second = await addVariant(page, "HO-RED");
    const sku = second.getByRole("textbox", { name: /^SKU/ });
    await expect(sku).toHaveAccessibleDescription(/This SKU is already used\./);
    await expect(second.getByText("This SKU is already used.")).toBeVisible();
    // The open dialog hides the screen from the accessibility tree; the rows are still there.
    await expect(page.locator("main table tbody tr")).toHaveCount(1);
  },
);

test(
  "AC-AEXT-17 the audit log names the extension's code and links its item",
  { tag: "@extension" },
  async ({ page, request }) => {
    const id = await variantOfHello(request, "HO-RED", "Red");
    await loginAs(page, "ada");
    await page.goto("/admin/audit");
    await expect(page.getByRole("heading", { level: 1 })).toHaveText("Audit log");

    const newest = bodyRows(page).first();
    for (const text of ["Ada Admin", "Admin", "Created variant", "HO-RED"]) {
      await expect(newest).toContainText(text);
    }
    await expect(newest.getByRole("link", { name: "HO-RED" })).toHaveAttribute(
      "href",
      `/admin/shop/variants/${id}`,
    );

    await page.getByRole("combobox", { name: "Action" }).click();
    await page.getByRole("option", { name: "Created variant", exact: true }).click();
    await expect(page).toHaveURL(/action=shop\.variant_created/);
    await expect(bodyRows(page)).toHaveCount(1);
    await expect(bodyRows(page).first()).toContainText("HO-RED");
  },
);

test(
  "AC-AEXT-18 a stale save of a variant opens the conflict dialog and Reload takes the other's",
  { tag: "@extension" },
  async ({ page, browser, baseURL, request }) => {
    const id = await variantOfHello(request, "HO-RED", "Red");
    const other = await secondContext(browser, baseURL);
    try {
      const b = await other.newPage();
      await loginAs(page, "ada");
      await loginAs(b, "ada");
      for (const tab of [page, b]) {
        await tab.goto(`${VARIANTS}/${id}`);
        await expect(tab.getByRole("heading", { level: 1 })).toHaveText("HO-RED");
      }

      await page.getByRole("button", { name: "Edit", exact: true }).click();
      const mine = page.getByRole("dialog", { name: "Edit variant" });
      await mine.getByRole("textbox", { name: /^Label/ }).fill("Crimson");
      await mine.getByRole("button", { name: "Save" }).click();
      await expect(toast(page, "Changes saved")).toBeVisible();

      await b.getByRole("button", { name: "Edit", exact: true }).click();
      const theirs = b.getByRole("dialog", { name: "Edit variant" });
      await theirs.getByRole("textbox", { name: /^Label/ }).fill("Scarlet");
      const stale = b.waitForResponse((answer) =>
        answer.url().endsWith("/admin/api/actions/shop_variant_update"),
      );
      await theirs.getByRole("button", { name: "Save" }).click();
      expect((await stale).status()).toBe(409);
      const conflict = b.getByRole("alertdialog", {
        name: "This variant changed while you were editing",
      });
      await expect(conflict).toBeVisible();
      await conflict.getByRole("button", { name: "Reload" }).click();
      await expect(theirs.getByRole("textbox", { name: /^Label/ })).toHaveValue("Crimson");
    } finally {
      await other.close();
    }
  },
);

test(
  "AC-AEXT-19 deleting a variant asks first, then removes its row",
  { tag: "@extension" },
  async ({ page, request }) => {
    await variantOfHello(request, "HO-RED", "Red");
    await loginAs(page, "ada");
    await page.goto(VARIANTS);
    await expect(bodyRows(page)).toHaveCount(1);

    await page.getByRole("button", { name: "Actions for HO-RED" }).click();
    await page.getByRole("menuitem", { name: "Delete" }).click();
    const confirm = page.getByRole("alertdialog", { name: "Delete HO-RED?" });
    await expect(confirm).toBeVisible();
    await expect(confirm.getByRole("button", { name: "Cancel" })).toBeFocused();
    await confirm.getByRole("button", { name: "Delete" }).click();

    await expect(toast(page, "Variant deleted")).toBeVisible();
    await expect(page.getByText("No variants yet.")).toBeVisible();
  },
);

test(
  "AC-AEXT-20 an extension's values are text, and a user without its capability is refused",
  { tag: "@extension" },
  async ({ page, request }) => {
    const markup = '<img src=x onerror="window.__x=1">';
    const id = await variantOfHello(request, "HO-IMG", markup);
    await loginAs(page, "ada");
    for (const path of [VARIANTS, `${VARIANTS}/${id}`]) {
      await page.goto(path);
      await expect(page.getByRole("heading", { level: 1 })).toBeVisible();
      await expect(page.getByRole("main").getByText(markup, { exact: true })).toBeVisible();
      await expect(page.getByRole("main").locator("img")).toHaveCount(0);
      expect(
        await page.evaluate(() => (window as unknown as { __x?: unknown }).__x),
      ).toBeUndefined();
    }

    await page.context().clearCookies();
    await loginAs(page, "eddie");
    const response = await page.goto(VARIANTS);
    expect(response?.status()).toBe(403);
    await expect(page.getByText("You don't have access to this page")).toBeVisible();
  },
);
