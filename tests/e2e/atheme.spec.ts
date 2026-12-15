import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import type { Page } from "./fixture.ts";
import { expect, expectNoSeriousA11yViolations, ids, loginAs, test } from "./fixture.ts";

function brandFile(name: string): Buffer {
  return readFileSync(fileURLToPath(new URL(`../../docs/brand/${name}`, import.meta.url)));
}

test("AC-ATHEME-10 the sign-in logo follows the colour scheme", async ({ browser, baseURL }) => {
  for (const [scheme, shown, file] of [
    ["light", "logo-light", "oxleaf-logo.svg"],
    ["dark", "logo-dark", "oxleaf-logo-dark.svg"],
  ] as const) {
    const context = await browser.newContext({ baseURL: baseURL ?? "", colorScheme: scheme });
    try {
      const page = await context.newPage();
      const responses = new Map<string, Buffer>();
      page.on("response", (response) => {
        if (response.url().endsWith(".svg")) {
          void response.body().then(
            (body) => responses.set(new URL(response.url()).pathname, body),
            () => {},
          );
        }
      });
      await page.goto("/admin/login");
      await expect(page.getByRole("heading", { level: 1 })).toHaveText("Sign in to Oxleaf");

      const logos = page.locator("main img[data-brand]");
      await expect(logos).toHaveCount(2);
      const visible = [];
      for (const logo of await logos.all()) {
        const display = await logo.evaluate((element) => getComputedStyle(element).display);
        if (display !== "none") visible.push(logo);
      }
      expect(visible, scheme).toHaveLength(1);
      const logo = visible[0];
      if (logo === undefined) throw new Error("no visible logo");
      await expect(logo).toHaveAttribute("data-brand", shown);
      await expect(logo).toHaveAttribute("alt", "");
      const box = await logo.boundingBox();
      expect(box?.height, scheme).toBe(32);
      const src = new URL((await logo.getAttribute("src")) ?? "", page.url()).pathname;
      await expect.poll(() => responses.has(src)).toBe(true);
      expect(responses.get(src)?.equals(brandFile(file)), `${src} is ${file}`).toBe(true);
    } finally {
      await context.close();
    }
  }
});

/** Opens an admin screen and waits for its heading. */
async function openScreen(page: Page, url: string, title: string): Promise<void> {
  await page.goto(url);
  await expect(page.getByRole("heading", { level: 1 })).toHaveText(title);
}

test(
  "AC-ATHEME-09 the dark theme passes the axe scan on five screens",
  { tag: "@a11y" },
  async ({ page }) => {
    await loginAs(page, "ada");
    await openScreen(page, "/admin/account", "Account settings");
    await page
      .getByRole("radiogroup", { name: "Theme" })
      .getByRole("radio", { name: "Dark" })
      .check();
    await expect(page.locator("html")).toHaveAttribute("data-theme", "dark");
    // The page shows the theme at once; leaving before the save lands would lose it.
    await expect(
      page
        .getByRole("region", { name: "Notifications" })
        .getByText("Preferences saved", { exact: true }),
    ).toBeVisible();

    const screens = [
      ["/admin/account", "Account settings"],
      ["/admin/sites/demo-en/panels/pages", "Pages"],
      [`/admin/assets/${ids["asset.heroMountains"] ?? ""}`, "hero-mountains.jpg"],
      ["/admin/trash", "Trash"],
      ["/admin/users", "Users"],
    ] as const;
    for (const [url, title] of screens) {
      await test.step(`axe: ${title} in dark`, async () => {
        await openScreen(page, url, title);
        await expect(page.locator("html")).toHaveAttribute("data-theme", "dark");
        await expect(page.getByRole("main").getByRole("heading", { level: 1 })).toBeVisible();
        await expectNoSeriousA11yViolations(page);
      });
    }
  },
);
