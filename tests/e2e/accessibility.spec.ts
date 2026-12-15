import type { Locator, Page } from "./fixture.ts";
import {
  clearFaults,
  expect,
  expectNoSeriousA11yViolations,
  FIXTURE_IVY_INVITATION_TOKEN,
  FIXTURE_NOW,
  ids,
  loginAs,
  mail,
  setAppClock,
  setFault,
  test,
  updateAs,
} from "./fixture.ts";

const PAGES = "/admin/sites/demo-en/panels/pages";
const NEWS = "/admin/sites/demo-en/panels/news";
const leafUrl = (name: string, site = "demo-en") =>
  `/admin/sites/${site}/leaves/${ids[name] ?? ""}`;

function heading(page: Page): Locator {
  return page.getByRole("heading", { level: 1 });
}

async function open(page: Page, url: string, title: string | RegExp): Promise<void> {
  await page.goto(url);
  await expect(heading(page)).toHaveText(title);
}

/** The scan of UX 7.7, labelled with the state it covers so a failure names it. */
async function scan(page: Page, state: string): Promise<void> {
  await test.step(`axe: ${state}`, async () => {
    await expectNoSeriousA11yViolations(page);
  });
}

function toast(page: Page, text: string): Locator {
  return page.getByRole("region", { name: "Notifications" }).getByText(text, { exact: true });
}

function tree(page: Page, name = "Pages"): Locator {
  return page.getByRole("tree", { name });
}

function treeItem(page: Page, name: string, treeName = "Pages"): Locator {
  return tree(page, treeName).getByRole("treeitem", { name, exact: true });
}

async function openPages(page: Page, url = PAGES, treeName = "Pages"): Promise<void> {
  await page.goto(url);
  await expect(
    tree(page, treeName).locator('[role="treeitem"][aria-level="2"]').first(),
  ).toBeVisible();
}

async function morePublish(page: Page, item: string): Promise<void> {
  await page.getByRole("button", { name: "More publish options" }).click();
  await page.getByRole("menuitem", { name: item }).click();
}

async function moreActions(page: Page, item: string, menu = "More actions"): Promise<void> {
  await page.getByRole("button", { name: menu }).click();
  await page.getByRole("menuitem", { name: item }).click();
}

/** Closes the topmost dialog with Escape and waits until it is gone. */
async function dismiss(dialog: Locator, page: Page): Promise<void> {
  await page.keyboard.press("Escape");
  await expect(dialog).toHaveCount(0);
}

/**
 * Chooses the dark theme in account settings, as a user does, and waits until it is saved: the
 * page shows it at once, and leaving before the save lands would load the next pages light.
 */
async function chooseDark(page: Page): Promise<void> {
  await open(page, "/admin/account", "Account settings");
  await page
    .getByRole("radiogroup", { name: "Theme" })
    .getByRole("radio", { name: "Dark" })
    .check();
  await expect(page.locator("html")).toHaveAttribute("data-theme", "dark");
  await expect(toast(page, "Preferences saved")).toBeVisible();
}

type Theme = "light" | "dark";

/** A scan of rows 4, 6, 12 and 22: the page must render in `theme`, so a light page fails row 22. */
async function scanIn(page: Page, theme: Theme, state: string): Promise<void> {
  await expect(page.locator("html")).toHaveAttribute("data-theme", theme);
  await scan(page, `${theme}: ${state}`);
}

/** A valid 1 × 1 PNG. */
const PNG = Buffer.from(
  "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAAAAAA6fptVAAAACklEQVR4nGNgAAAAAgABc3UBGAAAAABJRU5ErkJggg==",
  "base64",
);

/** Row 4: the News list with a selection, its bulk bar and the bulk publish dialog. */
async function newsBulk(page: Page, theme: Theme): Promise<void> {
  await open(page, NEWS, "News");
  await page.getByRole("checkbox", { name: "Select Release notes 0.1" }).check();
  await page.getByRole("checkbox", { name: "Select Generated article 01" }).check();
  const bar = page.getByRole("toolbar", { name: "Bulk actions" });
  await expect(bar).toBeVisible();
  await scanIn(page, theme, "News list with the bulk bar");
  await bar.getByRole("button", { name: "Publish", exact: true }).click();
  const dialog = page.getByRole("dialog", { name: "Publish 2 items on English?" });
  await expect(dialog.getByRole("listitem").filter({ hasText: "Release notes 0.1" })).toContainText(
    "Category: This field is required.",
  );
  await scanIn(page, theme, "the bulk publish dialog");
}

/** Row 6: Hello Oxleaf on its Content tab and SEO tab, then with the error summary. */
async function helloTabs(page: Page, theme: Theme): Promise<void> {
  await open(page, leafUrl("leaf.helloOxleaf"), "Hello Oxleaf");
  await scanIn(page, theme, "Hello Oxleaf, Content tab");
  await page.getByRole("tab", { name: "SEO" }).click();
  await expect(page.getByLabel("Meta title")).toBeVisible();
  await scanIn(page, theme, "Hello Oxleaf, SEO tab");
  await page.getByLabel("Meta title").fill("a".repeat(61));
  await page.getByRole("tab", { name: "Content" }).click();
  await page.keyboard.press("ControlOrMeta+S");
  await expect(page.getByRole("heading", { level: 2, name: "1 problem to fix" })).toBeVisible();
  await scanIn(page, theme, "Hello Oxleaf with the error summary");
}

