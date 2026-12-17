import type { Locator, Page } from "./fixture.ts";
import { expect, ids, loginAs, test } from "./fixture.ts";

const NEWS = "/admin/sites/demo-en/panels/news";
const HELLO = `/admin/sites/demo-en/leaves/${ids["leaf.helloOxleaf"] ?? ""}`;
const NARROW_TEXT = "The Oxleaf admin is designed for screens at least 1024 pixels wide.";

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
    await expect(page.getByText(NARROW_TEXT)).toHaveCount(0);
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

test.describe("below the minimum supported viewport", () => {
  test.use({ viewport: { width: 900, height: 700 } });

  test("AC-RESP-03 a narrower screen shows the banner about the supported width", async ({
    page,
  }) => {
    await loginAs(page, "ada");
    await page.goto("/admin/sites/demo-en/panels/pages");
    await expect(heading(page)).toHaveText("Pages");

    await expect(page.getByText(NARROW_TEXT, { exact: true })).toBeVisible();
  });
});
