import type { Browser, BrowserContext, Locator, Page } from "./fixture.ts";
import { agent, expect, FIXTURE_AGENT_TOKEN, ids, loginAs, mail, test } from "./fixture.ts";

const USERS = "/admin/users";
const DENIED = "You don't have access to this page";

function userUrl(name: string): string {
  return `${USERS}/${ids[`user.${name}`] ?? ""}`;
}

function heading(page: Page): Locator {
  return page.getByRole("heading", { level: 1 });
}

function toast(page: Page, text: string): Locator {
  return page.getByRole("region", { name: "Notifications" }).getByText(text, { exact: true });
}

/** The body rows of the page's first table. */
function bodyRows(page: Page): Locator {
  return page.getByRole("table").first().getByRole("rowgroup").nth(1).getByRole("row");
}

/** The body row of the Users list whose name link is `name`. */
function userRow(page: Page, name: string): Locator {
  return bodyRows(page).filter({ has: page.getByRole("link", { name, exact: true }) });
}

/** The cell of a row under the column header `header`. */
async function cellOf(page: Page, row: Locator, header: string): Promise<Locator> {
  const headers = await page.getByRole("table").first().getByRole("columnheader").allTextContents();
  const index = headers.findIndex((text) => text.trim() === header);
  expect(index, `column ${header}`).toBeGreaterThanOrEqual(0);
  return row.getByRole("cell").nth(index);
}

async function openUsers(page: Page): Promise<void> {
  await page.goto(USERS);
  await expect(heading(page)).toHaveText("Users");
}

async function openDetail(page: Page, name: string, title: string): Promise<void> {
  await page.goto(userUrl(name));
  await expect(heading(page)).toHaveText(title);
}

async function openInvite(page: Page): Promise<void> {
  await openUsers(page);
  await page.getByRole("button", { name: "Invite user" }).click();
  await expect(page).toHaveURL(/\/admin\/users\/invite$/);
  await expect(heading(page)).toHaveText("Invite user");
}

function assignments(page: Page): Locator {
  return page.getByRole("main").getByRole("group", { name: "Role assignments" });
}

/** Adds an assignment row to the invite form and chooses its role and scope. */
async function addAssignment(page: Page, role: string, scope: string): Promise<void> {
  await assignments(page).getByRole("button", { name: "Add role assignment" }).click();
  await assignments(page)
    .getByRole("combobox", { name: "Role" })
    .last()
    .selectOption({ label: role });
  await assignments(page)
    .getByRole("combobox", { name: "Scope" })
    .last()
    .selectOption({ label: scope });
}

/** A second browser context like the test's own: the same app, locale and time zone. */
async function secondContext(
  browser: Browser,
  baseURL: string | undefined,
): Promise<BrowserContext> {
  return browser.newContext({
    baseURL: baseURL ?? "",
    locale: "en-GB",
    timezoneId: "Europe/Amsterdam",
    viewport: { width: 1440, height: 900 },
  });
}

test("AC-USER-01 the Users list shows every user with status and role assignments", async ({
  page,
}) => {
  await loginAs(page, "ada");
  await openUsers(page);

  await expect(bodyRows(page)).toHaveCount(8);
  await expect(await cellOf(page, userRow(page, "Ivy Invited"), "Status")).toHaveText("Invited");
  await expect(await cellOf(page, userRow(page, "Dirk Deactivated"), "Status")).toHaveText(
    "Deactivated",
  );
  const tessRoles = await cellOf(page, userRow(page, "Tess Translator"), "Roles");
  await expect(tessRoles).toContainText("Translator · Oxleaf Demo – Nederlands");
  await expect(tessRoles).toContainText("Viewer · Oxleaf Demo – English");
  await expect(await cellOf(page, userRow(page, "Nora News"), "Roles")).toHaveText(
    "Editor · Oxleaf Demo · Panels: News",
  );
});

