import {
  actAs,
  expect,
  expectNoSeriousA11yViolations,
  ids,
  loginAs,
  test,
  updateAs,
  type APIRequestContext,
  type Page,
} from "./fixture.ts";

test.use({ variant: "ux-video" });

const ARTICLE = ids["leaf.helloOxleaf"] as string;
const EDITOR = `/admin/sites/demo-en/leaves/${ARTICLE}`;
const URL = "https://www.youtube.com/watch?v=dQw4w9WgXcQ";

/** Answers the question for a video's details in the browser, so no test reaches a provider. */
async function provide(page: Page, details: { title: string; duration: number }): Promise<void> {
  await page.route("**/admin/api/reads/embed_resolve", async (route) => {
    const data = {
      provider: "youtube",
      id: "dQw4w9WgXcQ",
      url: URL,
      start: null,
      hash: null,
      caption: null,
      aspect_ratio: "16/9",
      poster: null,
      status: "ok",
      fetched_at: "2026-12-01T12:00:00Z",
      ...details,
    };
    await route.fulfill({ json: { data } });
  });
}

async function openArticle(page: Page): Promise<void> {
  await loginAs(page, "ada");
  await page.goto(EDITOR);
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Hello Oxleaf");
}

async function save(page: Page): Promise<void> {
  await page.getByRole("button", { name: "Save", exact: true }).click();
  await expect(page.getByRole("status").filter({ hasText: "Changes saved" })).toBeVisible();
}

async function article(request: APIRequestContext) {
  const login = await request.post("/__oxleaf/test/login", { data: { email: "ada@oxleaf.test" } });
  const read = await request.post("/admin/api/reads/leaf_get", {
    data: { leaf: ARTICLE, site: "demo-en" },
    headers: { Origin: new globalThis.URL(login.url()).origin },
  });
  const { data } = (await read.json()) as {
    data: { version: number; fields: Record<string, unknown> };
  };
  return data;
}

test("AC-FIELD-19 a pasted link fills the video field and keeps it across a save and a reload", async ({
  page,
}) => {
  await provide(page, { title: "Launch day", duration: 212 });
  await openArticle(page);
  const field = page.getByRole("group", { name: "Video", exact: true });

  await field
    .getByRole("textbox", { name: "Video link" })
    .fill("https://youtu.be/dQw4w9WgXcQ?t=90");

  await expect(field.getByRole("textbox", { name: "Title" })).toHaveValue("Launch day");
  await expect(field.getByText("YouTube · 3:32 · starts at 1:30")).toBeVisible();
  await field.getByRole("textbox", { name: "Caption (optional)" }).fill("On stage");
  // From the top, so that the sticky header cuts no other control in half.
  await page.getByRole("textbox", { name: "Title" }).first().scrollIntoViewIfNeeded();
  await expectNoSeriousA11yViolations(page);
  await save(page);
  await page.reload();
  await expect(field.getByRole("textbox", { name: "Video link" })).toHaveValue(`${URL}&t=90s`);
  await expect(field.getByRole("textbox", { name: "Title" })).toHaveValue("Launch day");
  await expect(field.getByRole("textbox", { name: "Caption (optional)" })).toHaveValue("On stage");
});

test("AC-FIELD-20 a video needs a known link to save and a title to publish", async ({ page }) => {
  await page.route("**/admin/api/reads/embed_resolve", (route) =>
    route.fulfill({
      status: 422,
      json: { error: { kind: "not_allowed_here", message: "", reason: "video_unavailable" } },
    }),
  );
  await openArticle(page);
  const field = page.getByRole("group", { name: "Video", exact: true });
  const link = field.getByRole("textbox", { name: "Video link" });

  await link.fill("https://example.com/video");
  await link.press("Tab");
  await expect(field.getByText("Use a YouTube or Vimeo link.")).toBeVisible();

  await link.fill(URL);
  await expect(field.getByRole("status")).toHaveText("YouTube can't find this video.");
  await save(page);
  await page
    .getByRole("button", { name: /^Publish/ })
    .first()
    .click();
  await expect(field.getByText("Give the video a title.")).toBeVisible();
  await expect(field.getByRole("textbox", { name: "Title" })).toHaveAttribute(
    "aria-invalid",
    "true",
  );
});

test("AC-FIELD-21 Video puts a video in the text, from the keyboard too", async ({
  page,
  request,
}) => {
  await provide(page, { title: "Launch day", duration: 212 });
  await openArticle(page);
  const body = page.getByRole("textbox", { name: "Body" });
  await body.getByText("Welcome to Oxleaf.").click();
  const button = page
    .getByRole("toolbar", { name: "Formatting for Body" })
    .getByRole("button", { name: "Video" });

  await button.focus();
  await page.keyboard.press("Enter");
  const dialog = page.getByRole("dialog", { name: "Video" });
  await expect(dialog.getByRole("textbox", { name: "Video link" })).toBeFocused();
  await page.keyboard.insertText(URL);
  await expect(dialog.getByRole("textbox", { name: "Title" })).toHaveValue("Launch day");
  await expectNoSeriousA11yViolations(page);
  await dialog.getByRole("button", { name: "Insert video" }).press("Enter");

  await expect(dialog).toHaveCount(0);
  await expect(body.locator("figure")).toHaveText("Launch dayYouTube");
  await expect(body).toBeFocused();
  await save(page);
  const saved = JSON.stringify((await article(request)).fields["body"]);
  expect(saved).toContain('"title":"Launch day"');
});

test(
  "AC-FIELD-22 a video in a published text contacts its provider only after a click",
  { tag: "@renderer" },
  async ({ page, request }) => {
    const attrs = { url: URL, title: "Launch day", caption: "On stage" };
    await updateAs(request, "ada", ARTICLE, "demo-en", () => ({
      body: { type: "doc", content: [{ type: "embed", attrs }] },
    }));
    const saved = await article(request);
    await actAs(request, "ada", "leaf_publish", {
      leaf: ARTICLE,
      site: "demo-en",
      base_version: saved.version,
    });
    const asked: string[] = [];
    await page.route(/youtube/, async (route) => {
      asked.push(route.request().url());
      await route.fulfill({ contentType: "text/html", body: "<title>Player</title>" });
    });

    await page.goto("/news/hello-oxleaf");
    const player = page.locator("figure [data-oxleaf-embed=youtube]");
    await expect(page.locator("figcaption")).toHaveText("On stage");
    await expect(player.getByRole("button", { name: "Launch day" })).toBeVisible();
    expect(asked).toEqual([]);
    await player.getByRole("button", { name: "Launch day" }).click();

    await expect(player.locator("iframe")).toHaveAttribute("title", "Launch day");
    await expect
      .poll(() => asked)
      .toEqual(["https://www.youtube-nocookie.com/embed/dQw4w9WgXcQ?autoplay=1"]);
  },
);