/** Row 12: the library as a grid, as a list, and with an upload in progress. */
async function library(page: Page, theme: Theme): Promise<void> {
  await open(page, "/admin/assets", "Assets");
  await expect(page.getByRole("list", { name: "Assets", exact: true })).toBeVisible();
  await scanIn(page, theme, "asset library grid");
  const list = page.getByRole("radiogroup", { name: "View" }).getByRole("radio", { name: "List" });
  await list.click();
  await expect(page.getByRole("main").getByRole("table")).toBeVisible();
  await scanIn(page, theme, "asset library list view");
  await setFault(page.request, { target: "asset.put", delayMs: 8000 });
  const chooser = page.waitForEvent("filechooser");
  await page.getByRole("button", { name: "Upload", exact: true }).click();
  await (await chooser).setFiles([{ name: "a11y.png", mimeType: "image/png", buffer: PNG }]);
  const uploads = page.getByRole("region", { name: "Uploads", exact: true });
  await expect(uploads.getByRole("progressbar", { name: "a11y.png" })).toBeVisible();
  await scanIn(page, theme, "the Uploads panel during an upload");
}

test(
  "AC-A11Y-01 row 1: sign in with the error alert visible",
  { tag: "@a11y" },
  async ({ page }) => {
    await page.goto("/admin/login");
    await page.getByLabel("Email").fill("ada@oxleaf.test");
    await page.getByLabel("Password").fill("wrong-password-1");
    await page.getByLabel("Password").press("Enter");
    await expect(page.getByRole("alert")).toContainText("The email or password is incorrect.");

    await scan(page, "sign in with the error alert");
  },
);

test(
  "AC-A11Y-01 row 2: forgot password and reset password",
  { tag: "@a11y" },
  async ({ page, request }) => {
    await page.goto("/admin/forgot-password");
    await expect(page.getByRole("button", { name: "Send reset link" })).toBeVisible();
    await scan(page, "forgot password");
    await page.getByLabel("Email").fill("eddie@oxleaf.test");
    await page.getByRole("button", { name: "Send reset link" }).click();
    await expect(
      page.getByText(
        "If an account exists for eddie@oxleaf.test, we've sent a link to reset the password.",
      ),
    ).toBeVisible();
    const link = (await mail(request))
      .find((entry) => entry.to === "eddie@oxleaf.test")
      ?.links.find((url) => url.includes("/admin/reset-password/"));
    expect(link, "the mail holds a reset link").toBeDefined();

    await page.goto(link ?? "");
    await expect(page.getByLabel("New password", { exact: true })).toBeVisible();
    await scan(page, "reset password");
  },
);

test(
  "AC-A11Y-01 row 3: the Pages tree with About us expanded and the Move dialog's impact step",
  { tag: "@a11y" },
  async ({ page }) => {
    await loginAs(page, "paula");
    await openPages(page);
    await treeItem(page, "About us").focus();
    await page.keyboard.press("ArrowRight");
    await expect(treeItem(page, "Team")).toBeVisible();
    await scan(page, "Pages tree with About us expanded");

    await page.getByRole("button", { name: "Actions for Team" }).click();
    await page.getByRole("menuitem", { name: "Move…" }).click();
    const dialog = page.getByRole("dialog", { name: "Move Team" });
    await dialog.getByRole("combobox", { name: "New parent" }).fill("Home");
    await page.getByRole("option", { name: /^Home\b/ }).click();
    await dialog.getByRole("button", { name: "Continue" }).click();
    await expect(dialog.getByRole("listitem")).toHaveText(["English: /about/team → /team"]);
    await scan(page, "the Move dialog at the impact step");
  },
);

test(
  "AC-A11Y-01 row 4: the News list with the bulk bar and the bulk publish dialog",
  { tag: "@a11y" },
  async ({ page }) => {
    await loginAs(page, "ada");
    await newsBulk(page, "light");
  },
);

test(
  "AC-A11Y-01 row 5: the Brand B News list in its empty state",
  { tag: "@a11y" },
  async ({ page }) => {
    await loginAs(page, "bob");
    await page.goto("/admin/sites/brand-b-en/panels/news");
    await expect(page.getByRole("heading", { name: "No articles yet" })).toBeVisible();

    await scan(page, "Brand B News, empty state");
  },
);

test(
  "AC-A11Y-01 row 6: Hello Oxleaf on its Content and SEO tabs and with the error summary",
  { tag: "@a11y" },
  async ({ page }) => {
    await loginAs(page, "ada");
    await helloTabs(page, "light");
  },
);

test(
  "AC-A11Y-01 row 7: About us with the Add block popover open and with the preview open",
  { tag: "@a11y" },
  async ({ page }) => {
    await loginAs(page, "ada");
    await open(page, leafUrl("leaf.about"), "About us");
    await page
      .getByRole("group", { name: "Blocks", exact: true })
      .getByRole("button", { name: "Add block", exact: true })
      .first()
      .click();
    const popover = page.getByRole("dialog", { name: "Add block" });
    await expect(popover.getByRole("searchbox", { name: "Filter blocks" })).toBeVisible();
    await scan(page, "About us with the Add block popover");
    await dismiss(popover, page);

    await page.getByRole("button", { name: "Preview", exact: true }).click();
    const frame = page.getByTitle("Preview of About us", { exact: true }).contentFrame();
    await expect(frame.locator("html")).toHaveAttribute("data-oxleaf-preview", "ready", {
      timeout: 5000,
    });
    await scan(page, "About us with the preview open");
  },
);

