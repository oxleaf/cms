import { cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeAll, beforeEach, expect, test } from "vitest";
import { setMessages } from "../../i18n";
import english from "../../i18n/locales/en.json";
import { createDataStub } from "../../../tests/stubs/data";
import { FormProviders } from "../../../tests/stubs/providers";
import { id, leafForm, uxDocument } from "../../../tests/ux";
import { CLIPBOARD_KEY } from "../blocks/clipboard";
import { LeafFormView } from "../LeafFormView";
import type { LeafForm } from "../model";
import type { StoredBlock } from "../types";

beforeAll(() => {
  setMessages("en", english);
});

beforeEach(() => {
  localStorage.clear();
});

afterEach(() => {
  cleanup();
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
