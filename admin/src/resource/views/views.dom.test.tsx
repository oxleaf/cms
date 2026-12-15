// A resource screen whose descriptions failed to load at boot: the load error with "Try again",
// which reads `resource_describe` again, against a resource the description does not know.

import { cleanup, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeAll, expect, test, vi } from "vitest";
import { App } from "../../app/App";
import { loadChrome } from "../../app/chromeLoader";
import { createAppRouter, createQueryClient } from "../../app/router";
import { AdminError } from "../../data/errors";
import { EMPTY_DESCRIPTION } from "../../data/resources";
import type { ScreenRequest } from "../../data/screens";
import { createSessionStore } from "../../data/session";
import { createVersionWatcher } from "../../data/version";
import { loadLocale } from "../../i18n";
import english from "../../i18n/locales/en.json";
import resourcesSnapshot from "../../../tests/fixtures/resources.gen.json";
import { createDataStub } from "../../../tests/stubs/data";
import { sessionOf } from "../../../tests/stubs/resource";
import IndexView from "../../routes/resource.index";
import type { ResourceDescription } from "../types";

const described = resourcesSnapshot as unknown as ResourceDescription;

const ROWS = {
  items: [
    {
      id: "u-ada",
      name: "Ada Admin",
      email: "ada@oxleaf.test",
      status: "active",
      assignments: [],
      last_sign_in_at: null,
    },
  ],
  total: 1,
  page: 1,
  per_page: 50,
};

beforeAll(async () => {
  await loadLocale("en");
  // The document's boot loads the signed-in chrome before its first render; so do these tests.
  await loadChrome();
});

afterEach(() => {
  cleanup();
});

/** The admin on the users screen, as `main.tsx` renders it, with `description` from the boot. */
function renderUsers(description: ResourceDescription, resource = "users") {
  const fetched: ScreenRequest[] = [];
  const reload = vi.fn();
  const props = { resource, data: { rows: ROWS } };
  const { router, adapter } = createAppRouter({
    queryClient: createQueryClient(),
    fetchScreen: (request) => {
      fetched.push(request);
      return Promise.resolve({ kind: "view", view: "resource.index", props });
    },
    watcher: createVersionWatcher("a.b"),
    location: { assign: vi.fn(), reload },
    initial: { screen: "users", view: "resource.index", params: {}, query: {}, props },
  });
  router.history.replace("/admin/users");
  // The boot's read failed; the first "Try again" fails as well, the second one succeeds.
  const answers = [
    () => Promise.reject(new AdminError("network", 0, "offline")),
    () => Promise.resolve(described),
  ];
  const data = createDataStub({
    resource_describe: () => (answers.shift() ?? (() => Promise.resolve(described)))(),
  });
  render(
    <App
      router={router}
      adapter={adapter}
      loadView={() => Promise.resolve(IndexView)}
      data={data}
      session={createSessionStore(sessionOf("ada"))}
      description={description}
    />,
  );
  return { data, fetched, reload };
}

test("RV-249 a failed resource_describe shows the load error, and Try again restores the screen", async () => {
  const user = userEvent.setup();
  const { data, fetched, reload } = renderUsers(EMPTY_DESCRIPTION);
  const describes = () => data.calls.filter((call) => call.name === "resource_describe");

  expect(await screen.findByText(english["error.load"])).toBeTruthy();
  expect(screen.queryByText(english["resource.unsupported"])).toBeNull();

  // A read that fails again keeps the load error and its "Try again".
  await user.click(screen.getByRole("button", { name: "Try again" }));
  await vi.waitFor(() => {
    expect(describes()).toHaveLength(1);
    expect(screen.getByRole<HTMLButtonElement>("button", { name: "Try again" }).disabled).toBe(
      false,
    );
  });
  expect(screen.getByText(english["error.load"])).toBeTruthy();

  await user.click(screen.getByRole("button", { name: "Try again" }));
  expect(await screen.findByRole("heading", { level: 1, name: "Users" })).toBeTruthy();
  expect(within(screen.getByRole("table")).getByText("Ada Admin")).toBeTruthy();
  expect(screen.queryByText(english["error.load"])).toBeNull();
  expect(describes()).toHaveLength(2);
  // The screen is read again in the document, never reloaded.
  expect(fetched).toHaveLength(1);
  expect(reload).not.toHaveBeenCalled();
});

test("RV-249 a resource the description does not know still shows the unsupported text", async () => {
  const { data } = renderUsers(described, "kit.gone");
  expect(await screen.findByText(english["resource.unsupported"])).toBeTruthy();
  expect(screen.queryByText(english["error.load"])).toBeNull();
  expect(screen.queryByRole("button", { name: "Try again" })).toBeNull();
  expect(data.calls.filter((call) => call.name === "resource_describe")).toHaveLength(0);
});
