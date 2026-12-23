import {
  actAs,
  actions,
  expect,
  expectNoSeriousA11yViolations,
  ids,
  loginAs,
  test,
  type APIRequestContext,
  type Page,
} from "./fixture.ts";

test.use({ variant: "ux-owned" });

const owner = ids["leaf.catProduct"];
const ownerPath = (site = "demo-en") => `/admin/sites/${site}/leaves/${owner}`;

async function create(
  request: APIRequestContext,
  title: string,
  type = "variant",
  site = "demo-en",
) {
  const saved = (await actAs(request, "ada", "leaf_create", {
    site,
    parent: owner,
    content_type: type,
    fields: { title },
  })) as { leaf: string; version: number };
  return saved;
}

function section(page: Page) {
  return page.getByRole("region", { name: "Child items" });
}

async function order(page: Page, names: string[]) {
  const links = section(page).getByRole("link");
  await expect(links).toHaveCount(names.length);
  for (const [index, name] of names.entries()) {
    await expect(links.nth(index).getByText(name, { exact: true })).toBeVisible();
  }
}

test("AC-EDIT-18 only visible child records on this site appear in sibling order", async ({
  page,
  request,
}) => {
  const first = await create(request, "Oak");
  await actAs(request, "ada", "leaf_publish", {
    site: "demo-en",
    leaf: first.leaf,
    base_version: first.version,
  });
  await create(request, "Care instructions", "page");
  await create(request, "Afmetingen", "specification", "demo-nl");
  const deleted = await create(request, "Retired");
  await actAs(request, "ada", "leaf_delete", { leaf: deleted.leaf });
  await create(request, "Dimensions", "specification");
  await loginAs(page, "ada");
  await page.goto(ownerPath());
  await order(page, ["Oak", "Dimensions"]);
  await expect(section(page).getByRole("link", { name: "Oak" })).toHaveAccessibleName(
    "Oak Variant Published",
  );
  await expect(section(page).getByText("Published", { exact: true })).toBeVisible();
  await expect(section(page).getByText("Draft", { exact: true })).toBeVisible();
  await expect(section(page).getByRole("button", { name: "Add Page" })).toHaveCount(0);
  await expectNoSeriousA11yViolations(page);
  await page.goto(ownerPath("demo-nl"));
  await order(page, ["Afmetingen"]);
  await expect(section(page).getByRole("button", { name: /^Reorder/ })).toHaveCount(0);
  await page.goto(`/admin/sites/demo-en/leaves/${ids["leaf.about"]}`);
  await expect(page.getByRole("heading", { name: "About us", level: 1 })).toBeVisible();
  await expect(section(page)).toHaveCount(0);
});

test("AC-EDIT-19 every allowed child type uses the current site and parent", async ({ page }) => {
  await loginAs(page, "ada");
  await page.goto(ownerPath("demo-nl"));
  await expect(section(page).getByText("No child items on this site.")).toBeVisible();
  for (const [type, name] of [
    ["Variant", "Eiken"],
    ["Specification", "Hoogte"],
  ] as const) {
    await section(page)
      .getByRole("button", { name: `Add ${type}` })
      .click();
    await expect(page).toHaveURL(
      `/admin/sites/demo-nl/leaves/new?type=${type.toLowerCase()}&parent=${owner}`,
    );
    await expect(page.getByRole("heading", { name: `Add ${type}`, level: 1 })).toBeVisible();
    await page.getByRole("textbox", { name: "Title", exact: true }).fill(name);
    await page.getByRole("button", { name: "Save", exact: true }).click();
    await expect(page.getByRole("heading", { name, level: 1 })).toBeVisible();
    await expect(page.getByRole("textbox", { name: "Slug", exact: true })).toHaveCount(0);
    await page.goto(ownerPath("demo-nl"));
    await expect(section(page).getByRole("link", { name })).toBeVisible();
  }
  await order(page, ["Eiken", "Hoogte"]);
});

test("AC-EDIT-20 opening a record previews its owner", async ({ page, request }) => {
  const child = await create(request, "Oak");
  await loginAs(page, "ada");
  await page.goto(ownerPath());
  const link = section(page).getByRole("link", { name: "Oak" });
  await expect(link).toHaveAttribute("href", `/admin/sites/demo-en/leaves/${child.leaf}`);
  await link.click();
  await expect(page.getByRole("heading", { name: "Oak", level: 1 })).toBeVisible();
  await expect(section(page)).toHaveCount(0);
  await page.getByRole("button", { name: "Preview", exact: true }).click();
  const iframe = page.getByTitle("Preview of Oak");
  await expect(iframe).toHaveAttribute("src", /\/categories\/product\?token=/);
  await expect(
    iframe.contentFrame().getByRole("heading", { name: "Product", level: 1 }),
  ).toBeVisible();

  const reloaded = page.waitForResponse(
    (response) =>
      response.request().resourceType() === "document" &&
      new URL(response.url()).pathname === "/categories/product",
  );
  await page.getByRole("textbox", { name: "Title", exact: true }).fill("Light oak");
  expect((await reloaded).status()).toBe(200);
  const updates = (await actions(request)).filter((entry) => entry.action === "UpdateLeaf");
  expect(updates.map((entry) => entry.leafId)).toEqual([child.leaf]);
  await expect(
    page
      .getByTitle(/^Preview of /)
      .contentFrame()
      .locator("h1"),
  ).toHaveText("Product");
});

