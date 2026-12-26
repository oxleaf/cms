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

  test("AC-RESP-02 Details opens over the form and gives the focus back", async ({ page }) => {
    await loginAs(page, "ada");
    await page.goto(HELLO);
    await expect(heading(page)).toHaveText("Hello Oxleaf");
    await expect(page.getByRole("button", { name: "Save", exact: true })).toBeInViewport({
      ratio: 1,
    });
    const open = page.getByRole("button", { name: "Details", exact: true });
    await expect(page.locator('[data-section="sites"]')).toBeHidden();

    await open.click();
    const details = page.getByRole("dialog", { name: "Details" });
    await expect(details.getByRole("button", { name: "Close" })).toBeFocused();
    for (const section of ["status", "url", "sites", "history"])
      await expect(details.locator(`[data-section="${section}"]`)).toBeVisible();
    // The form under it takes no focus and no press.
    const title = page.getByRole("textbox", { name: "Title" });
    await expect(title.locator("xpath=ancestor::*[@inert]")).toHaveCount(1);
    await expectNoSeriousA11yViolations(page);

    // The slug is part of the form: Mod+S saves it from here.
    await details.getByRole("textbox", { name: "Slug" }).fill("hello-again");
    await page.keyboard.press("ControlOrMeta+KeyS");
    await expect(page.getByRole("status").filter({ hasText: "Changes saved" })).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(details).toHaveCount(0);
    await expect(open).toBeFocused();

    await open.click();
    await expect(details).toBeVisible();
    await page.mouse.click(300, 400);
    await expect(details).toHaveCount(0);
  });

  test("AC-RESP-11 a slug problem in the summary opens Details at the slug", async ({ page }) => {
    await loginAs(page, "ada");
    await page.goto(HELLO);
    await expect(heading(page)).toHaveText("Hello Oxleaf");
    await page.getByRole("button", { name: "Details", exact: true }).click();
    const slug = page.getByRole("textbox", { name: "Slug" });
    await slug.fill("");
    // Saved from Details, which makes way for the summary.
    await page.keyboard.press("ControlOrMeta+KeyS");

    const summary = page.getByRole("region", { name: "1 problem to fix" });
    await expect(summary).toBeFocused();
    await summary.getByRole("link", { name: /^Slug: / }).click();

    await expect(page.getByRole("dialog", { name: "Details" })).toBeVisible();
    await expect(slug).toBeFocused();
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

test.describe("the editor on a phone", () => {
  test.use({ viewport: { width: 390, height: 844 } });

  /** The bar with the actions, pinned to the bottom. */
  const save = (page: Page) => page.getByRole("button", { name: "Save", exact: true });

  test("AC-RESP-09 the actions stay at the bottom and the preview covers the screen", async ({
    page,
  }) => {
    await loginAs(page, "ada");
    await page.goto(HELLO);
    await expect(heading(page)).toHaveText("Hello Oxleaf");
    const title = page.getByRole("textbox", { name: "Title" });
    const field = await title.boundingBox();
    await title.press("End");
    await title.pressSequentially(" again");
    await expect(page.getByRole("status").filter({ hasText: "Unsaved changes" })).toBeVisible();
    // The save state and "Save and publish" do not move the field under the caret.
    expect(await title.boundingBox()).toEqual(field);

    await page.evaluate(() => {
      window.scrollTo(0, 300);
    });
    for (const button of [save(page), page.getByRole("button", { name: "Save and publish" })])
      await expect(button).toBeInViewport({ ratio: 1 });

    const preview = page.getByRole("button", { name: "Preview", exact: true });
    await preview.click();
    const pane = page.getByRole("dialog", { name: "Preview", exact: true });
    await expect(pane.getByRole("button", { name: "Close preview" })).toBeFocused();
    expect(await pane.boundingBox()).toEqual({ x: 0, y: 0, width: 390, height: 844 });
    await expect(pane.locator("iframe").contentFrame().locator("h1")).toHaveText(
      "Hello Oxleaf again",
    );
    await expectNoSeriousA11yViolations(page);
    await page.keyboard.press("Escape");

    await expect(pane).toHaveCount(0);
    await expect(preview).toBeFocused();
    expect(await page.evaluate(() => window.scrollY)).toBe(300);
    await expect(title).toHaveValue("Hello Oxleaf again");

    // A preview left open does not cover the next item.
    await preview.click();
    await expect(pane).toBeVisible();
    await page.goto(HELLO);
    await expect(heading(page)).toHaveText("Hello Oxleaf");
    await expect(pane).toHaveCount(0);
  });

  for (const width of [360, 320]) {
    test(`AC-RESP-10 at ${String(width)} px Preview and Details are in More actions`, async ({
      page,
    }) => {
      await page.setViewportSize({ width, height: 792 });
      await loginAs(page, "ada");
      await page.goto(HELLO);
      await expect(heading(page)).toHaveText("Hello Oxleaf");
      await page.getByRole("textbox", { name: "Title" }).fill("Hello again");
      await expect(save(page)).toBeInViewport({ ratio: 1 });
      const publish = page.getByRole("button", { name: "Save and publish" });
      await expect(publish).toBeInViewport({ ratio: 1 });
      await expect(publish).toHaveText("Save and publish");
      expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(
        width,
      );
      const more = page.getByRole("button", { name: "More actions" });

      for (const name of ["Details", "Preview"]) {
        await expect(page.getByRole("button", { name, exact: true })).toHaveCount(0);
        await more.click();
        await page.getByRole("menuitem", { name, exact: true }).click();
        const layer = page.getByRole("dialog", { name, exact: true });
        await expect(layer.getByRole("button", { name: /^Close/ })).toBeFocused();
        await page.keyboard.press("Escape");
        await expect(layer).toHaveCount(0);
        await expect(more).toBeFocused();
      }
      await expect(page.getByRole("textbox", { name: "Title" })).toHaveValue("Hello again");
    });
  }

  test("AC-RESP-12 a reader keeps Preview and Details, and has no Save", async ({ page }) => {
    await page.setViewportSize({ width: 320, height: 792 });
    await loginAs(page, "tess");
    await page.goto(HELLO);
    await expect(heading(page)).toHaveText("Hello Oxleaf");

    await expect(page.getByRole("button", { name: "Voorbeeld", exact: true })).toBeInViewport();
    await expect(page.getByRole("button", { name: "Opslaan", exact: true })).toHaveCount(0);
    await page.getByRole("button", { name: "Details", exact: true }).click();
    await expect(page.getByRole("dialog", { name: "Details" })).toBeVisible();
  });
});

test("AC-RESP-13 an edit, its selection and its open slug survive a change of the width", async ({
  page,
}) => {
  await loginAs(page, "ada");
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto(HELLO);
  await expect(heading(page)).toHaveText("Hello Oxleaf");
  const title = page.getByRole("textbox", { name: "Title" });
  await title.fill("Hello wide world");
  await title.evaluate((input: HTMLInputElement) => {
    input.dataset["kept"] = "yes";
    input.setSelectionRange(6, 10);
  });

  for (const width of [1024, 390, 320, 768, 1440]) {
    await page.setViewportSize({ width, height: 900 });
    await expect(title).toBeFocused();
    await expect(title).toHaveAttribute("data-kept", "yes");
    expect(
      await title.evaluate((input: HTMLInputElement) => [input.selectionStart, input.selectionEnd]),
    ).toEqual([6, 10]);
  }
  await expect(title).toHaveValue("Hello wide world");

  // Details is one part of the screen, over it on a tablet and beside the form on a desktop.
  await page.setViewportSize({ width: 1024, height: 900 });
  await page.getByRole("button", { name: "Details", exact: true }).click();
  const slug = page.getByRole("textbox", { name: "Slug" });
  await slug.fill("hello-wide");
  await page.setViewportSize({ width: 1440, height: 900 });
  await expect(page.getByRole("complementary", { name: "Details" })).toBeVisible();
  await expect(slug).toBeFocused();
  await expect(slug).toHaveValue("hello-wide");
  await expect(title).toBeVisible();
});
