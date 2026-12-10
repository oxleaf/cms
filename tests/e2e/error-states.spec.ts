import { expect, loginAs, setFault, test } from "./fixture.ts";

test("AC-ERR-02 a slow screen load shows a busy skeleton, then the screen", async ({
  page,
  request,
}) => {
  await loginAs(page, "ada");
  await page.goto("/admin/sites/demo-en/panels/pages");
  await expect(page.getByRole("heading", { level: 1, name: "Pages" })).toBeVisible();
  await setFault(request, { target: "panel.load", delayMs: 1000 });

  await page.getByRole("navigation", { name: "Main" }).getByRole("link", { name: "News" }).click();

  await expect(page.getByRole("main").locator('[aria-busy="true"]').first()).toBeAttached({
    timeout: 700,
  });
  const rows = page.getByRole("table").getByRole("rowgroup").nth(1).getByRole("row");
  await expect(rows).toHaveCount(20, { timeout: 3000 });
  await expect(page.locator('[aria-busy="true"]')).toHaveCount(0);
});
