import type { Locator, Page } from "./fixture.ts";
import { expect, ids, loginAs, test } from "./fixture.ts";

const HELLO = `/admin/sites/demo-en/leaves/${ids["leaf.helloOxleaf"]}`;
const HELLO_NL = `/admin/sites/demo-nl/leaves/${ids["leaf.helloOxleaf"]}`;
const ABOUT = `/admin/sites/demo-en/leaves/${ids["leaf.about"]}`;

async function openEditor(page: Page, url: string, heading: string): Promise<void> {
  await page.goto(url);
  await expect(page.getByRole("heading", { level: 1 })).toHaveText(heading);
}

function field(page: Page, name: string): Locator {
  return page.getByRole("group", { name, exact: true });
}

/**
 * Waits until the page has run the tasks it queued so far. A keyboard drag listens for its arrow
 * keys only from a task it queues when the item is picked up.
 */
function settled(page: Page): Promise<void> {
  return page.evaluate(() => new Promise<void>((resolve) => setTimeout(resolve, 0)));
}

/** The titles of a picker's options, in order. */
function optionTitles(dialog: Locator): Promise<(string | null)[]> {
  return dialog
    .getByRole("option")
    .evaluateAll((options) =>
      options.map((option) =>
        option.getAttribute("aria-labelledby") === null
          ? option.textContent
          : (document.getElementById(option.getAttribute("aria-labelledby") ?? "")?.textContent ??
            null),
      ),
    );
}

/** The titles of a relation field's rows, in order. */
async function rowTitles(group: Locator): Promise<string[]> {
  const rows = group.getByRole("listitem");
  const titles: string[] = [];
  for (const row of await rows.all()) {
    const handle = row.getByRole("button", { name: /^Reorder / });
    const name = (await handle.getAttribute("aria-label")) ?? "";
    titles.push(name.replace(/^Reorder /, ""));
  }
  return titles;
}

test("AC-REL-02 Change opens the picker with the search focused and the current leaf marked", async ({
  page,
}) => {
  await loginAs(page, "ada");
  await openEditor(page, HELLO, "Hello Oxleaf");

  await field(page, "Category").getByRole("button", { name: "Change" }).click();

  const dialog = page.getByRole("dialog", { name: "Choose category" });
  await expect(dialog.getByRole("searchbox", { name: "Search" })).toBeFocused();
  await expect.poll(() => optionTitles(dialog)).toEqual(["Community", "Engineering", "Product"]);
  const product = dialog.getByRole("option", { name: "Product" });
  await expect(product).toHaveAttribute("aria-disabled", "true");
  await expect(product).toContainText("Already added");
});

test("AC-REL-03 a single relation takes the chosen option and focus returns to Change", async ({
  page,
}) => {
  await loginAs(page, "ada");
  await openEditor(page, HELLO, "Hello Oxleaf");
  await field(page, "Category").getByRole("button", { name: "Change" }).click();
  const dialog = page.getByRole("dialog", { name: "Choose category" });
  await expect(dialog.getByRole("option", { name: "Engineering" })).toBeVisible();

  await page.keyboard.press("ArrowDown");
  await expect(dialog.getByRole("option", { name: "Community" })).toBeFocused();
  await page.keyboard.press("ArrowDown");
  await expect(dialog.getByRole("option", { name: "Engineering" })).toBeFocused();
  await page.keyboard.press("Enter");

  await expect(dialog).toHaveCount(0);
  await expect(field(page, "Category")).toContainText("Engineering");
  await expect(field(page, "Category").getByRole("button", { name: "Change" })).toBeFocused();
});

test("AC-REL-04 Create new creates the leaf in a slide-over and selects it", async ({ page }) => {
  await loginAs(page, "ada");
  await openEditor(page, HELLO, "Hello Oxleaf");
  await field(page, "Category").getByRole("button", { name: "Change" }).click();

  await page.getByRole("button", { name: "Create new category" }).click();
  const slideOver = page.getByRole("dialog", { name: "Add category" });
  await slideOver.getByRole("textbox", { name: "Title" }).fill("Design");
  await slideOver.getByRole("button", { name: "Create and select" }).click();

  await expect(slideOver).toHaveCount(0);
  await expect(page.getByRole("dialog", { name: "Choose category" })).toHaveCount(0);
  await expect(field(page, "Category")).toContainText("Design");
  await expect(field(page, "Category")).toContainText("Draft");
  await expect(page.getByRole("status").filter({ hasText: "Category created" })).toBeVisible();
});

