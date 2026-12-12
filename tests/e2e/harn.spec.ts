import { existsSync, mkdirSync, readFileSync, rmdirSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { actions, agent, expect, FIXTURE_AGENT_TOKEN, ids, loginAs, test } from "./fixture.ts";

const ROOT_DIR = fileURLToPath(new URL("../..", import.meta.url));

test("AC-HARN-53 a page fetched without JavaScript was rendered by the SSR sidecar", async ({
  request,
  staticHtml,
}) => {
  const response = await request.get("/about");

  expect(response.status()).toBe(200);
  const page = await staticHtml(await response.text());
  await expect(page.locator("h1")).toHaveText("About us");
});

test(
  "AC-HARN-51 a signed-in admin sees the live About page with its blocks and three menu links",
  { tag: "@renderer" },
  async ({ page }) => {
    await loginAs(page, "ada");

    await page.goto("/about");

    await expect(page.locator("h1")).toHaveCount(1);
    await expect(page.locator("h1")).toHaveText("About us");
    await expect(page.locator("[data-oxleaf-block]")).toHaveCount(10);
    await expect(
      page.locator(`[data-oxleaf-uid="${ids["uid.aboutQuote"] ?? ""}"]`),
    ).toHaveJSProperty("tagName", "BLOCKQUOTE");
    await expect(page.getByRole("navigation", { name: "Main menu" }).getByRole("link")).toHaveText([
      "Home",
      "About us",
      "News",
    ]);
  },
);

test(
  "AC-HARN-52 the minijinja site serves About with its blocks and without any script",
  { tag: "@minijinja" },
  async ({ page }) => {
    const scripts: string[] = [];
    page.on("request", (request) => {
      if (request.resourceType() === "script") scripts.push(request.url());
    });

    const response = await page.goto("/about");

    expect(response?.status()).toBe(200);
    await expect(page.locator("h1")).toHaveCount(1);
    await expect(page.locator("h1")).toHaveText("About us");
    await expect(page.locator("[data-oxleaf-block]")).toHaveCount(10);
    await expect(page.locator("html")).not.toHaveAttribute("data-oxleaf-preview");
    await page.waitForLoadState("load");
    await expect(page.locator("script")).toHaveCount(0);
    expect(scripts).toEqual([]);
  },
);

test("AC-HARN-54 an agent with an unknown token is refused and writes nothing", async ({
  request,
  baseURL,
}) => {
  const result = await agent("oxl_" + "A".repeat(43), baseURL ?? "").call("UpdateLeaf", {
    leaf: ids["leaf.contact"],
    site: "demo-en",
    base_version: 1,
    fields: { title: "X" },
  });

  expect(result.status).toBe(401);
  expect(await actions(request)).toEqual([]);
});

/** Where the two tests of AC-HARN-49 meet: a directory of this Playwright run, below `target/`. */
function rendezvous(): string {
  return join(ROOT_DIR, "target/harness/e2e/rendezvous", `harn-49-${String(process.ppid)}`);
}

/** Waits until `file` exists and returns its content. */
async function waitForFile(file: string, timeoutMs: number): Promise<string> {
  const deadline = Date.now() + timeoutMs;
  while (!existsSync(file)) {
    if (Date.now() > deadline)
      throw new Error(`${file} did not appear within ${String(timeoutMs)} ms`);
    await new Promise((resolve) => setTimeout(resolve, 100));
  }
  return readFileSync(file, "utf8");
}

test.describe("two workers at the same time", () => {
  test.describe.configure({ mode: "parallel" });

  test("AC-HARN-49 worker 0 saves a title through the admin", async ({
    page,
    baseURL,
  }, testInfo) => {
    test.setTimeout(120_000);
    const dir = rendezvous();
    mkdirSync(dir, { recursive: true });
    writeFileSync(join(dir, "writer"), baseURL ?? "");
    await waitForFile(join(dir, "reader"), 90_000);

    await loginAs(page, "eddie");
    await page.goto(`/admin/sites/demo-en/leaves/${ids["leaf.contact"]}`);
    await expect(page.getByRole("heading", { level: 1 })).toHaveText("Contact");
    await page.getByRole("textbox", { name: "Title" }).fill("Changed by worker 0");
    await page.getByRole("button", { name: "Save", exact: true }).click();
    await expect(page.getByRole("status").filter({ hasText: "Changes saved" })).toBeVisible();
    writeFileSync(join(dir, "saved"), String(testInfo.parallelIndex));
    await waitForFile(join(dir, "read"), 60_000);
    rmSync(dir, { recursive: true, force: true });
    try {
      rmdirSync(dirname(dir));
    } catch {
      // Another run's meeting point is still there.
    }
  });

  test("AC-HARN-49 worker 1 reads the same leaf through an agent token", async ({ baseURL }) => {
    test.setTimeout(120_000);
    const dir = rendezvous();
    mkdirSync(dir, { recursive: true });
    writeFileSync(join(dir, "reader"), baseURL ?? "");
    const writerURL = await waitForFile(join(dir, "writer"), 90_000);
    await waitForFile(join(dir, "saved"), 90_000);

    const result = await agent(FIXTURE_AGENT_TOKEN, baseURL ?? "").call("leaf_get", {
      leaf: ids["leaf.contact"],
      site: "demo-en",
    });
    writeFileSync(join(dir, "read"), "");

    expect(result.isError).toBe(false);
    const content = (result.result as { structuredContent?: { title?: string } }).structuredContent;
    expect(content?.title).toBe("Contact");
    expect(new URL(writerURL).port).not.toBe(new URL(baseURL ?? "").port);
  });
});

test.describe("one worker, one test after another", () => {
  test.describe.configure({ mode: "serial" });

  test("AC-HARN-50 a test saves a new title on Contact as eddie", async ({ page }) => {
    await loginAs(page, "eddie");
    await page.goto(`/admin/sites/demo-en/leaves/${ids["leaf.contact"]}`);
    await expect(page.getByRole("heading", { level: 1 })).toHaveText("Contact");
    await page
      .getByRole("textbox", { name: "Title" })
      .fill("Contact, changed by the previous test");
    await page.getByRole("button", { name: "Save", exact: true }).click();
    await expect(page.getByRole("status").filter({ hasText: "Changes saved" })).toBeVisible();
  });

  test("AC-HARN-50 the next test in the worker starts from the fixture", async ({
    page,
    request,
  }) => {
    expect(await actions(request)).toEqual([]);
    await loginAs(page, "ada");
    await page.goto(`/admin/sites/demo-en/leaves/${ids["leaf.contact"]}`);

    await expect(page.getByRole("textbox", { name: "Title" })).toHaveValue("Contact");
  });
});
