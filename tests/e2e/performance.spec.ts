import type { Browser, BrowserContext, Locator, Page } from "./fixture.ts";
import { expect, FIXTURE_PASSWORD, ids, loginAs, test } from "./fixture.ts";

/** Each measure runs this many times; the median must be within its budget. */
const RUNS = 5;
/** How long a step may take before the run fails outright, well above every budget. */
const STEP_LIMIT = 15_000;
const KB = 1000;

const PAGES = "/admin/sites/demo-en/panels/pages";
const NEWS = "/admin/sites/demo-en/panels/news";
const ABOUT = `/admin/sites/demo-en/leaves/${ids["leaf.about"] ?? ""}`;
const LONG = `/admin/sites/demo-en/leaves/${ids["leaf.longPage"] ?? ""}`;
const HELLO = `/admin/sites/demo-en/leaves/${ids["leaf.helloOxleaf"] ?? ""}`;

/** The top-level blocks of About us, by their groups' names. */
const ABOUT_BLOCKS = [
  "Hero: About Oxleaf",
  "Text: We are a small team building a fast CMS.",
  "Columns: Column one",
  "Quote: Fast to run, fast to ship.",
  "Call to action: Contact us",
] as const;

/** The median of the runs, recorded with every run's value in the test's annotations. */
function median(values: readonly number[], what = "measured"): number {
  const sorted = [...values].sort((a, b) => a - b);
  const middle = sorted[Math.floor(sorted.length / 2)] ?? Number.NaN;
  test.info().annotations.push({
    type: what,
    description: `median ${String(middle)}; runs ${values.join(", ")}`,
  });
  return middle;
}

/** Runs a measure `RUNS` times and returns every value, so a failure shows them all. */
async function measure(run: (index: number) => Promise<number>): Promise<number[]> {
  const values: number[] = [];
  for (let index = 0; index < RUNS; index += 1) values.push(await run(index));
  return values;
}

/** Milliseconds from just before `act` until `done` resolves. */
async function timed(act: () => Promise<unknown>, done: () => Promise<unknown>): Promise<number> {
  const start = performance.now();
  await act();
  await done();
  return performance.now() - start;
}

/**
 * A browser context of its own for one run: empty cache, no cookies, no local backup, with the
 * locale, time zone and viewport of the suite. The app's state is reset first.
 */
async function freshPage(
  browser: Browser,
  baseURL: string | undefined,
): Promise<{ context: BrowserContext; page: Page }> {
  const context = await browser.newContext({
    baseURL: baseURL ?? "",
    locale: "en-GB",
    timezoneId: "Europe/Amsterdam",
    viewport: { width: 1440, height: 900 },
  });
  const page = await context.newPage();
  const reset = await page.request.post("/__oxleaf/test/reset");
  expect(reset.status(), "POST /__oxleaf/test/reset").toBe(204);
  // A dirty form asks before the document unloads; the next run starts in a new context anyway.
  page.on("dialog", (dialog) => {
    void dialog.accept();
  });
  return { context, page };
}

/** Runs one measure in a fresh context per run and closes it afterwards. */
async function eachFresh(
  browser: Browser,
  baseURL: string | undefined,
  run: (page: Page) => Promise<number>,
): Promise<number[]> {
  return measure(async () => {
    const { context, page } = await freshPage(browser, baseURL);
    try {
      return await run(page);
    } finally {
      await context.close();
    }
  });
}

/** The bytes the page transferred for script resources so far. */
function scriptBytes(page: Page): Promise<number> {
  return page.evaluate(() =>
    performance
      .getEntriesByType("resource")
      .filter((entry): entry is PerformanceResourceTiming => "transferSize" in entry)
      .filter(
        (entry) => entry.initiatorType === "script" || /\.m?js$/.test(new URL(entry.name).pathname),
      )
      .reduce((sum, entry) => sum + entry.transferSize, 0),
  );
}

/** Waits until the screen has settled: nothing busy, and two frames painted. */
async function settled(page: Page): Promise<void> {
  await expect(page.locator("[aria-busy=true]")).toHaveCount(0, { timeout: STEP_LIMIT });
  await page.evaluate(
    () =>
      new Promise<void>((resolve) => {
        requestAnimationFrame(() => {
          requestAnimationFrame(() => {
            resolve();
          });
        });
      }),
  );
}

