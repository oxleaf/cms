import type { Page } from "./fixture.ts";
import {
  expect,
  FIXTURE_NOW,
  ids,
  loginAs,
  runScheduler,
  setAppClock,
  test,
  updateAs,
} from "./fixture.ts";

const leafUrl = (name: string, site = "demo-en") => `/admin/sites/${site}/leaves/${ids[name]}`;

async function openEditor(page: Page, url: string, heading: string): Promise<void> {
  await page.goto(url);
  await expect(page.getByRole("heading", { level: 1 })).toHaveText(heading);
}

/** The status badge of the action bar: the first status text in `main`, before the form. */
function badge(page: Page, text: string) {
  return page.getByRole("main").getByText(text, { exact: true }).first();
}

function toast(page: Page, text: string) {
  return page.getByRole("region", { name: "Notifications" }).getByText(text, { exact: true });
}

function details(page: Page) {
  return page.getByRole("complementary", { name: "Details" });
}

function morePublish(page: Page) {
  return page.getByRole("button", { name: "More publish options" });
}

async function publishMenu(page: Page, item: string): Promise<void> {
  await morePublish(page).click();
  await page.getByRole("menuitem", { name: item }).click();
}

test("AC-PUB-01 Publish takes the draft live, says so and adds a revision", async ({
  page,
  request,
  staticHtml,
}) => {
  await loginAs(page, "paula");
  await openEditor(page, leafUrl("leaf.services"), "Services");

  await page.getByRole("button", { name: "Publish", exact: true }).click();

  await expect(toast(page, "Published on English")).toBeVisible();
  await expect(badge(page, "Published")).toBeVisible();
  await expect(details(page).getByText("History (4)")).toBeVisible();
  const response = await request.get("/services");
  expect(response.status()).toBe(200);
  const site = await staticHtml(await response.text());
  await expect(site.getByRole("heading", { level: 1 })).toHaveText("Services");
  await expect(site.locator("body")).toContainText("We design and build websites.");
});

test("AC-PUB-02 Save and publish saves a changed draft and publishes it", async ({ page }) => {
  await loginAs(page, "paula");
  await openEditor(page, leafUrl("leaf.contact"), "Contact");
  await page.getByRole("textbox", { name: "Title" }).fill("Contact us");

  await page.getByRole("button", { name: "Save and publish" }).click();

  await expect(toast(page, "Published on English")).toBeVisible();
  await expect(badge(page, "Published")).toBeVisible();
  await page.goto(`${leafUrl("leaf.contact")}/revisions`);
  const items = page.getByRole("list", { name: "Revisions" }).getByRole("link");
  await expect(items).toHaveText(["#3 · Published", "#2 · Updated", "#1 · Created"]);
});

test("AC-PUB-03 Unpublish asks first, then removes the live version", async ({ page, request }) => {
  await loginAs(page, "paula");
  await openEditor(page, leafUrl("leaf.winterSale"), "Winter sale");

  await publishMenu(page, "Unpublish");
  const dialog = page.getByRole("alertdialog", { name: "Unpublish Winter sale on English?" });
  await expect(dialog).toContainText(
    "It will no longer be visible on English. Your draft is kept.",
  );
  await dialog.getByRole("button", { name: "Unpublish" }).click();

  await expect(badge(page, "Draft")).toBeVisible();
  await expect(toast(page, "Unpublished on English")).toBeVisible();
  const response = await request.get("/news/winter-sale", { maxRedirects: 0 });
  expect(response.status()).toBe(404);
});

test("AC-PUB-04 Escape closes the unpublish dialog and returns focus to the menu button", async ({
  page,
}) => {
  await loginAs(page, "paula");
  await openEditor(page, leafUrl("leaf.winterSale"), "Winter sale");
  await publishMenu(page, "Unpublish");
  const dialog = page.getByRole("alertdialog", { name: "Unpublish Winter sale on English?" });
  await expect(dialog).toBeVisible();

  await page.keyboard.press("Escape");

  await expect(dialog).toHaveCount(0);
  await expect(badge(page, "Published")).toBeVisible();
  await expect(morePublish(page)).toBeFocused();
});

