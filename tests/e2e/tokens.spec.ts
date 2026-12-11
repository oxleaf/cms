import type { Locator, Page } from "./fixture.ts";
import {
  actions,
  agent,
  expect,
  FIXTURE_AGENT_TOKEN,
  FIXTURE_NOW,
  ids,
  loginAs,
  setAppClock,
  test,
} from "./fixture.ts";

const TOKENS = "/admin/account/tokens";
const HELLO_EN = `/admin/sites/demo-en/leaves/${ids["leaf.helloOxleaf"]}`;
const HELLO_NL = `/admin/sites/demo-nl/leaves/${ids["leaf.helloOxleaf"]}`;

function heading(page: Page): Locator {
  return page.getByRole("heading", { level: 1 });
}

function toast(page: Page, text: string): Locator {
  return page.getByRole("region", { name: "Notifications" }).getByText(text, { exact: true });
}

function tokenTable(page: Page): Locator {
  return page.getByRole("main").getByRole("table");
}

/** The body rows of the token table. */
function bodyRows(page: Page): Locator {
  return tokenTable(page).getByRole("rowgroup").nth(1).getByRole("row");
}

/** The body row whose first cell starts with the token's name. */
function tokenRow(page: Page, name: string): Locator {
  return bodyRows(page).filter({
    has: page.getByRole("cell").first().getByText(name, { exact: true }),
  });
}

/** The cell of a row under the column header `header`. */
async function cellOf(page: Page, row: Locator, header: string): Promise<Locator> {
  const headers = (await tokenTable(page).getByRole("columnheader").allTextContents()).map((h) =>
    h.trim(),
  );
  const index = headers.indexOf(header);
  expect(index, `column ${header}`).toBeGreaterThanOrEqual(0);
  return row.getByRole("cell").nth(index);
}

async function openTokens(page: Page): Promise<void> {
  await page.goto(TOKENS);
  await expect(heading(page)).toHaveText("Agent tokens");
}

function createDialog(page: Page): Locator {
  return page.getByRole("dialog", { name: "Create token" });
}

async function openCreate(page: Page): Promise<Locator> {
  await page.getByRole("button", { name: "Create token" }).click();
  const dialog = createDialog(page);
  await expect(dialog).toBeVisible();
  return dialog;
}

/** Creates a token through the dialog and returns its secret from the show-once view. */
async function createToken(
  page: Page,
  name: string,
  scopes: readonly string[],
  expires?: string,
): Promise<string> {
  const dialog = await openCreate(page);
  await dialog.getByRole("textbox", { name: "Name" }).fill(name);
  for (const scope of scopes) await dialog.getByRole("checkbox", { name: scope }).check();
  if (expires !== undefined) {
    await dialog.getByRole("combobox", { name: "Expires" }).click();
    await page.getByRole("option", { name: expires, exact: true }).click();
  }
  await dialog.getByRole("button", { name: "Create", exact: true }).click();
  const secret = dialog.getByRole("textbox", { name: "Token" });
  await expect(secret).toHaveValue(/^oxl_/);
  const value = await secret.inputValue();
  await dialog.getByRole("button", { name: "Done" }).click();
  await expect(dialog).toHaveCount(0);
  return value;
}

/** The `leaf_get` of a leaf through an agent token. */
async function leafGet(
  token: string,
  baseURL: string,
  leaf: string,
  site: string,
): Promise<{ version: number; fields: Record<string, unknown> }> {
  const read = await agent(token, baseURL).call("leaf_get", { leaf, site });
  expect(read.isError, JSON.stringify(read.error)).toBe(false);
  return (
    read.result as { structuredContent: { version: number; fields: Record<string, unknown> } }
  ).structuredContent;
}

/** The items of a leaf's History list. */
async function historyItems(page: Page, url: string, title: string): Promise<Locator> {
  await page.goto(`${url}/revisions`);
  await expect(heading(page)).toHaveText(`History of ${title}`);
  return page.getByRole("list", { name: "Revisions" }).getByRole("listitem");
}

test("AC-TOKEN-01 the token list shows the token's scopes, last use and expiry", async ({
  page,
}) => {
  await loginAs(page, "paula");
  await openTokens(page);

  await expect(bodyRows(page)).toHaveCount(1);
  const row = tokenRow(page, "Content agent");
  await expect(row).toHaveCount(1);
  await expect(await cellOf(page, row, "Scopes")).toHaveText(
    "English: View, Edit · Nederlands: View, Edit",
  );
  await expect(await cellOf(page, row, "Last used")).toHaveText("27 Nov 2026, 08:15");
  await expect(await cellOf(page, row, "Expires")).toHaveText("26 Dec 2026, 13:00");
});