function heading(page: Page): Locator {
  return page.getByRole("heading", { level: 1 });
}

function blocksField(page: Page): Locator {
  return page.getByRole("group", { name: "Blocks", exact: true });
}

function newsRows(page: Page): Locator {
  return page.getByRole("main").getByRole("table").getByRole("rowgroup").nth(1).getByRole("row");
}

/** Every one of `count` matches is visible. */
async function allVisible(locator: Locator, count: number): Promise<void> {
  await expect(locator).toHaveCount(count, { timeout: STEP_LIMIT });
  await expect(locator.last()).toBeVisible({ timeout: STEP_LIMIT });
  await expect(locator.first()).toBeVisible({ timeout: STEP_LIMIT });
}

test(
  "AC-PERF-01 the sign-in screen loads at most 250 KB of script",
  { tag: "@perf" },
  async ({ browser, baseURL }) => {
    const bytes = await eachFresh(browser, baseURL, async (page) => {
      await page.goto("/admin/login");
      await expect(page.getByRole("button", { name: "Sign in" })).toBeVisible();
      await page.waitForLoadState("networkidle");
      return scriptBytes(page);
    });

    expect(median(bytes), `script bytes per run: ${bytes.join(", ")}`).toBeLessThanOrEqual(
      250 * KB,
    );
  },
);

test(
  "AC-PERF-02 the Pages panel loads at most 500 KB of script without a cache",
  { tag: "@perf" },
  async ({ browser, baseURL }) => {
    const bytes = await eachFresh(browser, baseURL, async (page) => {
      await loginAs(page, "ada");
      await page.goto(PAGES);
      await expect(page.getByRole("treeitem", { name: "Home", exact: true })).toBeVisible();
      await page.waitForLoadState("networkidle");
      return scriptBytes(page);
    });

    expect(median(bytes), `script bytes per run: ${bytes.join(", ")}`).toBeLessThanOrEqual(
      500 * KB,
    );
  },
);

test(
  "AC-PERF-03 signing in shows the Pages tree within 1500 ms",
  { tag: "@perf" },
  async ({ browser, baseURL }) => {
    const times = await eachFresh(browser, baseURL, async (page) => {
      await page.goto("/admin/login");
      await page.getByLabel("Email").fill("ada@oxleaf.test");
      await page.getByLabel("Password").fill(FIXTURE_PASSWORD);
      return timed(
        () => page.getByRole("button", { name: "Sign in" }).click(),
        () =>
          expect(page.getByRole("treeitem", { name: "Home", exact: true })).toBeVisible({
            timeout: STEP_LIMIT,
          }),
      );
    });

    expect(median(times), `ms per run: ${times.join(", ")}`).toBeLessThanOrEqual(1500);
  },
);

test(
  "AC-PERF-04 News shows its 20 rows within 800 ms of activating it",
  { tag: "@perf" },
  async ({ browser, baseURL }) => {
    const times = await eachFresh(browser, baseURL, async (page) => {
      await loginAs(page, "ada");
      await page.goto(PAGES);
      await expect(page.getByRole("treeitem", { name: "Home", exact: true })).toBeVisible();
      await settled(page);
      return timed(
        () =>
          page
            .getByRole("navigation", { name: "Main" })
            .getByRole("link", { name: "News", exact: true })
            .click(),
        () => allVisible(newsRows(page), 20),
      );
    });

    expect(median(times), `ms per run: ${times.join(", ")}`).toBeLessThanOrEqual(800);
  },
);