test("AC-PUB-05 scheduling a publish shows Scheduled and the time, also in the tree", async ({
  page,
}) => {
  await page.clock.setFixedTime(FIXTURE_NOW);
  await loginAs(page, "paula");
  await openEditor(page, leafUrl("leaf.contact"), "Contact");

  await publishMenu(page, "Schedule…");
  const dialog = page.getByRole("dialog", { name: "Schedule publishing" });
  await dialog.getByLabel("Publish at", { exact: true }).fill("2026-12-10T09:00");
  await dialog.getByRole("button", { name: "Schedule", exact: true }).click();

  await expect(dialog).toHaveCount(0);
  await expect(badge(page, "Scheduled")).toBeVisible();
  await expect(details(page).getByText("Publishes 10 Dec 2026, 09:00")).toBeVisible();
  await page.goto("/admin/sites/demo-en/panels/pages");
  await expect(page.getByRole("treeitem", { name: "Contact", exact: true })).toContainText(
    "Scheduled",
  );
});

test("AC-PUB-06 a publish time in the past is refused in the dialog", async ({ page }) => {
  await page.clock.setFixedTime(FIXTURE_NOW);
  await loginAs(page, "paula");
  await openEditor(page, leafUrl("leaf.contact"), "Contact");
  await publishMenu(page, "Schedule…");
  const dialog = page.getByRole("dialog", { name: "Schedule publishing" });
  await dialog.getByLabel("Publish at", { exact: true }).fill("2026-11-30T09:00");

  await dialog.getByRole("button", { name: "Schedule", exact: true }).click();

  await expect(dialog.getByLabel("Publish at", { exact: true })).toHaveAccessibleDescription(
    "Choose a time in the future.",
  );
  await expect(dialog).toBeVisible();
});

test("AC-PUB-07 an unpublish time before the publish time is refused", async ({ page }) => {
  await page.clock.setFixedTime(FIXTURE_NOW);
  await loginAs(page, "paula");
  await openEditor(page, leafUrl("leaf.contact"), "Contact");
  await publishMenu(page, "Schedule…");
  const dialog = page.getByRole("dialog", { name: "Schedule publishing" });
  await dialog.getByLabel("Publish at", { exact: true }).fill("2026-12-10T09:00");
  await dialog.getByLabel("Unpublish at", { exact: true }).fill("2026-12-09T09:00");

  await dialog.getByRole("button", { name: "Schedule", exact: true }).click();

  await expect(dialog.getByText("Unpublish must be after publish.")).toBeVisible();
  await expect(dialog).toBeVisible();
});

test("AC-PUB-08 the scheduler publishes the scheduled snapshot as the user who scheduled it", async ({
  page,
  request,
}) => {
  const after = "2026-12-08T09:00:01Z";
  await setAppClock(request, after);
  await page.clock.setFixedTime(after);
  await runScheduler(request);

  await loginAs(page, "ada");
  await openEditor(page, leafUrl("leaf.spring"), "Spring campaign");
  await expect(badge(page, "Published")).toBeVisible();
  await page.goto(`${leafUrl("leaf.spring")}/revisions`);
  const first = page.getByRole("list", { name: "Revisions" }).getByRole("listitem").first();
  await expect(first).toContainText("#3 · Published");
  await expect(first).toContainText("Paula Publisher");
  await expect(first).toContainText("Scheduler");
  const response = await request.get("/spring-campaign");
  expect(response.status()).toBe(200);
});

