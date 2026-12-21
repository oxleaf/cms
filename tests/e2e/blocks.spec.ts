import type { Locator, Page } from "./fixture.ts";
import { expect, ids, loginAs, test } from "./fixture.ts";

const ABOUT = `/admin/sites/demo-en/leaves/${ids["leaf.about"]}`;
const ABOUT_NL = `/admin/sites/demo-nl/leaves/${ids["leaf.about"]}`;
const LONG = `/admin/sites/demo-en/leaves/${ids["leaf.longPage"]}`;
const SERVICES = `/admin/sites/demo-en/leaves/${ids["leaf.services"]}`;

const HERO = "Hero: About Oxleaf";
const TEXT = "Text: We are a small team building a fast CMS.";
const COLUMNS = "Columns: Column one";
const QUOTE = "Quote: Fast to run, fast to ship.";
const CTA = "Call to action: Contact us";

async function openEditor(page: Page, url: string, heading: string): Promise<void> {
  await page.goto(url);
  await expect(page.getByRole("heading", { level: 1 })).toHaveText(heading);
}

/** The top-level "Blocks" field. */
function blocksField(page: Page): Locator {
  return page.getByRole("group", { name: "Blocks", exact: true });
}

/** A block's group by its exact name. */
function block(page: Page, name: string): Locator {
  return page.getByRole("group", { name, exact: true });
}

/** Asserts that the named block groups are on the page, in this order from top to bottom. */
async function expectOrder(page: Page, names: readonly string[]): Promise<void> {
  await expect(async () => {
    const tops: number[] = [];
    for (const name of names) {
      const box = await block(page, name).boundingBox();
      expect(box, name).not.toBeNull();
      tops.push(box?.y ?? 0);
    }
    for (let index = 1; index < tops.length; index += 1) {
      expect(tops[index], names[index]).toBeGreaterThan(tops[index - 1] ?? 0);
    }
  }).toPass({ timeout: 5000 });
}

/**
 * Waits until the page has run the tasks it queued so far. A keyboard drag listens for its arrow
 * keys only from a task it queues when the item is picked up.
 */
function settled(page: Page): Promise<void> {
  return page.evaluate(() => new Promise<void>((resolve) => setTimeout(resolve, 0)));
}

/** The live region announcement with this text. */
function announced(page: Page, text: string): Locator {
  return page.getByRole("status").filter({ hasText: text });
}

test("AC-BLOCK-01 the blocks field shows its count and its blocks in order, expanded", async ({
  page,
}) => {
  await loginAs(page, "ada");
  await openEditor(page, ABOUT, "About us");

  await expect(blocksField(page).getByText("5 of 80", { exact: true })).toBeVisible();
  await expectOrder(page, [HERO, TEXT, COLUMNS, QUOTE, CTA]);
  for (const [name, label] of [
    [HERO, "Hero"],
    [TEXT, "Text"],
    [COLUMNS, "Columns"],
    [QUOTE, "Quote"],
    [CTA, "Call to action"],
  ] as const) {
    await expect(
      block(page, name)
        .getByRole("button", { name: `Collapse ${label}`, exact: true })
        .first(),
    ).toHaveAttribute("aria-expanded", "true");
  }
});

test("AC-BLOCK-02 Add block lists the allowed types under their group headings, with a filter", async ({
  page,
}) => {
  await loginAs(page, "ada");
  await openEditor(page, ABOUT, "About us");

  await blocksField(page).getByRole("button", { name: "Add block", exact: true }).first().click();

  const popover = page.getByRole("dialog", { name: "Add block" });
  await expect(popover.getByRole("searchbox", { name: "Filter blocks" })).toBeVisible();
  for (const heading of ["Layout", "Content", "Media"]) {
    await expect(popover.getByText(heading, { exact: true })).toBeVisible();
  }
  await expect(popover.getByRole("option")).toHaveText([
    /^Hero/,
    /^Columns/,
    /^Text/,
    /^Quote/,
    /^Call to action/,
    /^Image/,
    /^Gallery/,
  ]);
  await expect(popover.getByRole("option", { name: "Column", exact: true })).toHaveCount(0);
});