test("AC-USER-02 an editor is denied the Users list with 403", async ({ page }) => {
  await loginAs(page, "eddie");
  const response = await page.goto(USERS);

  expect(response?.status()).toBe(403);
  await expect(heading(page)).toHaveText(DENIED);
});

test("AC-USER-03 inviting a user sends the invitation and lists the user as Invited", async ({
  page,
  request,
}) => {
  await loginAs(page, "ada");
  await openInvite(page);

  await page.getByRole("textbox", { name: "Name" }).fill("New Person");
  await page.getByRole("textbox", { name: "Email" }).fill("new@oxleaf.test");
  await addAssignment(page, "Editor", "All sites in Oxleaf Demo");
  await page.getByRole("button", { name: "Send invitation" }).click();

  await expect(toast(page, "Invitation sent to new@oxleaf.test")).toBeVisible();
  await expect(page).toHaveURL(/\/admin\/users$/);
  await expect(await cellOf(page, userRow(page, "New Person"), "Status")).toHaveText("Invited");
  const sent = (await mail(request)).filter((entry) => entry.to === "new@oxleaf.test");
  expect(sent).toHaveLength(1);
  expect(sent[0]?.links.some((link) => /\/admin\/invitation\//.test(link))).toBe(true);
});

test("AC-USER-04 inviting an existing email is refused below Email", async ({ page }) => {
  await loginAs(page, "ada");
  await openInvite(page);

  await page.getByRole("textbox", { name: "Name" }).fill("Paula Again");
  await page.getByRole("textbox", { name: "Email" }).fill("paula@oxleaf.test");
  await addAssignment(page, "Editor", "All sites in Oxleaf Demo");
  await page.getByRole("button", { name: "Send invitation" }).click();

  await expect(page.getByRole("textbox", { name: "Email" })).toHaveAccessibleDescription(
    /A user with this email already exists\./,
  );
  await expect(page.getByText("A user with this email already exists.")).toBeVisible();
});

test("AC-USER-05 an invitation without a role assignment is refused", async ({ page, request }) => {
  await loginAs(page, "ada");
  await openInvite(page);

  await page.getByRole("textbox", { name: "Name" }).fill("No Role");
  await page.getByRole("textbox", { name: "Email" }).fill("norole@oxleaf.test");
  await page.getByRole("button", { name: "Send invitation" }).click();

  await expect(page.getByText("Add at least one role.")).toBeVisible();
  await expect(page).toHaveURL(/\/admin\/users\/invite$/);
  expect(await mail(request)).toEqual([]);
});

test("AC-USER-06 a narrower role takes Publish away from the user", async ({
  page,
  browser,
  baseURL,
}) => {
  await loginAs(page, "ada");
  await openDetail(page, "paula", "Paula Publisher");

  await assignments(page).getByRole("combobox", { name: "Role" }).selectOption({ label: "Editor" });
  await expect(
    assignments(page).getByRole("combobox", { name: "Scope" }).locator("option:checked"),
  ).toHaveText("All sites in Oxleaf Demo");
  await page.getByRole("button", { name: "Save", exact: true }).click();
  await expect(toast(page, "Changes saved")).toBeVisible();

  const other = await secondContext(browser, baseURL);
  try {
    const paula = await other.newPage();
    await loginAs(paula, "paula");
    await paula.goto(`/admin/sites/demo-en/leaves/${ids["leaf.services"]}`);
    await paula.reload();
    await expect(heading(paula)).toHaveText("Services");
    await expect(paula.getByRole("button", { name: "Save", exact: true })).toBeVisible();
    await expect(paula.getByRole("button", { name: "Publish", exact: true })).toHaveCount(0);
  } finally {
    await other.close();
  }
});

test("AC-USER-07 an administrator can't deactivate her own account", async ({ page }) => {
  await loginAs(page, "ada");
  await openDetail(page, "ada", "Ada Admin");

  const deactivate = page.getByRole("button", { name: "Deactivate user" });
  await expect(deactivate).toBeDisabled();
  await expect(deactivate).toHaveAccessibleDescription("You can't deactivate your own account.");
});

test("AC-USER-08 deactivating a user ends her sessions and her tokens", async ({
  page,
  browser,
  baseURL,
}) => {
  const other = await secondContext(browser, baseURL);
  try {
    const paula = await other.newPage();
    await loginAs(paula, "paula");
    await paula.goto("/admin/sites/demo-en/panels/pages");
    await expect(heading(paula)).toHaveText("Pages");

    await loginAs(page, "ada");
    await openDetail(page, "paula", "Paula Publisher");
    await page.getByRole("button", { name: "Deactivate user" }).click();
    const dialog = page.getByRole("alertdialog");
    await dialog.getByRole("button", { name: "Deactivate", exact: true }).click();
    await expect(dialog).toHaveCount(0);
    // The dialog closes when the action is sent. The detail offers "Reactivate user" once
    // `DeactivateUser` answered and the user was reloaded; leaving the page earlier aborts the
    // request or reads the list before the action committed.
    await expect(page.getByRole("button", { name: "Reactivate user" })).toBeVisible();

    await openUsers(page);
    await expect(await cellOf(page, userRow(page, "Paula Publisher"), "Status")).toHaveText(
      "Deactivated",
    );

    await paula
      .getByRole("navigation", { name: "Main" })
      .getByRole("link", { name: "News", exact: true })
      .click();
    await expect(paula).toHaveURL(/\/admin\/login(\?|$)/);

    const answer = await agent(FIXTURE_AGENT_TOKEN, baseURL ?? "").call("leaf_get", {
      leaf: ids["leaf.helloOxleaf"],
      site: "demo-en",
    });
    expect(answer.status).toBe(401);
  } finally {
    await other.close();
  }
});

test("AC-USER-09 Resend invitation sends Ivy a new email", async ({ page, request }) => {
  const before = (await mail(request)).filter((entry) => entry.to === "ivy@oxleaf.test").length;
  await loginAs(page, "ada");
  await openDetail(page, "ivy", "Ivy Invited");

  await page.getByRole("button", { name: "Resend invitation" }).click();

  await expect(toast(page, "Invitation sent to ivy@oxleaf.test")).toBeVisible();
  const after = (await mail(request)).filter((entry) => entry.to === "ivy@oxleaf.test");
  expect(after).toHaveLength(before + 1);
  expect(after.at(-1)?.links.some((link) => /\/admin\/invitation\//.test(link))).toBe(true);
});

test("AC-USER-10 the last administrator keeps her role", async ({ page }) => {
  await loginAs(page, "ada");
  await openDetail(page, "ada", "Ada Admin");

  const remove = assignments(page).getByRole("button", { name: "Remove" });
  await expect(remove).toHaveCount(2);
  await remove.first().click();
  await remove.first().click();
  await expect(assignments(page).getByRole("combobox", { name: "Role" })).toHaveCount(0);
  await page.getByRole("button", { name: "Save", exact: true }).click();

  await expect(page.getByText("At least one administrator is required.")).toBeVisible();

  await page.reload();
  await expect(heading(page)).toHaveText("Ada Admin");
  const roles = assignments(page).getByRole("combobox", { name: "Role" });
  const scopes = assignments(page).getByRole("combobox", { name: "Scope" });
  await expect(roles).toHaveCount(2);
  await expect(roles.locator("option:checked")).toHaveText(["Administrator", "Administrator"]);
  const chosen = await scopes.locator("option:checked").allTextContents();
  expect(chosen.sort()).toEqual(["All sites in Brand B", "All sites in Oxleaf Demo"]);
});

test("unsaved role assignments survive a look at another tab", async ({ page }) => {
  await loginAs(page, "ada");
  await openDetail(page, "eddie", "Eddie Editor");
  await page.getByRole("tab", { name: "Roles" }).click();
  const all = assignments(page).getByRole("checkbox", { name: "All panels" });
  await all.uncheck();

  await page.getByRole("tab", { name: "Tokens" }).click();
  await expect(all).toBeHidden();
  await page.getByRole("tab", { name: "Roles" }).click();

  await expect(all).not.toBeChecked();
  // The edit still counts as unsaved while its tab is hidden.
  await page.getByRole("tab", { name: "Tokens" }).click();
  await page.getByRole("link", { name: "News", exact: true }).click();
  await expect(page.getByRole("alertdialog", { name: "Leave without saving?" })).toBeVisible();
});

test("AC-USER-11 limiting an editor to one panel denies him the others", async ({
  page,
  browser,
  baseURL,
}) => {
  await loginAs(page, "ada");
  await openDetail(page, "eddie", "Eddie Editor");
  await page.getByRole("tab", { name: "Roles" }).click();

  const panels = assignments(page).getByRole("group", { name: "Panels" });
  await panels.getByRole("checkbox", { name: "All panels" }).uncheck();
  await panels.getByRole("checkbox", { name: "News", exact: true }).check();
  await page.getByRole("button", { name: "Save", exact: true }).click();
  await expect(toast(page, "Changes saved")).toBeVisible();

  await openUsers(page);
  await expect(await cellOf(page, userRow(page, "Eddie Editor"), "Roles")).toHaveText(
    "Editor · Oxleaf Demo · Panels: News",
  );

  const other = await secondContext(browser, baseURL);
  try {
    const eddie = await other.newPage();
    await loginAs(eddie, "eddie");
    const response = await eddie.goto("/admin/sites/demo-en/panels/pages");
    expect(response?.status()).toBe(403);
    await expect(heading(eddie)).toHaveText(DENIED);
  } finally {
    await other.close();
  }
});

test("AC-USER-12 a stale role save opens the conflict dialog and Reload shows theirs", async ({
  page,
  browser,
  baseURL,
}) => {
  const other = await secondContext(browser, baseURL);
  try {
    const b = await other.newPage();
    await loginAs(page, "ada");
    await loginAs(b, "ada");
    await openDetail(page, "paula", "Paula Publisher");
    await openDetail(b, "paula", "Paula Publisher");

    await assignments(page)
      .getByRole("combobox", { name: "Role" })
      .selectOption({ label: "Editor" });
    await page.getByRole("button", { name: "Save", exact: true }).click();
    await expect(toast(page, "Changes saved")).toBeVisible();

    const statuses: number[] = [];
    b.on("response", (response) => {
      if (response.url().includes("/admin/api/actions/user_update")) {
        statuses.push(response.status());
      }
    });
    await assignments(b).getByRole("combobox", { name: "Role" }).selectOption({ label: "Viewer" });
    await b.getByRole("button", { name: "Save", exact: true }).click();

    const dialog = b.getByRole("alertdialog", { name: "This user changed while you were editing" });
    await expect(dialog).toBeVisible();
    expect(statuses).toContain(409);
    await dialog.getByRole("button", { name: "Reload" }).click();
    await expect(dialog).toHaveCount(0);
    await expect(assignments(b).getByRole("combobox", { name: "Role" })).toHaveValue("editor");
  } finally {
    await other.close();
  }
});

test("AC-USER-13 an assignment without a panel is refused and sends no email", async ({
  page,
  request,
}) => {
  await loginAs(page, "ada");
  await openInvite(page);

  await page.getByRole("textbox", { name: "Name" }).fill("No Panel");
  await page.getByRole("textbox", { name: "Email" }).fill("nopanel@oxleaf.test");
  await addAssignment(page, "Editor", "All sites in Oxleaf Demo");
  await assignments(page).getByRole("checkbox", { name: "All panels" }).uncheck();
  await page.getByRole("button", { name: "Send invitation" }).click();

  await expect(page.getByText("Choose at least one panel.")).toBeVisible();
  expect(await mail(request)).toEqual([]);
});
