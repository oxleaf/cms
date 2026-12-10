import { expect, FIXTURE_PASSWORD, loginAs, test } from "./fixture.ts";

test("AC-ACCT-01 the admin language switches at once and stays after a reload", async ({
  page,
}) => {
  await loginAs(page, "ada");
  await page.goto("/admin/account");
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Account settings");

  await page.getByRole("combobox", { name: "Admin language" }).click();
  await page.getByRole("option", { name: "Nederlands", exact: true }).click();

  await expect(page.locator("html")).toHaveAttribute("lang", "nl");
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Accountinstellingen");
  await expect(
    page.getByRole("region", { name: "Meldingen" }).getByText("Voorkeuren opgeslagen"),
  ).toBeVisible();
  const sidebar = page.getByRole("navigation", { name: "Hoofdnavigatie" });
  await expect(sidebar.getByRole("link", { name: "Bestanden", exact: true })).toBeVisible();
  await expect(sidebar.getByRole("link", { name: "Assets", exact: true })).toHaveCount(0);

  await page.reload();
  await expect(page.locator("html")).toHaveAttribute("lang", "nl");
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Accountinstellingen");
  await expect(sidebar.getByRole("link", { name: "Bestanden", exact: true })).toBeVisible();
});

test("AC-ACCT-02 the theme applies at once, survives a reload and System follows the browser", async ({
  page,
}) => {
  await loginAs(page, "ada");
  await page.emulateMedia({ colorScheme: "light" });
  await page.goto("/admin/account");
  await page.getByRole("radio", { name: "Dark" }).check();

  await expect(page.locator("html")).toHaveAttribute("data-theme", "dark");
  await expect(page.getByRole("status").filter({ hasText: "Preferences saved" })).toBeVisible();
  await page.reload();
  await expect(page.locator("html")).toHaveAttribute("data-theme", "dark");
  await expect(page.getByRole("radio", { name: "Dark" })).toBeChecked();

  await page.getByRole("radio", { name: "System" }).check();
  await expect(page.locator("html")).toHaveAttribute("data-theme", "light");
});

test("AC-ACCT-03 a wrong current password is shown below the field", async ({ page }) => {
  await loginAs(page, "ada");
  await page.goto("/admin/account");
  await page.getByLabel("Current password").fill("not-the-password-1");
  await page.getByLabel("New password", { exact: true }).fill("another-pass-14");
  await page.getByLabel("Confirm new password").fill("another-pass-14");
  await page.getByRole("button", { name: "Change password" }).click();

  await expect(page.getByText("Your current password is incorrect.")).toBeVisible();
  await expect(page.getByLabel("Current password")).toHaveAccessibleDescription(
    "Your current password is incorrect.",
  );
  await expect(page.getByLabel("Current password")).toHaveAttribute("aria-invalid", "true");
});

test("AC-ACCT-04 a password change ends the user's other sessions", async ({
  page,
  browser,
  baseURL,
}) => {
  const other = await browser.newContext({ baseURL: baseURL ?? "" });
  try {
    const second = await other.newPage();
    await loginAs(page, "ada");
    await loginAs(second, "ada");
    await second.goto("/admin/sites/demo-en/panels/pages");
    await expect(second.getByRole("button", { name: "User menu, Ada Admin" })).toBeVisible();

    await page.goto("/admin/account");
    await page.getByLabel("Current password").fill(FIXTURE_PASSWORD);
    await page.getByLabel("New password", { exact: true }).fill("another-pass-14");
    await page.getByLabel("Confirm new password").fill("another-pass-14");
    await page.getByRole("button", { name: "Change password" }).click();
    await expect(page.getByRole("status").filter({ hasText: "Password changed" })).toBeVisible();

    await second.getByRole("button", { name: "User menu, Ada Admin" }).click();
    await second.getByRole("menuitem", { name: "Account settings" }).click();
    await expect(second).toHaveURL(/\/admin\/login/);
    expect(new URL(second.url()).pathname).toBe("/admin/login");
  } finally {
    await other.close();
  }
});

test("AC-ACCT-05 a changed name shows in the user menu", async ({ page }) => {
  await loginAs(page, "ada");
  await page.goto("/admin/account");
  await page.getByLabel("Name").fill("Ada Lovelace");
  await page.getByRole("button", { name: "Save profile" }).click();

  await expect(page.getByRole("button", { name: "User menu, Ada Lovelace" })).toBeVisible();
});
