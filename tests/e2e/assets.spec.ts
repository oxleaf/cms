import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { crc32, deflateSync } from "node:zlib";
import type { Locator, Page, Request } from "./fixture.ts";
import { clearFaults, expect, ids, loginAs, setFault, test } from "./fixture.ts";

const FIXTURE_ASSETS = new URL("../../crates/oxleaf/tests/fixtures/ux/assets/", import.meta.url);

/** The bytes of a file of the `ux` seed's asset directory. */
function seedFile(path: string): Buffer {
  return readFileSync(fileURLToPath(new URL(path, FIXTURE_ASSETS)));
}

/** A valid PNG of `width` × `height` grey pixels. */
function png(width = 4, height = 3): Buffer {
  const chunk = (type: string, data: Buffer) => {
    const body = Buffer.concat([Buffer.from(type, "ascii"), data]);
    const length = Buffer.alloc(4);
    length.writeUInt32BE(data.length);
    const crc = Buffer.alloc(4);
    crc.writeUInt32BE(crc32(body));
    return Buffer.concat([length, body, crc]);
  };
  const header = Buffer.alloc(13);
  header.writeUInt32BE(width, 0);
  header.writeUInt32BE(height, 4);
  header.set([8, 0, 0, 0, 0], 8);
  const rows = Buffer.alloc((width + 1) * height, 0x80);
  for (let row = 0; row < height; row += 1) rows[row * (width + 1)] = 0;
  return Buffer.concat([
    Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
    chunk("IHDR", header),
    chunk("IDAT", deflateSync(rows)),
    chunk("IEND", Buffer.alloc(0)),
  ]);
}

interface UploadFile {
  name: string;
  mimeType: string;
  buffer: Buffer;
}

function pngFile(name: string, width = 4, height = 3): UploadFile {
  return { name, mimeType: "image/png", buffer: png(width, height) };
}

async function openLibrary(page: Page, query = ""): Promise<void> {
  await page.goto(`/admin/assets${query}`);
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Assets");
}

/** The list of asset cards of the grid. */
function grid(page: Page): Locator {
  return page.getByRole("list", { name: "Assets", exact: true });
}

/** The card of an asset in the grid, by its file name. */
function card(page: Page, filename: string): Locator {
  return grid(page)
    .getByRole("listitem")
    .filter({ has: page.getByRole("link", { name: filename, exact: true }) });
}

/** The file names of the grid's cards, in order. */
function cardNames(page: Page): Locator {
  return grid(page).getByRole("listitem").getByRole("link");
}

function tree(page: Page): Locator {
  return page.getByRole("tree", { name: "Folders" });
}

function uploads(page: Page): Locator {
  return page.getByRole("region", { name: "Uploads", exact: true });
}

function toast(page: Page, text: string): Locator {
  return page.getByRole("region", { name: "Notifications" }).getByText(text, { exact: true });
}

async function chooseOption(page: Page, select: string, option: string): Promise<void> {
  await page.getByRole("combobox", { name: select }).click();
  await page.getByRole("option", { name: option, exact: true }).click();
}

/** Clicks "Upload" and answers the file chooser with `files`. */
async function upload(page: Page, files: readonly UploadFile[]): Promise<void> {
  const chooser = page.waitForEvent("filechooser");
  await page.getByRole("button", { name: "Upload", exact: true }).click();
  await (await chooser).setFiles([...files]);
}

/** Every PUT the page sends from now on. */
function watchPuts(page: Page): Request[] {
  const puts: Request[] = [];
  page.on("request", (request) => {
    if (request.method() === "PUT") puts.push(request);
  });
  return puts;
}

test("AC-ASSET-01 the library shows its folders, the range and the five assets", async ({
  page,
}) => {
  await loginAs(page, "ada");
  await openLibrary(page);

  const items = tree(page).getByRole("treeitem");
  await expect(items).toHaveCount(4);
  for (const name of ["All assets", "images", "documents", "archive"]) {
    await expect(tree(page).getByRole("treeitem", { name, exact: true })).toBeVisible();
  }
  await expect(page.getByText("1–5 of 5", { exact: true })).toBeVisible();
  await expect(grid(page).getByRole("listitem")).toHaveCount(5);
});

test("AC-ASSET-02 a card warns of missing alt text and shows the alt text of the current site", async ({
  page,
}) => {
  await loginAs(page, "ada");
  await openLibrary(page);

  await expect(card(page, "office.png")).toContainText("Missing alt text");
  await expect(card(page, "hero-mountains.jpg")).not.toContainText("Missing alt text");
  await expect(card(page, "hero-mountains.jpg").getByRole("img")).toHaveAttribute(
    "alt",
    "Snowy mountains at sunrise",
  );
});

