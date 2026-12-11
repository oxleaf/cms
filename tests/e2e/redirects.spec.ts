import type { Locator, Page } from "./fixture.ts";
import { expect, loginAs, test } from "./fixture.ts";

const REDIRECTS = "/admin/sites/demo-en/redirects";

function heading(page: Page): Locator {
  return page.getByRole("heading", { level: 1 });
}

function toast(page: Page, text: string): Locator {
  return page.getByRole("region", { name: "Notifications" }).getByText(text, { exact: true });
}

function table(page: Page): Locator {
  return page.getByRole("main").getByRole("table");
}

function bodyRows(page: Page): Locator {
  return table(page).getByRole("rowgroup").nth(1).getByRole("row");
}

/** The texts of every body row, by column header, without the row controls' column. */
async function rows(page: Page): Promise<Array<Record<string, string>>> {
  const headers = (await table(page).getByRole("columnheader").allTextContents()).map((h) =>
    h.trim(),
  );
  const out = [];
  for (const row of await bodyRows(page).all()) {
    const cells = (await row.getByRole("cell").allTextContents()).map((c) => c.trim());
    out.push(
      Object.fromEntries(
        headers
          .map((header, index) => [header, cells[index] ?? ""] as const)
          .filter(([header]) => ["From", "To", "Type", "Origin"].includes(header)),
      ),
    );
  }
  return out;
}

async function openRedirects(page: Page, url = REDIRECTS): Promise<void> {
  await page.goto(url);
  await expect(heading(page)).toHaveText("Redirects");
}

function dialog(page: Page): Locator {
  return page.getByRole("dialog", { name: "New redirect" });
}

/** Opens "New redirect" and fills "From". */
async function newRedirect(page: Page, from: string): Promise<Locator> {
  await page.getByRole("button", { name: "New redirect" }).click();
  const form = dialog(page);
  await expect(form).toBeVisible();
  await form.getByRole("textbox", { name: "From" }).fill(from);
  return form;
}

/** Chooses a page as the redirect's target in the link field "To". */
async function chooseTarget(page: Page, form: Locator, title: string): Promise<void> {
  await form.getByRole("button", { name: "Choose page" }).click();
  const picker = page.getByRole("dialog", { name: "Choose page" });
  await picker.getByRole("searchbox", { name: "Search" }).fill(title.split(" ")[0] ?? title);
  await picker.getByRole("option", { name: new RegExp(`^${title}`) }).click();
  await expect(picker).toHaveCount(0);
}

test("AC-REDIR-01 the redirects list shows the manual and the automatic redirect", async ({
  page,
}) => {
  await loginAs(page, "ada");
  await openRedirects(page);

  await expect(bodyRows(page)).toHaveCount(2);
  expect(await rows(page)).toEqual([
    { From: "/old-contact", To: "/contact", Type: "301 Permanent", Origin: "Manual" },
    { From: "/about-us", To: "About us (/about)", Type: "301 Permanent", Origin: "Automatic" },
  ]);
});

test("AC-REDIR-02 Manual keeps the manual redirects", async ({ page }) => {
  await loginAs(page, "ada");
  await openRedirects(page);

  await page
    .getByRole("radiogroup", { name: "Origin" })
    .getByRole("radio", { name: "Manual" })
    .check();

  await expect(page).toHaveURL(/[?&]origin=manual(&|$)/);
  await expect(bodyRows(page)).toHaveCount(1);
  expect((await rows(page))[0]?.["From"]).toBe("/old-contact");
});

test("AC-REDIR-03 a manual redirect to a page answers with its type", async ({ page, request }) => {
  await loginAs(page, "ada");
  await openRedirects(page);

  const form = await newRedirect(page, "/promo");
  await chooseTarget(page, form, "Spring campaign");
  await form.getByRole("combobox", { name: "Type" }).click();
  await page.getByRole("option", { name: "302 Temporary", exact: true }).click();
  await form.getByRole("button", { name: "Save", exact: true }).click();

  await expect(toast(page, "Redirect created")).toBeVisible();
  await expect(form).toHaveCount(0);
  expect(await rows(page)).toContainEqual({
    From: "/promo",
    To: "Spring campaign (/spring-campaign)",
    Type: "302 Temporary",
    Origin: "Manual",
  });
  const response = await request.get("/promo", { maxRedirects: 0 });
  expect(response.status()).toBe(302);
  expect(response.headers()["location"]).toMatch(/\/spring-campaign$/);
});