test(
  "AC-PERF-05 About us shows its five blocks within 1200 ms and Long page its 60 within 2000 ms",
  { tag: "@perf" },
  async ({ browser, baseURL }) => {
    test.setTimeout(120_000);
    const open = async (page: Page, title: string) => {
      await loginAs(page, "ada");
      await page.goto(PAGES);
      const item = page.getByRole("treeitem", { name: title, exact: true });
      await expect(item).toBeVisible();
      await settled(page);
      return item;
    };

    const about = await eachFresh(browser, baseURL, async (page) => {
      const item = await open(page, "About us");
      return timed(
        async () => {
          await item.focus();
          await page.keyboard.press("Enter");
        },
        async () => {
          for (const name of ABOUT_BLOCKS) {
            await expect(page.getByRole("group", { name, exact: true })).toBeVisible({
              timeout: STEP_LIMIT,
            });
          }
        },
      );
    });
    const long = await eachFresh(browser, baseURL, async (page) => {
      const item = await open(page, "Long page");
      return timed(
        async () => {
          await item.focus();
          await page.keyboard.press("Enter");
        },
        () =>
          allVisible(blocksField(page).getByRole("group", { name: /^(Text|Columns|Image): / }), 60),
      );
    });

    expect(
      median(about, "About us"),
      `About us, ms per run: ${about.join(", ")}`,
    ).toBeLessThanOrEqual(1200);
    expect(
      median(long, "Long page"),
      `Long page, ms per run: ${long.join(", ")}`,
    ).toBeLessThanOrEqual(2000);
  },
);

test(
  "AC-PERF-06 a typed character reaches the preview within 500 ms",
  { tag: "@perf" },
  async ({ browser, baseURL }) => {
    const times = await eachFresh(browser, baseURL, async (page) => {
      await loginAs(page, "ada");
      await page.goto(`${ABOUT}?preview=1`);
      const html = page
        .getByTitle(/^Preview of /)
        .contentFrame()
        .locator("html");
      await expect(html).toHaveAttribute("data-oxleaf-preview", "ready", { timeout: STEP_LIMIT });
      const seq = (await html.getAttribute("data-oxleaf-preview-seq")) ?? "";
      const title = page.getByRole("textbox", { name: "Title" });
      await title.click();
      await title.press("End");
      await settled(page);
      return timed(
        () => page.keyboard.type("s"),
        async () => {
          await expect(html).not.toHaveAttribute("data-oxleaf-preview-seq", seq, {
            timeout: STEP_LIMIT,
          });
          await expect(
            page
              .getByTitle(/^Preview of /)
              .contentFrame()
              .locator("h1"),
          ).toHaveText("About uss", { timeout: STEP_LIMIT });
        },
      );
    });

    expect(median(times), `ms per run: ${times.join(", ")}`).toBeLessThanOrEqual(500);
  },
);

test(
  "AC-PERF-07 the palette shows its first result within 500 ms of the last keystroke",
  { tag: "@perf" },
  async ({ browser, baseURL }) => {
    const times = await eachFresh(browser, baseURL, async (page) => {
      await loginAs(page, "ada");
      await page.goto(NEWS);
      await expect(heading(page)).toHaveText("News");
      await page.keyboard.press("ControlOrMeta+K");
      const palette = page.getByRole("dialog", { name: "Search", exact: true });
      const field = palette.getByRole("combobox", {
        name: "Search content, assets and actions",
        exact: true,
      });
      await expect(field).toBeFocused();
      await settled(page);
      await field.pressSequentially("hell");
      return timed(
        () => field.press("o"),
        () =>
          expect(palette.getByRole("option").first()).toContainText("Hello Oxleaf", {
            timeout: STEP_LIMIT,
          }),
      );
    });

    expect(median(times), `ms per run: ${times.join(", ")}`).toBeLessThanOrEqual(500);
  },
);

test(
  "AC-PERF-08 Mod+S shows Changes saved within 1000 ms",
  { tag: "@perf" },
  async ({ browser, baseURL }) => {
    const times = await eachFresh(browser, baseURL, async (page) => {
      await loginAs(page, "ada");
      await page.goto(HELLO);
      await expect(heading(page)).toHaveText("Hello Oxleaf");
      await page.getByRole("textbox", { name: "Title" }).fill("Hello Oxleaf, edited");
      await expect(page.getByRole("status").filter({ hasText: "Unsaved changes" })).toBeVisible();
      await settled(page);
      return timed(
        () => page.keyboard.press("ControlOrMeta+S"),
        () =>
          expect(
            page.getByRole("region", { name: "Notifications" }).getByText("Changes saved", {
              exact: true,
            }),
          ).toBeVisible({ timeout: STEP_LIMIT }),
      );
    });

    expect(median(times), `ms per run: ${times.join(", ")}`).toBeLessThanOrEqual(1000);
  },
);

