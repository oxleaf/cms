import type { APIRequestContext, FrameLocator, Locator, Page } from "./fixture.ts";
import {
  actions,
  clearFaults,
  expect,
  FIXTURE_NOW,
  ids,
  loginAs,
  setFault,
  test,
} from "./fixture.ts";

const ABOUT = `/admin/sites/demo-en/leaves/${ids["leaf.about"]}`;
const HELLO = `/admin/sites/demo-en/leaves/${ids["leaf.helloOxleaf"]}`;
const HELLO_NL = `/admin/sites/demo-nl/leaves/${ids["leaf.helloOxleaf"]}`;
const LONG = `/admin/sites/demo-en/leaves/${ids["leaf.longPage"]}`;
const MENU = `/admin/sites/demo-en/leaves/${ids["leaf.mainMenu"]}`;
const SETTINGS = `/admin/sites/demo-en/leaves/${ids["leaf.settings"]}`;
const B_ABOUT = `/admin/sites/brand-b-en/leaves/${ids["leaf.bAbout"]}`;
const NEW_ARTICLE = `/admin/sites/demo-en/leaves/new?type=article&parent=${ids["leaf.news"]}`;

async function openEditor(page: Page, url: string, heading: string): Promise<void> {
  await page.goto(url);
  await expect(page.getByRole("heading", { level: 1 })).toHaveText(heading);
}

function previewToggle(page: Page): Locator {
  return page.getByRole("button", { name: "Preview", exact: true });
}

function pane(page: Page): Locator {
  return page.getByRole("region", { name: "Preview", exact: true });
}

/** The preview iframe element. */
function iframe(page: Page): Locator {
  return page.getByTitle(/^Preview of /);
}

function frame(page: Page): FrameLocator {
  return iframe(page).contentFrame();
}

/** Opens the preview and waits for the page's handshake. */
async function openPreview(page: Page): Promise<void> {
  await previewToggle(page).click();
  await expect(frame(page).locator("html")).toHaveAttribute("data-oxleaf-preview", "ready", {
    timeout: 5000,
  });
}

/** The `seq` of the last update the page rendered. */
async function renderedSeq(page: Page): Promise<number> {
  return Number(await frame(page).locator("html").getAttribute("data-oxleaf-preview-seq"));
}

/** The text field "Title" with the caret at its end. */
async function titleAtEnd(page: Page): Promise<Locator> {
  const title = page.getByRole("textbox", { name: "Title" });
  await title.click();
  await title.press("End");
  return title;
}

