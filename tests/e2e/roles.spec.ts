import type { Locator, Page } from "./fixture.ts";
import { expect, loginAs, test } from "./fixture.ts";

function heading(page: Page): Locator {
  return page.getByRole("heading", { level: 1 });
}

/** The body rows of a table. */
function bodyRows(table: Locator): Locator {
  return table.getByRole("rowgroup").nth(1).getByRole("row");
}

test("AC-ROLE-01 the roles list says roles live in code and counts their users", async ({
  page,
}) => {
  await loginAs(page, "ada");
  await page.goto("/admin/roles");
  await expect(heading(page)).toHaveText("Roles");

  await expect(
    page.getByText("Roles are defined in code. To change them, edit your app and deploy.", {
      exact: true,
    }),
  ).toBeVisible();
  const table = page.getByRole("table", { name: "Roles" });
  const rows = bodyRows(table);
  await expect(rows.getByRole("link")).toHaveText([
    "Administrator",
    "Publisher",
    "Editor",
    "Translator",
    "Viewer",
  ]);
  const headers = (await table.getByRole("columnheader").allTextContents()).map((h) => h.trim());
  const users = headers.indexOf("Users");
  expect(users).toBeGreaterThanOrEqual(0);
  const counts: string[] = [];
  for (const row of await rows.all()) {
    counts.push(((await row.getByRole("cell").nth(users).textContent()) ?? "").trim());
  }
  expect(counts).toEqual(["1", "2", "4", "1", "1"]);
});

test("AC-ROLE-02 a role's detail lists its leaf actions and has no controls", async ({ page }) => {
  await loginAs(page, "ada");
  await page.goto("/admin/roles/editor");
  await expect(heading(page)).toHaveText("Editor");
  const crumbs = page.getByRole("navigation", { name: "Breadcrumbs" });
  await expect(crumbs.getByRole("listitem")).toHaveText(["Users", "Roles", "Editor"]);
  await expect(crumbs.getByRole("link")).toHaveText(["Users", "Roles"]);

  const actions = page.getByRole("table", { name: "Leaf actions" });
  for (const [action, cell] of [
    ["View", "Allowed"],
    ["Edit", "Allowed"],
    ["Publish", "Not allowed"],
    ["Delete", "Not allowed"],
    ["Move", "Not allowed"],
  ] as const) {
    const row = actions
      .getByRole("row")
      .filter({ has: page.getByRole("rowheader", { name: action, exact: true }) });
    await expect(row.getByRole("cell")).toHaveText(cell);
  }
  const main = page.getByRole("main");
  await expect(main.locator("input, select, textarea, button")).toHaveCount(0);
  await expect(main.locator('[role="switch"], [role="checkbox"], [role="combobox"]')).toHaveCount(
    0,
  );
});

test("AC-ROLE-03 a publisher is denied the roles", async ({ page }) => {
  await loginAs(page, "paula");
  const response = await page.goto("/admin/roles");

  expect(response?.status()).toBe(403);
  await expect(heading(page)).toHaveText("You don't have access to this page");
});