test("AC-BLOCK-03 a filtered type is appended with Enter, expanded, with its first field focused", async ({
  page,
}) => {
  await loginAs(page, "ada");
  await openEditor(page, ABOUT, "About us");
  await blocksField(page).getByRole("button", { name: "Add block", exact: true }).first().click();

  await page.getByRole("searchbox", { name: "Filter blocks" }).fill("quo");
  await page.keyboard.press("Enter");

  const added = block(page, "Quote: Quote");
  await expect(added).toBeVisible();
  await expect(added.getByRole("button", { name: "Collapse Quote" })).toHaveAttribute(
    "aria-expanded",
    "true",
  );
  await expect(added.getByRole("textbox", { name: "Quote" })).toBeFocused();
  await expect(blocksField(page).getByText("6 of 80", { exact: true })).toBeVisible();
  await expectOrder(page, [CTA, "Quote: Quote"]);
});

test("AC-BLOCK-04 a block is reordered with the keyboard, with announcements", async ({ page }) => {
  await loginAs(page, "ada");
  await openEditor(page, ABOUT, "About us");
  const handle = block(page, QUOTE).getByRole("button", { name: "Reorder Quote" });
  await handle.focus();

  await page.keyboard.press("Space");
  await expect(announced(page, "Quote lifted. Position 4 of 5.")).not.toHaveCount(0);
  await settled(page);
  await page.keyboard.press("ArrowUp");
  await expect(announced(page, "Quote moved to position 3 of 5.")).not.toHaveCount(0);
  await page.keyboard.press("ArrowUp");
  await expect(announced(page, "Quote moved to position 2 of 5.")).not.toHaveCount(0);
  await page.keyboard.press("Space");

  await expect(announced(page, "Quote dropped at position 2 of 5.")).not.toHaveCount(0);
  await expectOrder(page, [HERO, QUOTE, TEXT, COLUMNS, CTA]);
  await expect(block(page, QUOTE).getByRole("button", { name: "Reorder Quote" })).toBeFocused();
});

test("AC-BLOCK-05 Escape cancels a keyboard reorder", async ({ page }) => {
  await loginAs(page, "ada");
  await openEditor(page, ABOUT, "About us");
  await block(page, QUOTE).getByRole("button", { name: "Reorder Quote" }).focus();

  await page.keyboard.press("Space");
  await expect(announced(page, "Quote lifted. Position 4 of 5.")).not.toHaveCount(0);
  await settled(page);
  await page.keyboard.press("ArrowDown");
  await expect(announced(page, "Quote moved to position 5 of 5.")).not.toHaveCount(0);
  await page.keyboard.press("Escape");

  await expect(announced(page, "Reorder cancelled. Quote returned to position 4.")).not.toHaveCount(
    0,
  );
  await expectOrder(page, [HERO, TEXT, COLUMNS, QUOTE, CTA]);
});

test("AC-BLOCK-06 dragging a block with the pointer shows the drop indicator and moves it", async ({
  page,
}) => {
  await loginAs(page, "ada");
  await openEditor(page, ABOUT, "About us");
  const handle = block(page, CTA).getByRole("button", { name: "Reorder Call to action" });
  await handle.scrollIntoViewIfNeeded();
  const from = await handle.boundingBox();
  const hero = await block(page, HERO).boundingBox();
  if (from === null || hero === null) throw new Error("no boxes");

  await page.mouse.move(from.x + from.width / 2, from.y + from.height / 2);
  await page.mouse.down();
  await page.mouse.move(from.x + from.width / 2, from.y - 20, { steps: 5 });
  await page.mouse.move(hero.x + hero.width / 2, hero.y + 8, { steps: 20 });
  await expect(page.getByTestId("drop-indicator")).toBeVisible();
  await page.mouse.up();

  await expectOrder(page, [CTA, HERO, TEXT, COLUMNS, QUOTE]);
});

