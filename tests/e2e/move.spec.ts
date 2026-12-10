import type { Locator, Page } from "./fixture.ts";
import { expect, loginAs, test } from "./fixture.ts";

const PAGES = "/admin/sites/demo-en/panels/pages";

function tree(page: Page): Locator {
  return page.getByRole("tree", { name: "Pages" });
}

function item(page: Page, name: string): Locator {
  return tree(page).getByRole("treeitem", { name, exact: true });
}

function level(page: Page, n: number): Locator {
  return tree(page).locator(`[role="treeitem"][aria-level="${String(n)}"]`);
}

async function openPages(page: Page): Promise<void> {
  await page.goto(PAGES);
  await expect(level(page, 2).first()).toBeVisible();
}

async function expandAboutUs(page: Page): Promise<void> {
  await item(page, "About us").focus();
  await page.keyboard.press("ArrowRight");
  await expect(item(page, "Team")).toBeVisible();
}

/** Opens "Move…" for an item and chooses the new parent by typing part of its title. */
async function startMove(page: Page, title: string, parent: string): Promise<Locator> {
  await page.getByRole("button", { name: `Actions for ${title}` }).click();
  await page.getByRole("menuitem", { name: "Move…" }).click();
  const dialog = page.getByRole("dialog", { name: `Move ${title}` });
  await dialog.getByRole("combobox", { name: "New parent" }).fill(parent);
  await page.getByRole("option", { name: new RegExp(`^${parent}\\b`) }).click();
  return dialog;
}

/** AC-MOVE-01's steps: Team moved to the end of Home's children. */
async function moveTeamToHome(page: Page): Promise<void> {
  await expandAboutUs(page);
  const dialog = await startMove(page, "Team", "Home");
  await expect(dialog.getByRole("combobox", { name: "Position" })).toHaveText(/Last child/);
  await dialog.getByRole("button", { name: "Continue" }).click();
  await expect(dialog.getByRole("listitem")).toHaveText(["English: /about/team → /team"]);
  await dialog.getByRole("button", { name: "Move", exact: true }).click();
  await expect(
    page.getByRole("status").filter({ hasText: "Team moved. 1 redirect created." }),
  ).toBeVisible();
}

test("AC-MOVE-01 moving a page lists the URL that changes and creates its redirect", async ({
  page,
}) => {
  await loginAs(page, "paula");
  await openPages(page);

  await moveTeamToHome(page);

  const names = await level(page, 2).evaluateAll((items) =>
    items.map((element) => {
      const id = element.getAttribute("aria-labelledby") ?? "";
      return document.getElementById(id)?.textContent ?? "";
    }),
  );
  expect(names.at(-1)).toBe("Team");
  expect(names.at(-2)).toBe("Categories");
});

test("AC-MOVE-03 the old path of a moved page redirects with 301", async ({ page, request }) => {
  await loginAs(page, "paula");
  await openPages(page);
  await moveTeamToHome(page);

  const response = await request.get("/about/team", { maxRedirects: 0 });

  expect(response.status()).toBe(301);
  expect(response.headers()["location"]).toMatch(/\/team$/);
});

test("AC-MOVE-04 moving a subtree lists every changed URL on every site", async ({ page }) => {
  await loginAs(page, "paula");
  await openPages(page);

  const dialog = await startMove(page, "About us", "Services");
  await dialog.getByRole("button", { name: "Continue" }).click();

  await expect(dialog.getByRole("listitem")).toHaveText([
    "English: /about → /services/about",
    "English: /about/team → /services/about/team",
    "Nederlands: /over-ons → /diensten/over-ons",
  ]);
  await dialog.getByRole("button", { name: "Move", exact: true }).click();
  await expect(
    page.getByRole("status").filter({ hasText: "About us moved. 3 redirects created." }),
  ).toBeVisible();
});

test("AC-MOVE-05 a descendant is never offered as the new parent", async ({ page }) => {
  await loginAs(page, "paula");
  await openPages(page);

  await page.getByRole("button", { name: "Actions for About us" }).click();
  await page.getByRole("menuitem", { name: "Move…" }).click();
  const dialog = page.getByRole("dialog", { name: "Move About us" });
  await dialog.getByRole("combobox", { name: "New parent" }).fill("Team");

  await expect(page.getByText("No matching items")).toBeVisible();
  await expect(page.getByRole("option", { name: /^Team\b/ })).toHaveCount(0);
});

