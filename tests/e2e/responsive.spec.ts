import type { Locator, Page } from "./fixture.ts";
import { expect, expectNoSeriousA11yViolations, ids, loginAs, test } from "./fixture.ts";

const NEWS = "/admin/sites/demo-en/panels/news";
const HELLO = `/admin/sites/demo-en/leaves/${ids["leaf.helloOxleaf"] ?? ""}`;

/** The middle of an element, for a press at the same point later. */
async function centre(locator: Locator): Promise<{ x: number; y: number }> {
  const box = await locator.boundingBox();
  if (box === null) throw new Error("the element has no box");
  return { x: box.x + box.width / 2, y: box.y + box.height / 2 };
}

function heading(page: Page): Locator {
  return page.getByRole("heading", { level: 1 });
}

test.describe("at the minimum supported viewport", () => {
  test.use({ viewport: { width: 1024, height: 768 } });

  test("AC-RESP-01 the News panel starts with the sidebar collapsed and fits the width", async ({
    page,
  }) => {
    await loginAs(page, "ada");
    await page.goto(NEWS);
    await expect(heading(page)).toHaveText("News");

    await expect(page.getByRole("button", { name: "Expand sidebar" })).toBeVisible();
    const rows = page
      .getByRole("main")
      .getByRole("table")
      .getByRole("rowgroup")
      .nth(1)
      .getByRole("row");
    await expect(rows).toHaveCount(20);
    for (const row of await rows.all()) await expect(row).toBeVisible();
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(
      1024,
    );
  });

  test("AC-RESP-02 the Details aside sits below the form in two columns and Save is in view", async ({
    page,
  }) => {
    await loginAs(page, "ada");
    await page.goto(HELLO);
    await expect(heading(page)).toHaveText("Hello Oxleaf");

    const title = await page.getByRole("textbox", { name: "Title" }).boundingBox();
    const aside = await page.getByRole("complementary", { name: "Details" }).boundingBox();
    expect(title).not.toBeNull();
    expect(aside).not.toBeNull();
    expect(aside?.y ?? 0).toBeGreaterThan((title?.y ?? 0) + (title?.height ?? 0));
    // The aside's sections stand in two columns: Sites to the right of Status.
    const details = page.getByRole("complementary", { name: "Details" });
    const status = await details.locator('[data-section="status"]').boundingBox();
    const sites = await details.locator('[data-section="sites"]').boundingBox();
    expect(sites?.x ?? 0).toBeGreaterThanOrEqual((status?.x ?? 0) + (status?.width ?? 0));
    expect(await page.evaluate(() => window.scrollY)).toBe(0);
    await expect(page.getByRole("button", { name: "Save", exact: true })).toBeInViewport({
      ratio: 1,
    });
  });
});

test.describe("the navigation on a tablet", () => {
  test.use({ viewport: { width: 900, height: 700 } });

  test("AC-RESP-03 the expanded sidebar lies over the content and its menus are usable", async ({
    page,
  }) => {
    await loginAs(page, "ada");
    await page.goto(NEWS);
    await expect(heading(page)).toHaveText("News");
    const before = await page.getByRole("main").boundingBox();

    await page.getByRole("button", { name: "Expand sidebar" }).click();

    const nav = page.getByRole("navigation", { name: "Main" });
    await expect(page.getByRole("button", { name: "Collapse sidebar" })).toBeVisible();
    expect((await nav.boundingBox())?.width).toBe(240);
    expect(await page.locator("#main").boundingBox()).toEqual(before);
    // What lies under it takes no focus and no press.
    await expect(page.locator("#main").locator("xpath=..")).toHaveAttribute("inert", "");
    await expectNoSeriousA11yViolations(page);
    await nav.getByRole("button", { name: /^Switch site, current:/ }).click();
    await page.getByRole("menuitemradio", { name: "Nederlands · nl" }).click();
    await expect(page).toHaveURL(/\/admin\/sites\/demo-nl\/panels\/news$/);
    await expect(page.getByRole("button", { name: "Expand sidebar" })).toBeVisible();
  });

  test("AC-RESP-04 Escape, a press outside and a link close the expanded sidebar", async ({
    page,
  }) => {
    await loginAs(page, "ada");
    await page.goto(NEWS);
    await expect(heading(page)).toHaveText("News");
    const expand = page.getByRole("button", { name: "Expand sidebar" });
    const collapse = page.getByRole("button", { name: "Collapse sidebar" });

    await expand.click();
    await expect(collapse).toBeVisible();
    // Escape closes an open menu first, then the sidebar.
    await page.getByRole("button", { name: "User menu, Ada Admin" }).click();
    await expect(page.getByRole("menu")).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(page.getByRole("menu")).toHaveCount(0);
    await expect(collapse).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(expand).toBeVisible();

    await expand.click();
    await page.mouse.click(700, 400);
    await expect(expand).toBeVisible();
    await expect(page).toHaveURL(/\/panels\/news$/);

    await expand.click();
    await page.getByRole("link", { name: "Pages", exact: true }).click();
    await expect(heading(page)).toHaveText("Pages");
    await expect(expand).toBeVisible();
    await expect(heading(page)).toBeFocused();
  });

  test("AC-RESP-05 expanding it on a tablet leaves the choice made on a wide screen", async ({
    page,
  }) => {
    await loginAs(page, "ada");
    await page.setViewportSize({ width: 1440, height: 900 });
    await page.goto(NEWS);
    const stored = page.waitForResponse((response) => response.url().endsWith("/session/ui-state"));
    await page.getByRole("button", { name: "Collapse sidebar" }).click();
    await stored;

    await page.setViewportSize({ width: 900, height: 700 });
    await page.getByRole("button", { name: "Expand sidebar" }).click();
    await expect(page.getByRole("button", { name: "Collapse sidebar" })).toBeVisible();
    await page.setViewportSize({ width: 1440, height: 900 });

    await expect(page.getByRole("button", { name: "Expand sidebar" })).toBeVisible();
    await page.setViewportSize({ width: 900, height: 700 });
    await expect(page.getByRole("button", { name: "Expand sidebar" })).toBeVisible();
    await page.setViewportSize({ width: 1440, height: 900 });
    await page.reload();
    await expect(page.getByRole("button", { name: "Expand sidebar" })).toBeVisible();
  });
});