test("AC-BLOCK-07 Move down moves a block and keeps focus on its actions button", async ({
  page,
}) => {
  await loginAs(page, "ada");
  await openEditor(page, ABOUT, "About us");
  const actions = block(page, TEXT).getByRole("button", { name: "Actions for Text" }).first();

  await actions.click();
  await page.getByRole("menuitem", { name: "Move down" }).click();

  await expectOrder(page, [HERO, COLUMNS, TEXT, QUOTE, CTA]);
  await expect(actions).toBeFocused();
});

test("AC-BLOCK-08 Move up is unavailable on the first block", async ({ page }) => {
  await loginAs(page, "ada");
  await openEditor(page, ABOUT, "About us");

  await block(page, HERO).getByRole("button", { name: "Actions for Hero" }).click();

  await expect(page.getByRole("menuitem", { name: "Move up" })).toHaveAttribute(
    "aria-disabled",
    "true",
  );
});

test("AC-BLOCK-09 a collapsed block hides its fields and stays collapsed after a reload", async ({
  page,
}) => {
  await loginAs(page, "ada");
  await openEditor(page, ABOUT, "About us");

  await block(page, HERO).getByRole("button", { name: "Collapse Hero" }).click();

  const expand = block(page, HERO).getByRole("button", { name: "Expand Hero" });
  await expect(expand).toHaveAttribute("aria-expanded", "false");
  await expect(
    block(page, HERO).getByRole("textbox", { name: "Heading", exact: true }),
  ).toHaveCount(0);
  await page.reload();
  await expect(block(page, HERO).getByRole("button", { name: "Expand Hero" })).toHaveAttribute(
    "aria-expanded",
    "false",
  );
});

test("AC-BLOCK-10 Collapse all and Expand all switch every top-level block", async ({ page }) => {
  await loginAs(page, "ada");
  await openEditor(page, ABOUT, "About us");
  const toggles = [
    [HERO, "Hero"],
    [TEXT, "Text"],
    [COLUMNS, "Columns"],
    [QUOTE, "Quote"],
    [CTA, "Call to action"],
  ] as const;

  await blocksField(page).getByRole("button", { name: "Collapse all" }).first().click();
  for (const [name, label] of toggles) {
    await expect(
      block(page, name).getByRole("button", { name: `Expand ${label}`, exact: true }),
    ).toHaveAttribute("aria-expanded", "false");
  }
  await blocksField(page).getByRole("button", { name: "Expand all" }).first().click();
  for (const [name, label] of toggles) {
    await expect(
      block(page, name)
        .getByRole("button", { name: `Collapse ${label}`, exact: true })
        .first(),
    ).toHaveAttribute("aria-expanded", "true");
  }
});

test("AC-BLOCK-11 a field of 60 blocks starts with every block collapsed", async ({ page }) => {
  await loginAs(page, "ada");
  await openEditor(page, LONG, "Long page");
  const field = blocksField(page);

  await expect(field.getByRole("group", { name: /^(Text|Columns|Image): / })).toHaveCount(60);
  const toggles = field.getByRole("button", { name: /^(Expand|Collapse) (Text|Columns|Image)$/ });
  await expect(toggles).toHaveCount(60);
  for (const toggle of await toggles.all()) {
    await expect(toggle).toHaveAttribute("aria-expanded", "false");
  }
  await expect(field.getByText("60 of 80", { exact: true })).toBeVisible();
});

