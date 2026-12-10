import { act, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeAll, expect, test, vi } from "vitest";
import { createDataStub } from "../../tests/stubs/data";
import { createRouterStub } from "../../tests/stubs/router";
import { RouterContext } from "./adminRouter";
import { DataContext } from "../data/context";
import { SessionContext, createSessionStore } from "../data/session";
import { setMessages } from "../i18n";
import english from "../i18n/locales/en.json";
import { ToastProvider, ToastRegion } from "../ui/Toast";
import View from "../routes/account";

beforeAll(() => {
  setMessages("en", english);
});

afterEach(() => {
  vi.unstubAllGlobals();
});

const ADA = {
  user: {
    id: "u-ada",
    name: "Ada Admin",
    email: "ada@oxleaf.test",
    admin_language: "en",
    theme: "system",
  },
  ui_state: { last_site: "demo-en", sidebar_collapsed: false, recent_leaves: [] },
  access: { capabilities: [], sites: [] },
};

test("AC-ATHEME-07 choosing Dark applies the theme at once and saves it once, without a reload", async () => {
  vi.stubGlobal("matchMedia", (query: string) => ({
    matches: false,
    media: query,
    addEventListener: () => {},
    removeEventListener: () => {},
  }));
  document.documentElement.dataset["theme"] = "light";
  let resolve: ((value: unknown) => void) | undefined;
  const data = createDataStub({
    account_update: () =>
      new Promise((done) => {
        resolve = done;
      }),
    session_get: () => Promise.resolve(ADA),
  });
  const marker = Symbol("no reload");
  (window as unknown as Record<string, unknown>)["oxleafNoReload"] = marker;
  render(
    <DataContext.Provider value={data}>
      <SessionContext.Provider value={createSessionStore(ADA)}>
        <RouterContext.Provider
          value={createRouterStub({ screen: "account", view: "account" }).router}
        >
          <ToastProvider>
            <View />
            <ToastRegion />
          </ToastProvider>
        </RouterContext.Provider>
      </SessionContext.Provider>
    </DataContext.Provider>,
  );

  await userEvent.click(screen.getByRole("radio", { name: "Dark" }));

  expect(document.documentElement.dataset["theme"]).toBe("dark");
  const updates = data.calls.filter(
    (call) => call.kind === "dispatch" && call.name === "account_update",
  );
  expect(updates).toHaveLength(1);
  expect(updates[0]?.input).toEqual({ theme: "dark" });
  await act(async () => {
    resolve?.({ user: "u-ada" });
    await Promise.resolve();
  });
  expect(await screen.findByText("Preferences saved")).toBeDefined();
  expect(document.documentElement.dataset["theme"]).toBe("dark");
  expect(data.calls.filter((call) => call.name === "account_update")).toHaveLength(1);
  expect((window as unknown as Record<string, unknown>)["oxleafNoReload"]).toBe(marker);
});
