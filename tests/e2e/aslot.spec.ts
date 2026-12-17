import type { Locator, Page } from "./fixture.ts";
import { actAs, expect, ids, loginAs, test } from "./fixture.ts";

function toast(page: Page, text: string): Locator {
  return page.getByRole("region", { name: "Notifications" }).getByText(text, { exact: true });
}

/** A save state text of the edit screen: "Unsaved changes", "Saving…", "Saved at …" or "Save failed". */
function saveStates(page: Page): Locator {
  return page
    .getByRole("status")
    .filter({ hasText: /^(Unsaved changes|Saving…|Saved at .*|Save failed)$/ });
}

test(
  "AC-ASLOT-07 a variant is created in the tab Variants of an article",
  { tag: "@extension" },
  async ({ page }) => {
    await loginAs(page, "ada");
    await page.goto(`/admin/sites/demo-en/leaves/${ids["leaf.helloOxleaf"]}`);
    await expect(page.getByRole("heading", { level: 1 })).toHaveText("Hello Oxleaf");

    await page.getByRole("tab", { name: "Variants" }).click();
    await expect(page).toHaveURL(/[?&]tab=shop\.variants/);
    const panel = page.getByRole("tabpanel");
    await expect(panel.getByText("No variants yet.")).toBeVisible();

    await panel.getByRole("button", { name: "Add variant" }).click();
    const dialog = page.getByRole("dialog", { name: "Add variant" });
    await expect(dialog.getByText("Leaf", { exact: true })).toHaveCount(0);
    await dialog.getByRole("textbox", { name: /^SKU/ }).fill("HO-RED");
    await dialog.getByRole("textbox", { name: /^Label/ }).fill("Red");
    await dialog.getByRole("spinbutton", { name: /^Price/ }).fill("1999");
    await dialog.getByRole("button", { name: "Create" }).click();

    await expect(toast(page, "Variant created")).toBeVisible();
    const rows = panel.getByRole("table").getByRole("rowgroup").nth(1).getByRole("row");
    await expect(rows).toHaveCount(1);
    for (const text of ["HO-RED", "Red", "1,999"]) await expect(rows.first()).toContainText(text);
    await expect(saveStates(page)).toHaveCount(0);
  },
);

test(
  "AC-ASLOT-08 a page's card lists its variants at the end of the Details aside",
  { tag: "@extension" },
  async ({ page, request }) => {
    for (const sku of ["AB-1", "AB-2"]) {
      await actAs(request, "ada", "shop_variant_create", {
        leaf: ids["leaf.about"],
        sku,
        price: 100,
      });
    }
    await loginAs(page, "ada");
    await page.goto(`/admin/sites/demo-en/leaves/${ids["leaf.about"]}`);
    await expect(page.getByRole("heading", { level: 1 })).toHaveText("About us");

    const aside = page.getByRole("complementary", { name: "Details" });
    const card = aside.getByRole("region", { name: "Variants" });
    await expect(card).toBeVisible();
    await expect(aside.locator(":scope > *").last()).toHaveAttribute(
      "aria-labelledby",
      (await card.getAttribute("aria-labelledby")) ?? "",
    );
    // Directly after the section "History (…)", which ends the column before the card.
    await expect(
      card.locator("xpath=preceding-sibling::*[1]").locator(":scope > *").last(),
    ).toHaveAttribute("data-section", "history");
    const rows = card.getByRole("table").getByRole("rowgroup").nth(1).getByRole("row");
    await expect(rows).toHaveCount(2);
    await expect(rows.nth(0)).toContainText("AB-1");
    await expect(rows.nth(1)).toContainText("AB-2");
    await expect(card.getByText("2 variants")).toBeVisible();
    await expect(
      page.getByRole("tablist", { name: "Sections" }).getByRole("tab", { name: "Variants" }),
    ).toHaveCount(0);
  },
);

test(
  "AC-ASLOT-09 a variant is edited and deleted in the tab Variants of an article",
  { tag: "@extension" },
  async ({ page, request }) => {
    await actAs(request, "ada", "shop_variant_create", {
      leaf: ids["leaf.helloOxleaf"],
      sku: "HO-RED",
      label: "Red",
      price: 1999,
    });
    await loginAs(page, "ada");
    await page.goto(`/admin/sites/demo-en/leaves/${ids["leaf.helloOxleaf"]}`);
    await expect(page.getByRole("heading", { level: 1 })).toHaveText("Hello Oxleaf");

    await page.getByRole("tab", { name: "Variants" }).click();
    const panel = page.getByRole("tabpanel");
    const rows = panel.getByRole("table").getByRole("rowgroup").nth(1).getByRole("row");
    await expect(rows).toHaveCount(1);

    await panel.getByRole("button", { name: "Actions for HO-RED" }).click();
    await page.getByRole("menuitem", { name: "Edit" }).click();
    const dialog = page.getByRole("dialog", { name: "Edit variant" });
    await dialog.getByRole("textbox", { name: /^Label/ }).fill("Crimson");
    await dialog.getByRole("button", { name: "Save" }).click();

    await expect(toast(page, "Changes saved")).toBeVisible();
    await expect(dialog).toHaveCount(0);
    await expect(rows).toHaveCount(1);
    for (const text of ["HO-RED", "Crimson"]) await expect(rows.first()).toContainText(text);

    await panel.getByRole("button", { name: "Actions for HO-RED" }).click();
    await page.getByRole("menuitem", { name: "Delete" }).click();
    const confirm = page.getByRole("alertdialog", { name: "Delete HO-RED?" });
    await confirm.getByRole("button", { name: "Delete" }).click();

    await expect(toast(page, "Variant deleted")).toBeVisible();
    await expect(panel.getByText("No variants yet.")).toBeVisible();
    await expect(saveStates(page)).toHaveCount(0);
  },
);
