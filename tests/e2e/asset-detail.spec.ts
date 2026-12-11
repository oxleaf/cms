import type { Locator, Page } from "./fixture.ts";
import { expect, ids, loginAs, test } from "./fixture.ts";

const HERO = `/admin/assets/${ids["asset.heroMountains"]}`;
const ADA_JPG = `/admin/assets/${ids["asset.teamAda"]}`;
const OFFICE = `/admin/assets/${ids["asset.office"]}`;

async function openDetail(page: Page, url: string, filename: string): Promise<void> {
  await page.goto(url);
  await expect(page.getByRole("heading", { level: 1 })).toHaveText(filename);
}

function toast(page: Page, text: string): Locator {
  return page.getByRole("region", { name: "Notifications" }).getByText(text, { exact: true });
}

/** The links of the list that follows the heading "Used in ({n})". */
function usedIn(page: Page, n: number): Locator {
  return page
    .getByRole("heading", { level: 2, name: `Used in (${String(n)})` })
    .locator("xpath=following-sibling::ul[1]")
    .getByRole("link");
}

test("AC-ADET-01 the detail shows the focal point, the alt text per site and the crop previews", async ({
  page,
}) => {
  await loginAs(page, "ada");
  await openDetail(page, HERO, "hero-mountains.jpg");

  await expect(page.getByRole("spinbutton", { name: "Focal point X (%)" })).toHaveValue("50");
  await expect(page.getByRole("spinbutton", { name: "Focal point Y (%)" })).toHaveValue("40");
  await expect(page.getByRole("textbox", { name: "English (Oxleaf Demo)" })).toHaveValue(
    "Snowy mountains at sunrise",
  );
  await expect(page.getByRole("textbox", { name: "Nederlands (Oxleaf Demo)" })).toHaveValue(
    "Besneeuwde bergen bij zonsopgang",
  );
  await expect(page.getByRole("textbox", { name: "Brand B (Brand B)" })).toHaveValue(
    "Snowy mountains at sunrise",
  );
  const captions = page.getByRole("figure").locator("figcaption");
  await expect(captions).toHaveText([
    "card (600 × 400)",
    "square (400 × 400)",
    "wide (1200 × 500)",
  ]);
});

test("AC-ADET-02 Used in lists one link per leaf and site with its field paths", async ({
  page,
}) => {
  await loginAs(page, "ada");
  await openDetail(page, HERO, "hero-mountains.jpg");

  await expect(usedIn(page, 5)).toHaveText([
    "About us · English · Blocks › Hero › Image",
    "Over ons · Nederlands · Blocks › Hero › Image",
    "Hello Oxleaf · English · Hero image",
    "Hallo Oxleaf · Nederlands · Hero image",
    "Long page · English · Blocks › Image › Image",
  ]);
});

test("AC-ADET-03 the focal point moves with the arrow keys and is saved", async ({ page }) => {
  await loginAs(page, "ada");
  await openDetail(page, HERO, "hero-mountains.jpg");
  const x = page.getByRole("spinbutton", { name: "Focal point X (%)" });
  const y = page.getByRole("spinbutton", { name: "Focal point Y (%)" });
  await expect(x).toHaveValue("50");
  await expect(y).toHaveValue("40");

  await page.getByRole("button", { name: "Move focal point" }).focus();
  for (let press = 0; press < 3; press += 1) await page.keyboard.press("ArrowRight");
  await page.keyboard.press("Shift+ArrowDown");

  await expect(x).toHaveValue("53");
  await expect(y).toHaveValue("50");
  const card = page.getByRole("figure").filter({ hasText: "card (600 × 400)" }).locator("img");
  await expect(card).toHaveCSS("object-position", "53% 50%");
  await page.getByRole("button", { name: "Save", exact: true }).click();
  await expect(toast(page, "Asset saved")).toBeVisible();
  await page.reload();
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("hero-mountains.jpg");
  await expect(x).toHaveValue("53");
  await expect(y).toHaveValue("50");
});

test("AC-ADET-04 clicking the image sets the focal point there", async ({ page }) => {
  await loginAs(page, "ada");
  await openDetail(page, HERO, "hero-mountains.jpg");
  const image = page.getByRole("group", { name: "Focal point" }).getByRole("img");
  await expect(image).toBeVisible();
  await expect.poll(async () => (await image.boundingBox())?.width ?? 0).toBeGreaterThan(100);
  const box = await image.boundingBox();
  if (box === null) throw new Error("the focal point image has no box");

  await image.click({ position: { x: box.width * 0.25, y: box.height * 0.75 } });

  const x = Number(await page.getByRole("spinbutton", { name: "Focal point X (%)" }).inputValue());
  const y = Number(await page.getByRole("spinbutton", { name: "Focal point Y (%)" }).inputValue());
  expect(Math.abs(x - 25)).toBeLessThanOrEqual(1);
  expect(Math.abs(y - 75)).toBeLessThanOrEqual(1);
});

test("AC-ADET-05 a saved Dutch alt text takes the image out of the missing alt text filter", async ({
  page,
}) => {
  await loginAs(page, "ada");
  await openDetail(page, ADA_JPG, "ada.jpg");

  await page.getByRole("textbox", { name: "Nederlands (Oxleaf Demo)" }).fill("Portret van Ada");
  await page.getByRole("button", { name: "Save", exact: true }).click();

  await expect(toast(page, "Asset saved")).toBeVisible();
  await page.goto("/admin/assets?missing_alt=demo-nl");
  const cards = page.getByRole("list", { name: "Assets", exact: true }).getByRole("listitem");
  await expect(cards.getByRole("link")).toHaveText(["office.png"]);
});

