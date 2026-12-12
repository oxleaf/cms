import type { APIRequestContext, Locator, Page } from "./fixture.ts";
import { clearFaults, expect, ids, loginAs, setFault, test } from "./fixture.ts";

test("AC-ERR-02 a slow screen load shows a busy skeleton, then the screen", async ({
  page,
  request,
}) => {
  await loginAs(page, "ada");
  await page.goto("/admin/sites/demo-en/panels/pages");
  await expect(page.getByRole("heading", { level: 1, name: "Pages" })).toBeVisible();
  await setFault(request, { target: "panel.load", delayMs: 1000 });

  await page.getByRole("navigation", { name: "Main" }).getByRole("link", { name: "News" }).click();

  await expect(page.getByRole("main").locator('[aria-busy="true"]').first()).toBeAttached({
    timeout: 700,
  });
  const rows = page.getByRole("table").getByRole("rowgroup").nth(1).getByRole("row");
  await expect(rows).toHaveCount(20, { timeout: 3000 });
  await expect(page.locator('[aria-busy="true"]')).toHaveCount(0);
});

const PAGES = "/admin/sites/demo-en/panels/pages";
const NEWS = "/admin/sites/demo-en/panels/news";
const SERVICES = `/admin/sites/demo-en/leaves/${ids["leaf.services"] ?? ""}`;

function sidebarLink(page: Page, name: string): Locator {
  return page.getByRole("navigation", { name: "Main" }).getByRole("link", { name, exact: true });
}

function bodyRows(page: Page): Locator {
  return page.getByRole("main").getByRole("table").getByRole("rowgroup").nth(1).getByRole("row");
}

/** One row of the error and loading state coverage table. */
interface ErrorRow {
  row: number;
  start: { url: string; heading: string };
  target: string;
  navigate: (page: Page) => Promise<void>;
  ready: (page: Page) => Promise<void>;
}

const ROWS: readonly ErrorRow[] = [
  {
    row: 1,
    start: { url: PAGES, heading: "Pages" },
    target: "panel.load",
    navigate: (page) => sidebarLink(page, "News").click(),
    ready: (page) => expect(bodyRows(page)).toHaveCount(20),
  },
  {
    row: 2,
    start: { url: NEWS, heading: "News" },
    target: "panel.load",
    navigate: (page) => sidebarLink(page, "Pages").click(),
    ready: (page) => expect(page.getByRole("treeitem", { name: /^Home/ })).toBeVisible(),
  },
  {
    row: 3,
    start: { url: NEWS, heading: "News" },
    target: "leaf.load",
    navigate: (page) =>
      page.getByRole("main").getByRole("link", { name: "Hello Oxleaf", exact: true }).click(),
    ready: (page) => expect(page.getByRole("heading", { level: 1 })).toHaveText("Hello Oxleaf"),
  },
  {
    row: 4,
    start: { url: SERVICES, heading: "Services" },
    target: "revisions.load",
    navigate: async (page) => {
      await page.getByRole("button", { name: "More actions" }).click();
      await page.getByRole("menuitem", { name: "History" }).click();
    },
    ready: (page) =>
      expect(page.getByRole("list", { name: "Revisions" }).getByRole("listitem")).toHaveCount(3),
  },
  {
    row: 5,
    start: { url: PAGES, heading: "Pages" },
    target: "assets.load",
    navigate: (page) => sidebarLink(page, "Assets").click(),
    ready: (page) =>
      expect(
        page.getByRole("list", { name: "Assets", exact: true }).getByRole("listitem"),
      ).toHaveCount(5),
  },
  {
    row: 6,
    start: { url: "/admin/assets", heading: "Assets" },
    target: "asset.load",
    navigate: (page) =>
      page
        .getByRole("list", { name: "Assets", exact: true })
        .getByRole("link", { name: "hero-mountains.jpg", exact: true })
        .click(),
    ready: (page) =>
      expect(page.getByRole("heading", { level: 1 })).toHaveText("hero-mountains.jpg"),
  },
  {
    row: 7,
    start: { url: PAGES, heading: "Pages" },
    target: "users.load",
    navigate: (page) => sidebarLink(page, "Users").click(),
    ready: (page) => expect(bodyRows(page)).toHaveCount(8),
  },
  {
    row: 8,
    start: { url: PAGES, heading: "Pages" },
    target: "audit.load",
    navigate: (page) => sidebarLink(page, "Audit log").click(),
    ready: (page) => expect(bodyRows(page)).toHaveCount(10),
  },
  {
    row: 9,
    start: { url: PAGES, heading: "Pages" },
    target: "redirects.load",
    navigate: (page) => sidebarLink(page, "Redirects").click(),
    ready: (page) => expect(bodyRows(page)).toHaveCount(2),
  },
  {
    row: 10,
    start: { url: PAGES, heading: "Pages" },
    target: "tokens.load",
    navigate: async (page) => {
      await page.getByRole("button", { name: "User menu, Ada Admin" }).click();
      await page.getByRole("menuitem", { name: "Agent tokens" }).click();
    },
    ready: (page) =>
      expect(page.getByText("You have no agent tokens yet.", { exact: true })).toBeVisible(),
  },
  {
    row: 11,
    start: { url: PAGES, heading: "Pages" },
    target: "trash.load",
    navigate: (page) => sidebarLink(page, "Trash").click(),
    ready: (page) => expect(bodyRows(page)).toHaveCount(2),
  },
];