test("AC-EDIT-21 keyboard reorder persists without saving or losing the parent draft", async ({
  page,
  request,
}) => {
  await create(request, "Oak");
  await create(request, "Care instructions", "page");
  await create(request, "Height", "specification");
  await loginAs(page, "ada");
  await page.goto(ownerPath());
  await order(page, ["Oak", "Height"]);
  await expect(
    section(page).getByText("Changing the order affects all sites in Oxleaf Demo."),
  ).toBeVisible();
  const title = page.getByRole("textbox", { name: "Title", exact: true });
  await title.fill("Edited product");
  const handle = section(page).getByRole("button", { name: "Reorder Height" });
  await handle.focus();
  await page.keyboard.press("Space");
  await expect(
    page.getByRole("status").filter({ hasText: "Height lifted. Position 2 of 2." }),
  ).not.toHaveCount(0);
  await page.evaluate(() => new Promise<void>((resolve) => setTimeout(resolve, 0)));
  await page.keyboard.press("ArrowUp");
  await expect(
    page.getByRole("status").filter({ hasText: "Height moved to position 1 of 2." }),
  ).not.toHaveCount(0);
  await page.keyboard.press("Space");
  await order(page, ["Height", "Oak"]);
  await expect(handle).toBeFocused();
  await expect(title).toHaveValue("Edited product");
  await expect(page.getByText("Unsaved changes", { exact: true })).toBeVisible();
  expect((await actions(request)).map((item) => item.action)).toEqual([
    "CreateLeaf",
    "CreateLeaf",
    "CreateLeaf",
    "ReorderLeaf",
  ]);
  await section(page).getByRole("link", { name: "Oak" }).click();
  const guard = page.getByRole("alertdialog", { name: "Leave without saving?" });
  await guard.getByRole("button", { name: "Stay" }).click();
  await expect(title).toHaveValue("Edited product");
  await title.fill("Product");
  await page.reload();
  await order(page, ["Height", "Oak"]);
});

test("AC-EDIT-22 dragging a record down persists the order", async ({ page, request }) => {
  for (const title of ["Oak", "Walnut", "Ash"]) await create(request, title);
  await loginAs(page, "ada");
  await page.goto(ownerPath());
  await order(page, ["Oak", "Walnut", "Ash"]);
  const handle = (name: string) => section(page).getByRole("button", { name: `Reorder ${name}` });
  const first = await handle("Oak").boundingBox();
  const last = await handle("Ash").boundingBox();
  if (first === null || last === null) throw new Error("Missing drag handles");
  const x = first.x + first.width / 2;
  await page.mouse.move(x, first.y + first.height / 2);
  await page.mouse.down();
  await page.mouse.move(x, first.y + first.height, { steps: 4 });
  await page.mouse.move(x, last.y + last.height / 2, { steps: 15 });
  await page.mouse.up();
  await order(page, ["Walnut", "Ash", "Oak"]);
  await page.reload();
  await order(page, ["Walnut", "Ash", "Oak"]);
});

test("AC-EDIT-23 editors can add but only movers can reorder and viewers can only open", async ({
  page,
  request,
}) => {
  await create(request, "Oak");
  await create(request, "Walnut");
  await loginAs(page, "eddie");
  await page.goto(ownerPath());
  await order(page, ["Oak", "Walnut"]);
  await expect(section(page).getByRole("button", { name: "Add Variant" })).toBeVisible();
  await expect(section(page).getByRole("button", { name: /^Reorder/ })).toHaveCount(0);
  await loginAs(page, "tess");
  await page.goto(ownerPath());
  const items = page.getByRole("region", { name: "Onderliggende items" });
  await expect(items.getByRole("link")).toHaveCount(2);
  await expect(items.getByRole("button")).toHaveCount(0);
  await items.getByRole("link", { name: "Oak" }).click();
  await expect(page.getByRole("heading", { level: 1, name: "Oak" })).toBeVisible();
  await expect(page.getByRole("button", { name: "Opslaan", exact: true })).toHaveCount(0);
});
