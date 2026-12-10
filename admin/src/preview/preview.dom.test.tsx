import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeAll, beforeEach, expect, test, vi } from "vitest";
import { createSessionStore, SessionContext } from "../data/session";
import { LeafFormView } from "../form/LeafFormView";
import { setMessages, t } from "../i18n";
import english from "../i18n/locales/en.json";
import View from "../routes/leaf.edit";
import { createDataStub } from "../../tests/stubs/data";
import { FormProviders } from "../../tests/stubs/providers";
import { createRouterStub } from "../../tests/stubs/router";
import { createToastStub, formTexts, id, leafForm, uxDocument } from "../../tests/ux";
import { createPreviewController, type PreviewFrame } from "./controller";

beforeAll(() => {
  setMessages("en", english);
});

beforeEach(() => {
  localStorage.clear();
});

afterEach(() => {
  cleanup();
  vi.useRealTimers();
  localStorage.clear();
});

const ADA = {
  user: {
    id: id("user.ada"),
    name: "Ada Admin",
    email: "ada@oxleaf.test",
    admin_language: "en",
    theme: "system",
  },
  ui_state: { last_site: "demo-en", sidebar_collapsed: false, recent_leaves: [] },
  access: { capabilities: [], sites: [] },
};

const STORAGE_KEY = `oxleaf.preview.${id("user.ada")}`;

function stored(): unknown {
  return JSON.parse(localStorage.getItem(STORAGE_KEY) ?? "null");
}

test("AC-APREV-02 the pane opens from its stored state, keeps its width in range and closes", async () => {
  localStorage.setItem(STORAGE_KEY, JSON.stringify({ open: true, width: 60 }));
  const doc = uxDocument("leaf.about@demo-en");
  const path = `/admin/sites/demo-en/leaves/${doc.leaf}`;
  const props = {
    leaf: doc,
    access: { "demo-en": ["view", "edit", "translate", "publish", "delete", "move"] },
    refs: {},
    revision_count: 2,
    breadcrumb: { panel: "pages" },
  };
  const stub = createRouterStub({
    screen: "leaf.edit",
    view: "leaf.edit",
    params: { site: "demo-en", leafId: doc.leaf },
    query: {},
    props,
  });
  const data = createDataStub({
    preview_url: () => Promise.resolve({ url: "about:blank", mode: "client-merge" }),
    refs_resolve: () => Promise.resolve({ leaves: {}, assets: {} }),
  });
  render(
    <FormProviders data={data} router={stub.router}>
      <SessionContext.Provider value={createSessionStore(ADA)}>
        <View props={props} />
      </SessionContext.Provider>
    </FormProviders>,
  );

  const region = await screen.findByRole("region", { name: "Preview" });
  expect(stub.navigations).toEqual([{ to: `${path}?preview=1`, opts: { replace: true } }]);
  const iframe = region.querySelector('iframe[title="Preview of About us"]');
  if (!(iframe instanceof HTMLIFrameElement)) throw new Error("no preview frame");
  expect([...iframe.sandbox].sort()).toEqual([
    "allow-forms",
    "allow-popups",
    "allow-popups-to-escape-sandbox",
    "allow-same-origin",
    "allow-scripts",
  ]);
  expect(screen.getByRole("button", { name: "Preview" }).getAttribute("aria-pressed")).toBe("true");
  const separator = screen.getByRole("separator", { name: "Resize preview" });
  expect(separator.getAttribute("aria-valuenow")).toBe("60");

  // A drag to where the pane would take 90% of the area.
  const area = separator.parentElement?.getBoundingClientRect();
  if (area === undefined) throw new Error("no split area");
  const at = area.left + area.width * 0.1;
  fireEvent.pointerDown(separator, { pointerId: 1, clientX: area.left + area.width * 0.4 });
  fireEvent.pointerMove(separator, { pointerId: 1, clientX: at });
  fireEvent.pointerUp(separator, { pointerId: 1, clientX: at });
  expect(separator.getAttribute("aria-valuenow")).toBe("75");
  expect(stored()).toEqual({ open: true, width: 75 });

  await userEvent.click(screen.getByRole("button", { name: "Close preview" }));

  expect(screen.queryByRole("region", { name: "Preview" })).toBeNull();
  expect(stored()).toEqual({ open: false, width: 75 });
  expect(stub.navigations).toHaveLength(2);
  expect(stub.navigations[1]).toEqual({ to: path, opts: { replace: true } });
});

test("AC-APREV-17 a save-blocking problem stops the autosave and shows inline, focus stays", async () => {
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  const data = createDataStub({
    preview_url: () =>
      Promise.resolve({ url: "http://site.test/about?token=tok1", mode: "autosave-reload" }),
    leaf_update: () => Promise.resolve({ version: 2 }),
  });
  const form = leafForm("leaf.about@demo-en", {
    data,
    toasts: createToastStub(),
    texts: formTexts(t),
  });
  const srcs: string[] = [];
  const onLoad = new Set<() => void>();
  const frame: PreviewFrame = {
    get src() {
      return srcs.at(-1) ?? "";
    },
    set src(value: string) {
      srcs.push(value);
    },
    referrerPolicy: "",
    contentWindow: { postMessage: () => {} },
    addEventListener: (_type, listener) => {
      onLoad.add(listener);
    },
    removeEventListener: (_type, listener) => {
      onLoad.delete(listener);
    },
  };
  const controller = createPreviewController({ data, form, mayEdit: true, messages: null });
  controller.attach(frame);
  render(
    <FormProviders data={data}>
      <LeafFormView
        form={form}
        title="About us"
        readOnly={false}
        editShared
        groupName="Oxleaf Demo"
        leaf={form.leaf}
      />
    </FormProviders>,
  );
  await act(async () => {
    controller.open();
    await vi.advanceTimersByTimeAsync(0);
  });
  for (const listener of onLoad) listener();
  expect(controller.getState().phase).toBe("ready");
  const title = screen.getByRole("textbox", { name: "Title" });

  title.focus();
  fireEvent.change(title, { target: { value: "a".repeat(121) } });
  await act(async () => {
    await vi.advanceTimersByTimeAsync(3000);
  });

  expect(data.calls.filter((call) => call.kind === "dispatch")).toEqual([]);
  expect(srcs).toHaveLength(1);
  expect(title.getAttribute("aria-invalid")).toBe("true");
  expect(screen.getByText("Use 120 characters or fewer.")).toBeTruthy();
  expect(screen.queryByRole("region", { name: /to fix/ })).toBeNull();
  expect(document.activeElement).toBe(title);
  controller.destroy();
  form.destroy();
});