/** Runs one row: the fault on the start screen, the navigation, then the recovery. */
async function checkRow(page: Page, request: APIRequestContext, number: number): Promise<void> {
  const row = ROWS.find((candidate) => candidate.row === number);
  if (row === undefined) throw new Error(`There is no row ${String(number)}.`);
  await loginAs(page, "ada");
  await page.goto(row.start.url);
  await expect(page.getByRole("heading", { level: 1 })).toHaveText(row.start.heading);
  await setFault(request, { target: row.target, status: 500 });

  await row.navigate(page);

  const alert = page.getByRole("main").getByRole("alert");
  await expect(alert).toContainText("Couldn't load this page.");
  const again = page.getByRole("main").getByRole("button", { name: "Try again" });
  await expect(again).toBeVisible();

  await clearFaults(request);
  // A full page load would start a fresh window without this marker.
  await page.evaluate(() => {
    (window as unknown as Record<string, unknown>)["oxleafNoReload"] = true;
  });
  await again.click();

  await row.ready(page);
  await expect(page.getByRole("main").getByRole("alert")).toHaveCount(0);
  expect(
    await page.evaluate(() => (window as unknown as Record<string, unknown>)["oxleafNoReload"]),
  ).toBe(true);
}

test("AC-ERR-01 row 1: a failed panel load of News recovers with Try again", async ({
  page,
  request,
}) => {
  await checkRow(page, request, 1);
});

test("AC-ERR-01 row 2: a failed panel load of Pages recovers with Try again", async ({
  page,
  request,
}) => {
  await checkRow(page, request, 2);
});

test("AC-ERR-01 row 3: a failed leaf load recovers with Try again", async ({ page, request }) => {
  await checkRow(page, request, 3);
});

test("AC-ERR-01 row 4: a failed revisions load recovers with Try again", async ({
  page,
  request,
}) => {
  await checkRow(page, request, 4);
});

test("AC-ERR-01 row 5: a failed asset library load recovers with Try again", async ({
  page,
  request,
}) => {
  await checkRow(page, request, 5);
});

test("AC-ERR-01 row 6: a failed asset detail load recovers with Try again", async ({
  page,
  request,
}) => {
  await checkRow(page, request, 6);
});

test("AC-ERR-01 row 7: a failed users load recovers with Try again", async ({ page, request }) => {
  await checkRow(page, request, 7);
});

test("AC-ERR-01 row 8: a failed audit log load recovers with Try again", async ({
  page,
  request,
}) => {
  await checkRow(page, request, 8);
});

test("AC-ERR-01 row 9: a failed redirects load recovers with Try again", async ({
  page,
  request,
}) => {
  await checkRow(page, request, 9);
});

test("AC-ERR-01 row 10: a failed agent tokens load recovers with Try again", async ({
  page,
  request,
}) => {
  await checkRow(page, request, 10);
});

test("AC-ERR-01 row 11: a failed trash load recovers with Try again", async ({ page, request }) => {
  await checkRow(page, request, 11);
});
