import type { Page } from "./fixture.ts";
import { actAs, expect, ids, loginAs, test } from "./fixture.ts";

const NEW_ARTICLE = `/admin/sites/demo-en/leaves/new?type=article&parent=${ids["leaf.news"]}`;

async function openNewArticle(page: Page): Promise<void> {
  await page.goto(NEW_ARTICLE);
  await expect(page.getByRole("heading", { level: 1, name: "Add article" })).toBeVisible();
}

/** AC-CREATE-03's steps: the article "Draft idea" saved from the create screen. */
async function createDraftIdea(page: Page): Promise<void> {
  await openNewArticle(page);
  await page.getByLabel("Title").fill("Draft idea");
  await page.getByRole("button", { name: "Save", exact: true }).click();
  await expect(page).toHaveURL(/\/admin\/sites\/demo-en\/leaves\/[0-9a-f-]{36}$/);
}

test("AC-CREATE-01 Add article opens the create screen with the title focused", async ({
  page,
}) => {
  await loginAs(page, "ada");
  await page.goto("/admin/sites/demo-en/panels/news");
  await page.getByRole("button", { name: "Add article" }).click();

  await expect(page).toHaveURL(/\/admin\/sites\/demo-en\/leaves\/new\?/);
  const url = new URL(page.url());
  expect(url.searchParams.get("type")).toBe("article");
  expect(url.searchParams.get("parent")).toBe(ids["leaf.news"]);
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Add article");
  await expect(page).toHaveTitle("Add article · English · Oxleaf");
  await expect(page.getByLabel("Title")).toBeFocused();
});

test("AC-CREATE-02 the slug follows the title until it is edited", async ({ page }) => {
  await loginAs(page, "ada");
  await openNewArticle(page);

  await page.getByLabel("Title").fill("My first post");
  await expect(page.getByLabel("Slug")).toHaveValue("my-first-post");
  await page.getByLabel("Slug").fill("custom");
  await page.getByLabel("Title").fill("Other");

  await expect(page.getByLabel("Slug")).toHaveValue("custom");
});

test("AC-CREATE-03 saving creates a draft and opens it", async ({ page }) => {
  await loginAs(page, "ada");

  await createDraftIdea(page);

  await expect(page.getByRole("status").filter({ hasText: "Article created" })).toBeVisible();
  await expect(page.getByRole("main").getByText("Draft", { exact: true }).first()).toBeVisible();
  await page.goto("/admin/sites/demo-en/panels/news?q=Draft%20idea");
  const rows = page.getByRole("table").getByRole("rowgroup").nth(1).getByRole("row");
  await expect(rows).toHaveCount(1);
  await expect(rows.getByRole("link")).toHaveText("Draft idea");
  await expect(rows.getByText("Draft", { exact: true })).toBeVisible();
});

