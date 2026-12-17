import type { Page } from "./fixture.ts";
import {
  actions,
  clearFaults,
  expect,
  FIXTURE_NOW,
  ids,
  loginAs,
  setFault,
  statusBadge,
  test,
} from "./fixture.ts";

const HELLO = `/admin/sites/demo-en/leaves/${ids["leaf.helloOxleaf"]}`;
const SERVICES = `/admin/sites/demo-en/leaves/${ids["leaf.services"]}`;

/** Opens an edit screen and waits until its form is there. */
async function openEditor(page: Page, url: string, heading: string): Promise<void> {
  await page.goto(url);
  await expect(page.getByRole("heading", { level: 1 })).toHaveText(heading);
}

function saveState(page: Page, text: string) {
  return page.getByRole("status").filter({ hasText: text });
}

test("AC-EDIT-01 the edit screen shows the leaf's title, status, tabs and details", async ({
  page,
}) => {
  await loginAs(page, "ada");
  await openEditor(page, HELLO, "Hello Oxleaf");

  await expect(statusBadge(page, "Changed")).toBeVisible();
  const tabs = page.getByRole("tablist", { name: "Sections" });
  await expect(tabs.getByRole("tab")).toHaveText(["Content", "SEO"]);
  await expect(tabs.getByRole("tab", { name: "Content" })).toHaveAttribute("aria-selected", "true");
  const details = page.getByRole("complementary", { name: "Details" });
  await expect(details.getByText("Live since 21 Nov 2026, 09:30")).toBeVisible();
  await expect(details.getByText("History (3)")).toBeVisible();
});

test("AC-EDIT-03 Mod+S saves the draft, shows the time and adds a revision", async ({ page }) => {
  await page.clock.setFixedTime(FIXTURE_NOW);
  await loginAs(page, "ada");
  await openEditor(page, HELLO, "Hello Oxleaf");
  const title = page.getByRole("textbox", { name: "Title" });
  await title.click();
  await title.press("End");
  await title.pressSequentially(" today");
  await expect(saveState(page, "Unsaved changes")).toBeVisible();

  await page.keyboard.press("ControlOrMeta+S");

  await expect(page.getByRole("status").filter({ hasText: "Changes saved" })).toBeVisible({
    timeout: 1000,
  });
  await expect(saveState(page, "Saved at 13:00")).toBeVisible();
  await expect(statusBadge(page, "Changed")).toBeVisible();
  await expect(
    page.getByRole("complementary", { name: "Details" }).getByText("History (4)"),
  ).toBeVisible();
});

test("AC-EDIT-04 Save on an unchanged form says so and dispatches nothing", async ({
  page,
  request,
}) => {
  await loginAs(page, "ada");
  await openEditor(page, SERVICES, "Services");
  const before = (await actions(request)).length;

  await page.getByRole("button", { name: "Save", exact: true }).click();

  await expect(page.getByRole("status").filter({ hasText: "No changes to save" })).toBeVisible();
  expect((await actions(request)).length).toBe(before);
});

test("AC-EDIT-06 a failed save keeps the edit and offers Try again", async ({ page, request }) => {
  await loginAs(page, "ada");
  await openEditor(page, HELLO, "Hello Oxleaf");
  await setFault(request, { target: "leaf.save", status: 500 });
  const title = page.getByRole("textbox", { name: "Title" });
  await title.fill("Hello Oxleaf, edited");

  await page.getByRole("button", { name: "Save", exact: true }).click();

  const alert = page
    .getByRole("alert")
    .filter({ hasText: "Couldn't save. Your changes are still here." });
  await expect(alert).toBeVisible();
  await expect(saveState(page, "Save failed")).toBeVisible();
  await expect(title).toHaveValue("Hello Oxleaf, edited");
  await clearFaults(request);
  await alert.getByRole("button", { name: "Try again" }).click();
  await expect(page.getByRole("status").filter({ hasText: "Changes saved" })).toBeVisible();
});

test("AC-EDIT-08 a viewer sees the leaf read-only without Save", async ({ page }) => {
  await loginAs(page, "tess");
  await openEditor(page, HELLO, "Hello Oxleaf");

  await expect(
    page.getByText("Je kunt dit item op English bekijken, maar niet bewerken."),
  ).toBeVisible();
  await expect(page.getByRole("textbox", { name: "Titel" })).toBeDisabled();
  await expect(page.getByRole("button", { name: "Opslaan", exact: true })).toHaveCount(0);
});

test("AC-EDIT-13 the tab in the URL is selected", async ({ page }) => {
  await loginAs(page, "ada");
  await openEditor(page, `${HELLO}?tab=seo`, "Hello Oxleaf");

  await expect(page.getByRole("tab", { name: "SEO" })).toHaveAttribute("aria-selected", "true");
  await expect(page.getByLabel("Meta title")).toHaveValue("Hello Oxleaf");
});