test("AC-MOVE-06 moving a page that was never published needs no impact step", async ({ page }) => {
  await loginAs(page, "paula");
  await openPages(page);

  const dialog = await startMove(page, "Contact", "Services");
  await expect(dialog.getByRole("button", { name: "Continue" })).toHaveCount(0);
  await dialog.getByRole("button", { name: "Move", exact: true }).click();

  await expect(page.getByRole("status").filter({ hasText: /^Contact moved\.$/ })).toBeVisible();
  await expect(item(page, "Contact")).toHaveAttribute("aria-level", "3");
});

test("AC-MOVE-08 dragging a page onto another opens the move dialog", async ({ page }) => {
  await loginAs(page, "paula");
  await openPages(page);

  const source = item(page, "Contact").getByText("Contact", { exact: true });
  const target = item(page, "Services");
  const from = await source.boundingBox();
  const to = await target.boundingBox();
  if (from === null || to === null) throw new Error("the rows have no box");
  await page.mouse.move(from.x + from.width / 2, from.y + from.height / 2);
  await page.mouse.down();
  await page.mouse.move(from.x + from.width / 2, from.y + from.height / 2 + 10, { steps: 3 });
  await page.mouse.move(to.x + to.width / 3, to.y + to.height / 2, { steps: 10 });
  await expect(page.getByTestId("drop-indicator")).toBeVisible();
  await page.mouse.up();

  const dialog = page.getByRole("dialog", { name: "Move Contact" });
  await expect(dialog).toBeVisible();
  await dialog.getByRole("button", { name: "Move", exact: true }).click();

  await expect(item(page, "Services")).toHaveAttribute("aria-expanded", "true");
  const contact = item(page, "Contact");
  await expect(contact).toHaveAttribute("aria-level", "3");
  const names = await tree(page)
    .getByRole("treeitem")
    .evaluateAll((items) =>
      items.map((element) => {
        const id = element.getAttribute("aria-labelledby") ?? "";
        return document.getElementById(id)?.textContent ?? "";
      }),
    );
  expect(names.indexOf("Contact")).toBe(names.indexOf("Services") + 1);
});

test("AC-MOVE-09 a page is moved with the keyboard alone", async ({ page }) => {
  await loginAs(page, "paula");
  await openPages(page);
  await expandAboutUs(page);

  await item(page, "Team").focus();
  await page.keyboard.press("Shift+F10");
  const move = page.getByRole("menuitem", { name: "Move…" });
  await expect(page.getByRole("menu")).toBeVisible();
  for (let presses = 0; presses < 8; presses += 1) {
    if (await move.evaluate((element) => element === document.activeElement)) break;
    await page.keyboard.press("ArrowDown");
  }
  await expect(move).toBeFocused();
  await page.keyboard.press("Enter");

  const dialog = page.getByRole("dialog", { name: "Move Team" });
  const parent = dialog.getByRole("combobox", { name: "New parent" });
  await expect(parent).toBeFocused();
  await page.keyboard.type("Home");
  await expect(page.getByRole("option", { name: /^Home\b/ })).toBeVisible();
  await page.keyboard.press("Enter");
  await expect(parent).toHaveValue("Home");

  const proceed = dialog.getByRole("button", { name: "Continue" });
  await expect(proceed).toBeEnabled();
  for (let presses = 0; presses < 6; presses += 1) {
    if (await proceed.evaluate((element) => element === document.activeElement)) break;
    await page.keyboard.press("Tab");
  }
  await expect(proceed).toBeFocused();
  await page.keyboard.press("Enter");

  const confirm = dialog.getByRole("button", { name: "Move", exact: true });
  await expect(confirm).toBeVisible();
  for (let presses = 0; presses < 4; presses += 1) {
    if (await confirm.evaluate((element) => element === document.activeElement)) break;
    await page.keyboard.press("Tab");
  }
  await expect(confirm).toBeFocused();
  await page.keyboard.press("Enter");

  const team = item(page, "Team");
  await expect(team).toHaveAttribute("aria-level", "2");
  await expect(team).toBeFocused();
});
