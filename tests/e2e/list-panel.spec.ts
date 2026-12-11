import type { Locator, Page } from "./fixture.ts";
import { clearFaults, expect, loginAs, setFault, test } from "./fixture.ts";

const NEWS = "/admin/sites/demo-en/panels/news";

/** The body rows of the panel's table. */
function bodyRows(page: Page): Locator {
  return page.getByRole("table").getByRole("rowgroup").nth(1).getByRole("row");
}

/** The body row whose title link is `title`. */
function row(page: Page, title: string): Locator {
  return bodyRows(page).filter({ has: page.getByRole("link", { name: title, exact: true }) });
}

/** The title of each body row, in order. */
async function titles(page: Page): Promise<string[]> {
  return bodyRows(page)
    .getByRole("link")
    .allTextContents()
    .then((texts) => texts.map((text) => text.trim()));
}

async function openNews(page: Page, query = ""): Promise<void> {
  await page.goto(`${NEWS}${query}`);
  await expect(page.getByRole("heading", { level: 1, name: "News" })).toBeVisible();
}

async function choose(page: Page, select: string, option: string): Promise<void> {
  await page.getByRole("combobox", { name: select }).click();
  await page.getByRole("option", { name: option, exact: true }).click();
}

test("AC-LIST-01 the News panel lists 20 articles newest first", async ({ page }) => {
  await loginAs(page, "ada");
  await openNews(page);

  await expect(bodyRows(page)).toHaveCount(20);
  await expect(page.getByText("1–20 of 25")).toBeVisible();
  const listed = await titles(page);
  expect(listed[0]).toBe("Release notes 0.1");
  expect(listed[1]).toBe("Hello Oxleaf");
  await expect(row(page, "Release notes 0.1")).toContainText("5 Dec 2026");
  await expect(page.getByRole("columnheader", { name: "Published at" })).toHaveAttribute(
    "aria-sort",
    "descending",
  );
});

test("AC-LIST-02 rows show the status badge, dates and the related category", async ({ page }) => {
  await loginAs(page, "ada");
  await openNews(page);

  const hello = row(page, "Hello Oxleaf");
  await expect(hello).toContainText("Changed");
  await expect(hello).toContainText("21 Nov 2026, 09:30");
  await expect(hello).toContainText("Product");
  await page.getByRole("button", { name: "Next page" }).click();
  const winter = row(page, "Winter sale");
  await expect(winter).toContainText("Published");
  await expect(winter).toContainText("Unpublishes 1 Jan 2027, 00:00");
});

test("AC-LIST-03 Next page shows the last five articles", async ({ page }) => {
  await loginAs(page, "ada");
  await openNews(page);

  await page.getByRole("button", { name: "Next page" }).click();

  await expect(page).toHaveURL(/[?&]page=2/);
  await expect(bodyRows(page)).toHaveCount(5);
  await expect(page.getByText("21–25 of 25")).toBeVisible();
  await expect(page.getByText("Page 2 of 2")).toBeVisible();
  await expect(page.getByRole("button", { name: "Next page" })).toBeDisabled();
});

test("AC-LIST-04 the Title sort button sorts ascending, then descending", async ({ page }) => {
  await loginAs(page, "ada");
  await openNews(page);

  await page.getByRole("button", { name: "Title", exact: true }).click();
  await expect(page).toHaveURL(/[?&]sort=title(&|$)/);
  await expect(page.getByRole("columnheader", { name: "Title" })).toHaveAttribute(
    "aria-sort",
    "ascending",
  );
  await expect(bodyRows(page).first().getByRole("link")).toHaveText("Generated article 01");

  await page.getByRole("button", { name: "Title", exact: true }).click();
  await expect(page).toHaveURL(/[?&]sort=-title(&|$)/);
  await expect(bodyRows(page).first().getByRole("link")).toHaveText("Winter sale");
});

test("AC-LIST-05 searching filters the rows and writes q", async ({ page }) => {
  await loginAs(page, "ada");
  await openNews(page);

  await page.getByRole("searchbox", { name: "Search News" }).fill("winter");

  await expect(bodyRows(page)).toHaveCount(1, { timeout: 1000 });
  await expect(bodyRows(page).getByRole("link")).toHaveText("Winter sale");
  await expect(page).toHaveURL(/[?&]q=winter/);
});

test("AC-LIST-06 the Status filter lists the drafts", async ({ page }) => {
  await loginAs(page, "ada");
  await openNews(page);

  await choose(page, "Status", "Draft");

  await expect(page).toHaveURL(/[?&]status=draft/);
  await expect(bodyRows(page)).toHaveCount(1);
  await expect(bodyRows(page).getByRole("link")).toHaveText("Release notes 0.1");
});

