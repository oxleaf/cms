import { crc32, deflateSync } from "node:zlib";
import type { Locator, Page } from "./fixture.ts";
import { expect, ids, loginAs, test } from "./fixture.ts";

const HELLO = `/admin/sites/demo-en/leaves/${ids["leaf.helloOxleaf"]}`;
const ABOUT = `/admin/sites/demo-en/leaves/${ids["leaf.about"]}`;

async function openEditor(page: Page, url: string, heading: string): Promise<void> {
  await page.goto(url);
  await expect(page.getByRole("heading", { level: 1 })).toHaveText(heading);
}

function field(page: Page, name: string): Locator {
  return page.getByRole("group", { name, exact: true });
}

function blocksField(page: Page): Locator {
  return page.getByRole("group", { name: "Blocks", exact: true });
}

/** Waits until the page has run the tasks it queued so far (a keyboard drag listens from one). */
function settled(page: Page): Promise<void> {
  return page.evaluate(() => new Promise<void>((resolve) => setTimeout(resolve, 0)));
}

/** The names of a picker's options, in order. */
function optionNames(dialog: Locator): Promise<(string | null)[]> {
  return dialog
    .getByRole("option")
    .evaluateAll((options) => options.map((option) => option.getAttribute("aria-label")));
}

/** A valid PNG of 4 × 3 grey pixels. */
function png(): Buffer {
  const chunk = (type: string, data: Buffer) => {
    const body = Buffer.concat([Buffer.from(type, "ascii"), data]);
    const length = Buffer.alloc(4);
    length.writeUInt32BE(data.length);
    const crc = Buffer.alloc(4);
    crc.writeUInt32BE(crc32(body));
    return Buffer.concat([length, body, crc]);
  };
  const header = Buffer.alloc(13);
  header.writeUInt32BE(4, 0);
  header.writeUInt32BE(3, 4);
  header.set([8, 0, 0, 0, 0], 8);
  const rows = Buffer.alloc(5 * 3, 0x80);
  for (let row = 0; row < 3; row += 1) rows[row * 5] = 0;
  return Buffer.concat([
    Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
    chunk("IHDR", header),
    chunk("IDAT", deflateSync(rows)),
    chunk("IEND", Buffer.alloc(0)),
  ]);
}

/** Opens "Choose hero image" from the Hero image field of Hello Oxleaf. */
async function openHeroPicker(page: Page): Promise<Locator> {
  await openEditor(page, HELLO, "Hello Oxleaf");
  await field(page, "Hero image").getByRole("button", { name: "Replace" }).click();
  const dialog = page.getByRole("dialog", { name: "Choose hero image" });
  await expect(dialog.getByRole("option", { name: "office.png" })).toBeVisible();
  return dialog;
}

/** Moves focus with the arrow keys from the search field to the option `name`. */
async function arrowTo(page: Page, dialog: Locator, name: string): Promise<void> {
  const target = dialog.getByRole("option", { name, exact: true });
  await page.keyboard.press("ArrowDown");
  for (let step = 0; step < 10; step += 1) {
    if (await target.evaluate((element) => element === document.activeElement)) return;
    await page.keyboard.press("ArrowRight");
  }
  await expect(target).toBeFocused();
}

test("AC-APICK-01 a single asset field shows its asset with alt text, Replace and Remove", async ({
  page,
}) => {
  await loginAs(page, "ada");
  await openEditor(page, HELLO, "Hello Oxleaf");

  const hero = field(page, "Hero image");
  await expect(hero).toContainText("hero-mountains.jpg");
  await expect(hero).toContainText("Snowy mountains at sunrise");
  await expect(hero.getByRole("button", { name: "Replace" })).toBeVisible();
  await expect(hero.getByRole("button", { name: "Remove" })).toBeVisible();
});

test("AC-APICK-02 an images-only field's picker lists the images, with the type fixed", async ({
  page,
}) => {
  await loginAs(page, "ada");
  const dialog = await openHeroPicker(page);

  expect([...(await optionNames(dialog))].sort()).toEqual(
    ["ada.jpg", "hero-mountains.jpg", "office.png", "unused-banner.webp"].sort(),
  );
  const type = dialog.getByRole("combobox", { name: "Type" });
  await expect(type).toBeDisabled();
  await expect(type).toHaveText(/Images/);
});

