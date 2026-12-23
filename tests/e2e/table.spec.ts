import { expect, expectNoSeriousA11yViolations, ids, loginAs, test, type Page } from "./fixture.ts";

test.use({ variant: "ux-table" });

const SETTINGS = ids["leaf.settings"] as string;

async function openSettings(page: Page): Promise<void> {
  await loginAs(page, "ada");
  await page.goto(`/admin/sites/demo-en/leaves/${SETTINGS}`);
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Settings");
}

/** Adds a row per name and fills in its day. */
async function addDays(page: Page, days: readonly string[]): Promise<void> {
  for (const [index, day] of days.entries()) {
    await page.getByRole("button", { name: "Add opening hours" }).click();
    const cell = page.getByRole("textbox", { name: `Day, row ${String(index + 1)}` });
    await expect(cell).toBeFocused();
    await page.keyboard.insertText(day);
  }
}

const days = (page: Page) =>
  page
    .getByRole("textbox", { name: /^Day, row/ })
    .evaluateAll((inputs) => inputs.map((input) => (input as HTMLInputElement).value));

async function save(page: Page): Promise<void> {
  await page.getByRole("button", { name: "Save", exact: true }).click();
  await expect(page.getByRole("status").filter({ hasText: "Changes saved" })).toBeVisible();
}

test("AC-FIELD-23 rows filled in as a table are kept across a save and a reload", async ({
  page,
}) => {
  await openSettings(page);
  await addDays(page, ["Monday", "Tuesday"]);
  const table = page.getByRole("table", { name: "Opening hours" });

  // Tab goes through the cells of a row in the order of its columns.
  await page.getByRole("textbox", { name: "Day, row 1" }).focus();
  await page.keyboard.press("Tab");
  await expect(page.getByRole("textbox", { name: "Hours, row 1" })).toBeFocused();
  await page.keyboard.insertText("09:00–17:00");
  await page.keyboard.press("Tab");
  await page.keyboard.insertText("40");
  await page.getByRole("combobox", { name: "Open to, row 1" }).click();
  await page.getByRole("option", { name: "Members" }).click();
  await page.getByLabel("From, row 1").fill("2027-01-04");
  await page.getByRole("switch", { name: "Closed, row 2" }).click();
  await table.scrollIntoViewIfNeeded();
  await expectNoSeriousA11yViolations(page);
  await save(page);
  await page.reload();

  await expect.poll(() => days(page)).toEqual(["Monday", "Tuesday"]);
  await expect(page.getByRole("textbox", { name: "Hours, row 1" })).toHaveValue("09:00–17:00");
  await expect(page.getByRole("spinbutton", { name: "Places, row 1" })).toHaveValue("40");
  await expect(page.getByRole("combobox", { name: "Open to, row 1" })).toHaveText("Members");
  await expect(page.getByLabel("From, row 1")).toHaveValue("2027-01-04");
  await expect(page.getByRole("switch", { name: "Closed, row 2" })).toHaveAttribute(
    "aria-checked",
    "true",
  );
});

test("AC-FIELD-24 rows move with the keyboard and with the pointer", async ({ page }) => {
  await openSettings(page);
  await addDays(page, ["Monday", "Tuesday", "Wednesday"]);
  const announced = (text: string) => page.getByRole("status").filter({ hasText: text });

  await page.getByRole("button", { name: "Reorder row 3" }).focus();
  await page.keyboard.press("Space");
  await expect(announced("Opening hours lifted. Position 3 of 3.")).toHaveCount(1);
  await expect(async () => {
    await page.keyboard.press("ArrowUp");
    await expect(announced("Opening hours moved to position 2 of 3.")).toHaveCount(1, {
      timeout: 500,
    });
  }).toPass();
  await page.keyboard.press("Space");
  await expect.poll(() => days(page)).toEqual(["Monday", "Wednesday", "Tuesday"]);
  await expect(page.getByRole("button", { name: "Reorder row 2" })).toBeFocused();

  const from = await page.getByRole("button", { name: "Reorder row 1" }).boundingBox();
  const to = await page.getByRole("button", { name: "Reorder row 3" }).boundingBox();
  if (from === null || to === null) throw new Error("no handles");
  const scroller = page.getByRole("table", { name: "Opening hours" }).locator("..");
  await page.mouse.move(from.x + 8, from.y + 8);
  await page.mouse.down();
  // Far below and beside the table: the row stays among the rows and the table does not scroll.
  await page.mouse.move(to.x + 200, to.y + 300, { steps: 10 });
  expect(await scroller.evaluate((node) => [node.scrollLeft, node.scrollTop])).toEqual([0, 0]);
  await page.mouse.up();
  await expect.poll(() => days(page)).toEqual(["Wednesday", "Tuesday", "Monday"]);
});

test(
  "AC-FIELD-25 a narrow form scrolls the table, not the page",
  { tag: "@narrow" },
  async ({ page }) => {
    await openSettings(page);
    await addDays(page, ["Monday"]);
    const scroller = page.getByRole("table", { name: "Opening hours" }).locator("..");

    expect(await scroller.evaluate((node) => node.scrollWidth > node.clientWidth)).toBe(true);
    expect(
      await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth),
    ).toBe(true);
    await page.getByRole("switch", { name: "Closed, row 1" }).focus();
    await expect(page.getByRole("switch", { name: "Closed, row 1" })).toBeInViewport();

    // A drag that stays at the right edge does not scroll the table sideways.
    await page.getByRole("button", { name: "Add opening hours" }).click();
    await scroller.evaluate((node) => {
      node.scrollLeft = 0;
    });
    const handle = await page.getByRole("button", { name: "Reorder row 1" }).boundingBox();
    const box = await scroller.boundingBox();
    if (handle === null || box === null) throw new Error("no table");
    await page.mouse.move(handle.x + 8, handle.y + 8);
    await page.mouse.down();
    await page.mouse.move(box.x + box.width - 4, handle.y + 60, { steps: 10 });
    await page.waitForTimeout(500);
    expect(await scroller.evaluate((node) => node.scrollLeft)).toBe(0);
    await page.mouse.up();
    await expect.poll(() => days(page)).toEqual(["", "Monday"]);
    await page.getByRole("textbox", { name: "Day, row 1" }).fill("Sunday");
    await save(page);

    // A reader has no control in the table to focus: the table itself scrolls with the keyboard.
    // The admin of `tess` is in Dutch.
    await loginAs(page, "tess");
    await page.reload();
    await expect(page.getByRole("textbox", { name: "Dag, rij 1" })).toBeDisabled();
    const region = page.getByRole("region", { name: "Openingstijden" });
    await region.focus();
    await page.keyboard.press("ArrowRight");
    await expect.poll(() => region.evaluate((node) => node.scrollLeft)).toBeGreaterThan(0);
    await expectNoSeriousA11yViolations(page);
  },
);