test("AC-PUB-09 a save after scheduling keeps Scheduled and warns that the snapshot is older", async ({
  page,
  request,
  staticHtml,
}) => {
  await loginAs(page, "paula");
  await openEditor(page, leafUrl("leaf.spring"), "Spring campaign");
  await page.getByRole("textbox", { name: "Title" }).fill("Spring sale");
  await page.getByRole("button", { name: "Save", exact: true }).click();

  await expect(toast(page, "Changes saved")).toBeVisible();
  await expect(badge(page, "Scheduled")).toBeVisible();
  await expect(
    details(page).getByText("Your latest changes are not in the scheduled version."),
  ).toBeVisible();
  await expect(
    details(page).getByRole("button", { name: "Update scheduled version" }),
  ).toBeVisible();

  const after = "2026-12-08T09:00:01Z";
  await setAppClock(request, after);
  await runScheduler(request);
  const response = await request.get("/spring-campaign");
  const site = await staticHtml(await response.text());
  await expect(site.getByRole("heading", { level: 1 })).toHaveText("Spring campaign");
  // A week later the session has expired: sign in again.
  await loginAs(page, "paula");
  await page.reload();
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Spring sale");
  await expect(badge(page, "Changed")).toBeVisible();
});

test("AC-PUB-10 Update scheduled version takes the latest draft into the schedule", async ({
  page,
  request,
  staticHtml,
}) => {
  await loginAs(page, "paula");
  await openEditor(page, leafUrl("leaf.spring"), "Spring campaign");
  await page.getByRole("textbox", { name: "Title" }).fill("Spring sale");
  await page.getByRole("button", { name: "Save", exact: true }).click();
  const update = details(page).getByRole("button", { name: "Update scheduled version" });
  await expect(update).toBeVisible();

  await update.click();
  await expect(
    details(page).getByText("Your latest changes are not in the scheduled version."),
  ).toHaveCount(0);
  const after = "2026-12-08T09:00:01Z";
  await setAppClock(request, after);
  await runScheduler(request);

  const response = await request.get("/spring-campaign");
  const site = await staticHtml(await response.text());
  await expect(site.getByRole("heading", { level: 1 })).toHaveText("Spring sale");
  await loginAs(page, "paula");
  await page.reload();
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Spring sale");
  await expect(badge(page, "Published")).toBeVisible();
});

test("AC-PUB-11 Cancel schedule removes the schedule", async ({ page }) => {
  await loginAs(page, "paula");
  await openEditor(page, leafUrl("leaf.spring"), "Spring campaign");

  await publishMenu(page, "Cancel schedule");

  await expect(toast(page, "Schedule cancelled")).toBeVisible();
  await expect(badge(page, "Draft")).toBeVisible();
});

test("AC-PUB-12 a scheduled unpublish takes the leaf offline at its time", async ({
  page,
  request,
}) => {
  const after = "2026-12-31T23:00:01Z";
  await setAppClock(request, after);
  await page.clock.setFixedTime(after);
  await runScheduler(request);

  await loginAs(page, "paula");
  await page.goto("/admin/sites/demo-en/panels/news?q=Winter%20sale");
  const row = page.getByRole("row").filter({ hasText: "Winter sale" });
  await expect(row).toContainText("Draft");
  const response = await request.get("/news/winter-sale", { maxRedirects: 0 });
  expect(response.status()).toBe(404);
});

test("AC-PUB-13 a published leaf schedules only an unpublish", async ({ page }) => {
  await page.clock.setFixedTime(FIXTURE_NOW);
  await loginAs(page, "paula");
  await openEditor(page, leafUrl("leaf.winterSale"), "Winter sale");
  await publishMenu(page, "Schedule…");
  const dialog = page.getByRole("dialog", { name: "Schedule publishing" });
  await expect(dialog.getByLabel("Publish at", { exact: true })).not.toHaveAttribute(
    "required",
    /.*/,
  );

  await dialog.getByLabel("Unpublish at", { exact: true }).fill("2027-01-15T09:00");
  await dialog.getByRole("button", { name: "Schedule", exact: true }).click();

  await expect(dialog).toHaveCount(0);
  await expect(badge(page, "Published")).toBeVisible();
  await expect(details(page).getByText("Unpublishes 15 Jan 2027, 09:00")).toBeVisible();
});