test(
  "AC-PERF-09 expanding, typing in and collapsing Long page keeps every event under 200 ms",
  { tag: "@perf" },
  async ({ browser, baseURL }) => {
    test.setTimeout(180_000);
    const longest = await eachFresh(browser, baseURL, async (page) => {
      await page.addInitScript(() => {
        const events: number[] = [];
        (window as unknown as { oxleafEvents: number[] }).oxleafEvents = events;
        new PerformanceObserver((list) => {
          for (const entry of list.getEntries()) events.push(entry.duration);
        }).observe({
          type: "event",
          durationThreshold: 16,
          buffered: true,
        } as PerformanceObserverInit);
      });
      await loginAs(page, "ada");
      await page.goto(LONG);
      await expect(heading(page)).toHaveText("Long page");
      const field = blocksField(page);
      await expect(field.getByRole("group", { name: /^(Text|Columns|Image): / })).toHaveCount(60);
      await settled(page);
      await page.evaluate(() => {
        (window as unknown as { oxleafEvents: number[] }).oxleafEvents.length = 0;
      });

      await field.getByRole("button", { name: "Expand all" }).first().click();
      // The group's name follows its summary, so it is found by the start of its text.
      const paragraph = page
        .getByRole("group", { name: /^Text: Paragraph 01/ })
        .getByRole("textbox")
        .first();
      await expect(paragraph).toBeVisible({ timeout: STEP_LIMIT });
      await paragraph.click();
      await page.keyboard.press("End");
      await page.keyboard.type("twenty more letters!");
      await expect(paragraph).toContainText("Paragraph 01twenty more letters!");
      await field.getByRole("button", { name: "Collapse all" }).first().click();
      await expect(
        field.getByRole("button", { name: /^Expand (Text|Columns|Image)$/ }),
      ).toHaveCount(60, { timeout: STEP_LIMIT });
      await settled(page);

      const durations = await page.evaluate(
        () => (window as unknown as { oxleafEvents: number[] }).oxleafEvents,
      );
      return durations.reduce((max, duration) => Math.max(max, duration), 0);
    });

    expect(
      median(longest),
      `longest event entry per run, ms: ${longest.join(", ")}`,
    ).toBeLessThanOrEqual(200);
  },
);

test(
  "AC-PERF-10 the News panel and About us load with a layout shift of at most 0.1",
  { tag: "@perf" },
  async ({ browser, baseURL }) => {
    test.setTimeout(120_000);
    const shiftOf = async (page: Page, url: string, ready: () => Promise<void>) => {
      await page.addInitScript(() => {
        const state = { sum: 0 };
        (window as unknown as { oxleafShift: { sum: number } }).oxleafShift = state;
        new PerformanceObserver((list) => {
          for (const entry of list.getEntries() as (PerformanceEntry & {
            value: number;
            hadRecentInput: boolean;
          })[]) {
            if (!entry.hadRecentInput) state.sum += entry.value;
          }
        }).observe({ type: "layout-shift", buffered: true });
      });
      await loginAs(page, "ada");
      await page.goto(url);
      await ready();
      await settled(page);
      await page.waitForLoadState("networkidle");
      await settled(page);
      return page.evaluate(
        () => (window as unknown as { oxleafShift: { sum: number } }).oxleafShift.sum,
      );
    };

    const news = await eachFresh(browser, baseURL, (page) =>
      shiftOf(page, NEWS, () => allVisible(newsRows(page), 20)),
    );
    const about = await eachFresh(browser, baseURL, (page) =>
      shiftOf(page, ABOUT, async () => {
        for (const name of ABOUT_BLOCKS) {
          await expect(page.getByRole("group", { name, exact: true })).toBeVisible();
        }
      }),
    );

    expect(
      median(news, "News"),
      `News, layout shift per run: ${news.join(", ")}`,
    ).toBeLessThanOrEqual(0.1);
    expect(
      median(about, "About us"),
      `About us, layout shift per run: ${about.join(", ")}`,
    ).toBeLessThanOrEqual(0.1);
  },
);