test(
  "AC-A11Y-01 row 8: the schedule, unpublish, delete-blocked and Move to trash dialogs",
  { tag: "@a11y" },
  async ({ page }) => {
    await page.clock.setFixedTime(FIXTURE_NOW);
    await loginAs(page, "paula");
    await open(page, leafUrl("leaf.contact"), "Contact");
    await morePublish(page, "Schedule…");
    const schedule = page.getByRole("dialog", { name: "Schedule publishing" });
    await expect(schedule.getByLabel("Publish at", { exact: true })).toBeVisible();
    await scan(page, "the schedule dialog");
    await dismiss(schedule, page);

    await moreActions(page, "Delete");
    const blocked = page.getByRole("alertdialog", { name: "Contact can't be deleted" });
    await expect(blocked.getByRole("link").first()).toBeVisible();
    await scan(page, "the delete-blocked dialog");
    await dismiss(blocked, page);

    await open(page, leafUrl("leaf.winterSale"), "Winter sale");
    await morePublish(page, "Unpublish");
    const unpublish = page.getByRole("alertdialog", { name: "Unpublish Winter sale on English?" });
    await expect(unpublish).toBeVisible();
    await scan(page, "the unpublish dialog");
    await dismiss(unpublish, page);

    await open(page, leafUrl("leaf.services"), "Services");
    await moreActions(page, "Delete");
    const trash = page.getByRole("alertdialog", { name: "Move Services to the trash?" });
    await expect(trash.getByRole("button", { name: "Cancel" })).toBeFocused();
    await scan(page, "the Move to trash dialog");
  },
);

test("AC-A11Y-01 row 9: the revisions of Services", { tag: "@a11y" }, async ({ page }) => {
  await loginAs(page, "ada");
  await page.goto(`${leafUrl("leaf.services")}/revisions`);
  await expect(page.getByRole("list", { name: "Revisions" }).getByRole("listitem")).toHaveCount(3);

  await scan(page, "History of Services");
});

test(
  "AC-A11Y-01 row 10: Team on Nederlands and the result view of Copy from site",
  { tag: "@a11y" },
  async ({ page }) => {
    await loginAs(page, "ada");
    await open(page, leafUrl("leaf.team", "demo-nl"), "Team");
    await expect(page.getByRole("button", { name: "Enable on Nederlands" })).toBeVisible();
    await scan(page, "Team on Nederlands, disabled");

    await open(page, leafUrl("leaf.about", "demo-nl"), "Over ons");
    await moreActions(page, "Copy from site…");
    const dialog = page.getByRole("dialog", { name: "Copy content from another site" });
    await dialog.getByRole("button", { name: "Copy", exact: true }).click();
    await expect(
      dialog.getByText("Copied 0 fields and added 0 blocks from English. Nothing is published."),
    ).toBeVisible();
    await scan(page, "the Copy from site dialog's result view");
  },
);

test("AC-A11Y-01 row 11: the conflict dialog", { tag: "@a11y" }, async ({ page, request }) => {
  await loginAs(page, "paula");
  await open(page, leafUrl("leaf.services"), "Services");
  await page.getByRole("textbox", { name: "Title" }).fill("Services by Paula");
  await updateAs(request, "eddie", ids["leaf.services"] ?? "", "demo-en", (fields) => ({
    ...fields,
    title: "Services 2",
  }));

  await page.getByRole("button", { name: "Save", exact: true }).click();
  const dialog = page.getByRole("alertdialog", {
    name: "This item changed while you were editing",
  });
  await expect(dialog).toBeVisible();
  await scan(page, "the conflict dialog");
});

test(
  "AC-A11Y-01 row 12: the asset library grid, list view and Uploads panel",
  { tag: "@a11y" },
  async ({ page }) => {
    await loginAs(page, "ada");
    await library(page, "light");
  },
);

test(
  "AC-A11Y-01 row 13: the asset detail of hero-mountains",
  { tag: "@a11y" },
  async ({ page }) => {
    await loginAs(page, "ada");
    await open(page, `/admin/assets/${ids["asset.heroMountains"] ?? ""}`, "hero-mountains.jpg");

    await scan(page, "asset detail of hero-mountains");
  },
);

test(
  "AC-A11Y-01 row 14: the asset picker and the relation picker with its create slide-over",
  { tag: "@a11y" },
  async ({ page }) => {
    await loginAs(page, "ada");
    await open(page, leafUrl("leaf.helloOxleaf"), "Hello Oxleaf");
    await page
      .getByRole("group", { name: "Hero image", exact: true })
      .getByRole("button", { name: "Replace" })
      .click();
    const picker = page.getByRole("dialog", { name: "Choose hero image" });
    await expect(picker.getByRole("option", { name: "office.png" })).toBeVisible();
    await scan(page, "the asset picker");
    await dismiss(picker, page);

    await page
      .getByRole("group", { name: "Category", exact: true })
      .getByRole("button", { name: "Change" })
      .click();
    await page.getByRole("button", { name: "Create new category" }).click();
    const slideOver = page.getByRole("dialog", { name: "Add category" });
    await expect(slideOver.getByRole("textbox", { name: "Title" })).toBeVisible();
    await scan(page, "the relation picker with its create slide-over");
  },
);

