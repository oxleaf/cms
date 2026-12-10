import type { Page } from "./fixture.ts";
import { expect, ids, test } from "./fixture.ts";

/** Waits until the Inertia client has taken over the page: it keeps its page in the history state. */
async function hydrated(page: Page): Promise<void> {
  await page.waitForFunction(() => {
    const state: unknown = window.history.state;
    return typeof state === "object" && state !== null && "page" in state;
  });
}

test("AC-INERTIA-22 an article rendered on the server carries its fields and its head", async ({
  page,
  staticHtml,
}) => {
  const response = await page.request.get("/news/hello-oxleaf");

  expect(response.status()).toBe(200);
  const html = await staticHtml(await response.text());
  await expect(html.locator("h1")).toHaveText("Hello Oxleaf");
  await expect(html.locator('[data-oxleaf-field="summary"]')).toHaveText("Our first article.");
  await expect(html.locator('[data-oxleaf-field="body"] p')).toHaveText("Welcome to Oxleaf.");
  await expect(html).toHaveTitle("Hello Oxleaf");
});

test(
  "AC-INERTIA-20 the About page renders its blocks in order, the quote and the main menu",
  { tag: "@renderer" },
  async ({ page }) => {
    await page.goto("/about");

    await expect(page.locator("h1")).toHaveCount(1);
    await expect(page.locator("h1")).toHaveText("About us");
    await expect
      .poll(() =>
        page
          .locator("[data-oxleaf-block]")
          .evaluateAll((elements) =>
            elements.map((element) => element.getAttribute("data-oxleaf-block")),
          ),
      )
      .toEqual([
        "hero",
        "text",
        "columns",
        "column",
        "text",
        "column",
        "text",
        "image",
        "quote",
        "cta",
      ]);
    const quote = page.locator(`[data-oxleaf-uid="${ids["uid.aboutQuote"] ?? ""}"]`);
    await expect(quote).toHaveJSProperty("tagName", "BLOCKQUOTE");
    await expect(quote).toContainText("Fast to run, fast to ship.");
    await expect(page.getByRole("navigation", { name: "Main menu" }).getByRole("link")).toHaveText([
      "Home",
      "About us",
      "News",
    ]);
  },
);

test(
  "AC-INERTIA-21 a menu link is an Inertia visit that applies the next page's head",
  { tag: "@renderer" },
  async ({ page }) => {
    await page.goto("/news/hello-oxleaf");
    await hydrated(page);
    await expect(page).toHaveTitle("Hello Oxleaf");
    await page.evaluate(() => {
      (window as unknown as Record<string, unknown>)["__oxleafMarker"] = 1;
    });

    await page
      .getByRole("navigation", { name: "Main menu" })
      .getByRole("link", { name: "About us", exact: true })
      .click();

    await expect(page).toHaveURL((url) => url.pathname === "/about");
    await expect(page.locator("h1")).toHaveText("About us");
    await expect(page).toHaveTitle("About us");
    expect(
      await page.evaluate(() => (window as unknown as Record<string, unknown>)["__oxleafMarker"]),
    ).toBe(1);
  },
);