test("AC-BLOCK-12 Duplicate puts a copy below with its own _uid, also in the preview and after a save", async ({
  page,
}) => {
  await loginAs(page, "ada");
  await openEditor(page, ABOUT, "About us");
  await page.getByRole("button", { name: "Preview", exact: true }).click();
  const frame = page.getByTitle(/^Preview of /).contentFrame();
  await expect(frame.locator("html")).toHaveAttribute("data-oxleaf-preview", "ready");

  await block(page, QUOTE).getByRole("button", { name: "Actions for Quote" }).first().click();
  await page.getByRole("menuitem", { name: "Duplicate" }).click();

  await expect(block(page, QUOTE)).toHaveCount(2);
  await expectOrder(page, [HERO, TEXT, COLUMNS, CTA]);
  const quotes = await block(page, QUOTE).all();
  const [original, copy] = quotes;
  if (original === undefined || copy === undefined) throw new Error("two quote blocks");
  const top = async (locator: Locator) => (await locator.boundingBox())?.y ?? 0;
  expect(await top(original)).toBeGreaterThan(await top(block(page, COLUMNS)));
  expect(await top(copy)).toBeGreaterThan(await top(original));
  expect(await top(copy)).toBeLessThan(await top(block(page, CTA)));
  await expect(blocksField(page).getByText("6 of 80", { exact: true })).toBeVisible();
  await expect(copy.getByRole("button", { name: "Reorder Quote" })).toBeFocused();
  const quoteUids = () =>
    frame
      .locator('[data-oxleaf-block="quote"]')
      .evaluateAll((elements) =>
        elements.map((element) => element.getAttribute("data-oxleaf-uid")),
      );
  await expect(frame.locator('[data-oxleaf-block="quote"]')).toHaveCount(2, { timeout: 500 });
  const previewed = await quoteUids();
  expect(new Set(previewed).size).toBe(2);

  await page.keyboard.press("ControlOrMeta+S");
  await expect(page.getByRole("status").filter({ hasText: "Changes saved" })).toBeVisible();
  await page.reload();
  await expect(page).toHaveURL(/[?&]preview=1(&|$)/);
  await expect(frame.locator("html")).toHaveAttribute("data-oxleaf-preview", "ready");
  await expect(frame.locator('[data-oxleaf-block="quote"]')).toHaveCount(2);
  const saved = await quoteUids();
  expect(new Set(saved).size).toBe(2);
  expect(saved).toEqual(previewed);
});

test("AC-BLOCK-13 Remove takes a block out with Undo, and focus moves to the next block", async ({
  page,
}) => {
  await loginAs(page, "ada");
  await openEditor(page, ABOUT, "About us");

  await block(page, TEXT).getByRole("button", { name: "Actions for Text" }).first().click();
  await page.getByRole("menuitem", { name: "Remove" }).click();

  await expect(blocksField(page).getByText("4 of 80", { exact: true })).toBeVisible();
  await expect(block(page, TEXT)).toHaveCount(0);
  const toast = page.getByRole("status").filter({ hasText: "Text removed" });
  await expect(toast).toBeVisible();
  await expect(
    block(page, COLUMNS).getByRole("button", { name: "Reorder Columns", exact: true }),
  ).toBeFocused();
  await toast.getByRole("button", { name: "Undo" }).click();
  await expectOrder(page, [HERO, TEXT, COLUMNS, QUOTE, CTA]);
});

test("AC-BLOCK-14 a field of one allowed type adds it directly, up to its maximum", async ({
  page,
}) => {
  await loginAs(page, "ada");
  await openEditor(page, ABOUT, "About us");
  const columns = block(page, COLUMNS).getByRole("group", { name: "Columns", exact: true });
  await expect(columns.getByText("2 of 4", { exact: true })).toBeVisible();
  const add = columns.getByRole("button", { name: "Add column" }).last();

  await add.click();
  await expect(page.getByRole("dialog", { name: "Add block" })).toHaveCount(0);
  await add.click();

  await expect(columns.getByText("4 of 4", { exact: true })).toBeVisible();
  await expect(add).toHaveAttribute("aria-disabled", "true");
  await expect(columns.getByText("Maximum of 4 reached.").last()).toBeVisible();
});

test("AC-BLOCK-15 a nested field lists only its types, without a filter, up to its maximum", async ({
  page,
}) => {
  await loginAs(page, "ada");
  await openEditor(page, ABOUT, "About us");
  const column = block(page, "Column: Column two");
  const add = column.getByRole("button", { name: "Add block", exact: true });

  await add.click();
  const popover = page.getByRole("dialog", { name: "Add block" });
  await expect(popover.getByRole("option")).toHaveText([/^Text/, /^Image/]);
  await expect(popover.getByRole("searchbox", { name: "Filter blocks" })).toHaveCount(0);
  await popover.getByRole("option", { name: "Text", exact: true }).click();

  await expect(column.getByText("3 of 3", { exact: true })).toBeVisible();
  await expect(add).toHaveAttribute("aria-disabled", "true");
});