test("AC-TOKEN-02 the scope table offers only what the user's roles include", async ({ page }) => {
  await loginAs(page, "eddie");
  await openTokens(page);
  const dialog = await openCreate(page);

  const scopes = dialog.getByRole("table", { name: "Scopes" });
  await expect(scopes.getByRole("rowgroup").nth(1).getByRole("row")).toHaveCount(2);
  await expect(
    scopes.getByRole("cell", { name: "Oxleaf Demo – English", exact: true }),
  ).toBeVisible();
  await expect(
    scopes.getByRole("cell", { name: "Oxleaf Demo – Nederlands", exact: true }),
  ).toBeVisible();
  const publish = dialog.getByRole("checkbox", { name: "Publish on English" });
  await expect(publish).toBeDisabled();
  await expect(publish).toHaveAccessibleDescription("Your roles don't include Publish on English.");
  await expect(dialog.getByRole("checkbox", { name: "Delete on English" })).toBeDisabled();
  await expect(dialog.getByRole("checkbox", { name: "View on English" })).toBeEnabled();
  await expect(dialog.getByRole("checkbox", { name: "Edit on English" })).toBeEnabled();
});

test("AC-TOKEN-03 a new token is shown once and listed with its scopes and expiry", async ({
  page,
}) => {
  await page.clock.setFixedTime(FIXTURE_NOW);
  await loginAs(page, "eddie");
  await openTokens(page);
  const dialog = await openCreate(page);

  await dialog.getByRole("textbox", { name: "Name" }).fill("Translator bot");
  await dialog.getByRole("checkbox", { name: "Edit on Nederlands" }).check();
  await expect(dialog.getByRole("checkbox", { name: "View on Nederlands" })).toBeChecked();
  await dialog.getByRole("button", { name: "Create", exact: true }).click();

  await expect(dialog.getByText("Copy this token now. You won't see it again.")).toBeVisible();
  const secret = dialog.getByRole("textbox", { name: "Token" });
  await expect(secret).toHaveValue(/^oxl_/);
  await expect(secret).toHaveAttribute("readonly", "");
  await dialog.getByRole("button", { name: "Done" }).click();
  await expect(dialog).toHaveCount(0);

  const row = tokenRow(page, "Translator bot");
  await expect(await cellOf(page, row, "Scopes")).toHaveText("Nederlands: View, Edit");
  await expect(await cellOf(page, row, "Last used")).toHaveText("Never");
  await expect(await cellOf(page, row, "Expires")).toHaveText("31 Dec 2026, 13:00");
});

test("AC-TOKEN-04 a token writes only where its scopes allow and is named in History", async ({
  page,
  request,
  baseURL,
}) => {
  await loginAs(page, "eddie");
  await openTokens(page);
  const secret = await createToken(page, "Translator bot", ["Edit on Nederlands"]);
  const enBefore = await (await historyItems(page, HELLO_EN, "Hello Oxleaf")).count();

  const leaf = ids["leaf.helloOxleaf"] ?? "";
  const en = await leafGet(FIXTURE_AGENT_TOKEN, baseURL ?? "", leaf, "demo-en");
  const refused = await agent(secret, baseURL ?? "").call("UpdateLeaf", {
    leaf,
    site: "demo-en",
    base_version: en.version,
    fields: { ...en.fields, summary: "Agent edit" },
  });
  expect(refused.isError).toBe(true);
  expect((await actions(request)).filter((entry) => entry.action === "UpdateLeaf")).toEqual([]);
  await expect(await historyItems(page, HELLO_EN, "Hello Oxleaf")).toHaveCount(enBefore);

  const nl = await leafGet(secret, baseURL ?? "", leaf, "demo-nl");
  const done = await agent(secret, baseURL ?? "").call("UpdateLeaf", {
    leaf,
    site: "demo-nl",
    base_version: nl.version,
    fields: { ...nl.fields, summary: "Door de vertaalbot." },
  });
  expect(done.isError, JSON.stringify(done.error)).toBe(false);

  const items = await historyItems(page, HELLO_NL, "Hallo Oxleaf");
  const newest = items.first();
  await expect(newest).toContainText("Translator bot (Eddie Editor)");
  await expect(newest).toContainText("MCP");
});