test("AC-ASSET-03 a subfolder opens with its query, breadcrumbs and only its assets", async ({
  page,
}) => {
  await loginAs(page, "ada");
  await openLibrary(page);

  await tree(page).getByRole("treeitem", { name: "images", exact: true }).press("ArrowRight");
  await tree(page).getByRole("treeitem", { name: "team", exact: true }).click();

  await expect(page).toHaveURL(/folder=images%2Fteam/);
  await expect(
    page.getByRole("navigation", { name: "Breadcrumbs" }).getByRole("listitem"),
  ).toHaveText(["Assets", "images", "team"]);
  await expect(cardNames(page)).toHaveText(["ada.jpg"]);
  await expect(tree(page).getByRole("treeitem", { name: "team", exact: true })).toHaveAttribute(
    "aria-selected",
    "true",
  );
});

test("AC-ASSET-04 the missing alt text filter lists the images without Dutch alt text", async ({
  page,
}) => {
  await loginAs(page, "ada");
  await openLibrary(page);

  await chooseOption(page, "Missing alt text", "Oxleaf Demo – Nederlands");

  await expect(page).toHaveURL(/missing_alt=demo-nl/);
  await expect(cardNames(page)).toHaveText(["ada.jpg", "office.png"]);
});

test("AC-ASSET-05 the search finds a file by name and by its Dutch alt text", async ({ page }) => {
  await loginAs(page, "ada");
  await openLibrary(page);
  const search = page.getByRole("searchbox", { name: "Search assets" });

  await search.fill("mountains");
  await expect(page).toHaveURL(/q=mountains/);
  await expect(cardNames(page)).toHaveText(["hero-mountains.jpg"]);

  await search.fill("bergen");
  await expect(page).toHaveURL(/q=bergen/);
  await expect(cardNames(page)).toHaveText(["hero-mountains.jpg"]);
});

test("AC-ASSET-06 the type filter lists the documents", async ({ page }) => {
  await loginAs(page, "ada");
  await openLibrary(page);

  await chooseOption(page, "Type", "Documents");

  await expect(page).toHaveURL(/type=document/);
  await expect(cardNames(page)).toHaveText(["price-list.pdf"]);
});

test("AC-ASSET-07 the list view is a table of the assets with their facts", async ({ page }) => {
  await loginAs(page, "ada");
  await openLibrary(page);

  const list = page.getByRole("radiogroup", { name: "View" }).getByRole("radio", { name: "List" });
  await list.click();
  await expect(list).toBeChecked();

  const table = page.getByRole("table");
  await expect(table.getByRole("columnheader")).toHaveText([
    "Preview",
    "Filename",
    "Folder",
    "Type",
    "Size",
    "Dimensions",
    "Alt text (English)",
    "Uploaded",
  ]);
  const hero = table
    .getByRole("row")
    .filter({ has: page.getByRole("link", { name: "hero-mountains.jpg", exact: true }) });
  await expect(hero).toContainText("2400 × 1600");
  await expect(hero).toContainText("412 KB");
});

test("AC-ASSET-08 two files upload with progress, one PUT each with the whole file, and appear", async ({
  page,
}) => {
  await loginAs(page, "ada");
  await openLibrary(page, "?folder=images");
  const puts = watchPuts(page);
  const files = [pngFile("a.png", 4, 3), pngFile("b.png", 6, 5)];

  await upload(page, files);

  await expect(uploads(page).getByRole("progressbar", { name: "a.png" })).toBeVisible();
  await expect(uploads(page).getByText("Uploads: 2 of 2 done")).toBeVisible();
  await expect(uploads(page).getByText("Done", { exact: true })).toHaveCount(2);
  expect(puts).toHaveLength(2);
  // Chromium reports no body for a request that sends a file, but the length it sent.
  const lengths: number[] = [];
  for (const put of puts) lengths.push(Number((await put.allHeaders())["content-length"]));
  expect(lengths.sort((a, b) => a - b)).toEqual(
    files.map((file) => file.buffer.length).sort((a, b) => a - b),
  );
  await expect(card(page, "a.png")).toContainText("Missing alt text");
  await expect(card(page, "b.png")).toContainText("Missing alt text");
});