test("AC-APICK-03 an asset chosen with the keyboard replaces the field's asset", async ({
  page,
}) => {
  await loginAs(page, "ada");
  const dialog = await openHeroPicker(page);
  await expect(dialog.getByRole("searchbox", { name: "Search assets" })).toBeFocused();

  await arrowTo(page, dialog, "office.png");
  await page.keyboard.press(" ");
  await expect(dialog.getByRole("option", { name: "office.png" })).toHaveAttribute(
    "aria-selected",
    "true",
  );
  await dialog.getByRole("button", { name: "Choose", exact: true }).click();

  const hero = field(page, "Hero image");
  await expect(dialog).toBeHidden();
  await expect(hero).toContainText("office.png");
  await expect(hero).toContainText("No alt text for English");
  await expect(hero.getByRole("button", { name: "Add alt text" })).toBeVisible();
});

test("AC-APICK-04 Add alt text saves the asset in a slide-over and keeps the leaf form dirty", async ({
  page,
}) => {
  await loginAs(page, "ada");
  const dialog = await openHeroPicker(page);
  await dialog.getByRole("option", { name: "office.png" }).click();
  await dialog.getByRole("button", { name: "Choose", exact: true }).click();
  const hero = field(page, "Hero image");
  await expect(hero).toContainText("No alt text for English");

  await hero.getByRole("button", { name: "Add alt text" }).click();
  const slideOver = page.getByRole("dialog", { name: "office.png" });
  await slideOver.getByRole("textbox", { name: "English (Oxleaf Demo)" }).fill("Our office");
  await slideOver.getByRole("button", { name: "Save", exact: true }).click();

  await expect(slideOver).toBeHidden();
  await expect(hero).toContainText("Our office");
  await expect(hero).not.toContainText("No alt text for English");
  await expect(page.getByRole("status").filter({ hasText: "Unsaved changes" })).toBeVisible();
});

test("AC-APICK-05 a gallery takes several images in one picker session, in that order", async ({
  page,
}) => {
  await loginAs(page, "ada");
  await openEditor(page, ABOUT, "About us");
  await blocksField(page).getByRole("button", { name: "Add block", exact: true }).first().click();
  await page.getByRole("searchbox", { name: "Filter blocks" }).fill("gallery");
  await page.keyboard.press("Enter");

  const gallery = page.getByRole("group", { name: "Images", exact: true });
  await expect(gallery.getByText("0 of 6", { exact: true })).toBeVisible();
  await gallery.getByRole("button", { name: "Add images" }).click();
  const dialog = page.getByRole("dialog", { name: "Choose images" });
  await expect(dialog.getByRole("listbox")).toHaveAttribute("aria-multiselectable", "true");
  await dialog.getByRole("option", { name: "hero-mountains.jpg" }).click();
  await dialog.getByRole("option", { name: "ada.jpg" }).click();
  await dialog.getByRole("button", { name: "Add 2" }).click();

  await expect(gallery.getByText("2 of 6", { exact: true })).toBeVisible();
  await expect
    .poll(() =>
      gallery
        .getByRole("button", { name: /^Reorder / })
        .evaluateAll((handles) => handles.map((handle) => handle.getAttribute("aria-label"))),
    )
    .toEqual(["Reorder hero-mountains.jpg", "Reorder ada.jpg"]);
});