test("AC-A11Y-01 row 15: the command palette with results", { tag: "@a11y" }, async ({ page }) => {
  await loginAs(page, "ada");
  await open(page, NEWS, "News");
  await page.keyboard.press("ControlOrMeta+K");
  const palette = page.getByRole("dialog", { name: "Search", exact: true });
  await expect(palette).toBeVisible();
  await page
    .getByRole("combobox", { name: "Search content, assets and actions", exact: true })
    .fill("hello");
  await expect(palette.getByRole("option").first()).toContainText("Hello Oxleaf");

  await scan(page, "the command palette with results");
});

test(
  "AC-A11Y-01 row 16: users, the invite form with errors, a user, roles and a role",
  { tag: "@a11y" },
  async ({ page }) => {
    await loginAs(page, "ada");
    await open(page, "/admin/users", "Users");
    await expect(page.getByRole("main").getByRole("table")).toBeVisible();
    await scan(page, "the Users list");

    await page.getByRole("button", { name: "Invite user" }).click();
    await expect(heading(page)).toHaveText("Invite user");
    await page.getByRole("textbox", { name: "Name" }).fill("Paula Again");
    await page.getByRole("textbox", { name: "Email" }).fill("paula@oxleaf.test");
    const assignments = page.getByRole("main").getByRole("group", { name: "Role assignments" });
    await assignments.getByRole("button", { name: "Add role assignment" }).click();
    await assignments
      .getByRole("combobox", { name: "Role" })
      .last()
      .selectOption({ label: "Editor" });
    await assignments
      .getByRole("combobox", { name: "Scope" })
      .last()
      .selectOption({ label: "All sites in Oxleaf Demo" });
    await page.getByRole("button", { name: "Send invitation" }).click();
    await expect(page.getByText("A user with this email already exists.")).toBeVisible();
    await scan(page, "the invite form with errors");

    await open(page, `/admin/users/${ids["user.eddie"] ?? ""}`, "Eddie Editor");
    await scan(page, "the detail of Eddie Editor");

    await open(page, "/admin/roles", "Roles");
    await scan(page, "the roles");

    await open(page, "/admin/roles/editor", "Editor");
    await expect(page.getByRole("table", { name: "Leaf actions" })).toBeVisible();
    await scan(page, "the detail of the role Editor");
  },
);

test(
  "AC-A11Y-01 row 17: agent tokens with the create dialog, the show-once view and the expiry badge",
  { tag: "@a11y" },
  async ({ page, request }) => {
    await page.clock.setFixedTime(FIXTURE_NOW);
    await loginAs(page, "eddie");
    await open(page, "/admin/account/tokens", "Agent tokens");
    await page.getByRole("button", { name: "Create token" }).click();
    const dialog = page.getByRole("dialog", { name: "Create token" });
    await expect(dialog.getByRole("textbox", { name: "Name" })).toBeVisible();
    await scan(page, "the create token dialog");
    await dialog.getByRole("textbox", { name: "Name" }).fill("Translator bot");
    await dialog.getByRole("checkbox", { name: "Edit on Nederlands" }).check();
    await dialog.getByRole("button", { name: "Create", exact: true }).click();
    await expect(dialog.getByRole("textbox", { name: "Token" })).toHaveValue(/^oxl_/);
    await scan(page, "the show-once view");

    const now = "2026-12-20T12:00:00Z";
    await setAppClock(request, now);
    await page.clock.setFixedTime(now);
    await loginAs(page, "paula");
    await open(page, "/admin/account/tokens", "Agent tokens");
    await expect(page.getByText("Expires in 6 days", { exact: true })).toBeVisible();
    await scan(page, "the token row with the Expires in 6 days badge");
  },
);

test(
  "AC-A11Y-01 row 18: the audit log with the details slide-over",
  { tag: "@a11y" },
  async ({ page }) => {
    await loginAs(page, "ada");
    await open(page, "/admin/audit", "Audit log");
    await page
      .getByRole("main")
      .getByRole("table")
      .getByRole("row")
      .filter({ hasText: "Eddie Editor" })
      .filter({ hasText: "Services" })
      .filter({ hasText: "Updated" })
      .getByRole("button", { name: /^Details/ })
      .click();
    const panel = page.getByRole("dialog", { name: "Audit entry" });
    await expect(panel.getByRole("link", { name: "Compare with previous revision" })).toBeVisible();

    await scan(page, "the audit log with the details slide-over");
  },
);

test("AC-A11Y-01 row 19: account settings", { tag: "@a11y" }, async ({ page }) => {
  await loginAs(page, "ada");
  await open(page, "/admin/account", "Account settings");

  await scan(page, "account settings");
});

test(
  "AC-A11Y-01 row 20: redirects with the new redirect dialog",
  { tag: "@a11y" },
  async ({ page }) => {
    await loginAs(page, "ada");
    await open(page, "/admin/sites/demo-en/redirects", "Redirects");
    await scan(page, "redirects");
    await page.getByRole("button", { name: "New redirect" }).click();
    const dialog = page.getByRole("dialog", { name: "New redirect" });
    await expect(dialog.getByRole("textbox", { name: "From" })).toBeVisible();

    await scan(page, "the new redirect dialog");
  },
);