test("AC-ASSET-09 a file type that isn't allowed fails in the browser without a PUT", async ({
  page,
}) => {
  await loginAs(page, "ada");
  await openLibrary(page);
  const puts = watchPuts(page);

  await upload(page, [
    { name: "malware.exe", mimeType: "application/octet-stream", buffer: Buffer.from("MZ") },
  ]);

  const row = uploads(page).getByRole("listitem").filter({ hasText: "malware.exe" });
  await expect(row).toContainText("Failed");
  await expect(row).toContainText("This file type isn't allowed.");
  expect(puts).toHaveLength(0);
});

test("AC-ASSET-10 a failed PUT offers Try again, which succeeds once the fault is gone", async ({
  page,
  request,
}) => {
  await loginAs(page, "ada");
  await openLibrary(page);
  await setFault(request, { target: "asset.put", status: 500 });

  await upload(page, [pngFile("a.png")]);

  const row = uploads(page).getByRole("listitem").filter({ hasText: "a.png" });
  await expect(row).toContainText("Failed");
  await clearFaults(request);
  await row.getByRole("button", { name: "Try again" }).click();
  await expect(row).toContainText("Done");
  await expect(card(page, "a.png")).toBeVisible();
});

test("AC-ASSET-11 a name taken in the folder is stored with a suffix", async ({ page }) => {
  await loginAs(page, "ada");
  await openLibrary(page, "?folder=images");

  await upload(page, [
    {
      name: "hero-mountains.jpg",
      mimeType: "image/jpeg",
      buffer: seedFile("images/hero-mountains.jpg"),
    },
  ]);

  await expect(uploads(page)).toContainText("Renamed to hero-mountains-1.jpg");
  await expect(card(page, "hero-mountains-1.jpg")).toBeVisible();
});

test("AC-ASSET-12 dragging files over the library shows the drop target of the folder", async ({
  page,
}) => {
  await loginAs(page, "ada");
  await openLibrary(page, "?folder=images");
  await expect(cardNames(page)).toHaveCount(3);
  const dataTransfer = await page.evaluateHandle(() => {
    const transfer = new DataTransfer();
    transfer.items.add(new File(["x"], "a.png", { type: "image/png" }));
    return transfer;
  });

  await grid(page).dispatchEvent("dragenter", { dataTransfer });

  const dropzone = page.getByTestId("asset-dropzone");
  await expect(dropzone).toBeVisible();
  await expect(dropzone).toHaveText("Drop files to upload to images");
});

test("AC-ASSET-13 New folder creates and opens an empty folder, and refuses a bad name", async ({
  page,
}) => {
  await loginAs(page, "ada");
  await openLibrary(page);

  await page.getByRole("button", { name: "New folder" }).click();
  let dialog = page.getByRole("dialog", { name: "New folder" });
  await dialog.getByRole("textbox", { name: "Folder name" }).fill("press");
  await dialog.getByRole("button", { name: "Create" }).click();

  await expect(page).toHaveURL(/folder=press/);
  await expect(tree(page).getByRole("treeitem", { name: "press", exact: true })).toBeVisible();
  await expect(page.getByText("This folder is empty.", { exact: true })).toBeVisible();

  await page.getByRole("button", { name: "New folder" }).click();
  dialog = page.getByRole("dialog", { name: "New folder" });
  await dialog.getByRole("textbox", { name: "Folder name" }).fill("bad/name");
  await dialog.getByRole("button", { name: "Create" }).click();
  await expect(
    dialog.getByText("Use letters, digits, hyphens and underscores only."),
  ).toBeVisible();
  await expect(page).toHaveURL(/folder=press$/);
});

test("AC-ASSET-14 Delete folder is unavailable for a folder with assets and removes an empty one", async ({
  page,
}) => {
  await loginAs(page, "ada");
  await openLibrary(page);

  await page.getByRole("button", { name: "Actions for images" }).click();
  const unavailable = page.getByRole("menuitem", { name: "Delete folder" });
  await expect(unavailable).toHaveAttribute("aria-disabled", "true");
  await expect(unavailable).toHaveAccessibleDescription(
    "Move or delete the assets in this folder first.",
  );
  await page.keyboard.press("Escape");

  await page.getByRole("button", { name: "Actions for archive" }).click();
  const remove = page.getByRole("menuitem", { name: "Delete folder" });
  await expect(remove).not.toHaveAttribute("aria-disabled", "true");
  await remove.click();
  await expect(tree(page).getByRole("treeitem", { name: "archive", exact: true })).toHaveCount(0);
});