test("AC-APICK-06 a gallery image is reordered with the keyboard", async ({ page }) => {
  await loginAs(page, "ada");
  await openEditor(page, ABOUT, "About us");
  await blocksField(page).getByRole("button", { name: "Add block", exact: true }).first().click();
  await page.getByRole("searchbox", { name: "Filter blocks" }).fill("gallery");
  await page.keyboard.press("Enter");
  const gallery = page.getByRole("group", { name: "Images", exact: true });
  await gallery.getByRole("button", { name: "Add images" }).click();
  const dialog = page.getByRole("dialog", { name: "Choose images" });
  await dialog.getByRole("option", { name: "hero-mountains.jpg" }).click();
  await dialog.getByRole("option", { name: "ada.jpg" }).click();
  await dialog.getByRole("button", { name: "Add 2" }).click();
  await expect(gallery.getByText("2 of 6", { exact: true })).toBeVisible();
  // The closed picker gives focus back to "Add images"; the handle takes it once that is done.
  await expect(dialog).toBeHidden();
  const handle = gallery.getByRole("button", { name: "Reorder hero-mountains.jpg" });
  await expect(async () => {
    await handle.focus();
    await page.evaluate(
      () => new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve))),
    );
    await expect(handle).toBeFocused({ timeout: 100 });
  }).toPass();

  await page.keyboard.press("Space");
  await expect(
    page.getByRole("status").filter({ hasText: "hero-mountains.jpg lifted. Position 1 of 2." }),
  ).not.toHaveCount(0);
  await settled(page);
  await page.keyboard.press("ArrowDown");
  await expect(
    page.getByRole("status").filter({ hasText: "hero-mountains.jpg moved to position 2 of 2." }),
  ).not.toHaveCount(0);
  await page.keyboard.press("Space");

  await expect
    .poll(() =>
      gallery
        .getByRole("button", { name: /^Reorder / })
        .evaluateAll((handles) => handles.map((handle) => handle.getAttribute("aria-label"))),
    )
    .toEqual(["Reorder ada.jpg", "Reorder hero-mountains.jpg"]);
});

test("AC-APICK-07 a file uploaded in the picker is selected when done", async ({ page }) => {
  await loginAs(page, "ada");
  const dialog = await openHeroPicker(page);
  await dialog
    .getByRole("tree", { name: "Folders" })
    .getByRole("treeitem", { name: "images", exact: true })
    .click();
  await expect(dialog.getByRole("option", { name: "ada.jpg" })).toHaveCount(0);

  const chooser = page.waitForEvent("filechooser");
  await dialog.getByRole("button", { name: "Upload", exact: true }).click();
  await (await chooser).setFiles([{ name: "c.png", mimeType: "image/png", buffer: png() }]);

  const uploads = dialog.getByRole("region", { name: "Uploads", exact: true });
  await expect(uploads.getByText("Done", { exact: true })).toBeVisible();
  await expect(dialog.getByRole("option", { name: "c.png" })).toHaveAttribute(
    "aria-selected",
    "true",
  );
});

test("AC-APICK-08 an Image block without an image blocks publishing", async ({ page }) => {
  await loginAs(page, "paula");
  await openEditor(page, ABOUT, "About us");
  await blocksField(page).getByRole("button", { name: "Add block", exact: true }).first().click();
  await page.getByRole("searchbox", { name: "Filter blocks" }).fill("image");
  await page.getByRole("option", { name: /^Image/ }).click();

  await page.getByRole("button", { name: "Save and publish" }).click();

  await expect(
    page.getByRole("heading", { level: 2, name: "Fix 1 problem before publishing" }),
  ).toBeVisible();
  await expect(
    page.getByRole("link", { name: "Blocks › Image › Image: This field is required." }),
  ).toBeVisible();
});

test("AC-BLOCK-19 a block added with the keyboard focuses the new Image block's Choose image", async ({
  page,
}) => {
  await loginAs(page, "ada");
  await openEditor(page, ABOUT, "About us");
  const add = blocksField(page).getByRole("button", { name: "Add block", exact: true }).first();
  await expect(page.getByRole("button", { name: "Choose image" })).toHaveCount(0);

  for (let step = 0; step < 200; step += 1) {
    if (await add.evaluate((element) => element === document.activeElement)) break;
    await page.keyboard.press("Tab");
  }
  await expect(add).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(page.getByRole("searchbox", { name: "Filter blocks" })).toBeFocused();
  await page.keyboard.type("image");
  await page.keyboard.press("Enter");

  const choose = page.getByRole("button", { name: "Choose image" });
  await expect(choose).toHaveCount(1);
  await expect(choose).toBeFocused();
  await expect(page.getByRole("group", { name: /^Image/ }).last()).toBeVisible();
});
