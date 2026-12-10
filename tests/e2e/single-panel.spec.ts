import { expect, ids, loginAs, test } from "./fixture.ts";

test("AC-SINGLE-01 a single panel on Nederlands opens its leaf there", async ({ page }) => {
  await loginAs(page, "ada");
  await page.goto("/admin/sites/demo-nl/panels/main-menu");

  await expect(page).toHaveURL(new RegExp(`/admin/sites/demo-nl/leaves/${ids["leaf.mainMenu"]}$`));
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Hoofdmenu");
});

test("AC-SINGLE-02 browser back after a single panel returns to the previous panel", async ({
  page,
}) => {
  await loginAs(page, "ada");
  await page.goto("/admin/sites/demo-en/panels/pages");
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Pages");

  await page
    .getByRole("navigation", { name: "Main" })
    .getByRole("link", { name: "Settings" })
    .click();
  await expect(page).toHaveURL(new RegExp(`/admin/sites/demo-en/leaves/${ids["leaf.settings"]}$`));
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Settings");
  await page.goBack();

  await expect(page).toHaveURL(/\/admin\/sites\/demo-en\/panels\/pages$/);
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Pages");
});