test("AC-LIST-07 the Category filter lists the articles of one category", async ({ page }) => {
  await loginAs(page, "ada");
  await openNews(page);

  await choose(page, "Category", "Product");

  await expect(bodyRows(page)).toHaveCount(2);
  expect((await titles(page)).sort()).toEqual(["Hello Oxleaf", "Winter sale"]);
});

test("AC-LIST-08 a search without matches offers Clear filters", async ({ page }) => {
  await loginAs(page, "ada");
  await openNews(page);

  await page.getByRole("searchbox", { name: "Search News" }).fill("zzz");
  await expect(page.getByText("No articles match these filters.")).toBeVisible();
  await page.getByRole("button", { name: "Clear filters" }).click();

  await expect(bodyRows(page)).toHaveCount(20);
  expect(new URL(page.url()).searchParams.has("q")).toBe(false);
});

test("AC-LIST-09 an empty list panel shows its empty state", async ({ page }) => {
  await loginAs(page, "bob");
  await page.goto("/admin/sites/brand-b-en/panels/news");

  await expect(page.getByRole("heading", { name: "No articles yet" })).toBeVisible();
  await expect(page.getByRole("button", { name: "Add article" })).toBeVisible();
  await expect(page.getByRole("table")).toHaveCount(0);
});

test("AC-LIST-10 on Nederlands the list counts every article, disabled ones included", async ({
  page,
}) => {
  await loginAs(page, "ada");
  await page.goto("/admin/sites/demo-nl/panels/news");
  await expect(page.getByRole("heading", { level: 1, name: "News" })).toBeVisible();

  await expect(page.getByText("1–20 of 25")).toBeVisible();
  await expect(row(page, "Hallo Oxleaf")).toContainText("Published");
  let release = row(page, "Release notes 0.1");
  if ((await release.count()) === 0) {
    await page.getByRole("button", { name: "Next page" }).click();
    await expect(page.getByText("21–25 of 25")).toBeVisible();
    release = row(page, "Release notes 0.1");
  }
  await expect(release).toContainText("Disabled");
});

test("AC-LIST-11 bulk publish lists each item's problems and publishes the ready ones", async ({
  page,
}) => {
  await loginAs(page, "ada");
  await openNews(page);

  await page.getByRole("checkbox", { name: "Select Release notes 0.1" }).check();
  await page.getByRole("checkbox", { name: "Select Generated article 01" }).check();
  await page
    .getByRole("toolbar", { name: "Bulk actions" })
    .getByRole("button", { name: "Publish", exact: true })
    .click();

  const dialog = page.getByRole("dialog", { name: "Publish 2 items on English?" });
  const release = dialog.getByRole("listitem").filter({ hasText: "Release notes 0.1" });
  await expect(release).toContainText("Category: This field is required.");
  await expect(
    dialog.getByRole("listitem").filter({ hasText: "Generated article 01" }),
  ).toContainText("Ready");
  await dialog.getByRole("button", { name: "Publish 1 ready item" }).click();

  await expect(
    page.getByRole("status").filter({ hasText: "Published 1 of 2 items. 1 has problems." }),
  ).toBeVisible();
  await expect(row(page, "Release notes 0.1")).toContainText("Draft");
});

test("AC-LIST-12 an editor's bulk bar has no publish, unpublish or delete", async ({ page }) => {
  await loginAs(page, "eddie");
  await openNews(page);

  await page.getByRole("checkbox", { name: "Select Hello Oxleaf" }).check();

  const bar = page.getByRole("toolbar", { name: "Bulk actions" });
  await expect(bar.getByRole("button", { name: "Clear selection" })).toBeVisible();
  for (const name of ["Publish", "Unpublish", "Delete"]) {
    await expect(bar.getByRole("button", { name, exact: true })).toHaveCount(0);
  }
});

test("AC-LIST-13 a translator gets no Add article button", async ({ page }) => {
  await loginAs(page, "tess");
  await page.goto("/admin/sites/demo-nl/panels/news");
  await expect(page.getByRole("heading", { level: 1, name: "Nieuws" })).toBeVisible();
  await expect(page.getByRole("table")).toBeVisible();

  await expect(page.getByRole("button", { name: "Artikel toevoegen" })).toHaveCount(0);
  await expect(page.getByRole("button", { name: "Add article" })).toHaveCount(0);
});

