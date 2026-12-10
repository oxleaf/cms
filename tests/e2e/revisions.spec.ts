import type { Page } from "./fixture.ts";
import { expect, ids, loginAs, statusBadge, test } from "./fixture.ts";

const SERVICES = `/admin/sites/demo-en/leaves/${ids["leaf.services"]}`;
const HELLO = `/admin/sites/demo-en/leaves/${ids["leaf.helloOxleaf"]}`;

async function openHistory(page: Page, url: string, title: string): Promise<void> {
  await page.goto(url);
  await expect(page.getByRole("heading", { level: 1 })).toHaveText(`History of ${title}`);
}

function revisions(page: Page) {
  return page.getByRole("list", { name: "Revisions" });
}

function compareRows(page: Page) {
  return page.getByRole("table", { name: "Compare" }).getByRole("row");
}

test("AC-REV-01 the history lists the revisions newest first with actor, source and markers", async ({
  page,
}) => {
  await loginAs(page, "ada");
  await openHistory(page, `${SERVICES}/revisions`, "Services");

  const items = revisions(page).getByRole("listitem");
  await expect(items).toHaveCount(3);
  await expect(revisions(page).getByRole("link")).toHaveText([
    "#3 · Updated",
    "#2 · Published",
    "#1 · Created",
  ]);
  await expect(items.nth(0)).toContainText("Eddie Editor");
  await expect(items.nth(0)).toContainText("Admin");
  await expect(items.nth(0).getByText("Draft", { exact: true })).toBeVisible();
  await expect(items.nth(1).getByText("Live", { exact: true })).toBeVisible();
});

test("AC-REV-02 the compare view shows a word diff of the changed block and the added one", async ({
  page,
}) => {
  await loginAs(page, "ada");
  await openHistory(page, `${SERVICES}/revisions`, "Services");

  await expect(page.getByRole("heading", { name: "Comparing #2 with #3" })).toBeVisible();
  const text = compareRows(page).filter({ hasText: "Changed" }).filter({ hasText: "Text" });
  await expect(text).toHaveCount(1);
  await expect(text.locator("ins")).toHaveText("design and");
  await expect(text.locator("del")).toHaveCount(0);
  await expect(
    compareRows(page).filter({ hasText: "Added" }).filter({ hasText: "Quote: Quality first." }),
  ).toHaveCount(1);
});

test("AC-REV-03 Show only changed fields hides the unchanged title until it is turned off", async ({
  page,
}) => {
  await loginAs(page, "ada");
  await openHistory(page, `${SERVICES}/revisions`, "Services");
  const onlyChanged = page.getByRole("switch", { name: "Show only changed fields" });
  await expect(onlyChanged).toHaveAttribute("aria-checked", "true");
  await expect(compareRows(page).filter({ hasText: "Title" })).toHaveCount(0);

  await onlyChanged.click();

  const title = compareRows(page).filter({
    has: page.getByRole("rowheader", { name: "Title", exact: true }),
  });
  await expect(title).toHaveCount(1);
  await expect(title.getByRole("cell")).toHaveText(["Services", "Services"]);
});

test("AC-REV-04 an agent's revision names the token and its owner and diffs the summary", async ({
  page,
}) => {
  await loginAs(page, "ada");
  await openHistory(page, `${HELLO}/revisions`, "Hello Oxleaf");

  const newest = revisions(page).getByRole("listitem").first();
  await expect(newest).toContainText("#3 · Updated");
  await expect(newest).toContainText("Content agent (Paula Publisher)");
  await expect(newest).toContainText("MCP");
  const summary = compareRows(page).filter({
    has: page.getByRole("rowheader", { name: "Summary", exact: true }),
  });
  const deleted = await summary.locator("del").allTextContents();
  const inserted = await summary.locator("ins").allTextContents();
  expect(deleted.length).toBeGreaterThan(0);
  expect(inserted.length).toBeGreaterThan(0);
  for (const text of deleted) expect("Our first article.").toContain(text);
  for (const text of inserted) expect("Updated by the content agent.").toContain(text);
});

test("AC-REV-05 selecting a revision and a From side is a deep link", async ({ page }) => {
  await loginAs(page, "ada");
  await openHistory(page, `${SERVICES}/revisions`, "Services");

  await revisions(page).getByRole("link", { name: "#2 · Published" }).click();
  await expect(page.getByRole("heading", { name: "Comparing #1 with #2" })).toBeVisible();
  await page.getByRole("combobox", { name: "From" }).click();
  await page.getByRole("option", { name: "#1", exact: true }).click();

  await expect(page.getByRole("heading", { name: "Comparing #1 with #2" })).toBeVisible();
  await expect(revisions(page).getByRole("link", { name: "#2 · Published" })).toHaveAttribute(
    "aria-current",
    "true",
  );
  await expect(page).toHaveURL(
    new RegExp(`/leaves/${ids["leaf.services"]}/revisions/2\\?compare=1$`),
  );
});