test("AC-CREATE-04 a new leaf is disabled on the group's other sites", async ({ page }) => {
  await loginAs(page, "ada");
  await createDraftIdea(page);
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Draft idea");

  await page.getByRole("button", { name: /^Switch site, current:/ }).click();
  await page.getByRole("menuitemradio", { name: "Nederlands · nl" }).click();

  await expect(page).toHaveURL(/\/admin\/sites\/demo-nl\/leaves\//);
  await expect(page.getByText("This item isn't enabled on Nederlands.")).toBeVisible();
  await expect(page.getByRole("main").getByText("Disabled", { exact: true })).toBeVisible();
});

test("AC-CREATE-05 a slug taken by a sibling is shown at the slug field", async ({ page }) => {
  await loginAs(page, "ada");
  await openNewArticle(page);

  await page.getByLabel("Title").fill("Hello Oxleaf");
  await page.getByLabel("Slug").fill("hello-oxleaf");
  await page.getByRole("button", { name: "Save", exact: true }).click();

  await expect(
    page.getByText("Another item at this level already uses this URL.", { exact: true }),
  ).toBeVisible();
  await expect(page.getByLabel("Slug")).toHaveAccessibleDescription(
    "Another item at this level already uses this URL.",
  );
  expect(page.url()).toContain("/leaves/new");
});

test("AC-CREATE-06 a type the parent does not allow cannot be created there", async ({ page }) => {
  await loginAs(page, "ada");
  await page.goto(`/admin/sites/demo-en/leaves/new?type=settings&parent=${ids["leaf.news"]}`);

  await expect(page.getByRole("heading", { level: 1 })).toHaveText(
    "This item can't be created here",
  );
});

test("AC-CREATE-07 a translator may not open the create screen", async ({ page }) => {
  await loginAs(page, "tess");
  await page.goto(`/admin/sites/demo-nl/leaves/new?type=article&parent=${ids["leaf.news"]}`);

  await expect(page.getByRole("heading", { level: 1 })).toHaveText(
    "Je hebt geen toegang tot deze pagina",
  );
});

test("AC-CREATE-09 Cancel with a filled title asks before leaving", async ({ page }) => {
  await loginAs(page, "ada");
  await openNewArticle(page);
  await page.getByLabel("Title").fill("Unsaved idea");

  await page.getByRole("button", { name: "Cancel" }).click();

  await expect(page.getByRole("alertdialog", { name: "Leave without saving?" })).toBeVisible();
  expect(page.url()).toContain("/leaves/new");
});

test("AC-CREATE-08 Save and publish creates and publishes an article with a category from the picker", async ({
  page,
}) => {
  await loginAs(page, "paula");
  await openNewArticle(page);
  await page.getByLabel("Title").fill("Launch");
  await page
    .getByRole("group", { name: "Category", exact: true })
    .getByRole("button", { name: "Choose category" })
    .click();
  await page
    .getByRole("dialog", { name: "Choose category" })
    .getByRole("option", { name: "Product" })
    .click();
  await expect(page.getByRole("group", { name: "Category", exact: true })).toContainText("Product");
  await page.getByLabel("Published at").fill("2026-12-01T10:00");

  await page.getByRole("button", { name: "Save and publish" }).click();

  await expect(page.getByRole("status").filter({ hasText: "Published on English" })).toBeVisible();
  await expect(page).toHaveURL(/\/admin\/sites\/demo-en\/leaves\/[0-9a-f-]{36}$/);
  // The action bar's badge comes before the form, where the category row has a badge too.
  await expect(
    page.getByRole("main").getByText("Published", { exact: true }).first(),
  ).toBeVisible();
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Launch");
});

test("AC-AFORM-48 a publish refused after the create opens the new article with the reason", async ({
  page,
  request,
}) => {
  const seasonal = (await actAs(request, "ada", "leaf_create", {
    site: "demo-en",
    parent: ids["leaf.categories"],
    content_type: "category",
    fields: { title: "Seasonal" },
  })) as { leaf: string };
  await loginAs(page, "paula");
  await openNewArticle(page);
  await page.getByLabel("Title").fill("Launch");
  await page
    .getByRole("group", { name: "Category", exact: true })
    .getByRole("button", { name: "Choose category" })
    .click();
  await page
    .getByRole("dialog", { name: "Choose category" })
    .getByRole("option", { name: "Seasonal" })
    .click();
  await expect(page.getByRole("group", { name: "Category", exact: true })).toContainText(
    "Seasonal",
  );
  await page.getByLabel("Published at").fill("2026-12-01T10:00");
  // The category goes to the trash after it was chosen: the create passes, the publish does not.
  await actAs(request, "ada", "leaf_delete", { leaf: seasonal.leaf });

  await page.getByRole("button", { name: "Save and publish" }).click();

  await expect(page).toHaveURL(/\/admin\/sites\/demo-en\/leaves\/[0-9a-f-]{36}$/);
  await expect(page.getByRole("status").filter({ hasText: "Article created" })).toBeVisible();
  await expect(
    page.getByRole("heading", { level: 2, name: "Fix 1 problem before publishing" }),
  ).toBeVisible();
  await expect(
    page.getByRole("link", { name: "Category: Remove the missing item or choose another." }),
  ).toBeVisible();
  await expect(page.getByRole("textbox", { name: "Title" })).toHaveValue("Launch");
  await expect(page.getByRole("status").filter({ hasText: "Published on English" })).toHaveCount(0);
});