test("AC-EDIT-14 a panel-limited editor edits leaves of her panel and is refused others", async ({
  page,
}) => {
  await loginAs(page, "nora");
  await openEditor(page, HELLO, "Hello Oxleaf");
  await expect(page.getByRole("textbox", { name: "Title" })).toBeEnabled();
  await expect(page.getByRole("button", { name: "Save", exact: true })).toBeVisible();

  const response = await page.goto(`/admin/sites/demo-en/leaves/${ids["leaf.about"]}`);
  expect(response?.status()).toBe(403);
  await expect(
    page.getByRole("heading", { name: "You don't have access to this page" }),
  ).toBeVisible();
});

test("AC-EDIT-10 a leaf in use can't be deleted, and the dialog lists where it is used", async ({
  page,
}) => {
  await loginAs(page, "paula");
  await openEditor(page, `/admin/sites/demo-en/leaves/${ids["leaf.contact"]}`, "Contact");

  await page.getByRole("button", { name: "More actions" }).click();
  await page.getByRole("menuitem", { name: "Delete" }).click();

  const dialog = page.getByRole("alertdialog", { name: "Contact can't be deleted" });
  await expect(dialog).toBeVisible();
  const links = await dialog.getByRole("link").allTextContents();
  expect([...links].sort()).toEqual(
    [
      "Main menu · English · Items › Link",
      "Hoofdmenu · Nederlands · Items › Link",
      "About us · English · Blocks › Call to action › Link",
      "Over ons · Nederlands · Blocks › Call to action › Link",
    ].sort(),
  );
  await expect(dialog.getByRole("button")).toHaveText(["Close"]);
});

test("AC-EDIT-02 a change makes the form unsaved and the publish button saves first", async ({
  page,
}) => {
  await loginAs(page, "ada");
  await openEditor(page, HELLO, "Hello Oxleaf");
  const title = page.getByRole("textbox", { name: "Title" });

  await title.click();
  await title.press("End");
  await title.pressSequentially(" today");

  await expect(saveState(page, "Unsaved changes")).toBeVisible();
  await expect(page.getByRole("button", { name: "Save and publish" })).toBeVisible();
  await expect(page.getByRole("button", { name: "Publish", exact: true })).toHaveCount(0);
});

test("AC-EDIT-05 saving a published page makes it Changed", async ({ page }) => {
  await loginAs(page, "ada");
  await openEditor(page, `/admin/sites/demo-en/leaves/${ids["leaf.about"]}`, "About us");
  await expect(statusBadge(page, "Published")).toBeVisible();

  await page
    .getByRole("group", { name: "Quote: Fast to run, fast to ship.", exact: true })
    .getByRole("textbox", { name: "Quote" })
    .fill("Fast and calm.");
  await page.keyboard.press("ControlOrMeta+S");

  await expect(page.getByRole("status").filter({ hasText: "Changes saved" })).toBeVisible();
  await expect(statusBadge(page, "Changed")).toBeVisible();
});

test("AC-EDIT-07 an editor saves but sees no publish controls", async ({ page }) => {
  await loginAs(page, "eddie");
  await openEditor(page, SERVICES, "Services");

  await expect(page.getByRole("button", { name: "Save", exact: true })).toBeVisible();
  await expect(page.getByRole("button", { name: "Publish", exact: true })).toHaveCount(0);
  await expect(page.getByRole("button", { name: "More publish options" })).toHaveCount(0);
  await expect(page.getByRole("complementary", { name: "Details" })).toContainText(
    "You can save changes. Someone with publish rights must publish them.",
  );
});

test("AC-EDIT-12 publishing a changed slug creates a redirect and says so", async ({
  page,
  request,
}) => {
  await loginAs(page, "paula");
  await openEditor(page, SERVICES, "Services");
  await page.getByLabel("Slug").fill("what-we-do");
  await page.getByRole("button", { name: "Save", exact: true }).click();
  await expect(page.getByRole("status").filter({ hasText: "Changes saved" })).toBeVisible();

  await page.getByRole("button", { name: "Publish", exact: true }).click();

  await expect(
    page
      .getByRole("region", { name: "Notifications" })
      .getByText("Published on English. 1 redirect created.", { exact: true }),
  ).toBeVisible();
  const response = await request.get("/services", { maxRedirects: 0 });
  expect(response.status()).toBe(301);
  expect(new URL(response.headers()["location"] ?? "", "http://x").pathname).toBe("/what-we-do");
});

test("AC-EDIT-15 an editor's More actions offer History and Copy from site only", async ({
  page,
}) => {
  await loginAs(page, "eddie");
  await openEditor(page, SERVICES, "Services");

  await page.getByRole("button", { name: "More actions" }).click();

  const menu = page.getByRole("menu");
  await expect(menu.getByRole("menuitem", { name: "History" })).toBeVisible();
  await expect(menu.getByRole("menuitem", { name: "Copy from site…" })).toBeVisible();
  for (const name of ["Move…", "Delete", "Activity"]) {
    await expect(menu.getByRole("menuitem", { name })).toHaveCount(0);
  }
});