test("AC-TOKEN-05 a token needs at least one scope", async ({ page }) => {
  await loginAs(page, "eddie");
  await openTokens(page);
  const dialog = await openCreate(page);

  await dialog.getByRole("textbox", { name: "Name" }).fill("No scope bot");
  await dialog.getByRole("button", { name: "Create", exact: true }).click();

  await expect(dialog.getByText("Choose at least one scope.")).toBeVisible();
  await expect(dialog.getByRole("textbox", { name: "Token" })).toHaveCount(0);
});

test("AC-TOKEN-06 a revoked token disappears and stops working", async ({ page, baseURL }) => {
  await loginAs(page, "paula");
  await openTokens(page);

  await page.getByRole("button", { name: "Revoke Content agent" }).click();
  const dialog = page.getByRole("alertdialog", { name: "Revoke Content agent?" });
  await expect(dialog).toContainText("Agents using this token stop working immediately.");
  await dialog.getByRole("button", { name: "Revoke", exact: true }).click();

  await expect(tokenRow(page, "Content agent")).toHaveCount(0);
  await expect(page.getByText("You have no agent tokens yet.")).toBeVisible();
  const answer = await agent(FIXTURE_AGENT_TOKEN, baseURL ?? "").call("leaf_get", {
    leaf: ids["leaf.helloOxleaf"],
    site: "demo-en",
  });
  expect(answer.status).toBe(401);
});

test("AC-TOKEN-07 an administrator sees a user's tokens with Revoke", async ({ page }) => {
  await loginAs(page, "ada");
  await page.goto(`/admin/users/${ids["user.paula"] ?? ""}`);
  await expect(heading(page)).toHaveText("Paula Publisher");
  await page.getByRole("tab", { name: "Tokens" }).click();

  const panel = page.getByRole("tabpanel", { name: "Tokens" });
  await expect(panel.getByText("Content agent", { exact: true })).toBeVisible();
  await expect(panel.getByRole("button", { name: "Revoke Content agent" })).toBeVisible();
});

test("AC-TOKEN-08 creating a token is audit-logged", async ({ page }) => {
  await loginAs(page, "paula");
  await openTokens(page);
  await createToken(page, "Release bot", ["View on English"]);

  await loginAs(page, "ada");
  await page.goto("/admin/audit");
  await expect(heading(page)).toHaveText("Audit log");
  const newest = page.getByRole("table").getByRole("rowgroup").nth(1).getByRole("row").first();
  const headers = (await page.getByRole("table").getByRole("columnheader").allTextContents()).map(
    (h) => h.trim(),
  );
  const cell = (name: string) => newest.getByRole("cell").nth(headers.indexOf(name));
  await expect(cell("Action")).toHaveText("Created token");
  await expect(cell("Item")).toHaveText("Release bot");
  await expect(cell("Actor")).toHaveText("Paula Publisher");
});

test("AC-TOKEN-09 narrowing the owner's role narrows the token at once", async ({
  page,
  request,
  baseURL,
}) => {
  await loginAs(page, "ada");
  await page.goto(`/admin/users/${ids["user.paula"] ?? ""}`);
  await expect(heading(page)).toHaveText("Paula Publisher");
  const assignments = page.getByRole("main").getByRole("group", { name: "Role assignments" });
  await assignments.getByRole("combobox", { name: "Role" }).selectOption({ label: "Viewer" });
  await expect(
    assignments.getByRole("combobox", { name: "Scope" }).locator("option:checked"),
  ).toHaveText("All sites in Oxleaf Demo");
  await page.getByRole("button", { name: "Save", exact: true }).click();
  await expect(toast(page, "Changes saved")).toBeVisible();

  await loginAs(page, "paula");
  await openTokens(page);
  await expect(tokenRow(page, "Content agent")).toContainText("Some scopes no longer apply");

  const leaf = ids["leaf.helloOxleaf"] ?? "";
  const doc = await leafGet(FIXTURE_AGENT_TOKEN, baseURL ?? "", leaf, "demo-en");
  const refused = await agent(FIXTURE_AGENT_TOKEN, baseURL ?? "").call("UpdateLeaf", {
    leaf,
    site: "demo-en",
    base_version: doc.version,
    fields: { ...doc.fields, summary: "Agent edit" },
  });
  expect(refused.isError).toBe(true);
  expect((await actions(request)).filter((entry) => entry.action === "UpdateLeaf")).toEqual([]);
});

