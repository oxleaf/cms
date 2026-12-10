import type { Page } from "./fixture.ts";
import { actions, expect, ids, loginAs, setFault, test } from "./fixture.ts";

const HELLO = `/admin/sites/demo-en/leaves/${ids["leaf.helloOxleaf"]}`;

/** AC-VAL-04's steps: a meta title over its maximum, saved from the Content tab. */
async function saveTooLongMetaTitle(page: Page): Promise<void> {
  await page.goto(HELLO);
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Hello Oxleaf");
  await page.getByRole("tab", { name: "SEO" }).click();
  await page.getByLabel("Meta title").fill("a".repeat(61));
  await page.getByRole("tab", { name: "Content" }).click();
  await page.keyboard.press("ControlOrMeta+S");
}

test("AC-VAL-04 a save-blocking problem on another tab is summarized and counted on its tab", async ({
  page,
  request,
}) => {
  await loginAs(page, "ada");
  const before = (await actions(request)).length;
  await saveTooLongMetaTitle(page);

  await expect(page.getByRole("heading", { level: 2, name: "1 problem to fix" })).toBeVisible();
  await expect(page.getByRole("tab", { name: "SEO, 1 problem" })).toBeVisible();
  expect((await actions(request)).length).toBe(before);
});

test("AC-VAL-05 a summary link opens the field's tab and focuses the field", async ({ page }) => {
  await loginAs(page, "ada");
  await saveTooLongMetaTitle(page);

  await page.getByRole("link", { name: "SEO › Meta title: Use 60 characters or fewer." }).click();

  await expect(page.getByRole("tab", { name: /^SEO/ })).toHaveAttribute("aria-selected", "true");
  await expect(page.getByLabel("Meta title")).toBeFocused();
});

test("AC-VAL-07 the summary disappears as soon as the problem is fixed", async ({ page }) => {
  await loginAs(page, "ada");
  await saveTooLongMetaTitle(page);
  await expect(page.getByRole("heading", { level: 2, name: "1 problem to fix" })).toBeVisible();

  await page.getByRole("tab", { name: "SEO, 1 problem" }).click();
  await page.getByLabel("Meta title").fill("a".repeat(20));

  await expect(page.getByRole("heading", { level: 2, name: "1 problem to fix" })).toHaveCount(0);
  await expect(page.getByRole("tab", { name: "SEO", exact: true })).toBeVisible();
});

test("AC-VAL-08 a problem the server finds is shown on its field and in the summary", async ({
  page,
  request,
}) => {
  await loginAs(page, "ada");
  await page.goto(HELLO);
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Hello Oxleaf");
  await setFault(request, {
    target: "leaf.save",
    validationError: { field: "title", key: "validation.maxLength", args: { max: 120 } },
  });
  await page.getByRole("textbox", { name: "Title" }).fill("Hello Oxleaf again");

  await page.getByRole("button", { name: "Save", exact: true }).click();

  const title = page.getByRole("textbox", { name: "Title" });
  await expect(title).toHaveAttribute("aria-invalid", "true");
  await expect(title).toHaveAccessibleDescription(/Use 120 characters or fewer\./);
  await expect(
    page.getByRole("link", { name: "Title: Use 120 characters or fewer." }),
  ).toBeVisible();
  await expect(page.getByRole("status").filter({ hasText: "Save failed" })).toBeVisible();
});

test("AC-VAL-03 an empty required field does not block saving", async ({ page }) => {
  await loginAs(page, "eddie");
  await page.goto(`/admin/sites/demo-en/leaves/${ids["leaf.releaseNotes"]}`);
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Release notes 0.1");
  const title = page.getByRole("textbox", { name: "Title" });
  await title.click();
  await title.press("End");
  await title.pressSequentially(" draft");

  await page.getByRole("button", { name: "Save", exact: true }).click();

  await expect(page.getByRole("status").filter({ hasText: "Changes saved" })).toBeVisible();
});

const RELEASE_NOTES = `/admin/sites/demo-en/leaves/${ids["leaf.releaseNotes"]}`;

/** AC-VAL-01's steps: Paula publishes Release notes 0.1, whose category is empty. */
async function publishReleaseNotes(page: Page): Promise<void> {
  await page.goto(RELEASE_NOTES);
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Release notes 0.1");
  await page.getByRole("button", { name: "Publish", exact: true }).click();
}

test("AC-VAL-01 Publish with an empty required field shows the publish summary and publishes nothing", async ({
  page,
}) => {
  await loginAs(page, "paula");
  await publishReleaseNotes(page);

  const heading = page.getByRole("heading", { level: 2, name: "Fix 1 problem before publishing" });
  await expect(heading).toBeVisible();
  const link = page.getByRole("link", { name: "Category: This field is required." });
  await expect(link).toBeVisible();
  const summary = page.getByRole("region", { name: "Fix 1 problem before publishing" });
  await expect(async () => {
    expect(await summary.evaluate((element) => element.contains(document.activeElement))).toBe(
      true,
    );
  }).toPass({ timeout: 3000 });
  await expect(page.getByRole("main").getByText("Draft", { exact: true }).first()).toBeVisible();
  await expect(
    page.getByRole("region", { name: "Notifications" }).getByText("Published on English"),
  ).toHaveCount(0);
});

test("AC-VAL-02 the summary link focuses the empty relation field's button", async ({ page }) => {
  await loginAs(page, "paula");
  await publishReleaseNotes(page);

  await page.getByRole("link", { name: "Category: This field is required." }).click();

  const category = page
    .getByRole("group", { name: "Category", exact: true })
    .getByRole("button", { name: "Choose category" });
  await expect(category).toBeFocused();
  await expect(category).toHaveAttribute("aria-invalid", "true");
});

test("AC-VAL-06 a failed publish expands the collapsed block that holds the problem", async ({
  page,
}) => {
  await loginAs(page, "ada");
  await page.goto(`/admin/sites/demo-en/leaves/${ids["leaf.about"]}`);
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("About us");
  await page
    .getByRole("group", { name: "Column: Column two", exact: true })
    .getByRole("button", { name: "Actions for Column" })
    .click();
  await page.getByRole("menuitem", { name: "Remove" }).click();
  await page
    .getByRole("group", { name: "Blocks", exact: true })
    .getByRole("button", { name: "Collapse all" })
    // The field's own button comes before those of the nested blocks fields.
    .first()
    .click();

  await page.getByRole("button", { name: "Save and publish" }).click();

  await expect(
    page.getByRole("link", { name: "Blocks › Columns › Columns: Add at least 2 columns." }),
  ).toBeVisible();
  const columns = page.getByRole("group", { name: /^Columns:/ });
  await expect(
    columns.getByRole("button", { name: "Collapse Columns", exact: true }),
  ).toHaveAttribute("aria-expanded", "true");
});