test(
  "AC-A11Y-01 row 21: the permission-denied and not-found screens",
  { tag: "@a11y" },
  async ({ page }) => {
    await loginAs(page, "eddie");
    await open(page, "/admin/audit", "You don't have access to this page");
    await scan(page, "the permission-denied screen");

    await open(page, "/admin/does-not-exist", "Page not found");
    await scan(page, "the not-found screen");
  },
);

test(
  "AC-A11Y-01 row 22: rows 4, 6 and 12 in the dark theme",
  { tag: "@a11y" },
  async ({ page }) => {
    test.setTimeout(60_000);
    await loginAs(page, "ada");
    await chooseDark(page);

    await newsBulk(page, "dark");
    await helloTabs(page, "dark");
    await library(page, "dark");
  },
);

test("AC-A11Y-01 row 23: rows 4 and 6 as tess in Dutch", { tag: "@a11y" }, async ({ page }) => {
  await loginAs(page, "tess");
  await open(page, "/admin/sites/demo-nl/panels/news", "Nieuws");
  await page.getByRole("checkbox", { name: "Hallo Oxleaf selecteren" }).check();
  await expect(page.getByRole("toolbar", { name: "Bulkacties" })).toBeVisible();
  await scan(page, "Nieuws with the bulk bar, as tess");

  await open(page, leafUrl("leaf.helloOxleaf", "demo-nl"), "Hallo Oxleaf");
  const tabs = page.getByRole("tablist").getByRole("tab");
  await scan(page, "Hallo Oxleaf, Content tab, as tess");
  await tabs.nth(1).click();
  await expect(page.getByLabel("Meta title")).toBeVisible();
  await scan(page, "Hallo Oxleaf, SEO tab, as tess");
  await page.getByLabel("Meta title").fill("a".repeat(61));
  await tabs.nth(0).click();
  await page.keyboard.press("ControlOrMeta+S");
  await expect(
    page.getByRole("heading", { level: 2, name: "1 probleem op te lossen" }),
  ).toBeVisible();
  await scan(page, "Hallo Oxleaf with the error summary, as tess");
});

test(
  "AC-A11Y-01 row 24: the Main menu and Settings edit screens",
  { tag: "@a11y" },
  async ({ page }) => {
    await loginAs(page, "ada");
    await open(page, leafUrl("leaf.mainMenu"), "Main menu");
    await scan(page, "Main menu edit");

    await open(page, leafUrl("leaf.settings"), "Settings");
    await scan(page, "Settings edit");
  },
);

test("AC-A11Y-01 row 25: Add article with the slug filled", { tag: "@a11y" }, async ({ page }) => {
  await loginAs(page, "ada");
  await page.goto(`${NEWS}`);
  await expect(heading(page)).toHaveText("News");
  await page.getByRole("button", { name: "Add article" }).click();
  await expect(heading(page)).toHaveText("Add article");
  await page.getByLabel("Title").fill("My first post");
  await expect(page.getByLabel("Slug")).toHaveValue("my-first-post");

  await scan(page, "Add article with the slug filled");
});

test(
  "AC-A11Y-01 row 26: accept invitation and the expired invitation",
  { tag: "@a11y" },
  async ({ page, request }) => {
    await page.goto(`/admin/invitation/#${FIXTURE_IVY_INVITATION_TOKEN}`);
    await expect(page.getByText("Set a password for ivy@oxleaf.test.")).toBeVisible();
    await scan(page, "accept invitation");

    await setAppClock(request, "2026-12-08T00:00:00Z");
    await page.goto("/admin/login");
    await page.goto(`/admin/invitation/#${FIXTURE_IVY_INVITATION_TOKEN}`);
    await expect(
      page.getByText("This invitation has expired. Ask an administrator to send a new one."),
    ).toBeVisible();
    await scan(page, "the expired invitation");
  },
);

test(
  "AC-A11Y-01 row 27: the site switcher menu and the Keyboard shortcuts dialog",
  { tag: "@a11y" },
  async ({ page }) => {
    await loginAs(page, "ada");
    await open(page, PAGES, "Pages");
    await page.getByRole("button", { name: /^Switch site, current:/ }).click();
    await expect(page.getByRole("menuitemradio", { name: /^English/ })).toBeVisible();
    await scan(page, "the site switcher menu");
    await page.keyboard.press("Escape");
    await expect(page.getByRole("menuitemradio")).toHaveCount(0);

    await page.getByRole("button", { name: "User menu, Ada Admin" }).click();
    await page.getByRole("menuitem", { name: "Keyboard shortcuts" }).click();
    await expect(
      page.getByRole("dialog", { name: "Keyboard shortcuts", exact: true }),
    ).toBeVisible();
    await scan(page, "the Keyboard shortcuts dialog");
  },
);

