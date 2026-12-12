import type { Locator, Page } from "./fixture.ts";
import { expect, ids, loginAs, test } from "./fixture.ts";

const HELLO = `/admin/sites/demo-en/leaves/${ids["leaf.helloOxleaf"]}`;

function shortcutsDialog(page: Page): Locator {
  return page.getByRole("dialog", { name: "Keyboard shortcuts", exact: true });
}

function toast(page: Page, text: string): Locator {
  return page.getByRole("region", { name: "Notifications" }).getByText(text, { exact: true });
}

async function open(page: Page, url: string, heading: string): Promise<void> {
  await page.goto(url);
  await expect(page.getByRole("heading", { level: 1 })).toHaveText(heading);
}

/** The browser reports Linux, as the CI browser does: Mod is Ctrl. */
async function asLinux(page: Page): Promise<void> {
  await page.addInitScript(() => {
    Object.defineProperty(Navigator.prototype, "platform", { get: () => "Linux x86_64" });
  });
}

test("AC-KEY-01 ? opens the shortcut map in the platform's form", async ({ page }) => {
  await asLinux(page);
  await loginAs(page, "ada");
  await open(page, "/admin/sites/demo-en/panels/news", "News");
  await expect.poll(() => page.evaluate(() => document.activeElement === document.body)).toBe(true);

  await page.keyboard.type("?");

  const dialog = shortcutsDialog(page);
  await expect(dialog).toBeVisible();
  await expect(dialog.getByRole("row").filter({ hasText: "Ctrl K" })).toContainText(
    "Open the command palette",
  );
  await expect(dialog.getByRole("row").filter({ hasText: "Ctrl S" })).toContainText(
    "Save and stay",
  );
});

test("AC-KEY-02 ? in a text field is typed, not a shortcut", async ({ page }) => {
  await loginAs(page, "ada");
  await open(page, HELLO, "Hello Oxleaf");
  // The shortcut works outside a field, so its chunk is loaded and it would open at once.
  await page.keyboard.type("?");
  await expect(shortcutsDialog(page)).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(shortcutsDialog(page)).toHaveCount(0);

  const title = page.getByRole("textbox", { name: "Title" });
  await title.click();
  await title.press("End");
  await page.keyboard.type("?");

  await expect(title).toHaveValue(/\?$/);
  await expect(title).toHaveValue("Hello Oxleaf?");
  await expect(shortcutsDialog(page)).toHaveCount(0);
  await expect(page.getByRole("dialog")).toHaveCount(0);
});

test("AC-KEY-03 Mod+S saves the asset detail", async ({ page }) => {
  await loginAs(page, "ada");
  await open(page, `/admin/assets/${ids["asset.office"] ?? ""}`, "office.png");
  const alt = page.getByRole("textbox", { name: "English (Oxleaf Demo)" });
  await alt.fill("Our office");

  await page.keyboard.press("ControlOrMeta+S");

  await expect(toast(page, "Asset saved")).toBeVisible();
  await page.reload();
  await expect(page.getByRole("textbox", { name: "English (Oxleaf Demo)" })).toHaveValue(
    "Our office",
  );
});

test("AC-KEY-04 the user menu opens the shortcut map and Escape returns to its button", async ({
  page,
}) => {
  await loginAs(page, "ada");
  await open(page, "/admin/sites/demo-en/panels/pages", "Pages");
  const menuButton = page.getByRole("button", { name: "User menu, Ada Admin" });
  await menuButton.click();

  await page.getByRole("menuitem", { name: "Keyboard shortcuts" }).click();
  await expect(shortcutsDialog(page)).toBeVisible();
  await page.keyboard.press("Escape");

  await expect(shortcutsDialog(page)).toHaveCount(0);
  await expect(menuButton).toBeFocused();
});