test("AC-EDIT-16 More actions › Move… moves the leaf from its edit screen", async ({ page }) => {
  const team = `/admin/sites/demo-en/leaves/${ids["leaf.team"]}`;
  await loginAs(page, "paula");
  await openEditor(page, team, "Team");

  await page.getByRole("button", { name: "More actions" }).click();
  await page.getByRole("menu").getByRole("menuitem", { name: "Move…" }).click();
  const dialog = page.getByRole("dialog", { name: "Move Team" });
  await dialog.getByRole("combobox", { name: "New parent" }).fill("Home");
  await page.getByRole("option", { name: /^Home\b/ }).click();
  await expect(dialog.getByRole("combobox", { name: "Position" })).toHaveText(/Last child/);
  await dialog.getByRole("button", { name: "Continue" }).click();
  await expect(dialog.getByRole("listitem")).toHaveText(["English: /about/team → /team"]);
  await dialog.getByRole("button", { name: "Move", exact: true }).click();

  await expect(
    page.getByRole("status").filter({ hasText: "Team moved. 1 redirect created." }),
  ).toBeVisible();
  await expect(page).toHaveURL(new RegExp(`${team}$`));
  await expect(
    page.getByRole("complementary", { name: "Details" }).getByText("/team", { exact: true }),
  ).toBeVisible();
});

test("AC-EDIT-17 the Details aside lists the three newest revisions", async ({ page }) => {
  await loginAs(page, "ada");
  await openEditor(page, HELLO, "Hello Oxleaf");

  const details = page.getByRole("complementary", { name: "Details" });
  const items = details.getByRole("list", { name: "History (3)" }).getByRole("listitem");
  await expect(items).toHaveCount(3);
  await expect(items.nth(0)).toContainText(/^Updated/);
  await expect(items.nth(1)).toContainText(/^Published/);
  await expect(items.nth(2)).toContainText(/^Created/);
  await expect(details.getByRole("link", { name: "View all" })).toHaveAttribute(
    "href",
    `${HELLO}/revisions`,
  );
});

test("AC-EDIT-09 Delete moves an unreferenced page to the trash", async ({ page, request }) => {
  await loginAs(page, "paula");
  await openEditor(page, `/admin/sites/demo-en/leaves/${ids["leaf.spring"]}`, "Spring campaign");

  await page.getByRole("button", { name: "More actions" }).click();
  await page.getByRole("menuitem", { name: "Delete" }).click();
  const dialog = page.getByRole("alertdialog", { name: "Move Spring campaign to the trash?" });
  await dialog.getByRole("button", { name: "Move to trash" }).click();

  await expect(page).toHaveURL(/\/admin\/sites\/demo-en\/panels\/pages$/);
  await expect(
    page
      .getByRole("region", { name: "Notifications" })
      .getByText("Spring campaign moved to the trash", { exact: true }),
  ).toBeVisible();
  const tree = page.getByRole("tree", { name: "Pages" });
  await expect(tree.getByRole("treeitem", { name: "About us", exact: true })).toBeVisible();
  await expect(tree.getByRole("treeitem", { name: "Spring campaign", exact: true })).toHaveCount(0);
  expect((await request.get("/spring-campaign", { maxRedirects: 0 })).status()).toBe(404);
});

test("AC-EDIT-11 deleting a page with a child asks to confirm the child first", async ({
  page,
}) => {
  await loginAs(page, "paula");
  await page.goto("/admin/sites/demo-en/panels/pages");
  await page.getByRole("button", { name: "Actions for Long page" }).click();
  await page.getByRole("menuitem", { name: "Add child…" }).click();
  await page
    .getByRole("menu")
    .filter({ has: page.getByRole("menuitem", { name: "Article" }) })
    .getByRole("menuitem", { name: "Page", exact: true })
    .click();
  await page.getByRole("textbox", { name: "Title" }).fill("Child");
  await page.getByRole("button", { name: "Save", exact: true }).click();
  await expect(page).toHaveURL(/\/admin\/sites\/demo-en\/leaves\/[0-9a-f-]{36}$/);
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Child");
  await openEditor(page, `/admin/sites/demo-en/leaves/${ids["leaf.longPage"]}`, "Long page");

  await page.getByRole("button", { name: "More actions" }).click();
  await page.getByRole("menuitem", { name: "Delete" }).click();

  const dialog = page.getByRole("alertdialog", { name: "Move Long page to the trash?" });
  await expect(dialog).toContainText("1 child item is moved to the trash too.");
  const confirm = dialog.getByRole("button", { name: "Move to trash" });
  await expect(confirm).toBeDisabled();
  await dialog
    .getByRole("checkbox", { name: "I understand that 1 child item is moved to the trash too." })
    .check();
  await expect(confirm).toBeEnabled();
});