test(
  "AC-A11Y-01 row 28: the guard dialog, the session expired dialog and the local-backup banner",
  { tag: "@a11y" },
  async ({ page }) => {
    await page.clock.install({ time: FIXTURE_NOW });
    await loginAs(page, "ada");
    const hello = leafUrl("leaf.helloOxleaf");
    await open(page, hello, "Hello Oxleaf");
    await page.getByRole("textbox", { name: "Title" }).fill("Backup test");
    await page.clock.runFor(2500);
    await page
      .getByRole("navigation", { name: "Main" })
      .getByRole("link", { name: "Pages", exact: true })
      .click();
    const guard = page.getByRole("alertdialog", { name: "Leave without saving?" });
    await expect(guard.getByRole("button", { name: "Stay" })).toBeFocused();
    await scan(page, "the Leave without saving? dialog");
    await guard.getByRole("button", { name: "Stay" }).click();
    await expect(guard).toHaveCount(0);

    page.on("dialog", (dialog) => {
      void dialog.accept();
    });
    await page.reload();
    await expect(heading(page)).toHaveText("Hello Oxleaf");
    await expect(
      page.getByText("You have unsaved changes from 13:00 on this device."),
    ).toBeVisible();
    await scan(page, "the local-backup banner");

    await page.getByRole("textbox", { name: "Title" }).fill("Hello Oxleaf, after a new sign-in");
    await page.context().clearCookies();
    await page.getByRole("button", { name: "Save", exact: true }).click();
    const expired = page.getByRole("dialog", { name: "Your session has expired" });
    await expect(expired.getByLabel("Password")).toBeVisible();
    await scan(page, "the Your session has expired dialog");
  },
);

test(
  "AC-A11Y-01 row 29: the empty folder archive and the filtered-empty audit log",
  { tag: "@a11y" },
  async ({ page }) => {
    await loginAs(page, "ada");
    await open(page, "/admin/assets?folder=archive", "Assets");
    await expect(page.getByRole("main").getByText(/^This folder is empty/)).toBeVisible();
    await scan(page, "the asset library in the empty folder archive");

    await open(page, "/admin/audit", "Audit log");
    await page.getByRole("combobox", { name: "Action" }).click();
    await page.getByRole("option", { name: "Emptied trash", exact: true }).click();
    await expect(page.getByText("No entries match these filters.", { exact: true })).toBeVisible();
    await scan(page, "the filtered-empty audit log");
  },
);

test(
  "AC-A11Y-01 row 30: the empty agent tokens of eddie and the empty Brand B Pages tree",
  { tag: "@a11y" },
  async ({ page }) => {
    await loginAs(page, "eddie");
    await open(page, "/admin/account/tokens", "Agent tokens");
    await expect(page.getByRole("main").getByRole("table")).toHaveCount(0);
    await scan(page, "agent tokens empty state as eddie");

    await loginAs(page, "bob");
    await openPages(page, "/admin/sites/brand-b-en/panels/pages");
    for (const title of ["About Brand B", "News"]) {
      await page.getByRole("button", { name: `Actions for ${title}` }).click();
      await page.getByRole("menuitem", { name: "Delete" }).click();
      await page.getByRole("alertdialog").getByRole("button", { name: "Move to trash" }).click();
      await expect(treeItem(page, title)).toHaveCount(0);
    }
    await expect(page.getByRole("main").getByText("No pages yet")).toBeVisible();
    await scan(page, "the empty Brand B Pages tree");
  },
);

test(
  "AC-A11Y-01 row 31: the inline load error and the preview that didn't respond",
  { tag: "@a11y" },
  async ({ page, request }) => {
    await loginAs(page, "ada");
    await open(page, NEWS, "News");
    await setFault(request, { target: "leaf.load", status: 500 });
    await page.getByRole("main").getByRole("link", { name: "Hello Oxleaf", exact: true }).click();
    await expect(page.getByRole("main").getByRole("alert")).toContainText(
      "Couldn't load this page.",
    );
    await scan(page, "the inline load error");
    await clearFaults(request);

    await page.clock.install();
    await setFault(request, { target: "preview.handshake", status: 500 });
    await open(page, leafUrl("leaf.about"), "About us");
    await page.getByRole("button", { name: "Preview", exact: true }).click();
    await expect(page.getByTitle(/^Preview of /)).toHaveAttribute("src", /[?&]token=/);
    await page.clock.runFor(10000);
    const pane = page.getByRole("region", { name: "Preview", exact: true });
    await expect(pane.getByText("The preview didn't respond.", { exact: true })).toBeVisible();
    await scan(page, "the preview that didn't respond");
  },
);

test(
  "AC-A11Y-01 row 32: the Move to trash confirmation with its child checkbox and the Enable dialog",
  { tag: "@a11y" },
  async ({ page }) => {
    await loginAs(page, "ada");
    await openPages(page);
    await page.getByRole("button", { name: "Actions for Long page" }).click();
    await page.getByRole("menuitem", { name: "Add child…" }).click();
    await page
      .getByRole("menu")
      .filter({ has: page.getByRole("menuitem", { name: "Article" }) })
      .getByRole("menuitem", { name: "Page", exact: true })
      .click();
    await page.getByRole("textbox", { name: "Title" }).fill("Child");
    await page.getByRole("button", { name: "Save", exact: true }).click();
    await expect(heading(page)).toHaveText("Child");
    await open(page, leafUrl("leaf.longPage"), "Long page");
    await moreActions(page, "Delete");
    const confirm = page.getByRole("alertdialog", { name: "Move Long page to the trash?" });
    await expect(
      confirm.getByRole("checkbox", {
        name: "I understand that 1 child item is moved to the trash too.",
      }),
    ).toBeVisible();
    await scan(page, "the Move to trash confirmation with the child-items checkbox");
    await dismiss(confirm, page);

    await open(page, leafUrl("leaf.team", "demo-nl"), "Team");
    await page.getByRole("button", { name: "Enable on Nederlands" }).click();
    const enable = page.getByRole("dialog", { name: "Enable Team on Nederlands" });
    await expect(enable.getByRole("radio", { name: "A copy of English" })).toBeChecked();
    await scan(page, "the Enable dialog on Team");
  },
);

