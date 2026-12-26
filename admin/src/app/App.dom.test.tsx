// The admin whose `schema_describe` failed at boot: the load error with "Try again" in place of the
// screen, and the screens that need no schema.

import { cleanup, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeAll, expect, test, vi } from "vitest";
import resourcesSnapshot from "../../tests/fixtures/resources.gen.ext.json";
import { createDataStub, type Answer } from "../../tests/stubs/data";
import { sessionOf } from "../../tests/stubs/resource";
import { uxSchema } from "../../tests/ux";
import type { ScreenName } from "../data/client";
import { AdminError } from "../data/errors";
import { EMPTY_DESCRIPTION } from "../data/resources";
import { createSessionStore } from "../data/session";
import { createVersionWatcher } from "../data/version";
import { loadLocale } from "../i18n";
import english from "../i18n/locales/en.json";
import type { ResourceDescription } from "../resource/types";
import { App } from "./App";
import { loadChrome } from "./chromeLoader";
import { createAppRouter, createQueryClient } from "./router";
import type { ViewComponent } from "./views";

const described = resourcesSnapshot as unknown as ResourceDescription;

beforeAll(async () => {
  await loadLocale("en");
  // The document's boot loads the signed-in chrome before its first render; so do these tests.
  await loadChrome();
});

afterEach(() => {
  cleanup();
});

const Screen: ViewComponent = () => <p>the requested screen</p>;

const offline: Answer = () => Promise.reject(new AdminError("network", 0, "offline"));

/** An answer that the test gives later. */
function deferred() {
  let resolve!: (value: unknown) => void;
  let reject!: (error: AdminError) => void;
  const promise = new Promise<unknown>((onResolve, onReject) => {
    resolve = onResolve;
    reject = onReject;
  });
  return { promise, resolve, reject };
}

/** Answers the first calls with `answers`, in order, and every later one with the last of them. */
function inOrder(...answers: Answer[]): Answer {
  let next = 0;
  return (input, opts) => {
    const answer = answers[Math.min(next, answers.length - 1)];
    next += 1;
    return answer === undefined ? Promise.resolve({}) : answer(input, opts);
  };
}

/** The admin as `main.tsx` renders it after a failed `schema_describe`. */
function renderFailed(
  answers: Record<string, Answer>,
  {
    name = "panel",
    description = described,
  }: { name?: ScreenName; description?: ResourceDescription } = {},
) {
  const reload = vi.fn();
  const { router, adapter } = createAppRouter({
    queryClient: createQueryClient(),
    fetchScreen: () => new Promise(() => {}),
    watcher: createVersionWatcher("a.b"),
    location: { assign: vi.fn(), reload },
    initial: {
      screen: name,
      view: "test.screen",
      params: name === "panel" ? { site: "demo-en", panel: "news" } : {},
      query: {},
      props: {},
    },
  });
  router.history.replace(name === "panel" ? "/admin/sites/demo-en/panels/news" : "/admin/login");
  const data = createDataStub(answers);
  render(
    <App
      router={router}
      adapter={adapter}
      loadView={() => Promise.resolve(Screen)}
      data={data}
      session={createSessionStore(sessionOf("ada"))}
      schemaFailed
      description={description}
    />,
  );
  const reads = (read: string) => data.calls.filter((call) => call.name === read).length;
  return { reads, reload };
}

test("a failed schema_describe shows the load error, and Try again restores the admin", async () => {
  const user = userEvent.setup();
  const first = deferred();
  const { reads, reload } = renderFailed({
    schema_describe: inOrder(
      () => first.promise,
      () => Promise.resolve(uxSchema),
    ),
  });

  expect((await screen.findByRole("alert")).textContent).toContain(english["error.load"]);
  expect(screen.queryByText("the requested screen")).toBeNull();

  // The button keeps the focus while it reads and after the read failed again.
  const button = screen.getByRole("button", { name: "Try again" });
  button.focus();
  await user.keyboard("{Enter}");
  expect(button.getAttribute("aria-busy")).toBe("true");
  expect(document.activeElement).toBe(button);
  // A second press during the read does not start another one.
  await user.keyboard("{Enter}");
  expect(reads("schema_describe")).toBe(1);
  first.reject(new AdminError("network", 0, "offline"));
  await vi.waitFor(() => {
    expect(button.getAttribute("aria-busy")).toBeNull();
  });
  expect(document.activeElement).toBe(button);
  expect(screen.getByText(english["error.load"])).toBeTruthy();

  await user.keyboard("{Enter}");
  expect(await screen.findByText("the requested screen")).toBeTruthy();
  expect(screen.getByRole("link", { name: "News" }).getAttribute("aria-current")).toBe("page");
  expect(screen.getByRole("button", { name: /Switch site/ })).toBeTruthy();
  expect(screen.queryByText(english["error.load"])).toBeNull();
  // The button is gone; the focus goes to the content that took its place.
  expect(document.activeElement).toBe(screen.getByRole("main"));
  expect(reads("schema_describe")).toBe(2);
  expect(reads("resource_describe")).toBe(0);
  expect(reload).not.toHaveBeenCalled();
});

test("Try again also reads the resource descriptions when those failed too", async () => {
  const user = userEvent.setup();
  const { reads } = renderFailed(
    {
      schema_describe: () => Promise.resolve(uxSchema),
      resource_describe: () => Promise.resolve(described),
    },
    { description: EMPTY_DESCRIPTION },
  );

  await user.click(await screen.findByRole("button", { name: "Try again" }));

  expect(await screen.findByText("the requested screen")).toBeTruthy();
  expect(reads("resource_describe")).toBe(1);
  const item = described.nav[0]?.items[0];
  expect(document.querySelector(`nav a[href="/admin${item?.path ?? "?"}"]`)).not.toBeNull();
});

test("Try again leaves a focus that has moved on where it is", async () => {
  const user = userEvent.setup();
  const read = deferred();
  renderFailed({ schema_describe: () => read.promise });
  await user.click(await screen.findByRole("button", { name: "Try again" }));
  const search = screen.getByRole("button", { name: /Search/ });
  search.focus();

  read.resolve(uxSchema);

  expect(await screen.findByText("the requested screen")).toBeTruthy();
  expect(document.activeElement).toBe(search);
});

test("a sign-in screen needs no schema and shows without the load error", async () => {
  renderFailed({ schema_describe: offline }, { name: "auth.login" });
  expect(await screen.findByText("the requested screen")).toBeTruthy();
  expect(screen.queryByRole("alert")).toBeNull();
  expect(screen.queryByRole("button", { name: "Try again" })).toBeNull();
});
