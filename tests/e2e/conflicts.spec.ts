import type { Browser, BrowserContext, Page } from "./fixture.ts";
import {
  actAs,
  agent,
  expect,
  FIXTURE_AGENT_TOKEN,
  FIXTURE_NOW,
  ids,
  loginAs,
  test,
} from "./fixture.ts";

const SERVICES = `/admin/sites/demo-en/leaves/${ids["leaf.services"]}`;
const HELLO = `/admin/sites/demo-en/leaves/${ids["leaf.helloOxleaf"]}`;
const CONFLICT = "This item changed while you were editing";

async function openServices(page: Page): Promise<void> {
  await page.goto(SERVICES);
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Services");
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

function alsoHere(page: Page) {
  return page.getByRole("group", { name: "Also here" });
}

function toast(page: Page, text: string) {
  return page.getByRole("region", { name: "Notifications" }).getByText(text, { exact: true });
}

/** The editable area of the Services Text block. */
function textBody(page: Page) {
  return page
    .getByRole("group", { name: /^Text:/ })
    .getByRole("textbox")
    .first();
}

async function editText(page: Page, words: string): Promise<void> {
  await textBody(page).click();
  await page.keyboard.press("End");
  await page.keyboard.type(words);
}

async function saveTitle(page: Page, title: string): Promise<void> {
  await page.getByRole("textbox", { name: "Title" }).fill(title);
  await page.getByRole("button", { name: "Save", exact: true }).click();
  await expect(toast(page, "Changes saved")).toBeVisible();
}

/** AC-CONF-03 and AC-CONF-04: Paula's unsaved Text edit, Eddie's saved title, Paula's stale save. */
async function staleSave(page: Page, eddie: Page): Promise<void> {
  await editText(page, " Paula was here.");
  await saveTitle(eddie, "Services 2");
  await expect(page.getByText("Eddie Editor saved a newer version at 13:00.")).toBeVisible({
    timeout: 3000,
  });
  await page.getByRole("button", { name: "Save", exact: true }).click();
  await expect(page.getByRole("alertdialog", { name: CONFLICT })).toBeVisible();
}

test("AC-CONF-01 two people on one leaf see each other, and a closed page leaves the group", async ({
  page,
  browser,
  baseURL,
}) => {
  await page.clock.setFixedTime(FIXTURE_NOW);
  const other = await secondContext(browser, baseURL);
  try {
    const eddie = await other.newPage();
    await eddie.clock.setFixedTime(FIXTURE_NOW);
    await loginAs(page, "paula");
    await loginAs(eddie, "eddie");
    await openServices(page);
    await openServices(eddie);

    await expect(alsoHere(page).getByRole("img", { name: "Eddie Editor" })).toBeVisible({
      timeout: 3000,
    });
    await expect(alsoHere(eddie).getByRole("img", { name: "Paula Publisher" })).toBeVisible({
      timeout: 3000,
    });
    await eddie.close();
    await expect(page.getByRole("img", { name: "Eddie Editor" })).toHaveCount(0, { timeout: 4000 });
  } finally {
    await other.close();
  }
});

test("AC-CONF-02 a clean form takes the other's saved version with a toast", async ({
  page,
  browser,
  baseURL,
}) => {
  await page.clock.setFixedTime(FIXTURE_NOW);
  const other = await secondContext(browser, baseURL);
  try {
    const eddie = await other.newPage();
    await loginAs(page, "paula");
    await loginAs(eddie, "eddie");
    await openServices(page);
    await openServices(eddie);

    await saveTitle(eddie, "Services 2");

    await expect(toast(page, "Updated with changes by Eddie Editor.")).toBeVisible({
      timeout: 3000,
    });
    await expect(page.getByRole("textbox", { name: "Title" })).toHaveValue("Services 2");
  } finally {
    await other.close();
  }
});

test("AC-CONF-03 a dirty form shows a banner instead", async ({ page, browser, baseURL }) => {
  await page.clock.setFixedTime(FIXTURE_NOW);
  const other = await secondContext(browser, baseURL);
  try {
    const eddie = await other.newPage();
    await loginAs(page, "paula");
    await loginAs(eddie, "eddie");
    await openServices(page);
    await openServices(eddie);
    await editText(page, " Paula was here.");

    await saveTitle(eddie, "Services 2");

    const banner = page.getByRole("status").filter({
      hasText: "Eddie Editor saved a newer version at 13:00.",
    });
    await expect(banner).toBeVisible({ timeout: 3000 });
    await expect(banner.getByRole("button", { name: "Review now" })).toBeVisible();
  } finally {
    await other.close();
  }
});

test("AC-CONF-04 a stale save answers 409 and the dialog lists what each changed", async ({
  page,
  browser,
  baseURL,
}) => {
  await page.clock.setFixedTime(FIXTURE_NOW);
  const other = await secondContext(browser, baseURL);
  try {
    const eddie = await other.newPage();
    await loginAs(page, "paula");
    await loginAs(eddie, "eddie");
    await openServices(page);
    await openServices(eddie);
    await editText(page, " Paula was here.");
    await saveTitle(eddie, "Services 2");
    await expect(page.getByText("Eddie Editor saved a newer version at 13:00.")).toBeVisible({
      timeout: 3000,
    });
    const statuses: number[] = [];
    page.on("response", (response) => {
      if (response.url().includes("/admin/api/actions/leaf_update"))
        statuses.push(response.status());
    });

    await page.getByRole("button", { name: "Save", exact: true }).click();

    const dialog = page.getByRole("alertdialog", { name: CONFLICT });
    await expect(dialog).toBeVisible();
    expect(statuses).toContain(409);
    await expect(
      dialog.getByRole("list", { name: "Changed only by Eddie Editor" }).getByRole("listitem"),
    ).toHaveText(["Title"]);
    await expect(
      dialog.getByRole("list", { name: "Changed by both of you" }).getByRole("listitem"),
    ).toHaveCount(0);
  } finally {
    await other.close();
  }
});

test("AC-CONF-05 Merge changes keeps both edits, and the merged form saves", async ({
  page,
  browser,
  baseURL,
}) => {
  await page.clock.setFixedTime(FIXTURE_NOW);
  const other = await secondContext(browser, baseURL);
  try {
    const eddie = await other.newPage();
    await loginAs(page, "paula");
    await loginAs(eddie, "eddie");
    await openServices(page);
    await openServices(eddie);
    await staleSave(page, eddie);

    await page
      .getByRole("alertdialog", { name: CONFLICT })
      .getByRole("button", { name: "Merge changes" })
      .click();
    await page.getByRole("button", { name: "Save", exact: true }).click();

    await expect(toast(page, "Changes saved")).toBeVisible();
    await page.reload();
    await expect(page.getByRole("textbox", { name: "Title" })).toHaveValue("Services 2");
    await expect(textBody(page)).toContainText("Paula was here.");
  } finally {
    await other.close();
  }
});

test("AC-CONF-06 Overwrite with mine saves my version on top of theirs, which stays in History", async ({
  page,
  browser,
  baseURL,
}) => {
  await page.clock.setFixedTime(FIXTURE_NOW);
  const other = await secondContext(browser, baseURL);
  try {
    const eddie = await other.newPage();
    await loginAs(page, "paula");
    await loginAs(eddie, "eddie");
    await openServices(page);
    await openServices(eddie);
    await page.getByRole("textbox", { name: "Title" }).fill("Paula title");
    await saveTitle(eddie, "Eddie title");

    await page.getByRole("button", { name: "Save", exact: true }).click();
    await page
      .getByRole("alertdialog", { name: CONFLICT })
      .getByRole("button", { name: "Overwrite with mine" })
      .click();
    await expect(toast(page, "Changes saved")).toBeVisible();

    await page.reload();
    await expect(page.getByRole("textbox", { name: "Title" })).toHaveValue("Paula title");
    await page.goto(`${SERVICES}/revisions`);
    const items = page.getByRole("list", { name: "Revisions" }).getByRole("listitem");
    await expect(items.nth(0)).toContainText("#5 · Updated");
    await expect(items.nth(0)).toContainText("Paula Publisher");
    await expect(items.nth(1)).toContainText("#4 · Updated");
    await expect(items.nth(1)).toContainText("Eddie Editor");
  } finally {
    await other.close();
  }
});

test("AC-CONF-07 Discard mine loads their version and the form is clean", async ({
  page,
  browser,
  baseURL,
}) => {
  await page.clock.setFixedTime(FIXTURE_NOW);
  const other = await secondContext(browser, baseURL);
  try {
    const eddie = await other.newPage();
    await loginAs(page, "paula");
    await loginAs(eddie, "eddie");
    await openServices(page);
    await openServices(eddie);
    await staleSave(page, eddie);

    await page
      .getByRole("alertdialog", { name: CONFLICT })
      .getByRole("button", { name: "Discard mine" })
      .click();

    await expect(page.getByRole("textbox", { name: "Title" })).toHaveValue("Services 2");
    await expect(textBody(page)).toHaveText("We design and build websites.");
    const saveState = page.getByRole("main").getByRole("status").first();
    await expect(saveState).toHaveText("");
    await expect(page.getByText("Eddie Editor saved a newer version at 13:00.")).toHaveCount(0);
  } finally {
    await other.close();
  }
});

test("AC-CONF-08 Escape closes the dialog and keeps my edit", async ({
  page,
  browser,
  baseURL,
}) => {
  await page.clock.setFixedTime(FIXTURE_NOW);
  const other = await secondContext(browser, baseURL);
  try {
    const eddie = await other.newPage();
    await loginAs(page, "paula");
    await loginAs(eddie, "eddie");
    await openServices(page);
    await openServices(eddie);
    await staleSave(page, eddie);

    await page.keyboard.press("Escape");

    await expect(page.getByRole("alertdialog", { name: CONFLICT })).toHaveCount(0);
    await expect(textBody(page)).toContainText("Paula was here.");
  } finally {
    await other.close();
  }
});

test("AC-CONF-09 an agent's save makes a stale save list its field under the agent", async ({
  page,
  baseURL,
}) => {
  await page.clock.setFixedTime(FIXTURE_NOW);
  await loginAs(page, "ada");
  await page.goto(HELLO);
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Hello Oxleaf");
  await page.getByRole("textbox", { name: "Title" }).fill("Hello Oxleaf, edited");
  const mcp = agent(FIXTURE_AGENT_TOKEN, baseURL ?? "");
  const read = await mcp.call("leaf_get", { leaf: ids["leaf.helloOxleaf"], site: "demo-en" });
  const doc = (
    read.result as { structuredContent: { version: number; fields: Record<string, unknown> } }
  ).structuredContent;
  const result = await mcp.call("UpdateLeaf", {
    leaf: ids["leaf.helloOxleaf"],
    site: "demo-en",
    base_version: doc.version,
    fields: { ...doc.fields, summary: "Agent edit" },
  });
  expect(result.isError).toBe(false);

  await page.getByRole("button", { name: "Save", exact: true }).click();

  const dialog = page.getByRole("alertdialog", { name: CONFLICT });
  await expect(
    dialog
      .getByRole("list", { name: "Changed only by Content agent (Paula Publisher)" })
      .getByRole("listitem"),
  ).toHaveText(["Summary"]);
});

test("AC-CONF-11 presence works by polling: no WebSocket is opened", async ({
  page,
  browser,
  baseURL,
}) => {
  const sockets: string[] = [];
  page.on("websocket", (socket) => sockets.push(socket.url()));
  const other = await secondContext(browser, baseURL);
  try {
    const eddie = await other.newPage();
    eddie.on("websocket", (socket) => sockets.push(socket.url()));
    await loginAs(page, "paula");
    await loginAs(eddie, "eddie");
    await openServices(page);
    await openServices(eddie);

    await expect(alsoHere(page).getByRole("img", { name: "Eddie Editor" })).toBeVisible({
      timeout: 3000,
    });
    expect(sockets).toEqual([]);
  } finally {
    await other.close();
  }
});

test("AC-CONF-10 a save of a leaf someone moved to the trash offers the edits as a download", async ({
  page,
  browser,
  baseURL,
}) => {
  await page.clock.install({ time: FIXTURE_NOW });
  await loginAs(page, "ada");
  await page.goto(`/admin/sites/demo-en/leaves/${ids["leaf.spring"] ?? ""}`);
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Spring campaign");
  await page.getByRole("textbox", { name: "Title" }).fill("Spring campaign, edited");

  const other = await secondContext(browser, baseURL);
  try {
    await actAs(other.request, "paula", "leaf_delete", { leaf: ids["leaf.spring"] });
  } finally {
    await other.close();
  }
  await page.getByRole("button", { name: "Save", exact: true }).click();

  const dialog = page.getByRole("alertdialog", { name: "This item was moved to the trash" });
  await expect(dialog).toContainText(
    "Paula Publisher moved it to the trash at 13:00. Your changes can't be saved.",
  );
  await expect(dialog.getByRole("button", { name: "Go to Pages" })).toBeVisible();
  const download = page.waitForEvent("download");
  await dialog.getByRole("button", { name: "Download my changes" }).click();
  expect((await download).suggestedFilename()).toMatch(/\.json$/);
});
