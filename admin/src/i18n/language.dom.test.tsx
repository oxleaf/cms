import { act, cleanup, render, screen } from "@testing-library/react";
import { afterEach, beforeAll, expect, test, vi } from "vitest";
import { createDataStub } from "../../tests/stubs/data";
import { FormProviders } from "../../tests/stubs/providers";
import { leafForm } from "../../tests/ux";
import { App } from "../app/App";
import { loadChrome } from "../app/chromeLoader";
import { createAppRouter, createQueryClient } from "../app/router";
import type { ViewComponent } from "../app/views";
import { createSessionStore } from "../data/session";
import { createVersionWatcher } from "../data/version";
import { LeafFormView } from "../form/LeafFormView";
import { loadLocale, localeImporters, setLanguage, t } from "./index";

beforeAll(async () => {
  // The document's boot loads the signed-in chrome before its first render; so do these tests.
  await loadChrome();
});

afterEach(() => {
  cleanup();
});

/**
 * A screen that shows a translated text without reading the language itself: it follows a switch
 * only through the re-render from `App` (admin-architecture.md 9.5).
 */
const Assets: ViewComponent = () => <p>{t("nav.assets")}</p>;

test("AC-AI18N-12 a language switch loads the other bundle once and renders again without a reload", async () => {
  const en = vi.spyOn(localeImporters, "en");
  const nl = vi.spyOn(localeImporters, "nl");
  // A reload would start a fresh window without this marker.
  const marker = Symbol("no reload");
  (window as unknown as Record<string, unknown>)["oxleafNoReload"] = marker;

  await loadLocale("en");
  const { router, adapter } = createAppRouter({
    queryClient: createQueryClient(),
    fetchScreen: () => new Promise(() => {}),
    watcher: createVersionWatcher("a.b"),
    location: { assign: vi.fn(), reload: vi.fn() },
    initial: { screen: "auth.login", view: "test.assets", params: {}, query: {}, props: {} },
  });
  router.history.replace("/admin/login");
  render(
    <App
      router={router}
      adapter={adapter}
      loadView={() => Promise.resolve(Assets)}
      data={createDataStub()}
      session={createSessionStore(null)}
    />,
  );
  expect(await screen.findByText("Assets")).toBeDefined();
  expect(en).toHaveBeenCalledTimes(1);
  expect(nl).not.toHaveBeenCalled();

  await act(async () => {
    await setLanguage("nl");
  });

  expect(nl).toHaveBeenCalledTimes(1);
  expect(en).toHaveBeenCalledTimes(1);
  expect(document.documentElement.lang).toBe("nl");
  expect(t("leaf.save")).toBe("Opslaan");
  expect(await screen.findByText("Bestanden")).toBeDefined();
  expect(screen.queryByText("Assets")).toBeNull();
  expect((window as unknown as Record<string, unknown>)["oxleafNoReload"]).toBe(marker);
});

test("a language switch reaches the fields behind the memo boundaries of a leaf form", async () => {
  await setLanguage("en");
  const form = leafForm("leaf.helloOxleaf@demo-en");
  render(
    <FormProviders>
      <LeafFormView
        form={form}
        title="Form"
        readOnly={false}
        editShared
        groupName="Oxleaf Demo"
        leaf={form.leaf}
      />
    </FormProviders>,
  );
  expect(await screen.findByRole("textbox", { name: "Title" })).toBeDefined();

  await act(async () => {
    await setLanguage("nl");
  });

  expect(await screen.findByRole("textbox", { name: "Titel" })).toBeDefined();
  expect(screen.queryByRole("textbox", { name: "Title" })).toBeNull();
});