test("AC-REDIR-04 a path a page uses can't be redirected", async ({ page }) => {
  await loginAs(page, "ada");
  await openRedirects(page);

  const form = await newRedirect(page, "/about");
  await chooseTarget(page, form, "Contact");
  await form.getByRole("button", { name: "Save", exact: true }).click();

  await expect(form.getByText("A page already uses this path.")).toBeVisible();
});

test("AC-REDIR-05 a path must start with a slash", async ({ page }) => {
  await loginAs(page, "ada");
  await openRedirects(page);

  const form = await newRedirect(page, "promo");
  await chooseTarget(page, form, "Contact");
  await form.getByRole("button", { name: "Save", exact: true }).click();

  await expect(form.getByText("Start the path with /.")).toBeVisible();
});

test("AC-REDIR-06 a deleted redirect stops answering", async ({ page, request }) => {
  await loginAs(page, "ada");
  await openRedirects(page);

  await page.getByRole("button", { name: "Actions for /old-contact" }).click();
  await page.getByRole("menuitem", { name: "Delete" }).click();
  const confirm = page.getByRole("alertdialog", { name: "Delete the redirect from /old-contact?" });
  await confirm.getByRole("button", { name: "Delete", exact: true }).click();

  await expect(bodyRows(page)).toHaveCount(1);
  expect((await rows(page)).map((row) => row["From"])).toEqual(["/about-us"]);
  const response = await request.get("/old-contact", { maxRedirects: 0 });
  expect(response.status()).toBe(404);
});

test("AC-REDIR-07 an editor sees the redirects without controls", async ({ page }) => {
  await loginAs(page, "eddie");
  await openRedirects(page);

  await expect(bodyRows(page)).toHaveCount(2);
  await expect(page.getByRole("button", { name: "New redirect" })).toHaveCount(0);
  await expect(bodyRows(page).getByRole("button")).toHaveCount(0);
  await expect(table(page).getByRole("columnheader", { name: "Actions" })).toHaveCount(0);
});

test("AC-REDIR-08 a site without redirects shows its empty state", async ({ page }) => {
  await loginAs(page, "ada");
  await openRedirects(page, "/admin/sites/demo-nl/redirects");

  await expect(page.getByText("No redirects on Nederlands yet.", { exact: true })).toBeVisible();
  await expect(table(page)).toHaveCount(0);
});

test("AC-REDIR-09 an automatic redirect follows its leaf's later move", async ({
  page,
  request,
}) => {
  await loginAs(page, "paula");
  await page.goto("/admin/sites/demo-en/panels/pages");
  const tree = page.getByRole("tree", { name: "Pages" });
  await expect(tree.getByRole("treeitem", { name: "About us", exact: true })).toBeVisible();
  await page.getByRole("button", { name: "Actions for About us" }).click();
  await page.getByRole("menuitem", { name: "Move…" }).click();
  const move = page.getByRole("dialog", { name: "Move About us" });
  await move.getByRole("combobox", { name: "New parent" }).fill("Services");
  await page.getByRole("option", { name: /^Services\b/ }).click();
  await move.getByRole("button", { name: "Continue" }).click();
  await move.getByRole("button", { name: "Move", exact: true }).click();
  await expect(move).toHaveCount(0);
  await expect(page.getByRole("region", { name: "Notifications" })).toContainText(
    "About us moved.",
  );

  const response = await request.get("/about-us", { maxRedirects: 0 });
  expect(response.status()).toBe(301);
  expect(response.headers()["location"]).toMatch(/\/services\/about$/);
});

test("AC-REDIR-10 searching filters by path and says when nothing matches", async ({ page }) => {
  await loginAs(page, "ada");
  await openRedirects(page);

  const search = page.getByRole("searchbox", { name: "Search redirects" });
  await search.fill("old");
  await expect(page).toHaveURL(/[?&]q=old(&|$)/);
  await expect(bodyRows(page)).toHaveCount(1);
  expect((await rows(page))[0]?.["From"]).toBe("/old-contact");

  await search.fill("zzz");
  await expect(page.getByText("No redirects match these filters.", { exact: true })).toBeVisible();
  await expect(table(page)).toHaveCount(0);
});

test("AC-REDIR-11 managing redirects applies within the assignment's scope", async ({ page }) => {
  await loginAs(page, "bob");
  await openRedirects(page, "/admin/sites/brand-b-en/redirects");
  await expect(page.getByRole("button", { name: "New redirect" })).toBeVisible();

  const response = await page.goto(REDIRECTS);
  expect(response?.status()).toBe(403);
  await expect(heading(page)).toHaveText("You don't have access to this page");
});