test("AC-TOKEN-10 a user without tokens sees the empty state", async ({ page }) => {
  await loginAs(page, "eddie");
  await openTokens(page);

  await expect(page.getByText("You have no agent tokens yet.", { exact: true })).toBeVisible();
  await expect(page.getByRole("button", { name: "Create token" })).toBeVisible();
  await expect(page.getByRole("table")).toHaveCount(0);
});

test("AC-TOKEN-11 a token is created with the keyboard alone", async ({ page }) => {
  await loginAs(page, "eddie");
  await openTokens(page);
  const dialog = await openCreate(page);

  const name = dialog.getByRole("textbox", { name: "Name" });
  await expect(name).toBeFocused();
  await page.keyboard.type("Kbd bot");
  const edit = dialog.getByRole("checkbox", { name: "Edit on English" });
  for (let step = 0; step < 20; step += 1) {
    if (await edit.evaluate((element) => element === document.activeElement)) break;
    await page.keyboard.press("Tab");
  }
  await expect(edit).toBeFocused();
  await page.keyboard.press("Space");
  await expect(edit).toBeChecked();
  await expect(dialog.getByRole("checkbox", { name: "View on English" })).toBeChecked();

  const create = dialog.getByRole("button", { name: "Create", exact: true });
  for (let step = 0; step < 20; step += 1) {
    if (await create.evaluate((element) => element === document.activeElement)) break;
    await page.keyboard.press("Tab");
  }
  await expect(create).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(dialog.getByRole("textbox", { name: "Token" })).toBeVisible();
  await expect(dialog.getByRole("textbox", { name: "Token" })).toHaveValue(/^oxl_/);
});

test("AC-TOKEN-12 every token expires, after 30 days unless chosen otherwise", async ({ page }) => {
  await page.clock.setFixedTime(FIXTURE_NOW);
  await loginAs(page, "eddie");
  await openTokens(page);
  const dialog = await openCreate(page);

  const expires = dialog.getByRole("combobox", { name: "Expires" });
  await expect(expires).toHaveText(/In 30 days/);
  await expires.click();
  await expect(page.getByRole("option")).toHaveText([
    "In 7 days",
    "In 30 days",
    "In 90 days",
    "In 365 days",
  ]);
  await expect(page.getByRole("option", { name: "In 30 days" })).toHaveAttribute(
    "aria-selected",
    "true",
  );
  await page.keyboard.press("Escape");
  await expect(page.getByRole("option")).toHaveCount(0);
  await expect(dialog).toBeVisible();

  await dialog.getByRole("textbox", { name: "Name" }).fill("Yearly bot");
  await dialog.getByRole("checkbox", { name: "View on English" }).check();
  await expires.click();
  await page.getByRole("option", { name: "In 365 days", exact: true }).click();
  await dialog.getByRole("button", { name: "Create", exact: true }).click();
  await expect(dialog.getByRole("textbox", { name: "Token" })).toHaveValue(/^oxl_/);
  await dialog.getByRole("button", { name: "Done" }).click();

  await expect(await cellOf(page, tokenRow(page, "Yearly bot"), "Expires")).toHaveText(
    "1 Dec 2027, 13:00",
  );
});

test("AC-TOKEN-13 a token warns a week before it expires and stops working after", async ({
  page,
  request,
  baseURL,
}) => {
  // Both clocks move together; the session starts at the new time, as one that ages idle would end.
  const at = async (now: string) => {
    await setAppClock(request, now);
    await page.clock.setFixedTime(now);
    await loginAs(page, "paula");
    await openTokens(page);
  };
  const row = tokenRow(page, "Content agent");

  await at("2026-12-18T12:00:00Z");
  await expect(row).toHaveCount(1);
  await expect(row.getByText(/^Expires in/)).toHaveCount(0);

  await at("2026-12-20T12:00:00Z");
  await expect(row.getByText("Expires in 6 days", { exact: true })).toBeVisible();

  await at("2026-12-26T12:00:01Z");
  await expect(row.getByText("Expired", { exact: true })).toBeVisible();
  const answer = await agent(FIXTURE_AGENT_TOKEN, baseURL ?? "").call("leaf_get", {
    leaf: ids["leaf.helloOxleaf"],
    site: "demo-en",
  });
  expect(answer.status).toBe(401);
});