test(
  "AC-A11Y-01 row 33: the history of About us on Nederlands as tess",
  { tag: "@a11y" },
  async ({ page }) => {
    await loginAs(page, "tess");
    await page.goto(`${leafUrl("leaf.about", "demo-nl")}/revisions`);
    await expect(heading(page)).toHaveText(/Over ons/);
    await expect(page.getByRole("list").getByRole("listitem").first()).toBeVisible();

    await scan(page, "the history of Over ons as tess");
  },
);

test(
  "AC-A11Y-01 row 34: the trash, its Empty dialog, the empty trash and a disabled Restore",
  { tag: "@a11y" },
  async ({ page }) => {
    test.setTimeout(60_000);
    await loginAs(page, "ada");
    await open(page, "/admin/trash", "Trash");
    await expect(page.getByRole("button", { name: "Restore Old promo" })).toBeVisible();
    await scan(page, "the trash with the two fixture items");

    await page.getByRole("button", { name: "Empty trash" }).click();
    const dialog = page.getByRole("alertdialog", { name: "Empty the trash?" });
    await expect(dialog.getByRole("button", { name: "Cancel" })).toBeFocused();
    await scan(page, "the Empty the trash? dialog");
    await dialog.getByRole("button", { name: "Empty trash" }).click();
    await expect(toast(page, "Trash emptied")).toBeVisible();
    await expect(
      page
        .getByRole("main")
        .getByRole("paragraph")
        .filter({ hasText: /^The trash is empty\.$/ }),
    ).toBeVisible();
    await scan(page, "the empty trash");

    await openPages(page);
    await page.getByRole("button", { name: "Actions for Long page" }).click();
    await page.getByRole("menuitem", { name: "Add child…" }).click();
    await page
      .getByRole("menu")
      .filter({ has: page.getByRole("menuitem", { name: "Article" }) })
      .getByRole("menuitem", { name: "Page", exact: true })
      .click();
    await page.getByRole("textbox", { name: "Title" }).fill("Child");
    await page.getByRole("button", { name: "Save", exact: true }).click();
    await expect(heading(page)).toHaveText("Child");
    await moreActions(page, "Delete");
    await page
      .getByRole("alertdialog", { name: "Move Child to the trash?" })
      .getByRole("button", { name: "Move to trash" })
      .click();
    await expect(toast(page, "Child moved to the trash")).toBeVisible();
    await open(page, leafUrl("leaf.longPage"), "Long page");
    await moreActions(page, "Delete");
    await page
      .getByRole("alertdialog", { name: "Move Long page to the trash?" })
      .getByRole("button", { name: "Move to trash" })
      .click();
    await expect(toast(page, "Long page moved to the trash")).toBeVisible();
    await open(page, "/admin/trash", "Trash");
    await expect(page.getByRole("button", { name: "Restore Child" })).toBeDisabled();
    await scan(page, "the trash with a disabled Restore");
  },
);

test(
  "AC-A11Y-01 row 35: Old promo after its restore, with the Missing item card and the error summary",
  { tag: "@a11y" },
  async ({ page }) => {
    await loginAs(page, "ada");
    await open(page, "/admin/trash", "Trash");
    await page.getByRole("button", { name: "Restore Old promo" }).click();
    await expect(toast(page, "Old promo restored")).toBeVisible();
    await open(page, leafUrl("leaf.oldPromo"), "Old promo");
    await expect(
      page.getByRole("group", { name: "Hero image" }).getByText("Missing item"),
    ).toBeVisible();
    await page.getByRole("textbox", { name: "Summary" }).fill("Back again.");
    await page.keyboard.press("ControlOrMeta+s");
    await expect(toast(page, "Changes saved")).toBeVisible();
    await page.getByRole("button", { name: "Publish", exact: true }).click();
    await expect(
      page.getByRole("heading", { level: 2, name: "Fix 1 problem before publishing" }),
    ).toBeVisible();

    await scan(page, "Old promo with the Missing item card and the error summary");
  },
);

test("AC-A11Y-02 Escape returns focus to the control that opened the menu or the dialog", async ({
  page,
}) => {
  await loginAs(page, "ada");
  await open(page, leafUrl("leaf.about"), "About us");
  const heroActions = page
    .getByRole("group", { name: /^Hero:/ })
    .getByRole("button", { name: "Actions for Hero" });

  await heroActions.click();
  await expect(page.getByRole("menu")).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(page.getByRole("menu")).toHaveCount(0);
  await expect(heroActions).toBeFocused();

  const more = page.getByRole("button", { name: "More publish options" });
  await more.click();
  await page.getByRole("menuitem", { name: "Schedule…" }).click();
  const dialog = page.getByRole("dialog", { name: "Schedule publishing" });
  await expect(dialog).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(dialog).toHaveCount(0);
  await expect(more).toBeFocused();
});