test("AC-ADET-06 a translator edits the alt text of her own site only", async ({ page }) => {
  await loginAs(page, "tess");
  await openDetail(page, ADA_JPG, "ada.jpg");

  await expect(page.getByRole("textbox", { name: "Nederlands (Oxleaf Demo)" })).toBeEditable();
  await expect(page.getByRole("textbox", { name: "English (Oxleaf Demo)" })).not.toBeEditable();
  await expect(page.getByRole("textbox", { name: /Brand B/ })).toHaveCount(0);
});

test("AC-ADET-07 deleting a used asset is refused with the places that use it", async ({
  page,
}) => {
  await loginAs(page, "ada");
  await openDetail(page, HERO, "hero-mountains.jpg");

  await page.getByRole("button", { name: "Delete asset" }).click();

  const dialog = page.getByRole("alertdialog", { name: "hero-mountains.jpg can't be deleted" });
  await expect(dialog).toContainText("It's used in 5 places. Remove it there first.");
  await expect(dialog.getByRole("button")).toHaveText(["Close"]);
  await expect(dialog.getByRole("link")).toHaveCount(5);
});

test("AC-ADET-09 a user without assets.delete has no Delete asset", async ({ page }) => {
  await loginAs(page, "eddie");
  await openDetail(page, OFFICE, "office.png");

  await expect(page.getByRole("textbox", { name: "English (Oxleaf Demo)" })).toBeVisible();
  await expect(page.getByRole("button", { name: "Delete asset" })).toHaveCount(0);
});

test("AC-ADET-10 an unused asset says it is not used anywhere", async ({ page }) => {
  await loginAs(page, "ada");
  await openDetail(page, OFFICE, "office.png");

  await expect(page.getByRole("heading", { level: 2, name: "Used in (0)" })).toBeVisible();
  await expect(page.getByText("Not used anywhere.", { exact: true })).toBeVisible();
});

test("AC-ADET-11 leaving with an unsaved alt text asks first", async ({ page }) => {
  await loginAs(page, "ada");
  await openDetail(page, OFFICE, "office.png");

  await page.getByRole("textbox", { name: "English (Oxleaf Demo)" }).fill("Our office");
  await page
    .getByRole("navigation", { name: "Breadcrumbs" })
    .getByRole("link", { name: "Assets", exact: true })
    .click();

  await expect(page.getByRole("alertdialog", { name: "Leave without saving?" })).toBeVisible();
  await expect(page).toHaveURL(new RegExp(`/admin/assets/${ids["asset.office"] ?? ""}$`));
});

test("AC-ADET-12 a stale asset save opens the conflict dialog", async ({ page, browser }) => {
  await loginAs(page, "ada");
  await openDetail(page, OFFICE, "office.png");
  const other = await browser.newContext({ baseURL: new URL(page.url()).origin });
  try {
    const paula = await other.newPage();
    await loginAs(paula, "paula");
    await openDetail(paula, OFFICE, "office.png");
    await paula.getByRole("textbox", { name: "English (Oxleaf Demo)" }).fill("Office");
    await paula.getByRole("button", { name: "Save", exact: true }).click();
    await expect(toast(paula, "Asset saved")).toBeVisible();

    await page.getByRole("textbox", { name: "English (Oxleaf Demo)" }).fill("Our office");
    const stale = page.waitForResponse(
      (response) =>
        response.url().endsWith("/admin/api/actions/asset_update") && response.status() === 409,
    );
    await page.getByRole("button", { name: "Save", exact: true }).click();

    await stale;
    const dialog = page.getByRole("alertdialog", {
      name: "This item changed while you were editing",
    });
    await expect(dialog).toBeVisible();
    await expect(dialog.getByRole("list", { name: "Changed by both of you" })).toContainText(
      "Alt text",
    );
  } finally {
    await other.close();
  }
});

test("AC-ADET-08 Delete asset moves an unused asset to the trash", async ({ page }) => {
  await loginAs(page, "ada");
  await openDetail(page, `/admin/assets/${ids["asset.unusedBanner"] ?? ""}`, "unused-banner.webp");

  await page.getByRole("button", { name: "Delete asset" }).click();
  await page
    .getByRole("alertdialog", { name: "Move unused-banner.webp to the trash?" })
    .getByRole("button", { name: "Move to trash" })
    .click();

  await expect(page).toHaveURL(/\/admin\/assets\?folder=images$/);
  await expect(toast(page, "unused-banner.webp moved to the trash")).toBeVisible();
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Assets");
  await expect(page.getByRole("main").getByText("unused-banner.webp")).toHaveCount(0);

  await page.goto("/admin/trash");
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Trash");
  const row = page
    .getByRole("main")
    .getByRole("table")
    .getByRole("row")
    .filter({ has: page.getByRole("button", { name: "Restore unused-banner.webp" }) });
  const cells = (await row.getByRole("cell").allTextContents()).map((cell) => cell.trim());
  expect(cells[0]).toBe("unused-banner.webp");
  expect(cells[1]).toBe("Asset");
  expect(cells[3]).toBe("Ada Admin");
});