test("AC-BLOCK-16 Paste block is unavailable where the copied type is not allowed", async ({
  page,
}) => {
  await loginAs(page, "ada");
  await openEditor(page, ABOUT, "About us");

  await block(page, QUOTE).getByRole("button", { name: "Actions for Quote" }).click();
  await page.getByRole("menuitem", { name: "Copy" }).click();

  const paste = block(page, "Column: Column one").getByRole("button", { name: "Paste block" });
  await expect(paste).toHaveAttribute("aria-disabled", "true");
  await expect(paste).toHaveAccessibleDescription("Quote isn't allowed here.");
});

test("AC-BLOCK-17 a block copied on one leaf is pasted on another and saved", async ({ page }) => {
  await loginAs(page, "ada");
  await openEditor(page, ABOUT, "About us");
  await block(page, QUOTE).getByRole("button", { name: "Actions for Quote" }).click();
  await page.getByRole("menuitem", { name: "Copy" }).click();

  await openEditor(page, SERVICES, "Services");
  await blocksField(page).getByRole("button", { name: "Paste block" }).first().click();

  await expect(block(page, QUOTE)).toBeVisible();
  await expectOrder(page, ["Quote: Quality first.", QUOTE]);
  await page.keyboard.press("ControlOrMeta+S");
  await expect(page.getByRole("status").filter({ hasText: "Changes saved" })).toBeVisible();
});

test("AC-BLOCK-18 a failed save expands a collapsed block with a problem and lists it", async ({
  page,
}) => {
  await loginAs(page, "ada");
  await openEditor(page, ABOUT, "About us");
  await block(page, HERO)
    .getByRole("textbox", { name: "Heading", exact: true })
    .fill("a".repeat(81));
  const hero = page.getByRole("group", { name: /^Hero: / });
  await hero.getByRole("button", { name: "Collapse Hero" }).click();
  await expect(hero.getByRole("button", { name: "Expand Hero" })).toBeVisible();

  await page.keyboard.press("ControlOrMeta+S");

  await expect(hero.getByText("Has problems")).toBeVisible();
  await expect(hero.getByRole("button", { name: "Collapse Hero" })).toHaveAttribute(
    "aria-expanded",
    "true",
  );
  await expect(
    page.getByRole("link", { name: "Blocks › Hero › Heading: Use 80 characters or fewer." }),
  ).toBeVisible();
});

test("AC-BLOCK-20 a translator may change the block structure on their site", async ({ page }) => {
  await loginAs(page, "tess");
  await openEditor(page, ABOUT_NL, "Over ons");

  await expect(
    page
      .getByRole("group", { name: /^Hero: / })
      .getByRole("textbox", { name: "Heading", exact: true }),
  ).toBeEnabled();
  await page
    .getByRole("group", { name: /^Citaat: / })
    .getByRole("button", { name: "Acties voor Citaat" })
    .click();
  await expect(page.getByRole("menuitem")).toHaveText([
    "Omhoog",
    "Omlaag",
    "Blok erboven invoegen",
    "Blok eronder invoegen",
    "Dupliceren",
    "Kopiëren",
    "Verwijderen",
  ]);
});

test("AC-BLOCK-21 Insert block above puts the new block before and focuses its first field", async ({
  page,
}) => {
  await loginAs(page, "ada");
  await openEditor(page, ABOUT, "About us");

  await block(page, QUOTE).getByRole("button", { name: "Actions for Quote" }).click();
  await page.getByRole("menuitem", { name: "Insert block above" }).click();
  await page
    .getByRole("dialog", { name: "Add block" })
    .getByRole("option", { name: "Text", exact: true })
    .click();

  await expect(blocksField(page).getByText("6 of 80", { exact: true })).toBeVisible();
  await expectOrder(page, [HERO, TEXT, COLUMNS, "Text: Text", QUOTE, CTA]);
  await expect(block(page, "Text: Text").getByRole("textbox", { name: "Body" })).toBeFocused();
});

