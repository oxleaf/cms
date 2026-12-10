import type { Page } from "./fixture.ts";
import { expect, ids, loginAs, test } from "./fixture.ts";

const HELLO = `/admin/sites/demo-en/leaves/${ids["leaf.helloOxleaf"]}`;
const MENU = `/admin/sites/demo-en/leaves/${ids["leaf.mainMenu"]}`;
const SETTINGS = `/admin/sites/demo-en/leaves/${ids["leaf.settings"]}`;

async function openEditor(page: Page, url: string, heading: string): Promise<void> {
  await page.goto(url);
  await expect(page.getByRole("heading", { level: 1 })).toHaveText(heading);
}

/** The item cards of the "Items" field. */
function menuItems(page: Page) {
  return page.getByRole("group", { name: "Items" }).getByRole("group", { name: /^Menu item: / });
}

/** The accessible names of the item cards, in order. */
function menuItemNames(page: Page): Promise<(string | null)[]> {
  return menuItems(page).evaluateAll((cards) =>
    cards.map((card) => card.getAttribute("aria-label")),
  );
}

test("AC-FIELD-01 a required text field is marked and counts its characters", async ({ page }) => {
  await loginAs(page, "ada");
  await openEditor(page, HELLO, "Hello Oxleaf");
  const title = page.getByRole("textbox", { name: "Title" });

  await expect(title).toHaveAttribute("aria-required", "true");
  await expect(title).toHaveValue("Hello Oxleaf");
  await expect(page.getByText("12 / 120", { exact: true })).toBeVisible();
});

test("AC-FIELD-02 a text over its maximum shows its problem after leaving the field", async ({
  page,
}) => {
  await loginAs(page, "ada");
  await openEditor(page, HELLO, "Hello Oxleaf");
  const summary = page.getByRole("textbox", { name: "Summary" });

  await summary.fill("a".repeat(301));
  await summary.press("Tab");

  await expect(page.getByText("Use 300 characters or fewer.")).toBeVisible();
  await expect(summary).toHaveAttribute("aria-invalid", "true");
});

test("AC-FIELD-03 a number outside its range or not whole shows the range problem", async ({
  page,
}) => {
  await loginAs(page, "ada");
  await openEditor(page, HELLO, "Hello Oxleaf");
  const minutes = page.getByRole("spinbutton", { name: "Reading time (minutes)" });
  const message = page.getByText("Enter a whole number from 1 to 60.");

  await minutes.fill("61");
  await minutes.press("Tab");
  await expect(message).toBeVisible();
  await minutes.fill("2.5");
  await expect(message).toBeVisible();
  await minutes.fill("5");
  await expect(message).toHaveCount(0);
});

test("AC-FIELD-04 Space toggles a switch and the form is unsaved", async ({ page }) => {
  await loginAs(page, "ada");
  await openEditor(page, HELLO, "Hello Oxleaf");
  const featured = page.getByRole("switch", { name: "Featured" });
  await expect(featured).toHaveAttribute("aria-checked", "true");

  await featured.focus();
  await page.keyboard.press("Space");

  await expect(featured).toHaveAttribute("aria-checked", "false");
  await expect(page.getByRole("status").filter({ hasText: "Unsaved changes" })).toBeVisible();
});

test("AC-FIELD-06 an invalid email shows its problem after leaving the field", async ({ page }) => {
  await loginAs(page, "ada");
  await openEditor(page, HELLO, "Hello Oxleaf");
  const email = page.getByRole("textbox", { name: "Author email" });

  await email.fill("not-an-email");
  await email.press("Tab");

  await expect(page.getByText("Enter a valid email address.")).toBeVisible();
});

test("AC-FIELD-07 a select keeps its choice across a save and a reload", async ({ page }) => {
  await loginAs(page, "ada");
  await openEditor(page, HELLO, "Hello Oxleaf");
  const format = page.getByRole("combobox", { name: "Format" });
  await expect(format).toHaveText("Standard");

  await format.click();
  await page.getByRole("option", { name: "Long read" }).click();
  await expect(format).toHaveText("Long read");
  await page.getByRole("button", { name: "Save", exact: true }).click();
  await expect(page.getByRole("status").filter({ hasText: "Changes saved" })).toBeVisible();
  await page.reload();

  await expect(page.getByRole("combobox", { name: "Format" })).toHaveText("Long read");
});