test("AC-PUB-14 an editor sees the schedule but no publish controls", async ({ page }) => {
  await loginAs(page, "eddie");
  await openEditor(page, leafUrl("leaf.spring"), "Spring campaign");

  await expect(details(page).getByText("Publishes 8 Dec 2026, 10:00")).toBeVisible();
  await expect(page.getByRole("button", { name: "Publish", exact: true })).toHaveCount(0);
  await expect(morePublish(page)).toHaveCount(0);
  await expect(page.getByRole("button", { name: "Cancel schedule" })).toHaveCount(0);
  await expect(page.getByRole("button", { name: "Update scheduled version" })).toHaveCount(0);
});

test("AC-PUB-15 publishing the Dutch version publishes only that site", async ({
  page,
  request,
  staticHtml,
}) => {
  await loginAs(page, "paula");
  await openEditor(page, leafUrl("leaf.about", "demo-nl"), "Over ons");

  await page.getByRole("button", { name: "Publish", exact: true }).click();

  await expect(badge(page, "Published")).toBeVisible();
  const sites = details(page).getByRole("list", { name: "Sites" });
  await expect(sites.getByRole("listitem").filter({ hasText: "English · en" })).toContainText(
    "Published",
  );
  await expect(sites.getByRole("listitem").filter({ hasText: "Nederlands · nl" })).toContainText(
    "Published",
  );
  const response = await request.get("/nl/over-ons");
  const site = await staticHtml(await response.text());
  await expect(site.locator("blockquote")).toContainText("Snel in gebruik, snel live.");
});

test("AC-PUB-16 scheduling works with the keyboard and focus returns to the menu button", async ({
  page,
}) => {
  await page.clock.setFixedTime(FIXTURE_NOW);
  await loginAs(page, "paula");
  await openEditor(page, leafUrl("leaf.contact"), "Contact");
  await morePublish(page).focus();

  await page.keyboard.press("Enter");
  const schedule = page.getByRole("menuitem", { name: "Schedule…" });
  for (let i = 0; i < 5; i += 1) {
    if (await schedule.evaluate((element) => element === document.activeElement)) break;
    await page.keyboard.press("ArrowDown");
  }
  await expect(schedule).toBeFocused();
  await page.keyboard.press("Enter");
  const dialog = page.getByRole("dialog", { name: "Schedule publishing" });
  await dialog.getByLabel("Publish at", { exact: true }).fill("2026-12-10T09:00");
  const submit = dialog.getByRole("button", { name: "Schedule", exact: true });
  for (let i = 0; i < 20; i += 1) {
    if (await submit.evaluate((element) => element === document.activeElement)) break;
    await page.keyboard.press("Tab");
  }
  await expect(submit).toBeFocused();
  await page.keyboard.press("Enter");

  await expect(dialog).toHaveCount(0);
  await expect(badge(page, "Scheduled")).toBeVisible();
  await expect(morePublish(page)).toBeFocused();
});

test("AC-PUB-17 Save and publish on a stale draft answers 409 and opens the conflict dialog", async ({
  page,
  request,
}) => {
  await loginAs(page, "paula");
  await openEditor(page, leafUrl("leaf.services"), "Services");
  // Paula's unsaved change to the Text block.
  const body = page
    .getByRole("group", { name: /^Text:/ })
    .getByRole("textbox")
    .first();
  await body.click();
  await page.keyboard.press("End");
  await page.keyboard.type(" Now.");
  await expect(page.getByRole("button", { name: "Save and publish" })).toBeVisible();
  // Eddie saves a new title in another context after Paula loaded the leaf.
  await updateAs(request, "eddie", ids["leaf.services"] as string, "demo-en", (fields) => ({
    ...fields,
    title: "Services 2",
  }));
  const statuses: number[] = [];
  page.on("response", (response) => {
    if (response.url().includes("/admin/api/actions/")) statuses.push(response.status());
  });

  await page.getByRole("button", { name: "Save and publish" }).click();

  await expect(
    page.getByRole("alertdialog", { name: "This item changed while you were editing" }),
  ).toBeVisible();
  expect(statuses).toContain(409);
  await expect(badge(page, "Changed")).toBeVisible();
});