test("AC-ASSET-15 Move to folder moves the selected asset and says so", async ({ page }) => {
  await loginAs(page, "ada");
  await openLibrary(page);

  await page.getByRole("checkbox", { name: "Select office.png" }).check();
  await page
    .getByRole("toolbar", { name: "Bulk actions" })
    .getByRole("button", { name: "Move to folder…" })
    .click();
  const dialog = page.getByRole("dialog", { name: "Move to folder" });
  await dialog.getByRole("combobox", { name: "Folder" }).fill("archive");
  await page.getByRole("option", { name: "archive", exact: true }).click();
  await dialog.getByRole("button", { name: "Move", exact: true }).click();

  await expect(toast(page, "Moved 1 asset to archive")).toBeVisible();
  await tree(page).getByRole("treeitem", { name: "archive", exact: true }).click();
  await expect(page).toHaveURL(/folder=archive/);
  await expect(cardNames(page)).toHaveText(["office.png"]);
});

test("AC-ASSET-16 a user without assets.upload gets no Upload or New folder", async ({ page }) => {
  await loginAs(page, "tess");
  await page.goto("/admin/assets");
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Bestanden");
  await expect(
    page.getByRole("list", { name: "Bestanden", exact: true }).getByRole("listitem"),
  ).toHaveCount(5);

  await expect(page.getByRole("button", { name: /^(Upload|Uploaden)$/ })).toHaveCount(0);
  await expect(page.getByRole("button", { name: /^(New folder|Nieuwe map)$/ })).toHaveCount(0);
});

test("AC-ASSET-17 a Brand B user sees the one library with Brand B's alt text", async ({
  page,
}) => {
  await loginAs(page, "bob");
  await openLibrary(page);

  await expect(grid(page).getByRole("listitem")).toHaveCount(5);
  await expect(card(page, "hero-mountains.jpg").getByRole("img")).toHaveAttribute(
    "alt",
    "Snowy mountains at sunrise",
  );
  for (const filename of ["ada.jpg", "office.png", "unused-banner.webp"]) {
    await expect(card(page, filename)).toContainText("Missing alt text");
  }
  await expect(card(page, "hero-mountains.jpg")).not.toContainText("Missing alt text");
});

test("AC-ASSET-18 a search without matches offers Clear filters", async ({ page }) => {
  await loginAs(page, "ada");
  await openLibrary(page);

  await page.getByRole("searchbox", { name: "Search assets" }).fill("zzz");

  await expect(page.getByText("No assets match these filters.", { exact: true })).toBeVisible();
  await page.getByRole("button", { name: "Clear filters" }).click();
  await expect(grid(page).getByRole("listitem")).toHaveCount(5);
  await expect(page.getByRole("searchbox", { name: "Search assets" })).toHaveValue("");
});

test("AC-ASSET-19 Upload works with the keyboard alone", async ({ page }) => {
  await loginAs(page, "ada");
  await openLibrary(page, "?folder=images");
  const button = page.getByRole("button", { name: "Upload", exact: true });
  // Playwright starts intercepting the file chooser without waiting for the browser's answer, so an
  // Enter sent right after it can open the chooser first. The steps below give it time to answer.
  const chooser = page.waitForEvent("filechooser");

  for (let step = 0; step < 60; step += 1) {
    if (await button.evaluate((element) => element === document.activeElement)) break;
    await page.keyboard.press("Tab");
  }
  await expect(button).toBeFocused();
  await page.keyboard.press("Enter");
  await (await chooser).setFiles([pngFile("a.png")]);

  await expect(uploads(page).getByText("Uploads: 1 of 1 done")).toBeVisible();
  await expect(card(page, "a.png")).toBeVisible();
});

test("AC-AST-77 a local-disk asset URL answers with the stored type and the framework's headers", async ({
  page,
  baseURL,
}) => {
  await loginAs(page, "ada");
  const read = await page.context().request.post("/admin/api/reads/asset_get", {
    data: { asset: ids["asset.priceList"] },
    headers: { Origin: new URL(baseURL ?? "").origin },
  });
  expect(read.status()).toBe(200);
  const url = ((await read.json()) as { data: { url: string } }).data.url;

  const response = await page.request.get(url);

  expect(response.status()).toBe(200);
  const headers = response.headers();
  expect(headers["content-type"]).toBe("application/pdf");
  expect(headers["x-content-type-options"]).toBe("nosniff");
  expect(headers["content-security-policy"]).toBe("sandbox; default-src 'none'");
  expect(headers["content-disposition"]?.startsWith("inline")).toBe(true);
  expect(Buffer.compare(await response.body(), seedFile("documents/price-list.pdf"))).toBe(0);
});