test("AC-REL-05 a multiple relation adds several leaves up to its maximum", async ({ page }) => {
  await loginAs(page, "ada");
  await openEditor(page, HELLO, "Hello Oxleaf");
  const related = field(page, "Related articles");
  await expect(related).toContainText("Winter sale");
  await expect(related.getByText("1 of 3", { exact: true })).toBeVisible();

  await related.getByRole("button", { name: "Add article" }).click();
  const dialog = page.getByRole("dialog", { name: "Choose article" });
  await dialog.getByRole("searchbox", { name: "Search" }).fill("generated");
  await dialog.getByRole("option", { name: "Generated article 01" }).click();
  await dialog.getByRole("option", { name: "Generated article 02" }).click();
  await dialog.getByRole("button", { name: "Add 2" }).click();

  await expect(related.getByRole("listitem")).toHaveCount(3);
  await expect(related.getByText("3 of 3", { exact: true })).toBeVisible();
  const add = related.getByRole("button", { name: "Add article" });
  await expect(add).toHaveAttribute("aria-disabled", "true");
  await expect(add).toHaveAccessibleDescription(/Maximum of 3 reached\./);
});

test("AC-REL-06 the picker marks the leaf being edited", async ({ page }) => {
  await loginAs(page, "ada");
  await openEditor(page, HELLO, "Hello Oxleaf");

  await field(page, "Related articles").getByRole("button", { name: "Add article" }).click();
  const dialog = page.getByRole("dialog", { name: "Choose article" });
  await dialog.getByRole("searchbox", { name: "Search" }).fill("hello");

  const self = dialog.getByRole("option", { name: "Hello Oxleaf" });
  await expect(self).toHaveAttribute("aria-disabled", "true");
  await expect(self).toContainText("This item");
});

test("AC-REL-07 a leaf not enabled on the site is added with a warning", async ({ page }) => {
  await loginAs(page, "ada");
  await openEditor(page, HELLO_NL, "Hallo Oxleaf");
  const related = field(page, "Related articles");
  // A row shows the leaf's title on the form's site: Winter sale is "Winteractie" on demo-nl.
  await expect.poll(() => rowTitles(related)).toEqual(["Winteractie"]);

  await related.getByRole("button", { name: "Add article" }).click();
  const dialog = page.getByRole("dialog", { name: "Choose article" });
  await dialog.getByRole("searchbox", { name: "Search" }).fill("release");
  const option = dialog.getByRole("option", { name: "Release notes 0.1" });
  await expect(option).toContainText("—");
  await option.click();
  await dialog.getByRole("button", { name: "Add 1" }).click();

  await expect.poll(() => rowTitles(related)).toEqual(["Winteractie", "Release notes 0.1"]);
  await expect(
    related.getByRole("listitem").filter({ hasText: "Release notes 0.1" }),
  ).toContainText("Not enabled on Nederlands");
});

test("AC-REL-08 the rows of a multiple relation are reordered with the keyboard", async ({
  page,
}) => {
  await loginAs(page, "ada");
  await openEditor(page, HELLO, "Hello Oxleaf");
  const related = field(page, "Related articles");
  await related.getByRole("button", { name: "Add article" }).click();
  const dialog = page.getByRole("dialog", { name: "Choose article" });
  await dialog.getByRole("searchbox", { name: "Search" }).fill("generated article 01");
  await dialog.getByRole("option", { name: "Generated article 01" }).click();
  await dialog.getByRole("button", { name: "Add 1" }).click();
  await expect.poll(() => rowTitles(related)).toEqual(["Winter sale", "Generated article 01"]);

  await related.getByRole("button", { name: "Reorder Winter sale" }).focus();
  await page.keyboard.press("Space");
  await expect(
    page.getByRole("status").filter({ hasText: "Winter sale lifted. Position 1 of 2." }),
  ).not.toHaveCount(0);
  await settled(page);
  await page.keyboard.press("ArrowDown");
  await expect(
    page.getByRole("status").filter({ hasText: "Winter sale moved to position 2 of 2." }),
  ).not.toHaveCount(0);
  await page.keyboard.press("Space");

  await expect.poll(() => rowTitles(related)).toEqual(["Generated article 01", "Winter sale"]);
});

test("AC-REL-09 a user without the categories panel still picks every category, but creates none", async ({
  page,
}) => {
  await loginAs(page, "nora");
  await openEditor(page, HELLO, "Hello Oxleaf");

  await field(page, "Category").getByRole("button", { name: "Change" }).click();

  const dialog = page.getByRole("dialog", { name: "Choose category" });
  await expect.poll(() => optionTitles(dialog)).toEqual(["Community", "Engineering", "Product"]);
  await expect(dialog.getByRole("button", { name: "Create new category" })).toHaveCount(0);
});

