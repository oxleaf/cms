import { cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeAll, expect, test, vi } from "vitest";
import { AdminError } from "../../data/errors";
import { createSessionStore, SessionContext } from "../../data/session";
import { setMessages } from "../../i18n";
import english from "../../i18n/locales/en.json";
import View from "../../routes/asset.detail";
import LeafEdit from "../../routes/leaf.edit";
import { createDataStub, type Answer } from "../../../tests/stubs/data";
import { FormProviders } from "../../../tests/stubs/providers";
import { createRouterStub } from "../../../tests/stubs/router";
import { id, uxDocument } from "../../../tests/ux";
import { assetSummaryOf } from "../refs";

beforeAll(() => {
  setMessages("en", english);
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

const ADA_REF = { kind: "user", user: id("user.ada"), name: "Ada Admin" };
const PAULA_REF = { kind: "user", user: id("user.paula"), name: "Paula Publisher" };
const AT = "2026-12-01T12:00:00Z";
const ADA = {
  user: {
    id: id("user.ada"),
    name: "Ada Admin",
    email: "ada@oxleaf.test",
    admin_language: "en",
    theme: "system",
  },
  ui_state: { last_site: "demo-en", sidebar_collapsed: false, recent_leaves: [] },
  access: {
    capabilities: ["assets.view", "assets.upload", "assets.edit", "assets.delete"],
    sites: [],
  },
};
/** A translator: may write the alt text of `demo-nl` and only view that of `demo-en`. */
const TESS = {
  user: {
    id: id("user.tess"),
    name: "Tess Translator",
    email: "tess@oxleaf.test",
    admin_language: "en",
    theme: "system",
  },
  ui_state: { last_site: "demo-nl", sidebar_collapsed: false, recent_leaves: [] },
  access: { capabilities: ["assets.view", "assets.edit"], sites: [] },
};
const NO_USAGES = { total: 0, hidden: 0, items: [] };
/** How long a test waits to see that a reload changed nothing. */
const QUIET_MS = 50;

/**
 * `asset.office` as `asset_get` returns it: no alt text anywhere and an empty credit, unless
 * changed. For the translator only the two sites of Oxleaf Demo, of which `demo-nl` is editable.
 */
function office(
  changes: {
    version?: number;
    enAlt?: string;
    nlAlt?: string;
    credit?: string;
    translator?: boolean;
  } = {},
) {
  const changed =
    changes.enAlt !== undefined || changes.nlAlt !== undefined || changes.credit !== undefined;
  const meta: Record<string, { alt: string; title: string }> = {
    "demo-en": { alt: changes.enAlt ?? "", title: "" },
    "demo-nl": { alt: changes.nlAlt ?? "", title: "" },
  };
  if (changes.translator !== true) meta["brand-b-en"] = { alt: "", title: "" };
  return {
    id: id("asset.office"),
    version: changes.version ?? 1,
    filename: "office.png",
    folder: "images",
    kind: "image",
    file_type: "png",
    media_type: "image/png",
    size: 983040,
    width: 1600,
    height: 900,
    transformable: true,
    focal_point: { x: 50, y: 50 },
    credit: changes.credit ?? "",
    url: "http://localhost:8000/storage/oxleaf-assets/office.png",
    thumbnail_url: null,
    meta,
    editable_meta_sites:
      changes.translator === true ? ["demo-nl"] : ["demo-en", "demo-nl", "brand-b-en"],
    uploaded_by: ADA_REF,
    created_at: "2026-11-25T10:00:00Z",
    updated_by: changed ? PAULA_REF : ADA_REF,
    updated_at: changed ? AT : "2026-11-25T10:00:00Z",
    transforms: [],
  };
}

type Office = ReturnType<typeof office>;

/** The 409 of a save based on version 1, after Paula saved `version`. */
function stale(version = 2) {
  return new AdminError("stale_version", 409, "The asset changed since version 1.", {
    current_version: version,
    actor: PAULA_REF,
    at: AT,
  });
}

/** Answers with the next of `answers` on each call, the last one again once they run out. */
function inTurn(...answers: (() => Promise<unknown>)[]): Answer {
  let call = 0;
  return () => {
    const answer = answers[Math.min(call, answers.length - 1)];
    call += 1;
    return answer === undefined ? Promise.resolve({}) : answer();
  };
}

/** The asset detail of `asset` with the data stub's answers; `reload` reads the props again. */
function renderDetail(asset: Office, answers: Record<string, Answer>, session: typeof ADA = ADA) {
  const data = createDataStub(answers);
  const stub = createRouterStub({
    screen: "asset.detail",
    view: "asset.detail",
    params: { assetId: asset.id },
    props: { asset, usages: NO_USAGES },
  });
  // The order of guard changes and navigations, to see that "Go to Assets" leaves unguarded.
  const steps: string[] = [];
  stub.router.setGuard = vi.fn((guard: unknown) => {
    steps.push(guard === null ? "guard:none" : "guard:set");
  }) as typeof stub.router.setGuard;
  stub.router.navigate = vi.fn((to: string) => {
    steps.push(`navigate:${to}`);
    return Promise.resolve();
  }) as typeof stub.router.navigate;
  const store = createSessionStore(session);
  const tree = (current: Office) => (
    <FormProviders data={data} router={stub.router}>
      <SessionContext.Provider value={store}>
        <View props={{ asset: current, usages: NO_USAGES }} />
      </SessionContext.Provider>
    </FormProviders>
  );
  const { rerender } = render(tree(asset));
  return {
    data,
    steps,
    reload: (next: Office) => {
      rerender(tree(next));
    },
  };
}

const updates = (data: ReturnType<typeof createDataStub>) =>
  data.calls.filter((call) => call.name === "asset_update").map((call) => call.input);

const englishAlt = () =>
  screen.getByRole<HTMLInputElement>("textbox", { name: "English (Oxleaf Demo)" });

const conflictDialog = () =>
  screen.findByRole("alertdialog", { name: "This item changed while you were editing" });

test("AC-ASTATE-21 a stale asset save opens the conflict dialog with their alt text change and the three options", async () => {
  const props = { asset: office(), usages: { total: 0, hidden: 0, items: [] } };
  const data = createDataStub({
    asset_update: () => Promise.reject(stale()),
    asset_get: () => Promise.resolve(office({ version: 2, enAlt: "Office" })),
  });
  const stub = createRouterStub({
    screen: "asset.detail",
    view: "asset.detail",
    params: { assetId: id("asset.office") },
    props,
  });
  render(
    <FormProviders data={data} router={stub.router}>
      <SessionContext.Provider value={createSessionStore(ADA)}>
        <View props={props} />
      </SessionContext.Provider>
    </FormProviders>,
  );
  const user = userEvent.setup();

  await user.type(screen.getByRole("textbox", { name: "Credit" }), "Photo: Ada");
  await user.click(screen.getByRole("button", { name: "Save" }));

  const dialog = await conflictDialog();
  const update = data.calls.find((call) => call.name === "asset_update");
  expect(update?.input).toEqual({
    asset: id("asset.office"),
    base_version: 1,
    credit: "Photo: Ada",
  });
  expect(data.calls.some((call) => call.name === "asset_get")).toBe(true);
  const theirs = within(dialog).getByRole("list", { name: "Changed only by Paula Publisher" });
  expect(
    within(theirs)
      .getAllByRole("listitem")
      .map((item) => item.textContent),
  ).toEqual(["Alt text: English (Oxleaf Demo)"]);
  const both = within(dialog).getByRole("list", { name: "Changed by both of you" });
  expect(within(both).queryAllByRole("listitem")).toHaveLength(0);
  const options = within(dialog)
    .getAllByRole("button")
    .map((button) => button.textContent)
    .filter((name) => name !== "Cancel");
  expect(options).toEqual(["Merge changes", "Overwrite with mine", "Discard mine"]);
  expect(within(dialog).getAllByRole("button", { name: "Cancel" })).toHaveLength(1);
  // The edit stays in the form behind the modal dialog.
  expect(screen.getByRole("textbox", { name: "Credit", hidden: true })).toHaveProperty(
    "value",
    "Photo: Ada",
  );
});

test("AC-ASTATE-23 Merge changes on an asset takes their alt text, keeps my credit, and the next save is based on their version", async () => {
  const { data } = renderDetail(office(), {
    asset_update: inTurn(
      () => Promise.reject(stale()),
      () =>
        Promise.resolve({
          asset: office({ version: 3, enAlt: "Office", credit: "Photo: Ada" }),
        }),
    ),
    asset_get: () => Promise.resolve(office({ version: 2, enAlt: "Office" })),
  });
  const user = userEvent.setup();
  await user.type(screen.getByRole("textbox", { name: "Credit" }), "Photo: Ada");
  await user.click(screen.getByRole("button", { name: "Save" }));
  const dialog = await conflictDialog();

  await user.click(within(dialog).getByRole("button", { name: "Merge changes" }));

  await waitFor(() => {
    expect(dialog.isConnected).toBe(false);
  });
  expect(screen.getByRole<HTMLInputElement>("textbox", { name: "Credit" }).value).toBe(
    "Photo: Ada",
  );
  expect(
    screen.getByRole<HTMLInputElement>("textbox", { name: "English (Oxleaf Demo)" }).value,
  ).toBe("Office");
  expect(await screen.findByText("Merged. Review and save.")).toBeDefined();
  expect(updates(data)).toHaveLength(1);

  await user.click(screen.getByRole("button", { name: "Save" }));

  await waitFor(() => {
    expect(updates(data)).toHaveLength(2);
  });
  expect(updates(data)[1]).toEqual({
    asset: id("asset.office"),
    base_version: 2,
    credit: "Photo: Ada",
  });
});

test("AC-ASTATE-24 Overwrite with mine on an asset saves once more on their version, with only the alt text the user may write", async () => {
  const { data } = renderDetail(
    office({ translator: true }),
    {
      asset_update: inTurn(
        () => Promise.reject(stale()),
        () =>
          Promise.resolve({
            asset: office({ translator: true, version: 3, enAlt: "Office", nlAlt: "Ons kantoor" }),
          }),
      ),
      asset_get: () =>
        Promise.resolve(
          office({ translator: true, version: 2, enAlt: "Office", nlAlt: "Kantoor" }),
        ),
    },
    TESS,
  );
  const user = userEvent.setup();
  await user.type(screen.getByRole("textbox", { name: "Nederlands (Oxleaf Demo)" }), "Ons kantoor");
  await user.click(screen.getByRole("button", { name: "Save" }));
  const dialog = await conflictDialog();
  expect(
    within(within(dialog).getByRole("list", { name: "Changed by both of you" }))
      .getAllByRole("listitem")
      .map((item) => item.textContent),
  ).toEqual(["Alt text: Nederlands (Oxleaf Demo)"]);

  await user.click(within(dialog).getByRole("button", { name: "Overwrite with mine" }));

  await waitFor(() => {
    expect(updates(data)).toHaveLength(2);
  });
  expect(updates(data)[1]).toEqual({
    asset: id("asset.office"),
    base_version: 2,
    meta: { "demo-nl": { alt: "Ons kantoor" } },
  });
  expect(await screen.findByText("Asset saved")).toBeDefined();
  expect(
    screen.getByRole<HTMLInputElement>("textbox", { name: "English (Oxleaf Demo)" }).value,
  ).toBe("Office");
  expect(
    screen.getByRole<HTMLInputElement>("textbox", { name: "Nederlands (Oxleaf Demo)" }).value,
  ).toBe("Ons kantoor");

  await user.click(screen.getByRole("button", { name: "Save" }));

  expect(await screen.findByText("No changes to save")).toBeDefined();
  expect(updates(data)).toHaveLength(2);
});

test("AC-ASTATE-25 Discard mine on an asset loads their version and leaves a clean form", async () => {
  const { data } = renderDetail(office(), {
    asset_update: () => Promise.reject(stale()),
    asset_get: () => Promise.resolve(office({ version: 2, enAlt: "Office" })),
  });
  const user = userEvent.setup();
  await user.type(screen.getByRole("textbox", { name: "Credit" }), "Photo: Ada");
  await user.click(screen.getByRole("button", { name: "Save" }));
  const dialog = await conflictDialog();

  await user.click(within(dialog).getByRole("button", { name: "Discard mine" }));

  await waitFor(() => {
    expect(dialog.isConnected).toBe(false);
  });
  expect(screen.getByRole<HTMLInputElement>("textbox", { name: "Credit" }).value).toBe("");
  expect(
    screen.getByRole<HTMLInputElement>("textbox", { name: "English (Oxleaf Demo)" }).value,
  ).toBe("Office");

  await user.click(screen.getByRole("button", { name: "Save" }));

  expect(await screen.findByText("No changes to save")).toBeDefined();
  expect(updates(data)).toHaveLength(1);
});

test("AC-ASTATE-26 Cancel on an asset keeps my edit and base version, and the next stale save opens the dialog again", async () => {
  const { data } = renderDetail(office(), {
    asset_update: () => Promise.reject(stale()),
    asset_get: () => Promise.resolve(office({ version: 2, enAlt: "Office" })),
  });
  const user = userEvent.setup();
  await user.type(screen.getByRole("textbox", { name: "Credit" }), "Photo: Ada");
  await user.click(screen.getByRole("button", { name: "Save" }));
  const dialog = await conflictDialog();

  await user.click(within(dialog).getByRole("button", { name: "Cancel" }));

  await waitFor(() => {
    expect(dialog.isConnected).toBe(false);
  });
  expect(screen.getByRole<HTMLInputElement>("textbox", { name: "Credit" }).value).toBe(
    "Photo: Ada",
  );
  expect(
    screen.getByRole<HTMLInputElement>("textbox", { name: "English (Oxleaf Demo)" }).value,
  ).toBe("");

  await user.click(screen.getByRole("button", { name: "Save" }));

  expect(await conflictDialog()).toBeDefined();
  expect(updates(data)).toEqual([
    { asset: id("asset.office"), base_version: 1, credit: "Photo: Ada" },
    { asset: id("asset.office"), base_version: 1, credit: "Photo: Ada" },
  ]);
  expect(data.calls.filter((call) => call.name === "asset_get")).toHaveLength(2);
});

test("AC-ASTATE-27 a newer copy of the asset from a reload becomes the base of a clean form and is ignored by a dirty one", async () => {
  const { data, reload } = renderDetail(office(), {
    asset_update: () =>
      Promise.resolve({ asset: office({ version: 3, enAlt: "Office", credit: "Photo: Ada" }) }),
  });
  const user = userEvent.setup();

  reload(office({ version: 2, enAlt: "Office" }));

  await waitFor(() => {
    expect(englishAlt().value).toBe("Office");
  });

  await user.type(screen.getByRole("textbox", { name: "Credit" }), "Photo: Ada");
  reload(office({ version: 3, enAlt: "Our office" }));
  await new Promise((resolve) => setTimeout(resolve, QUIET_MS));

  expect(englishAlt().value).toBe("Office");
  expect(screen.getByRole<HTMLInputElement>("textbox", { name: "Credit" }).value).toBe(
    "Photo: Ada",
  );

  await user.click(screen.getByRole("button", { name: "Save" }));

  await waitFor(() => {
    expect(updates(data)).toHaveLength(1);
  });
  expect(updates(data)[0]).toEqual({
    asset: id("asset.office"),
    base_version: 2,
    credit: "Photo: Ada",
  });
});

test("AC-ASTATE-28 when their asset cannot be read the conflict dialog shows the load error with Try again", async () => {
  const { data } = renderDetail(office(), {
    asset_update: () => Promise.reject(stale()),
    asset_get: inTurn(
      () => Promise.reject(new AdminError("internal", 500, "failed")),
      () => Promise.resolve(office({ version: 2, enAlt: "Office" })),
    ),
  });
  const user = userEvent.setup();
  await user.type(screen.getByRole("textbox", { name: "Credit" }), "Photo: Ada");
  await user.click(screen.getByRole("button", { name: "Save" }));

  const dialog = await conflictDialog();
  expect(await within(dialog).findByText("Couldn't load the newer version.")).toBeDefined();
  for (const name of ["Merge changes", "Overwrite with mine", "Discard mine"]) {
    expect(within(dialog).getByRole<HTMLButtonElement>("button", { name }).disabled).toBe(true);
  }
  expect(screen.queryByText("Couldn't save. Your changes are still here.")).toBeNull();

  await user.click(within(dialog).getByRole("button", { name: "Try again" }));

  const theirs = await within(dialog).findByRole("list", {
    name: "Changed only by Paula Publisher",
  });
  expect(
    within(theirs)
      .getAllByRole("listitem")
      .map((item) => item.textContent),
  ).toEqual(["Alt text: English (Oxleaf Demo)"]);
  expect(data.calls.filter((call) => call.name === "asset_get")).toHaveLength(2);
});

test("AC-ASTATE-29 a save of an asset moved to the trash meanwhile opens the trashed dialog with Download my changes and Go to Assets", async () => {
  const { data, steps } = renderDetail(office(), {
    asset_update: () =>
      Promise.reject(
        new AdminError("trashed", 410, "trashed", { trashed_by: PAULA_REF, trashed_at: AT }),
      ),
  });
  const files: Blob[] = [];
  const names: string[] = [];
  vi.spyOn(URL, "createObjectURL").mockImplementation((blob) => {
    files.push(blob as Blob);
    return "blob:changes";
  });
  vi.spyOn(URL, "revokeObjectURL").mockImplementation(() => {});
  vi.spyOn(HTMLAnchorElement.prototype, "click").mockImplementation(function (
    this: HTMLAnchorElement,
  ) {
    names.push(this.download);
  });
  const user = userEvent.setup();
  await user.type(screen.getByRole("textbox", { name: "Credit" }), "Photo: Ada");
  await user.click(screen.getByRole("button", { name: "Save" }));

  const dialog = await screen.findByRole("alertdialog", {
    name: "This item was moved to the trash",
  });
  expect(dialog.textContent).toMatch(
    /Paula Publisher moved it to the trash at .+\. Your changes can't be saved\./,
  );
  expect(
    within(dialog)
      .getAllByRole("button")
      .map((button) => button.textContent),
  ).toEqual(["Download my changes", "Go to Assets"]);
  expect(screen.queryByText("Couldn't save. Your changes are still here.")).toBeNull();
  const calls = data.calls.length;

  await user.click(within(dialog).getByRole("button", { name: "Download my changes" }));

  expect(data.calls).toHaveLength(calls);
  expect(names).toEqual(["office-changes.json"]);
  const json = JSON.parse(await (files[0] as Blob).text()) as Record<string, unknown>;
  expect(json["asset"]).toBe(id("asset.office"));
  expect(json["base_version"]).toBe(1);
  expect(json["credit"]).toBe("Photo: Ada");

  await user.click(within(dialog).getByRole("button", { name: "Go to Assets" }));

  expect(steps.slice(-2)).toEqual(["guard:none", "navigate:/admin/assets?folder=images"]);
});

test("AC-ASTATE-33 in the alt text slide-over the trashed dialog offers Close, which keeps the leaf's edit screen and its form", async () => {
  const doc = uxDocument("leaf.helloOxleaf@demo-en");
  doc.fields["hero_image"] = id("asset.office");
  const props = {
    leaf: doc,
    access: { "demo-en": ["view", "edit", "publish", "delete", "move"] },
    breadcrumb: { panel: "blog", ancestors: [] },
    refs: {
      assets: {
        [id("asset.office")]: assetSummaryOf({ ...office(), kind: "image" as const }, "demo-en"),
      },
    },
    revision_count: 1,
  };
  const data = createDataStub({
    asset_get: () => Promise.resolve(office()),
    asset_update: () =>
      Promise.reject(
        new AdminError("trashed", 410, "trashed", { trashed_by: PAULA_REF, trashed_at: AT }),
      ),
  });
  const stub = createRouterStub({
    screen: "leaf.edit",
    view: "leaf.edit",
    params: { site: doc.site, leafId: doc.leaf },
    props,
  });
  const steps: string[] = [];
  stub.router.setGuard = vi.fn((guard: unknown) => {
    steps.push(guard === null ? "guard:none" : "guard:set");
  }) as typeof stub.router.setGuard;
  stub.router.navigate = vi.fn((to: string) => {
    steps.push(`navigate:${to}`);
    return Promise.resolve();
  }) as typeof stub.router.navigate;
  render(
    <FormProviders data={data} router={stub.router}>
      <SessionContext.Provider value={createSessionStore(ADA)}>
        <LeafEdit props={props} />
      </SessionContext.Provider>
    </FormProviders>,
  );
  const user = userEvent.setup();
  const title = screen.getByRole<HTMLInputElement>("textbox", { name: "Title" });
  await user.clear(title);
  await user.type(title, "Hello again");
  await user.click(screen.getByRole("button", { name: "Add alt text" }));
  const slideOver = await screen.findByRole("dialog", { name: "office.png" });
  await user.type(
    await within(slideOver).findByRole("textbox", { name: "English (Oxleaf Demo)" }),
    "Mountains",
  );
  await user.click(within(slideOver).getByRole("button", { name: "Save" }));

  const trashed = await screen.findByRole("alertdialog", {
    name: "This item was moved to the trash",
  });
  expect(
    within(trashed)
      .getAllByRole("button")
      .map((button) => button.textContent),
  ).toEqual(["Download my changes", "Close"]);
  const before = steps.length;

  await user.click(within(trashed).getByRole("button", { name: "Close" }));

  await waitFor(() => {
    expect(screen.queryByRole("dialog", { name: "office.png" })).toBeNull();
  });
  expect(screen.queryByRole("alertdialog")).toBeNull();
  expect(steps.slice(before)).toEqual([]);
  expect(stub.navigations).toEqual([]);
  expect(document.querySelector('[data-view="leaf.edit"]')).not.toBeNull();
  expect(screen.getByRole<HTMLInputElement>("textbox", { name: "Title" }).value).toBe(
    "Hello again",
  );
  expect(screen.getAllByRole("status").map((status) => status.textContent)).toContain(
    "Unsaved changes",
  );
  expect(data.calls.map((call) => call.name)).not.toContain("leaf_update");
});