test("AC-A11Y-03 every visible control of About us is at least 24 by 24 pixels", async ({
  page,
}) => {
  await loginAs(page, "ada");
  await open(page, leafUrl("leaf.about"), "About us");
  await expect(page.getByRole("group", { name: /^Hero:/ })).toBeVisible();

  const small = await page.evaluate(() => {
    const selector = 'button, a, input, select, [role="switch"]';
    /** Clipped away with the visually hidden pattern: no pointer can reach it. */
    const clipped = (style: CSSStyleDeclaration) =>
      style.clip === "rect(0px, 0px, 0px, 0px)" || style.clipPath === "inset(50%)";
    const found: string[] = [];
    for (const element of Array.from(document.querySelectorAll<HTMLElement>(selector))) {
      // Inline links in text are exempt (WCAG 2.5.8).
      if (element.tagName === "A" && element.closest("p") !== null) continue;
      const style = getComputedStyle(element);
      if (style.display === "none" || style.visibility === "hidden") continue;
      let target: Element = element;
      if (clipped(style)) {
        // A control hidden this way is not visible: the skip link until it takes focus, the
        // native input behind a custom checkbox or radio. Such an input's pointer target is its
        // label, which is measured instead.
        if (element.tagName !== "INPUT" || element.closest('[aria-hidden="true"]') !== null) {
          continue;
        }
        const label =
          element.closest("label") ??
          (element.id === ""
            ? null
            : document.querySelector(`label[for="${CSS.escape(element.id)}"]`));
        if (label === null) continue;
        target = label;
      }
      const box = target.getBoundingClientRect();
      if (box.width === 0 && box.height === 0) continue;
      if (box.width < 24 || box.height < 24) {
        const name =
          element.getAttribute("aria-label") ??
          target.textContent?.trim() ??
          element.getAttribute("name") ??
          "";
        found.push(
          `${element.tagName.toLowerCase()} "${name.slice(0, 40)}" ${String(Math.round(box.width))}×${String(Math.round(box.height))}`,
        );
      }
    }
    return found;
  });

  expect(small).toEqual([]);
});

test("AC-A11Y-04 every element that takes focus on the News panel shows a focus indicator", async ({
  page,
}) => {
  await loginAs(page, "ada");
  await open(page, NEWS, "News");
  await expect(page.getByRole("main").getByRole("table").getByRole("row")).toHaveCount(21);

  const seen = new Set<string>();
  const missing: string[] = [];
  for (let step = 0; step < 200; step += 1) {
    await page.keyboard.press("Tab");
    const focused = await page.evaluate(() => {
      const element = document.activeElement;
      if (element === null || element === document.body) return null;
      const style = getComputedStyle(element);
      const path: string[] = [];
      for (let node: Element | null = element; node !== null; node = node.parentElement) {
        path.unshift(
          `${node.tagName}:${String(Array.from(node.parentElement?.children ?? []).indexOf(node))}`,
        );
      }
      return {
        key: path.join(">"),
        label: element.getAttribute("aria-label") ?? element.textContent?.trim().slice(0, 40) ?? "",
        outline: style.outlineStyle,
        shadow: style.boxShadow,
      };
    });
    if (focused === null) continue;
    if (seen.has(focused.key)) break;
    seen.add(focused.key);
    if (focused.outline === "none" && focused.shadow === "none") {
      missing.push(focused.label);
    }
  }

  expect(seen.size).toBeGreaterThan(20);
  expect(missing).toEqual([]);
});

test("AC-A11Y-05 under reduced motion the schedule dialog has no transition or animation", async ({
  page,
}) => {
  await page.emulateMedia({ reducedMotion: "reduce" });
  await loginAs(page, "ada");
  await open(page, leafUrl("leaf.about"), "About us");

  await morePublish(page, "Schedule…");
  const dialog = page.getByRole("dialog", { name: "Schedule publishing" });
  await expect(dialog).toBeVisible();

  const durations = await dialog.evaluate((element) => {
    const style = getComputedStyle(element);
    return { transition: style.transitionDuration, animation: style.animationDuration };
  });
  for (const value of durations.transition.split(",")) expect(value.trim()).toBe("0s");
  for (const value of durations.animation.split(",")) expect(value.trim()).toBe("0s");
});

test("AC-A11Y-06 About us with the preview open has the landmarks of the admin", async ({
  page,
}) => {
  await loginAs(page, "ada");
  await open(page, `${leafUrl("leaf.about")}?preview=1`, "About us");
  await expect(page.getByRole("region", { name: "Preview", exact: true })).toBeVisible();

  await expect(page.getByRole("main")).toHaveCount(1);
  await expect(page.getByRole("navigation", { name: "Main", exact: true })).toHaveCount(1);
  await expect(page.getByRole("navigation", { name: "Breadcrumbs", exact: true })).toHaveCount(1);
  await expect(page.getByRole("region", { name: "Preview", exact: true })).toHaveCount(1);
  await expect(page.getByRole("region", { name: "Notifications", exact: true })).toHaveCount(1);
});