// Give the otherwise unused Gallery a fieldless declaration for this editor session.
// The shared UX fixture has a fixed picker and no fieldless block.
async function addFieldlessGallery(page: Page): Promise<Locator> {
  await loginAs(page, "ada");
  await page.route("**/admin/api/reads/schema_describe", async (route) => {
    const response = await route.fetch();
    const json: { data: { schema: { blocks: { handle: string; fields: unknown[] }[] } } } =
      await response.json();
    const gallery = json.data.schema.blocks.find((type) => type.handle === "gallery");
    if (!gallery) throw new Error("Missing Gallery in the UX schema");
    gallery.fields = [];
    await route.fulfill({ response, json });
  });
  await openEditor(page, ABOUT, "About us");
  await blocksField(page).getByRole("button", { name: "Add block", exact: true }).first().click();
  await page.getByRole("option", { name: "Gallery", exact: true }).click();
  return block(page, "Gallery");
}

test("AC-BLOCK-22 a fieldless block is one row with a handle and actions", async ({ page }) => {
  const gallery = await addFieldlessGallery(page);
  await expect(gallery.getByRole("button", { name: "Reorder Gallery" })).toBeFocused();
  await expect(gallery.getByText("Gallery", { exact: true })).toHaveCount(1);
  await expect(gallery.getByRole("button")).toHaveCount(2);
  await expect(gallery.locator(":scope > div")).toHaveCount(1);
  await gallery.getByRole("button", { name: "Actions for Gallery" }).click();
  await expect(page.getByRole("menuitem", { name: "Move up" })).toBeEnabled();
});

test("AC-BLOCK-23 Expand all leaves fieldless blocks compact", async ({ page }) => {
  const gallery = await addFieldlessGallery(page);
  const field = blocksField(page);
  await field.getByRole("button", { name: "Collapse all" }).first().click();
  await expect(block(page, HERO).getByRole("button", { name: "Expand Hero" })).toBeVisible();
  await field.getByRole("button", { name: "Expand all" }).first().click();
  await expect(block(page, HERO).getByRole("button", { name: "Collapse Hero" })).toBeVisible();
  await expect(gallery.getByRole("button", { name: /^(Collapse|Expand) Gallery$/ })).toHaveCount(0);
  await expect(gallery.locator(":scope > div")).toHaveCount(1);
});

test("AC-BLOCK-24 a fieldless block moves with the keyboard", async ({ page }) => {
  const gallery = await addFieldlessGallery(page);
  const handle = gallery.getByRole("button", { name: "Reorder Gallery" });
  await handle.focus();
  await page.keyboard.press("Space");
  await expect(announced(page, "Gallery lifted. Position 6 of 6.")).not.toHaveCount(0);
  await settled(page);
  await page.keyboard.press("ArrowUp");
  await expect(announced(page, "Gallery moved to position 5 of 6.")).not.toHaveCount(0);
  await page.keyboard.press("Space");
  await expectOrder(page, [QUOTE, "Gallery", CTA]);
  await expect(handle).toBeFocused();
});

test("AC-BLOCK-25 a block with empty fields can still be collapsed and expanded", async ({
  page,
}) => {
  await loginAs(page, "ada");
  await openEditor(page, ABOUT, "About us");
  await blocksField(page).getByRole("button", { name: "Add block", exact: true }).first().click();
  await page.getByRole("option", { name: "Quote", exact: true }).click();
  const added = block(page, "Quote: Quote");
  await added.getByRole("button", { name: "Collapse Quote" }).click();
  await added.getByRole("button", { name: "Expand Quote" }).click();
  await expect(added.getByRole("textbox", { name: "Quote" })).toHaveValue("");
});