for (const width of [1440, 900]) {
  test(`AC-RESP-06 the sidebar's button keeps its place and the focus at ${String(width)} px`, async ({
    page,
  }) => {
    await page.setViewportSize({ width, height: 800 });
    await loginAs(page, "ada");
    await page.goto(NEWS);
    await expect(heading(page)).toHaveText("News");
    const icon = page.locator('[data-icon="collapse"]');
    const button = page.getByRole("button", { name: /^(Expand|Collapse) sidebar$/ });
    const expanded = (await button.getAttribute("aria-expanded")) === "true";
    const place = await centre(icon);
    expect(place).toEqual({ x: 32, y: 800 - 98 });

    await button.focus();
    await page.keyboard.press("Enter");
    await expect(button).toHaveAttribute("aria-expanded", String(!expanded));
    await expect(button).toBeFocused();
    expect(await centre(icon)).toEqual(place);

    await page.mouse.click(place.x, place.y);
    await expect(button).toHaveAttribute("aria-expanded", String(expanded));
    await expect(button).toBeFocused();
  });
}

test.describe("the navigation on a phone", () => {
  test.use({ viewport: { width: 390, height: 844 } });

  test("AC-RESP-07 the menu button opens the navigation, which gives the focus back", async ({
    page,
  }) => {
    await loginAs(page, "ada");
    await page.goto(NEWS);
    await expect(heading(page)).toHaveText("News");
    const nav = page.getByRole("navigation", { name: "Main" });
    const menu = page.getByRole("button", { name: "Open menu" });
    await expect(nav).toHaveCount(0);

    await menu.click();
    await expect(nav).toBeVisible();
    await expect(nav.getByRole("button", { name: "Close menu" })).toBeFocused();
    await expectNoSeriousA11yViolations(page);
    await page.keyboard.press("Escape");
    await expect(nav).toHaveCount(0);
    await expect(menu).toBeFocused();

    await menu.click();
    await nav.getByRole("link", { name: "Pages", exact: true }).click();
    await expect(heading(page)).toHaveText("Pages");
    await expect(nav).toHaveCount(0);
    await expect(heading(page)).toBeFocused();
  });

  test("AC-RESP-08 the header holds the site, the search and the user menu, and a way back", async ({
    page,
  }) => {
    await loginAs(page, "ada");
    await page.goto(NEWS);
    await expect(heading(page)).toHaveText("News");
    const header = page.getByRole("banner");

    await header.getByRole("button", { name: "User menu, Ada Admin" }).click();
    await expect(page.getByRole("menuitem")).toHaveCount(3);
    await expectNoSeriousA11yViolations(page);
    await page.keyboard.press("Escape");
    await header.getByRole("button", { name: /^Search/ }).click();
    await expect(page.getByRole("dialog")).toBeVisible();
    await page.keyboard.press("Escape");

    await header.getByRole("button", { name: /^Switch site, current:/ }).click();
    await page.getByRole("menuitemradio", { name: "Nederlands · nl" }).click();
    await expect(page).toHaveURL(/\/admin\/sites\/demo-nl\/panels\/news$/);

    await page.goto(HELLO);
    await expect(heading(page)).toHaveText("Hello Oxleaf");
    await header.getByRole("link", { name: "News" }).click();
    await expect(heading(page)).toHaveText("News");
  });
});
