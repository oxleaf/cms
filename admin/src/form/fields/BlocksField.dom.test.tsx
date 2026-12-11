import { cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeAll, beforeEach, expect, test, vi } from "vitest";
import { blockOf, contentTypeOf, fieldOf } from "../../data/schema";
import { createSessionStore, SessionContext } from "../../data/session";
import { setMessages } from "../../i18n";
import english from "../../i18n/locales/en.json";
import { createDataStub } from "../../../tests/stubs/data";
import { FormProviders } from "../../../tests/stubs/providers";
import { createRouterStub } from "../../../tests/stubs/router";
import { id, leafForm, uxDocument, uxSchema } from "../../../tests/ux";
import { CLIPBOARD_KEY } from "../blocks/clipboard";
import { LeafFormView } from "../LeafFormView";
import { createLeafForm, type LeafForm } from "../model";
import type { StoredBlock } from "../types";

beforeAll(() => {
  setMessages("en", english);
});

beforeEach(() => {
  localStorage.clear();
});

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

function renderForm(form: LeafForm, data?: ReturnType<typeof createDataStub>) {
  return render(
    <FormProviders {...(data === undefined ? {} : { data })}>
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
}

/** The blocks of a form's `blocks` field. */
function blocks(form: LeafForm): StoredBlock[] {
  return form.getValue("fields.blocks") as StoredBlock[];
}

/** A block of About us (`demo-en`) as "Copy" stores it. */
function copyFromAbout(uid: string): void {
  const about = uxDocument("leaf.about@demo-en");
  const find = (list: unknown): StoredBlock | undefined => {
    for (const block of (list ?? []) as StoredBlock[]) {
      if (block["_uid"] === uid) return block;
      for (const value of Object.values(block)) {
        const found = Array.isArray(value) ? find(value) : undefined;
        if (found !== undefined) return found;
      }
    }
    return undefined;
  };
  const block = find(about.fields["blocks"]);
  if (block === undefined) throw new Error(`no block ${uid}`);
  localStorage.setItem(
    CLIPBOARD_KEY,
    JSON.stringify({ type: block["_type"], block, copied_at: "2026-12-10T09:00:00Z" }),
  );
}

async function chooseAction(group: HTMLElement, label: string, action: string) {
  await userEvent.click(within(group).getByRole("button", { name: `Actions for ${label}` }));
  await userEvent.click(await screen.findByRole("menuitem", { name: action }));
}

test("Undo of a removed nested block puts it back in its own column after the parent block moved", async () => {
  const form = leafForm("leaf.about@demo-en");
  renderForm(form);
  await chooseAction(screen.getByRole("group", { name: "Text: Column two" }), "Text", "Remove");
  await screen.findByText("Text removed");
  await chooseAction(
    screen.getByRole("group", { name: "Columns: Column one" }),
    "Columns",
    "Move up",
  );
  expect(blocks(form).map((block) => block["_uid"])).toEqual([
    id("uid.aboutHero"),
    id("uid.aboutColumns"),
    id("uid.aboutText"),
    id("uid.aboutQuote"),
    id("uid.aboutCta"),
  ]);

  await userEvent.click(screen.getByRole("button", { name: "Undo" }));

  const columns = blocks(form)[1] as unknown as {
    columns: { _uid: string; content: StoredBlock[] }[];
  };
  expect(columns.columns[1]?.content.map((block) => block["_uid"])).toEqual([
    id("uid.aboutColumn2Text"),
    id("uid.aboutColumn2Image"),
  ]);
  expect(blocks(form)[2]).not.toHaveProperty("columns");
  form.destroy();
});

test("Undo of a removed nested block does nothing once its parent block is gone", async () => {
  const form = leafForm("leaf.about@demo-en");
  renderForm(form);
  await chooseAction(screen.getByRole("group", { name: "Text: Column two" }), "Text", "Remove");
  await screen.findByText("Text removed");
  await chooseAction(
    screen.getByRole("group", { name: "Columns: Column one" }),
    "Columns",
    "Remove",
  );
  await screen.findByText("Columns removed");
  const before = structuredClone(blocks(form));

  const textToast = screen
    .getAllByRole("status")
    .find((element) => element.textContent.includes("Text removed"));
  if (textToast === undefined) throw new Error("no toast");
  await userEvent.click(within(textToast).getByRole("button", { name: "Undo" }));

  expect(blocks(form)).toEqual(before);
  expect(blocks(form).some((block) => "columns" in block)).toBe(false);
  form.destroy();
});

test("Paste block looks up the references of the pasted block", async () => {
  const contact = id("leaf.contact");
  const data = createDataStub({
    ref_summaries: () =>
      Promise.resolve({
        leaves: {
          [contact]: {
            leaf: contact,
            title: "Contact",
            content_type: "page",
            path: "/contact",
            slug: "contact",
            status: "published",
            site: "demo-en",
            site_group: "demo",
          },
        },
        assets: {},
      }),
  });
  const form = leafForm("leaf.services@demo-en", { data });
  copyFromAbout(id("uid.aboutCta"));
  renderForm(form, data);

  await userEvent.click(screen.getByRole("button", { name: "Paste block" }));

  const pasted = await screen.findByRole("group", { name: "Call to action: Contact us" });
  await waitFor(() => {
    expect(within(pasted).getByText("Contact")).toBeTruthy();
  });
  expect(within(pasted).getByText("/contact")).toBeTruthy();
  expect(within(pasted).queryByText(contact)).toBeNull();
  const asked = data.calls.filter((call) => call.name === "ref_summaries");
  expect(asked.map((call) => (call.input as { leaves: string[] }).leaves)).toEqual([[contact]]);
  form.destroy();
});

test("a pasted image block shows the filename of its asset once the reference is looked up", async () => {
  const asset = id("asset.teamAda");
  const data = createDataStub({
    ref_summaries: () =>
      Promise.resolve({
        leaves: {},
        assets: {
          [asset]: {
            asset,
            filename: "team-ada.jpg",
            folder: "/",
            kind: "image",
            media_type: "image/jpeg",
            width: 800,
            height: 600,
            url: "http://localhost:8000/assets/team-ada.jpg",
            thumbnail_url: null,
            alt: "Ada",
            title: null,
          },
        },
      }),
  });
  const form = leafForm("leaf.services@demo-en", { data });
  copyFromAbout(id("uid.aboutColumn2Image"));
  renderForm(form, data);

  await userEvent.click(screen.getByRole("button", { name: "Paste block" }));

  expect(await screen.findByRole("group", { name: "Image: team-ada.jpg" })).toBeTruthy();
  form.destroy();
});

/** A user who may upload assets. */
const UPLOADER = {
  user: {
    id: id("user.ada"),
    name: "Ada Admin",
    email: "ada@oxleaf.test",
    admin_language: "en",
    theme: "system",
  },
  ui_state: { last_site: "demo-en", sidebar_collapsed: false, recent_leaves: [] },
  access: { capabilities: ["assets.view", "assets.upload"], sites: [] },
};

/** An `XMLHttpRequest` stand-in whose PUT succeeds a moment later. */
class PutRequest {
  status = 0;
  responseText = "";
  withCredentials = false;
  upload = { addEventListener: () => {} };
  #load: (() => void) | null = null;
  open() {}
  setRequestHeader() {}
  addEventListener(name: string, listener: () => void) {
    if (name === "load") this.#load = listener;
  }
  send() {
    setTimeout(() => {
      this.status = 204;
      this.#load?.();
    }, 0);
  }
}

const FIRST_BLOCK = "6a1f6d0e-3c1b-4f0a-9d55-2f1e7b9c0a01";
const SECOND_BLOCK = "6a1f6d0e-3c1b-4f0a-9d55-2f1e7b9c0a02";
const UPLOADED = "6a1f6d0e-3c1b-4f0a-9d55-2f1e7b9c0a03";

/**
 * About us (`demo-en`) with two image blocks: "First image" without an image, "Second image" with
 * `asset.teamAda`. The data stub answers an upload, and holds its `asset_create` until `finish`.
 */
function uploadSetup() {
  let finish: (() => void) | null = null;
  const data = createDataStub({
    upload_url: () =>
      Promise.resolve({
        upload: "u1",
        url: "http://localhost:8000/__oxleaf/assets/upload/u1?expires=1796130000&signature=ab12",
        method: "PUT",
        media_type: "image/png",
      }),
    asset_create: () =>
      new Promise((resolve) => {
        finish = () => {
          resolve({
            asset: {
              id: UPLOADED,
              filename: "new.png",
              folder: "",
              kind: "image",
              media_type: "image/png",
              width: 1,
              height: 1,
              url: "http://localhost:8000/assets/new.png",
              thumbnail_url: null,
              meta: {},
            },
          });
        };
      }),
  });
  const doc = uxDocument("leaf.about@demo-en");
  const form = createLeafForm({
    schema: uxSchema,
    contentType: doc.content_type,
    values: {
      slug: doc.slug ?? "",
      fields: {
        ...doc.fields,
        blocks: [
          { _type: "image", _uid: FIRST_BLOCK, image: null, caption: "First image" },
          {
            _type: "image",
            _uid: SECOND_BLOCK,
            image: id("asset.teamAda"),
            caption: "Second image",
          },
        ],
      },
    },
    baseVersion: doc.version,
    site: doc.site,
    leaf: doc.leaf,
    data,
  });
  vi.stubGlobal("XMLHttpRequest", PutRequest);
  render(
    <SessionContext.Provider value={createSessionStore(UPLOADER)}>
      <FormProviders data={data}>
        <LeafFormView
          form={form}
          title="Form"
          readOnly={false}
          editShared
          groupName="Oxleaf Demo"
          leaf={form.leaf}
        />
      </FormProviders>
    </SessionContext.Provider>,
  );
  return {
    form,
    data,
    finish: async () => {
      await waitFor(() => {
        expect(finish).not.toBeNull();
      });
      finish?.();
      // The upload has ended once its asset is in the reference store.
      await waitFor(() => {
        expect(form.refs.assets.has(UPLOADED)).toBe(true);
      });
    },
  };
}

/** Starts an upload of `name` in the asset field of a block. */
function startUpload(group: HTMLElement, name: string): void {
  const input = group.querySelector<HTMLInputElement>('input[type="file"]');
  if (input === null) throw new Error("no file input");
  const transfer = new DataTransfer();
  transfer.items.add(new File([new Uint8Array([137, 80, 78, 71])], name, { type: "image/png" }));
  input.files = transfer.files;
  input.dispatchEvent(new Event("change", { bubbles: true }));
}

test("an upload that ends after its block was removed changes no other block", async () => {
  const { form, finish } = uploadSetup();
  const first = screen.getByRole("group", { name: "Image: First image" });
  startUpload(first, "new.png");
  await chooseAction(first, "Image", "Remove");
  await screen.findByText("Image removed");
  const before = structuredClone(blocks(form));

  await finish();

  expect(blocks(form)).toEqual(before);
  expect(blocks(form)[0]?.["image"]).toBe(id("asset.teamAda"));
  form.destroy();
});

test("an upload that ends after its collapsed block moved lands in that block", async () => {
  const { form, finish } = uploadSetup();
  const first = screen.getByRole("group", { name: "Image: First image" });
  startUpload(first, "new.png");
  await userEvent.click(within(first).getByRole("button", { name: "Collapse Image" }));
  await chooseAction(first, "Image", "Move down");
  expect(blocks(form).map((block) => block["_uid"])).toEqual([SECOND_BLOCK, FIRST_BLOCK]);

  await finish();

  expect(blocks(form).map((block) => [block["_uid"], block["image"]])).toEqual([
    [SECOND_BLOCK, id("asset.teamAda")],
    [FIRST_BLOCK, UPLOADED],
  ]);
  form.destroy();
});

/** A quote block with an empty optional category (the relation the test's schema copy adds). */
function quoteBlock(uid: string, text: string) {
  return { _type: "quote", _uid: uid, quote: text, author: "", category: null };
}

test("Create and select in a relation field selects in that field's block after a newer version moved the block", async () => {
  // A copy of the UX schema in which a quote block has an optional relation to a category.
  const schema = structuredClone(uxSchema);
  const category = fieldOf(contentTypeOf(schema, "article"), "category");
  const quote = blockOf(schema, "quote");
  if (category === null || quote === null) throw new Error("no article.category or quote");
  quote.fields = [
    ...quote.fields,
    { ...category, required: false, shared: false, indexed: false, tab: null },
  ];
  const created = "33333333-3333-4333-8333-333333333333";
  const pending: ((answer: unknown) => void)[] = [];
  const data = createDataStub({
    leaf_search: () => Promise.resolve({ items: [], total: 0, page: 1, per_page: 20 }),
    leaf_create: () => Promise.resolve({ leaf: created, version: 1 }),
    ref_summaries: (input) =>
      ((input as { leaves?: string[] }).leaves ?? []).includes(created)
        ? new Promise((resolve) => {
            pending.push(resolve);
          })
        : Promise.resolve({ leaves: {}, assets: {} }),
  });
  const doc = uxDocument("leaf.about@demo-en");
  const form = createLeafForm({
    schema,
    contentType: doc.content_type,
    values: {
      slug: doc.slug ?? "",
      fields: {
        ...doc.fields,
        blocks: [quoteBlock(FIRST_BLOCK, "First"), quoteBlock(SECOND_BLOCK, "Second")],
      },
    },
    baseVersion: doc.version,
    site: doc.site,
    leaf: doc.leaf,
    data,
  });
  const router = createRouterStub();
  router.screenProps = () => ({ parent: { leaf: id("leaf.categories") } });
  const all = ["view", "edit", "translate", "publish", "delete", "move"];
  const session = createSessionStore({
    ...UPLOADER,
    access: {
      capabilities: [],
      sites: [
        {
          site: "demo-en",
          site_group: "demo",
          capabilities: [],
          leaf_actions: all,
          panels: [{ panel: "categories", leaf_actions: all }],
        },
      ],
    },
  });
  render(
    <SessionContext.Provider value={session}>
      <FormProviders data={data} router={router.router} schema={schema}>
        <LeafFormView
          form={form}
          title="Form"
          readOnly={false}
          editShared
          groupName="Oxleaf Demo"
          leaf={form.leaf}
        />
      </FormProviders>
    </SessionContext.Provider>,
  );
  const user = userEvent.setup();
  const first = screen.getByRole("group", { name: "Quote: First" });
  await user.click(within(first).getByRole("button", { name: "Choose category" }));
  await user.click(await screen.findByRole("button", { name: "Create new category" }));
  const slideOver = await screen.findByRole("dialog", { name: "Add category" });
  await user.type(within(slideOver).getByRole("textbox", { name: "Title" }), "Design");
  await user.click(within(slideOver).getByRole("button", { name: "Create and select" }));
  await waitFor(() => {
    expect(pending).toHaveLength(1);
  });

  // While the new leaf's summary loads, a newer version swaps the two blocks.
  form.loadDocument(
    {
      slug: doc.slug ?? "",
      fields: {
        ...form.values.fields,
        blocks: [quoteBlock(SECOND_BLOCK, "Second"), quoteBlock(FIRST_BLOCK, "First")],
      },
    },
    doc.version + 1,
  );
  pending[0]?.({
    leaves: {
      [created]: {
        leaf: created,
        title: "Design",
        content_type: "category",
        path: "/categories/design",
        status: "draft",
      },
    },
    assets: {},
  });
  await waitFor(() => {
    expect(screen.queryByRole("dialog", { name: "Add category" })).toBeNull();
  });

  expect(blocks(form).map((block) => [block["_uid"], block["category"]])).toEqual([
    [SECOND_BLOCK, null],
    [FIRST_BLOCK, created],
  ]);
  form.destroy();
});