test("AC-GUARD-07 Escape on a changed slide-over asks to discard, and Keep editing keeps the title", async ({
  page,
}) => {
  await loginAs(page, "ada");
  await openEditor(page, HELLO, "Hello Oxleaf");
  await field(page, "Category").getByRole("button", { name: "Change" }).click();
  await page.getByRole("button", { name: "Create new category" }).click();
  const slideOver = page.getByRole("dialog", { name: "Add category" });
  const title = slideOver.getByRole("textbox", { name: "Title" });
  await title.fill("Design");

  await page.keyboard.press("Escape");

  const alert = page.getByRole("alertdialog", { name: "Discard changes?" });
  await expect(alert).toBeVisible();
  await alert.getByRole("button", { name: "Keep editing" }).click();
  await expect(alert).toHaveCount(0);
  await expect(title).toBeFocused();
  await expect(title).toHaveValue("Design");
});

test("AC-LINK-01 a page link shows its type and the linked page", async ({ page }) => {
  await loginAs(page, "ada");
  await openEditor(page, ABOUT, "About us");

  const link = page
    .getByRole("group", { name: "Call to action: Contact us" })
    .getByRole("group", { name: "Link", exact: true });
  await expect(link.getByRole("radio", { name: "Page" })).toBeChecked();
  await expect(link.getByText("Contact", { exact: true })).toBeVisible();
  await expect(link.getByText("/contact")).toBeVisible();
});

test("AC-LINK-02 a URL link accepts http, https and same-page anchors", async ({ page }) => {
  await loginAs(page, "ada");
  await openEditor(page, ABOUT, "About us");
  const link = page
    .getByRole("group", { name: "Call to action: Contact us" })
    .getByRole("group", { name: "Link", exact: true });

  await link.getByRole("radio", { name: "URL" }).click();
  const url = link.getByRole("textbox", { name: "URL" });
  const problem = link.getByText(
    "Enter a full URL starting with http:// or https://, or an anchor such as #intro.",
  );
  await url.fill("ftp://example.com");
  await url.press("Tab");
  await expect(problem).toBeVisible();
  await url.fill("/rss.xml");
  await expect(problem).toBeVisible();
  await url.fill("#intro");
  await expect(problem).toHaveCount(0);
  await url.fill("https://example.com");
  await expect(problem).toHaveCount(0);
});

test("AC-LINK-03 a phone link accepts digits, spaces and + - ( )", async ({ page }) => {
  await loginAs(page, "ada");
  await openEditor(page, ABOUT, "About us");
  const link = page
    .getByRole("group", { name: "Call to action: Contact us" })
    .getByRole("group", { name: "Link", exact: true });

  await link.getByRole("radio", { name: "Phone" }).click();
  const phone = link.getByRole("textbox", { name: "Phone number" });
  await phone.fill("12ab");
  await phone.press("Tab");
  await expect(link.getByText("Enter a valid phone number.")).toBeVisible();
  await phone.fill("+31 20 123 4567");
  await expect(link.getByText("Enter a valid phone number.")).toHaveCount(0);
});

test("AC-LINK-04 only the selected link type is stored", async ({ page }) => {
  await loginAs(page, "ada");
  await openEditor(page, ABOUT, "About us");
  const link = () =>
    page
      .getByRole("group", { name: "Call to action: Contact us" })
      .getByRole("group", { name: "Link", exact: true });

  await link().getByRole("radio", { name: "Email" }).click();
  await link().getByRole("textbox", { name: "Email address" }).fill("hi@example.com");
  await link().getByRole("radio", { name: "Page" }).click();
  await page.keyboard.press("ControlOrMeta+S");
  await expect(
    page.getByRole("status").filter({ hasText: /No changes to save|Changes saved/ }),
  ).toBeVisible();
  await page.reload();

  await expect(link().getByRole("radio", { name: "Page" })).toBeChecked();
  await expect(link().getByText("Contact", { exact: true })).toBeVisible();
  await link().getByRole("radio", { name: "Email" }).click();
  await expect(link().getByRole("textbox", { name: "Email address" })).toHaveValue("");
});

test("AC-REL-01 a single relation shows its leaf with path and status, Change and Remove", async ({
  page,
}) => {
  await loginAs(page, "ada");
  await openEditor(page, HELLO, "Hello Oxleaf");

  const category = field(page, "Category");
  const row = category.getByText("Product", { exact: true });
  await expect(row).toBeVisible();
  await expect(category).toContainText("/categories/product");
  await expect(category).toContainText("Published");
  await expect(category.getByRole("button", { name: "Change" })).toBeVisible();
  await expect(category.getByRole("button", { name: "Remove" })).toBeVisible();
});