test("AC-LIST-14 a failed panel load shows the inline error and Try again recovers", async ({
  page,
  request,
}) => {
  await loginAs(page, "ada");
  await page.goto("/admin/sites/demo-en/panels/pages");
  await expect(page.getByRole("heading", { level: 1, name: "Pages" })).toBeVisible();
  await setFault(request, { target: "panel.load", status: 500 });

  await page.getByRole("navigation", { name: "Main" }).getByRole("link", { name: "News" }).click();
  await expect(page.getByRole("alert")).toContainText("Couldn't load this page.");
  await clearFaults(request);
  await page.getByRole("button", { name: "Try again" }).click();

  await expect(bodyRows(page)).toHaveCount(20);
});

test("AC-LIST-15 a deep link with a status filter shows it in the select", async ({ page }) => {
  await loginAs(page, "ada");
  await openNews(page, "?status=draft&page=1");

  await expect(page.getByRole("combobox", { name: "Status" })).toHaveText(/Draft/);
  await expect(bodyRows(page)).toHaveCount(1);
});

test("AC-LIST-16 bulk unpublish turns the selected articles into drafts", async ({ page }) => {
  await loginAs(page, "paula");
  await openNews(page, "?page=2");

  await page.getByRole("checkbox", { name: "Select Winter sale" }).check();
  await page.getByRole("checkbox", { name: "Select Generated article 22" }).check();
  await page
    .getByRole("toolbar", { name: "Bulk actions" })
    .getByRole("button", { name: "Unpublish", exact: true })
    .click();
  await page
    .getByRole("dialog", { name: "Unpublish 2 items on English?" })
    .getByRole("button", { name: "Unpublish" })
    .click();

  await expect(page.getByRole("status").filter({ hasText: "Unpublished 2 items." })).toBeVisible();
  await expect(row(page, "Winter sale")).toContainText("Draft");
  await expect(row(page, "Generated article 22")).toContainText("Draft");
});

test("AC-LIST-18 a row is selected with the keyboard alone", async ({ page }) => {
  await loginAs(page, "ada");
  await openNews(page);

  const checkbox = page.getByRole("checkbox", { name: "Select Hello Oxleaf" });
  for (let presses = 0; presses < 80; presses += 1) {
    if (await checkbox.evaluate((element) => element === document.activeElement)) break;
    await page.keyboard.press("Tab");
  }
  await expect(checkbox).toBeFocused();
  await page.keyboard.press("Space");

  await expect(checkbox).toBeChecked();
  await expect(page.getByRole("toolbar", { name: "Bulk actions" })).toContainText("1 selected");
  await expect(page.getByRole("status").filter({ hasText: "1 selected" })).toHaveCount(1);
});

test("AC-LIST-17 bulk delete moves the free items to the trash and keeps the used ones", async ({
  page,
}) => {
  await loginAs(page, "paula");
  await openNews(page);

  await page.getByRole("button", { name: "Next page" }).click();
  await expect(page).toHaveURL(/[?&]page=2/);
  await page.getByRole("checkbox", { name: "Select Winter sale" }).check();
  await page.getByRole("checkbox", { name: "Select Generated article 22" }).check();
  await page
    .getByRole("toolbar", { name: "Bulk actions" })
    .getByRole("button", { name: "Delete", exact: true })
    .click();

  const dialog = page.getByRole("alertdialog", { name: "Move 2 items to the trash?" });
  await expect(dialog).toContainText(
    "This moves them to the trash on all sites in Oxleaf Demo. You can restore them for 30 days.",
  );
  await expect(dialog.getByRole("listitem").filter({ hasText: "Winter sale" })).toContainText(
    "Can't delete: used in 2 places",
  );
  await dialog.getByRole("button", { name: "Move to trash" }).click();

  await expect(
    page.getByRole("status").filter({ hasText: "Moved 1 item to the trash." }),
  ).toBeVisible();
  await page.goto(NEWS);
  await expect(page.getByText("1–20 of 24", { exact: true })).toBeVisible();
  await page.getByRole("button", { name: "Next page" }).click();
  await expect(bodyRows(page)).toHaveCount(4);
  expect(await titles(page)).not.toContain("Generated article 22");

  await page.goto("/admin/trash");
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Trash");
  const row = page
    .getByRole("main")
    .getByRole("table")
    .getByRole("row")
    .filter({ has: page.getByRole("button", { name: "Restore Generated article 22" }) });
  const cells = (await row.getByRole("cell").allTextContents()).map((cell) => cell.trim());
  expect(cells[0]).toBe("Generated article 22");
  expect(cells[3]).toBe("Paula Publisher");
});
