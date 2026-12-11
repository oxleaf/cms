import type { Page } from "./fixture.ts";
import { expect, FIXTURE_NOW, FIXTURE_PASSWORD, ids, loginAs, test } from "./fixture.ts";

const HELLO = `/admin/sites/demo-en/leaves/${ids["leaf.helloOxleaf"]}`;

async function openHello(page: Page): Promise<void> {
  await page.goto(HELLO);
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Hello Oxleaf");
}

function sidebarPages(page: Page) {
  return page
    .getByRole("navigation", { name: "Main" })
    .getByRole("link", { name: "Pages", exact: true });
}

test("AC-GUARD-01 leaving a dirty form asks first; Stay keeps the edit", async ({ page }) => {
  await page.clock.install({ time: FIXTURE_NOW });
  await loginAs(page, "ada");
  await openHello(page);
  await page.getByRole("textbox", { name: "Title" }).fill("Hello Oxleaf, edited");
  // The edit is in the local backup before the user leaves.
  await page.clock.runFor(2500);
  await expect.poll(() => backupCount(page)).toBe(1);

  await sidebarPages(page).click();
  const dialog = page.getByRole("alertdialog", { name: "Leave without saving?" });
  await expect(dialog).toBeVisible();
  await expect(dialog.getByRole("button", { name: "Stay" })).toBeFocused();
  await dialog.getByRole("button", { name: "Stay" }).click();
  await expect(page).toHaveURL(new RegExp(`${HELLO}$`));
  await expect(page.getByRole("textbox", { name: "Title" })).toHaveValue("Hello Oxleaf, edited");

  await sidebarPages(page).click();
  await page
    .getByRole("alertdialog", { name: "Leave without saving?" })
    .getByRole("button", { name: "Discard changes" })
    .click();
  await expect(page).toHaveURL(/\/admin\/sites\/demo-en\/panels\/pages$/);
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Pages");

  // "Discard changes" leaves no backup behind: reopening the leaf offers none.
  await page.clock.runFor(2500);
  await expect.poll(() => backupCount(page)).toBe(0);
  await openHello(page);
  await expect(page.getByRole("textbox", { name: "Title" })).toHaveValue("Hello Oxleaf");
  await expect(page.getByText(/You have unsaved changes from/)).toHaveCount(0);
});

test("AC-GUARD-02 a form whose edit was typed back leaves without asking", async ({ page }) => {
  await loginAs(page, "ada");
  await openHello(page);
  const title = page.getByRole("textbox", { name: "Title" });
  await title.fill("Changed");
  await title.fill("Hello Oxleaf");

  await sidebarPages(page).click();

  await expect(page).toHaveURL(/\/admin\/sites\/demo-en\/panels\/pages$/);
  await expect(page.getByRole("alertdialog")).toHaveCount(0);
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Pages");
});

test("AC-GUARD-01 browser back from a dirty form asks first; Stay keeps the URL and the edit", async ({
  page,
}) => {
  await loginAs(page, "ada");
  await page.goto("/admin/sites/demo-en/panels/news");
  await expect(page.getByRole("heading", { level: 1, name: "News" })).toBeVisible();
  // An in-app navigation, so going back is a history navigation inside the admin.
  await page.getByRole("link", { name: "Hello Oxleaf", exact: true }).click();
  await expect(page).toHaveURL(new RegExp(`${HELLO}$`));
  await page.getByRole("textbox", { name: "Title" }).fill("Hello Oxleaf, edited");

  await page.goBack();
  const dialog = page.getByRole("alertdialog", { name: "Leave without saving?" });
  await expect(dialog).toBeVisible();
  await expect(dialog.getByRole("button", { name: "Stay" })).toBeFocused();
  await dialog.getByRole("button", { name: "Stay" }).click();
  await expect(page).toHaveURL(new RegExp(`${HELLO}$`));
  await expect(page.getByRole("textbox", { name: "Title" })).toHaveValue("Hello Oxleaf, edited");

  await page.goBack();
  await page
    .getByRole("alertdialog", { name: "Leave without saving?" })
    .getByRole("button", { name: "Discard changes" })
    .click();
  await expect(page).toHaveURL(/\/admin\/sites\/demo-en\/panels\/news$/);
  await expect(page.getByRole("heading", { level: 1, name: "News" })).toBeVisible();
});

test("AC-GUARD-03 reloading a dirty form asks the browser's own question", async ({ page }) => {
  await loginAs(page, "ada");
  await openHello(page);
  await page.getByRole("textbox", { name: "Title" }).fill("Hello Oxleaf, edited");
  const types: string[] = [];
  page.on("dialog", (dialog) => {
    types.push(dialog.type());
    void dialog.accept();
  });

  await page.reload();

  expect(types).toContain("beforeunload");
});

