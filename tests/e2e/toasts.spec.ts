import type { Page } from "./fixture.ts";
import { clearFaults, expect, FIXTURE_NOW, ids, loginAs, setFault, test } from "./fixture.ts";

const HELLO = `/admin/sites/demo-en/leaves/${ids["leaf.helloOxleaf"]}`;

async function openHello(page: Page): Promise<void> {
  await page.goto(HELLO);
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Hello Oxleaf");
}

test("AC-TOAST-01 a success toast goes after 5 seconds; the save state stays", async ({ page }) => {
  await page.clock.install({ time: FIXTURE_NOW });
  await loginAs(page, "ada");
  await openHello(page);
  await page.getByRole("textbox", { name: "Title" }).fill("Hello Oxleaf, saved");
  await page.getByRole("button", { name: "Save", exact: true }).click();
  const toast = page.getByRole("status").filter({ hasText: "Changes saved" });
  await expect(toast).toBeVisible();

  await page.clock.runFor(5100);

  await expect(toast).toHaveCount(0);
  await expect(page.getByRole("status").filter({ hasText: "Saved at 13:00" })).toBeVisible();
});

test("AC-TOAST-02 an error toast stays until it is dismissed", async ({ page, request }) => {
  await page.clock.install({ time: FIXTURE_NOW });
  await loginAs(page, "ada");
  await openHello(page);
  await setFault(request, { target: "leaf.save", status: 500 });
  await page.getByRole("textbox", { name: "Title" }).fill("Hello Oxleaf, edited");
  await page.getByRole("button", { name: "Save", exact: true }).click();
  const toast = page
    .getByRole("alert")
    .filter({ hasText: "Couldn't save. Your changes are still here." });
  await expect(toast).toBeVisible();
  await clearFaults(request);

  await page.clock.runFor(30_000);

  await expect(toast).toBeVisible();
  await expect(toast.getByRole("button", { name: "Dismiss" })).toBeVisible();
});

test("AC-TOAST-03 a toast never takes focus", async ({ page }) => {
  await loginAs(page, "ada");
  await openHello(page);
  const title = page.getByRole("textbox", { name: "Title" });
  await title.fill("Hello Oxleaf, focused");
  await expect(title).toBeFocused();

  await page.keyboard.press("ControlOrMeta+S");

  await expect(page.getByRole("status").filter({ hasText: "Changes saved" })).toBeVisible();
  await expect(title).toBeFocused();
});