test("AC-FIELD-08 a multi-select is a group of checkboxes", async ({ page }) => {
  await loginAs(page, "ada");
  await openEditor(page, HELLO, "Hello Oxleaf");
  const tags = page.getByRole("group", { name: "Tags" });
  await expect(tags.getByRole("checkbox", { name: "News" })).toBeChecked();

  await tags.getByRole("checkbox", { name: "Event" }).click();

  await expect(tags.getByRole("checkbox", { name: "News" })).toBeChecked();
  await expect(tags.getByRole("checkbox", { name: "Event" })).toBeChecked();
  await expect(tags.getByRole("checkbox", { name: "Update" })).not.toBeChecked();
  await expect(tags.getByRole("checkbox", { name: "Guide" })).not.toBeChecked();
});

test("AC-FIELD-13 an embedded struct is a group of its fields", async ({ page }) => {
  await loginAs(page, "ada");
  await openEditor(page, `${HELLO}?tab=seo`, "Hello Oxleaf");
  const seo = page.getByRole("group", { name: "SEO" });

  await expect(seo.getByRole("textbox", { name: "Meta title" })).toBeVisible();
  await expect(seo.getByRole("textbox", { name: "Meta description" })).toBeVisible();
  await expect(seo.getByRole("group", { name: "OG image" })).toBeVisible();
  await expect(seo.getByRole("switch", { name: "Hide from search engines" })).toBeVisible();
});

test("AC-FIELD-15 a shared field saved on one site changes the other site's draft", async ({
  page,
}) => {
  await loginAs(page, "ada");
  await openEditor(page, HELLO, "Hello Oxleaf");
  await page.getByRole("switch", { name: "Featured" }).click();
  await page.getByRole("button", { name: "Save", exact: true }).click();
  await expect(page.getByRole("status").filter({ hasText: "Changes saved" })).toBeVisible();

  await page.getByRole("button", { name: /^Switch site, current:/ }).click();
  await page.getByRole("menuitemradio", { name: "Nederlands · nl" }).click();

  await expect(page).toHaveURL(/\/admin\/sites\/demo-nl\/leaves\//);
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Hallo Oxleaf");
  await expect(page.getByRole("switch", { name: "Featured" })).toHaveAttribute(
    "aria-checked",
    "false",
  );
  await expect(page.getByRole("main").getByText("Changed", { exact: true })).toBeVisible();
});

test("AC-FIELD-16 a list of structs shows its items, its count and its maximum", async ({
  page,
}) => {
  await loginAs(page, "ada");
  await openEditor(page, MENU, "Main menu");
  const items = page.getByRole("group", { name: "Items" });

  await expect(menuItems(page)).toHaveCount(4);
  await expect
    .poll(() => menuItemNames(page))
    .toEqual(["Menu item: Home", "Menu item: About us", "Menu item: News", "Menu item: Contact"]);
  await expect(items.getByText("4 of 8", { exact: true })).toBeVisible();
  const add = items.getByRole("button", { name: "Add menu item" });
  for (let n = 0; n < 4; n += 1) await add.click();

  await expect(menuItems(page)).toHaveCount(8);
  await expect(add).toBeDisabled();
  await expect(items.getByText("Maximum of 8 reached.")).toBeVisible();
});

test("AC-FIELD-17 a new list item opens with its first field focused", async ({ page }) => {
  await loginAs(page, "ada");
  await openEditor(page, SETTINGS, "Settings");

  await page.getByRole("button", { name: "Add social link" }).click();

  const item = page.getByRole("group", { name: "Social link: Social link" }).last();
  await expect(item.getByRole("button", { name: "Collapse Social link" })).toHaveAttribute(
    "aria-expanded",
    "true",
  );
  await expect(item.getByRole("combobox", { name: "Network" })).toBeFocused();
});

test("AC-FIELD-18 a list item moves with the keyboard and keeps focus", async ({ page }) => {
  await loginAs(page, "ada");
  await openEditor(page, MENU, "Main menu");
  const handle = page
    .getByRole("group", { name: "Menu item: Contact" })
    .getByRole("button", { name: "Reorder Menu item" });

  const announced = (text: string) => page.getByRole("status").filter({ hasText: text });

  await handle.focus();
  await page.keyboard.press("Space");
  await expect(announced("Menu item lifted. Position 4 of 4.")).toHaveCount(1);
  await page.keyboard.press("ArrowUp");
  await expect(announced("Menu item moved to position 3 of 4.")).toHaveCount(1);
  await page.keyboard.press("Space");
  await expect(announced("Menu item dropped at position 3 of 4.")).toHaveCount(1);

  await expect
    .poll(() => menuItemNames(page))
    .toEqual(["Menu item: Home", "Menu item: About us", "Menu item: Contact", "Menu item: News"]);
  await expect(
    page
      .getByRole("group", { name: "Menu item: Contact" })
      .getByRole("button", { name: "Reorder Menu item" }),
  ).toBeFocused();
});