/** The number of records in the local backup's store. */
function backupCount(page: Page): Promise<number> {
  return page.evaluate(
    () =>
      new Promise<number>((resolve, reject) => {
        const open = indexedDB.open("oxleaf-admin");
        open.onerror = () => {
          reject(new Error("the backup database does not open"));
        };
        open.onsuccess = () => {
          const db = open.result;
          if (!db.objectStoreNames.contains("backups")) {
            db.close();
            resolve(0);
            return;
          }
          const count = db.transaction("backups").objectStore("backups").count();
          count.onsuccess = () => {
            db.close();
            resolve(count.result);
          };
          count.onerror = () => {
            db.close();
            reject(new Error("the backups do not count"));
          };
        };
      }),
  );
}

/** AC-GUARD-04's steps: an edit kept in the local backup, then a reload. */
async function backupAndReload(page: Page): Promise<void> {
  await page.clock.install({ time: FIXTURE_NOW });
  await loginAs(page, "ada");
  await openHello(page);
  await page.getByRole("textbox", { name: "Title" }).fill("Backup test");
  await page.clock.runFor(2500);
  page.on("dialog", (dialog) => {
    void dialog.accept();
  });
  await page.reload();
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Hello Oxleaf");
}

test("AC-GUARD-04 an unsaved edit survives a reload and can be restored", async ({ page }) => {
  await backupAndReload(page);

  await expect(page.getByText("You have unsaved changes from 13:00 on this device.")).toBeVisible();
  await page.getByRole("button", { name: "Restore" }).click();
  await expect(page.getByRole("textbox", { name: "Title" })).toHaveValue("Backup test");
  await expect(page.getByRole("status").filter({ hasText: "Unsaved changes" })).toBeVisible();
});

test("AC-GUARD-05 Discard drops the backup for good", async ({ page }) => {
  await backupAndReload(page);
  await expect(page.getByText("You have unsaved changes from 13:00 on this device.")).toBeVisible();

  await page.getByRole("button", { name: "Discard", exact: true }).click();

  await expect(page.getByRole("textbox", { name: "Title" })).toHaveValue("Hello Oxleaf");
  await expect(page.getByText("You have unsaved changes from 13:00 on this device.")).toHaveCount(
    0,
  );
  // The record is deleted in the background: the store is empty before the leaf is opened again.
  await expect.poll(() => backupCount(page)).toBe(0);
  await openHello(page);
  await expect(page.getByRole("textbox", { name: "Title" })).toHaveValue("Hello Oxleaf");
  await expect(page.getByText(/You have unsaved changes from/)).toHaveCount(0);
});

test("AC-GUARD-08 Restore over changes made since the leaf opened asks first; Cancel keeps them", async ({
  page,
}) => {
  await backupAndReload(page);
  const banner = page.getByText("You have unsaved changes from 13:00 on this device.");
  const title = page.getByRole("textbox", { name: "Title" });
  await expect(banner).toBeVisible();
  await title.fill("Newer");
  // The form's own backup of the newer edit, beside the offered one.
  await page.clock.runFor(2500);
  await expect.poll(() => backupCount(page)).toBe(2);

  await page.getByRole("button", { name: "Restore" }).click();
  const dialog = page.getByRole("alertdialog", { name: "Replace your recent changes?" });
  await expect(dialog).toBeVisible();
  await expect(dialog).toContainText(
    "Restore replaces what you changed on this page just now with the changes from 13:00.",
  );
  await expect(dialog.getByRole("button", { name: "Cancel" })).toBeFocused();
  await dialog.getByRole("button", { name: "Cancel" }).click();

  await expect(dialog).toHaveCount(0);
  await expect(title).toHaveValue("Newer");
  await expect(banner).toBeVisible();
  await page.clock.runFor(2500);
  expect(await backupCount(page)).toBe(2);

  await page.getByRole("button", { name: "Restore" }).click();
  await dialog.getByRole("button", { name: "Restore" }).click();

  await expect(title).toHaveValue("Backup test");
  await expect(banner).toHaveCount(0);
  await expect(page.getByRole("status").filter({ hasText: "Unsaved changes" })).toBeVisible();
  await expect.poll(() => backupCount(page)).toBe(1);
});

test("AC-GUARD-06 an expired session asks for the password and the save goes through after it", async ({
  page,
}) => {
  await loginAs(page, "ada");
  await openHello(page);
  await page.getByRole("textbox", { name: "Title" }).fill("Hello Oxleaf, after a new sign-in");
  await page.context().clearCookies();

  await page.getByRole("button", { name: "Save", exact: true }).click();

  const dialog = page.getByRole("dialog", { name: "Your session has expired" });
  await expect(dialog).toBeVisible();
  await expect(dialog).toContainText("ada@oxleaf.test");
  await dialog.getByLabel("Password").fill(FIXTURE_PASSWORD);
  await dialog.getByRole("button", { name: "Sign in" }).click();
  await expect(page.getByRole("status").filter({ hasText: "Changes saved" })).toBeVisible();
  await expect(dialog).toHaveCount(0);

  await page.reload();
  await expect(page.getByRole("textbox", { name: "Title" })).toHaveValue(
    "Hello Oxleaf, after a new sign-in",
  );
});