test("AC-REV-06 restoring a revision replaces the draft and goes back to the edit screen", async ({
  page,
}) => {
  await loginAs(page, "ada");
  await openHistory(page, `${SERVICES}/revisions/2`, "Services");

  await page.getByRole("button", { name: "Restore revision #2" }).click();
  const dialog = page.getByRole("alertdialog", { name: "Restore revision #2?" });
  await expect(dialog).toContainText(
    "Your draft on English is replaced with revision #2. A new revision is created; nothing is published.",
  );
  await dialog.getByRole("button", { name: "Restore" }).click();

  await expect(page).toHaveURL(new RegExp(`${SERVICES}$`));
  await expect(
    page.getByRole("region", { name: "Notifications" }).getByText("Revision #2 restored"),
  ).toBeVisible();
  await expect(statusBadge(page, "Published")).toBeVisible();
  await page.goto(`${SERVICES}/revisions`);
  await expect(revisions(page).getByRole("link").first()).toHaveText("#4 · Restored from #2");
});

test("AC-REV-07 a viewer sees the history but cannot restore", async ({ page }) => {
  // Revision #2 is not the working draft, so only the permission can hide its Restore button.
  await loginAs(page, "tess");
  await page.goto(`${HELLO}/revisions/2`);
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Geschiedenis van Hello Oxleaf");
  await expect(page.getByRole("heading", { name: "#1 vergeleken met #2" })).toBeVisible();

  await expect(page.getByRole("list", { name: "Revisies" })).toBeVisible();
  await expect(page.getByRole("button", { name: /^Revisie #\d+ terugzetten/ })).toHaveCount(0);
  await expect(page.getByRole("button", { name: /^Restore revision/ })).toHaveCount(0);

  // The same screen offers the button to a user with `edit` there.
  await loginAs(page, "ada");
  await openHistory(page, `${HELLO}/revisions/2`, "Hello Oxleaf");
  await expect(page.getByRole("button", { name: "Restore revision #2" })).toBeVisible();
});

test("AC-REV-08 a leaf with one revision says so", async ({ page }) => {
  await loginAs(page, "ada");
  await openHistory(
    page,
    `/admin/sites/demo-nl/leaves/${ids["leaf.contact"]}/revisions`,
    "Contact",
  );

  await expect(page.getByText("This is the only revision.")).toBeVisible();
});

test("AC-REV-09 opening the history of a dirty form asks first", async ({ page }) => {
  await loginAs(page, "ada");
  await page.goto(HELLO);
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Hello Oxleaf");
  await page.getByRole("textbox", { name: "Title" }).fill("Hello Oxleaf, edited");

  await page.getByRole("button", { name: "More actions" }).click();
  await page.getByRole("menuitem", { name: "History" }).click();

  await expect(page.getByRole("alertdialog", { name: "Leave without saving?" })).toBeVisible();
});

test("AC-REV-10 restoring works with the keyboard alone", async ({ page }) => {
  await loginAs(page, "ada");
  await openHistory(page, `${SERVICES}/revisions`, "Services");
  const link = revisions(page).getByRole("link", { name: "#2 · Published" });
  for (let i = 0; i < 40; i += 1) {
    if (await link.evaluate((element) => element === document.activeElement)) break;
    await page.keyboard.press("Tab");
  }
  await expect(link).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(page.getByRole("heading", { name: "Comparing #1 with #2" })).toBeVisible();

  const restore = page.getByRole("button", { name: "Restore revision #2" });
  for (let i = 0; i < 40; i += 1) {
    if (await restore.evaluate((element) => element === document.activeElement)) break;
    await page.keyboard.press("Tab");
  }
  await expect(restore).toBeFocused();
  await page.keyboard.press("Enter");
  const dialog = page.getByRole("alertdialog", { name: "Restore revision #2?" });
  await expect(dialog.getByRole("button", { name: "Cancel" })).toBeFocused();
  const confirm = dialog.getByRole("button", { name: "Restore" });
  for (let i = 0; i < 5; i += 1) {
    if (await confirm.evaluate((element) => element === document.activeElement)) break;
    await page.keyboard.press("Tab");
  }
  await expect(confirm).toBeFocused();
  await page.keyboard.press("Enter");

  await expect(
    page.getByRole("region", { name: "Notifications" }).getByText("Revision #2 restored"),
  ).toBeVisible();
  await expect(page).toHaveURL(new RegExp(`/admin/sites/demo-en/leaves/${ids["leaf.services"]}$`));
});