/** Selects the word "Welcome" in the "Body" rich text editor. */
async function selectWelcome(page: Page): Promise<void> {
  const body = page.getByRole("textbox", { name: "Body" });
  await body.getByText("Welcome to Oxleaf.").dblclick({ position: { x: 12, y: 10 } });
  await expect
    .poll(() => page.evaluate(() => window.getSelection()?.toString().trim()))
    .toBe("Welcome");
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

test(
  "AC-PREV-01 the preview opens beside the form and shows the page",
  { tag: "@renderer" },
  async ({ page }) => {
    await loginAs(page, "ada");
    await openEditor(page, ABOUT, "About us");

    await previewToggle(page).click();

    await expect(previewToggle(page)).toHaveAttribute("aria-pressed", "true");
    await expect(page).toHaveURL(/[?&]preview=1(&|$)/);
    const element = pane(page).getByTitle("Preview of About us", { exact: true });
    await expect(element).toBeVisible();
    const page_ = element.contentFrame();
    await expect(page_.locator("html")).toHaveAttribute("data-oxleaf-preview", "ready", {
      timeout: 5000,
    });
    await expect(page_.locator("h1")).toHaveText("About us");
  },
);

test(
  "AC-PREV-02 a typed title reaches the preview without a save",
  { tag: "@renderer" },
  async ({ page }) => {
    let sockets = 0;
    page.on("websocket", () => {
      sockets += 1;
    });
    await loginAs(page, "ada");
    await openEditor(page, ABOUT, "About us");
    await openPreview(page);
    const before = (await actions(page.request)).length;

    const title = await titleAtEnd(page);
    await title.pressSequentially(" and more");

    await expect(frame(page).locator("h1")).toHaveText("About us and more", { timeout: 500 });
    await expect(page.getByRole("status").filter({ hasText: "Unsaved changes" })).toBeVisible();
    expect(await actions(page.request)).toHaveLength(before);
    expect(sockets).toBe(0);
  },
);

test(
  "AC-PREV-03 a block moved with the keyboard moves in the preview",
  { tag: "@renderer" },
  async ({ page }) => {
    await loginAs(page, "ada");
    await openEditor(page, ABOUT, "About us");
    await openPreview(page);
    const handle = page
      .getByRole("group", { name: "Quote: Fast to run, fast to ship.", exact: true })
      .getByRole("button", { name: "Reorder Quote" });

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

    await expect(frame(page).locator("[data-oxleaf-block]").nth(1)).toHaveAttribute(
      "data-oxleaf-block",
      "quote",
      { timeout: 500 },
    );
  },
);

test("AC-PREV-04 an update keeps the preview's scroll position", async ({ page }) => {
  await loginAs(page, "ada");
  await openEditor(page, LONG, "Long page");
  await openPreview(page);
  await expect(frame(page).locator("html")).toHaveAttribute("data-oxleaf-preview-seq", "1");
  const scrolled = await frame(page)
    .locator("html")
    .evaluate(() => {
      window.scrollTo(0, 2000);
      return window.scrollY;
    });
  expect(scrolled).toBe(2000);
  const paragraph = page.getByRole("group", { name: "Text: Paragraph 40", exact: true });
  await paragraph.getByRole("button", { name: "Expand Text", exact: true }).click();
  const seq = await renderedSeq(page);

  const body = paragraph.getByRole("textbox", { name: "Body" });
  await body.getByText("Paragraph 40").click();
  await page.keyboard.press("End");
  await page.keyboard.type(" edited");
  await expect(frame(page).locator("html")).not.toHaveAttribute(
    "data-oxleaf-preview-seq",
    String(seq),
  );

  const y = await frame(page)
    .locator("html")
    .evaluate(() => window.scrollY);
  expect(Math.abs(y - 2000)).toBeLessThanOrEqual(50);
});

test("AC-PREV-05 a device gives the frame its width, scaled down when the pane is narrower", async ({
  page,
}) => {
  await loginAs(page, "ada");
  await openEditor(page, ABOUT, "About us");
  await openPreview(page);
  const device = pane(page).getByRole("radiogroup", { name: "Device" });
  const width = () => iframe(page).evaluate((element) => element.clientWidth);

  await device.getByRole("radio", { name: "Mobile" }).check();
  await expect(page).toHaveURL(/[?&]device=mobile(&|$)/);
  await expect.poll(width).toBe(375);

  await device.getByRole("radio", { name: "Desktop" }).check();
  await expect.poll(width).toBe(1280);
  await expect(pane(page).getByText(/^Scaled to \d{1,3}%$/)).toBeVisible();
});

test("AC-PREV-06 the separator resizes the pane with the keyboard and remembers its width", async ({
  page,
}) => {
  await loginAs(page, "ada");
  await openEditor(page, ABOUT, "About us");
  await openPreview(page);
  const separator = page.getByRole("separator", { name: "Resize preview" });
  await expect(separator).toHaveAttribute("aria-valuenow", "50");
  const before = (await iframe(page).boundingBox())?.width ?? 0;

  await separator.focus();
  await page.keyboard.press("ArrowLeft");
  await page.keyboard.press("ArrowLeft");

  await expect(separator).toHaveAttribute("aria-valuenow", "60");
  await expect
    .poll(async () => (await iframe(page).boundingBox())?.width ?? 0)
    .toBeGreaterThan(before);
  await page.reload();
  await expect(page.getByRole("separator", { name: "Resize preview" })).toHaveAttribute(
    "aria-valuenow",
    "60",
  );
  await page.getByRole("separator", { name: "Resize preview" }).focus();
  await page.keyboard.press("End");
  await expect(page.getByRole("separator", { name: "Resize preview" })).toHaveAttribute(
    "aria-valuenow",
    "25",
  );
});

test("AC-PREV-07 Close preview gives the form its Details back", async ({ page }) => {
  await loginAs(page, "ada");
  await openEditor(page, ABOUT, "About us");
  await openPreview(page);
  await expect(page.getByRole("complementary", { name: "Details" })).toBeHidden();

  await pane(page).getByRole("button", { name: "Close preview" }).click();

  await expect(pane(page)).toHaveCount(0);
  await expect(previewToggle(page)).toHaveAttribute("aria-pressed", "false");
  await expect(page).not.toHaveURL(/[?&]preview=/);
  await expect(page.getByRole("complementary", { name: "Details" })).toBeVisible();
});

test("AC-PREV-07 opening and closing the preview of a dirty form asks nothing and keeps the edit", async ({
  page,
}) => {
  await loginAs(page, "ada");
  await openEditor(page, ABOUT, "About us");
  const title = await titleAtEnd(page);
  await title.pressSequentially(" and more");

  await openPreview(page);
  await expect(page).toHaveURL(/[?&]preview=1(&|$)/);
  await pane(page)
    .getByRole("radiogroup", { name: "Device" })
    .getByRole("radio", { name: "Mobile" })
    .check();
  await expect(page).toHaveURL(/[?&]device=mobile(&|$)/);
  await pane(page).getByRole("button", { name: "Close preview" }).click();

  await expect(page).not.toHaveURL(/[?&]preview=/);
  await expect(page.getByRole("alertdialog")).toHaveCount(0);
  await expect(page.getByRole("textbox", { name: "Title" })).toHaveValue("About us and more");
  await expect(page.getByRole("status").filter({ hasText: "Unsaved changes" })).toBeVisible();
});

test("AC-PREV-08 content without a page to preview has no preview", async ({ page }) => {
  await loginAs(page, "ada");
  await openEditor(page, SETTINGS, "Settings");

  await expect(previewToggle(page)).toHaveAttribute("aria-disabled", "true");
  await expect(previewToggle(page)).toHaveAccessibleDescription(
    "This content has no page to preview.",
  );
});

test("AC-PREV-09 the main menu previews on its preview target and shows a changed label", async ({
  page,
}) => {
  await loginAs(page, "ada");
  await openEditor(page, MENU, "Main menu");
  await openPreview(page);
  const src = (await iframe(page).getAttribute("src")) ?? "";
  expect(new URL(src).pathname).toBe("/");

  await page
    .getByRole("group", { name: "Menu item: News", exact: true })
    .getByRole("textbox", { name: "Label" })
    .fill("Updates");

  await expect(
    frame(page)
      .getByRole("navigation", { name: "Main menu" })
      .getByRole("link", { name: "Updates", exact: true }),
  ).toBeVisible({ timeout: 500 });
});

test("AC-PREV-10 a new leaf cannot be previewed before its first save", async ({ page }) => {
  await loginAs(page, "ada");
  await page.goto(NEW_ARTICLE);
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Add article");

  await expect(previewToggle(page)).toHaveAttribute("aria-disabled", "true");
  await expect(previewToggle(page)).toHaveAccessibleDescription("Save once to preview.");
});

test("AC-PREV-11 a preview without a handshake shows Try again after 10 s", async ({ page }) => {
  await page.clock.install();
  // The fault's status is ignored by the preview; the endpoint needs one.
  await setFault(page.request, { target: "preview.handshake", status: 500 });
  await loginAs(page, "ada");
  await openEditor(page, ABOUT, "About us");

  await previewToggle(page).click();
  await expect(iframe(page)).toHaveAttribute("src", /[?&]token=/);
  await page.clock.runFor(10000);

  await expect(pane(page).getByText("The preview didn't respond.", { exact: true })).toBeVisible();
  const again = pane(page).getByRole("button", { name: "Try again" });
  await expect(again).toBeVisible();
  await clearFaults(page.request);
  await again.click();
  await expect(frame(page).locator("html")).toHaveAttribute("data-oxleaf-preview", "ready");
});

test("AC-PREV-12 Mod+Alt+P opens and closes the preview", async ({ page }) => {
  await loginAs(page, "ada");
  await openEditor(page, ABOUT, "About us");
  await expect(previewToggle(page)).toHaveAttribute("aria-pressed", "false");

  await page.keyboard.press("ControlOrMeta+Alt+KeyP");
  await expect(pane(page)).toBeVisible();
  await expect(previewToggle(page)).toHaveAttribute("aria-pressed", "true");
  await page.keyboard.press("ControlOrMeta+Alt+KeyP");

  await expect(pane(page)).toHaveCount(0);
  await expect(previewToggle(page)).toHaveAttribute("aria-pressed", "false");
});

test("AC-PREV-13 on a narrow viewport the preview covers the form", async ({ page }) => {
  await page.setViewportSize({ width: 1024, height: 768 });
  await loginAs(page, "ada");
  await openEditor(page, ABOUT, "About us");
  const title = page.getByRole("textbox", { name: "Title" });
  await expect(title).toBeInViewport();
  const scrolled = () => page.evaluate(() => window.scrollY);
  await page.evaluate(() => {
    window.scrollTo(0, 120);
  });

  await previewToggle(page).click();
  await expect(pane(page)).toBeVisible();
  await expect(title).toBeHidden();
  await expect.poll(scrolled).toBe(0);

  await pane(page).getByRole("button", { name: "Close preview" }).click();
  await expect(title).toBeVisible();
  // The form is where it was.
  expect(await scrolled()).toBe(120);
});

test("on a narrow viewport a refused publish closes the preview and shows the problems", async ({
  page,
}) => {
  await page.setViewportSize({ width: 1024, height: 768 });
  await loginAs(page, "ada");
  await openEditor(page, ABOUT, "About us");
  await page.getByRole("textbox", { name: "Title" }).fill("");
  await previewToggle(page).click();
  await expect(pane(page)).toBeVisible();

  await page.getByRole("button", { name: "Save and publish" }).click();

  await expect(pane(page)).toHaveCount(0);
  await expect(page).not.toHaveURL(/preview=1/);
  const summary = page.getByRole("region", { name: "Fix 1 problem before publishing" });
  await expect(summary).toBeInViewport();
  await expect(summary).toBeFocused();
});

test("AC-PREV-14 the Dutch preview shows the Dutch page at its Dutch path", async ({ page }) => {
  await loginAs(page, "ada");
  await openEditor(page, HELLO_NL, "Hallo Oxleaf");
  await openPreview(page);

  const src = (await iframe(page).getAttribute("src")) ?? "";
  expect(new URL(src).pathname.startsWith("/nl/nieuws/hallo-oxleaf")).toBe(true);
  await expect(frame(page).locator("h1")).toHaveText("Hallo Oxleaf");
});

test("AC-PREV-15 Skip to preview moves focus to the frame", async ({ page }) => {
  await loginAs(page, "ada");
  await openEditor(page, ABOUT, "About us");
  await openPreview(page);

  // The link shows once it has the focus.
  await page.getByRole("link", { name: "Skip to preview" }).press("Enter");

  await expect(iframe(page)).toBeFocused();
});

test("AC-PREV-21 bold text in the editor is bold in the preview", async ({ page }) => {
  await loginAs(page, "ada");
  await openEditor(page, HELLO, "Hello Oxleaf");
  await openPreview(page);

  await selectWelcome(page);
  await page.keyboard.press("ControlOrMeta+B");

  await expect(frame(page).locator('[data-oxleaf-field="body"]').locator("strong")).toHaveText(
    "Welcome",
    { timeout: 500 },
  );
});

test("AC-PREV-22 the preview shows the working draft, the site the live page, a bad token nothing", async ({
  page,
  baseURL,
  staticHtml,
}) => {
  await loginAs(page, "ada");
  await openEditor(page, HELLO, "Hello Oxleaf");
  await openPreview(page);
  await expect(frame(page).locator('[data-oxleaf-field="summary"]')).toHaveText(
    "Updated by the content agent.",
  );
  const src = (await iframe(page).getAttribute("src")) ?? "";

  const live = await page.request.get(`${baseURL ?? ""}/news/hello-oxleaf`);
  expect(live.status()).toBe(200);
  const document = await staticHtml(await live.text());
  await expect(document.locator('[data-oxleaf-field="summary"]')).toHaveText("Our first article.");
  const last = src.at(-1) ?? "";
  const tampered = await page.request.get(`${src.slice(0, -1)}${last === "A" ? "B" : "A"}`);
  expect(tampered.status()).toBe(403);
});

test("AC-PVW-27 a site on another origin is previewed", async ({ page }) => {
  await loginAs(page, "ada");
  await openEditor(page, B_ABOUT, "About Brand B");

  await previewToggle(page).click();

  await expect(frame(page).locator("html")).toHaveAttribute("data-oxleaf-preview", "ready", {
    timeout: 5000,
  });
  await expect(frame(page).locator("h1")).toHaveText("About Brand B");
});

test("AC-PVW-28 every edit raises the rendered sequence number", async ({ page }) => {
  await loginAs(page, "ada");
  await openEditor(page, ABOUT, "About us");
  await openPreview(page);
  const first = await renderedSeq(page);
  expect(Number.isInteger(first) && first >= 0).toBe(true);

  const title = await titleAtEnd(page);
  await title.pressSequentially(" and more");

  await expect(frame(page).locator("h1")).toHaveText("About us and more");
  await expect.poll(() => renderedSeq(page)).toBeGreaterThan(first);
  const second = await renderedSeq(page);
  expect(Number.isInteger(second) && second >= 0).toBe(true);
});

// The autosave-and-reload preview of the `minijinja` project: the page has no bridge, the admin
// saves the draft a second after the last change and loads the frame again.

/** The save state of the edit screen with this text. */
function saveState(page: Page, text: string): Locator {
  return page.getByRole("status").filter({ hasText: text });
}

/** The `UpdateLeaf` actions of the write log for `leaf.about` on `demo-en`. */
async function aboutUpdates(request: APIRequestContext): Promise<number> {
  return (await actions(request)).filter(
    (entry) =>
      entry.action === "UpdateLeaf" &&
      entry.leafId === ids["leaf.about"] &&
      entry.site === "demo-en",
  ).length;
}

/** Opens the autosave preview of About us and waits for its page: it has no handshake. */
async function openReloadPreview(page: Page): Promise<void> {
  await previewToggle(page).click();
  await expect(frame(page).locator("h1")).toHaveText("About us", { timeout: 5000 });
}

/** Types at the end of "Title", runs the browser clock past the autosave's debounce and waits until the frame shows `heading`. */
async function autosave(page: Page, typed: string, heading: string): Promise<void> {
  const title = await titleAtEnd(page);
  await title.pressSequentially(typed);
  await page.clock.runFor(1500);
  await expect(frame(page).locator("h1")).toHaveText(heading);
}

/** The links of the History of About us (`demo-en`), newest first. */
async function aboutHistory(page: Page): Promise<Locator> {
  await page.goto(`${ABOUT}/revisions`);
  await expect(page.getByRole("heading", { level: 1 })).toHaveText(/^History of About us/);
  return page.getByRole("list", { name: "Revisions" }).getByRole("link");
}

test(
  "AC-PREV-16 the template preview shows the page without a handshake",
  { tag: "@minijinja" },
  async ({ page }) => {
    await loginAs(page, "ada");
    await openEditor(page, ABOUT, "About us");

    await previewToggle(page).click();

    await expect(frame(page).locator("h1")).toHaveText("About us", { timeout: 5000 });
    await expect(frame(page).locator("html")).not.toHaveAttribute("data-oxleaf-preview");
  },
);

test(
  "AC-PREV-17 a typed title is autosaved once and shown after the reload",
  { tag: "@minijinja" },
  async ({ page }) => {
    let sockets = 0;
    page.on("websocket", () => {
      sockets += 1;
    });
    await page.clock.setFixedTime(FIXTURE_NOW);
    await loginAs(page, "ada");
    await openEditor(page, ABOUT, "About us");
    await openReloadPreview(page);
    const before = await aboutUpdates(page.request);

    const title = await titleAtEnd(page);
    await title.pressSequentially(" and more");

    await expect(frame(page).locator("h1")).toHaveText("About us and more", { timeout: 3000 });
    await expect(saveState(page, "Saved at 13:00")).toBeVisible();
    expect((await aboutUpdates(page.request)) - before).toBe(1);
    expect(sockets).toBe(0);
    const history = await aboutHistory(page);
    await expect(history).toHaveText(["#3 · Updated", "#2 · Published", "#1 · Created"]);
    await expect(
      page.getByRole("list", { name: "Revisions" }).getByRole("listitem").first(),
    ).toContainText("Ada Admin");
  },
);

test(
  "AC-PREV-18 with the preview closed nothing is autosaved",
  { tag: "@minijinja" },
  async ({ page }) => {
    await page.clock.install();
    await loginAs(page, "ada");
    await openEditor(page, ABOUT, "About us");
    const before = (await actions(page.request)).length;

    const title = await titleAtEnd(page);
    await title.pressSequentially(" and more");
    await page.clock.runFor(3000);

    await expect(saveState(page, "Unsaved changes")).toBeVisible();
    expect(await actions(page.request)).toHaveLength(before);
  },
);

test(
  "AC-PREV-19 a failed autosave keeps the edit and the preview",
  { tag: "@minijinja" },
  async ({ page }) => {
    await loginAs(page, "ada");
    await openEditor(page, ABOUT, "About us");
    await openReloadPreview(page);
    await setFault(page.request, { target: "leaf.save", status: 500 });

    const title = await titleAtEnd(page);
    await title.pressSequentially(" and more");

    await expect(
      page.getByRole("alert").filter({ hasText: "Couldn't save. Your changes are still here." }),
    ).toBeVisible({ timeout: 3000 });
    await expect(saveState(page, "Save failed")).toBeVisible();
    await expect(frame(page).locator("h1")).toHaveText("About us");
  },
);

test(
  "AC-PREV-20 a title that is too long is not autosaved",
  { tag: "@minijinja" },
  async ({ page }) => {
    await page.clock.install();
    await loginAs(page, "ada");
    await openEditor(page, ABOUT, "About us");
    await openReloadPreview(page);
    const before = (await actions(page.request)).length;

    const title = page.getByRole("textbox", { name: "Title" });
    await title.fill("x".repeat(121));
    await page.clock.runFor(3000);

    await expect(title).toHaveAccessibleDescription(/Use 120 characters or fewer\./);
    await expect(page.getByText("Use 120 characters or fewer.", { exact: true })).toBeVisible();
    expect(await actions(page.request)).toHaveLength(before);
    await expect(frame(page).locator("h1")).toHaveText("About us");
  },
);

test(
  "AC-PREV-23 two autosaves of one run write one revision",
  { tag: "@minijinja" },
  async ({ page }) => {
    await page.clock.install();
    await loginAs(page, "ada");
    await openEditor(page, ABOUT, "About us");
    await openReloadPreview(page);
    const before = await aboutUpdates(page.request);

    await autosave(page, " and more", "About us and more");
    await autosave(page, " again", "About us and more again");

    expect((await aboutUpdates(page.request)) - before).toBe(2);
    const history = await aboutHistory(page);
    await expect(history).toHaveText(["#3 · Updated", "#2 · Published", "#1 · Created"]);
    await expect(
      page.getByRole("list", { name: "Revisions" }).getByRole("listitem").first(),
    ).toContainText("Ada Admin");
  },
);

test(
  "AC-PREV-24 an explicit save ends the autosave run",
  { tag: "@minijinja" },
  async ({ page }) => {
    await page.clock.install();
    await loginAs(page, "ada");
    await openEditor(page, ABOUT, "About us");
    await openReloadPreview(page);
    await autosave(page, " and more", "About us and more");

    const title = await titleAtEnd(page);
    await title.pressSequentially(" now");
    await page.keyboard.press("ControlOrMeta+S");
    await expect(page.getByRole("status").filter({ hasText: "Changes saved" })).toBeVisible();
    await autosave(page, " later", "About us and more now later");

    const history = await aboutHistory(page);
    await expect(history).toHaveText([
      "#5 · Updated",
      "#4 · Updated",
      "#3 · Updated",
      "#2 · Published",
      "#1 · Created",
    ]);
  },
);

test(
  "AC-PREV-25 leaving the edit screen ends the autosave run",
  { tag: "@minijinja" },
  async ({ page }) => {
    await page.clock.install();
    await loginAs(page, "ada");
    await openEditor(page, ABOUT, "About us");
    await openReloadPreview(page);
    await autosave(page, " and more", "About us and more");

    await page
      .getByRole("navigation", { name: "Main" })
      .getByRole("link", { name: "Pages", exact: true })
      .click();
    const about = page.getByRole("tree", { name: "Pages" }).getByRole("treeitem", {
      name: "About us and more",
      exact: true,
    });
    await about.focus();
    await page.keyboard.press("Enter");
    await expect(page.getByRole("heading", { level: 1 })).toHaveText("About us and more");
    await expect(frame(page).locator("h1")).toHaveText("About us and more", { timeout: 5000 });
    await autosave(page, " too", "About us and more too");

    const history = await aboutHistory(page);
    await expect(history).toHaveText([
      "#4 · Updated",
      "#3 · Updated",
      "#2 · Published",
      "#1 · Created",
    ]);
  },
);
