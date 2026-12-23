import { Editor } from "@tiptap/core";
import { cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import type { ReactNode } from "react";
import { afterEach, beforeAll, beforeEach, expect, test, vi } from "vitest";
import { contentTypeOf, fieldOf, type SchemaDescription } from "../data/schema";
import { createLeafForm, type LeafForm } from "../form/model";
import { LeafFormView } from "../form/LeafFormView";
import { validate } from "../form/validation";
import { setMessages, t } from "../i18n";
import english from "../i18n/locales/en.json";
import { assetSummaryOf } from "../form/refs";
import { extractReferences } from "../preview/refs";
import { createDataStub } from "../../tests/stubs/data";
import { FormProviders } from "../../tests/stubs/providers";
import { id, uxDocument, uxSchema, vectors, videoSchema, type DocumentName } from "../../tests/ux";
import { buildExtensions } from "./extensions";
import { LinkEditorContext, type LinkEditorOverride } from "./linkEditor";
import { normalizeDoc } from "./normalize";
import { profileNodes, profileOf, richTextCatalog } from "./profile";

beforeAll(() => {
  setMessages("en", english);
});

beforeEach(() => {
  localStorage.clear();
});

afterEach(() => {
  cleanup();
});

const MOD = /Mac|iPhone|iPad/.test(navigator.platform) ? "Meta" : "Control";

/** How long an untouched editor is watched for a write. */
const UNTOUCHED_MS = 100;

/** The next animation frame, after which the field has written what the editor holds. */
function frame(): Promise<void> {
  return new Promise((resolve) => {
    requestAnimationFrame(() => {
      resolve();
    });
  });
}

function bodyProfile(schema: SchemaDescription = uxSchema) {
  const field = fieldOf(contentTypeOf(schema, "article"), "body");
  if (field === null) throw new Error("no article.body");
  return profileOf(field);
}

/** A form on a document snapshot, with its fields changed by `patch`. */
function formOn(
  name: DocumentName,
  options: {
    schema?: SchemaDescription;
    patch?: (fields: Record<string, unknown>) => void;
    data?: ReturnType<typeof createDataStub>;
  } = {},
): LeafForm {
  const doc = uxDocument(name);
  options.patch?.(doc.fields);
  return createLeafForm({
    schema: options.schema ?? uxSchema,
    contentType: doc.content_type,
    values: { slug: doc.slug ?? "", fields: doc.fields },
    baseVersion: doc.version,
    site: doc.site,
    leaf: doc.leaf,
    data: options.data ?? null,
  });
}

function renderForm(
  form: LeafForm,
  options: {
    schema?: SchemaDescription;
    data?: ReturnType<typeof createDataStub>;
    linkEditor?: LinkEditorOverride;
  } = {},
) {
  const view: ReactNode = (
    <LeafFormView
      form={form}
      title="Form"
      readOnly={false}
      editShared
      groupName="Oxleaf Demo"
      leaf={form.leaf}
    />
  );
  return render(
    <FormProviders
      {...(options.data === undefined ? {} : { data: options.data })}
      schema={options.schema ?? uxSchema}
    >
      {options.linkEditor === undefined ? (
        view
      ) : (
        <LinkEditorContext.Provider value={options.linkEditor}>{view}</LinkEditorContext.Provider>
      )}
    </FormProviders>,
  );
}

/**
 * How long the first editor of a file may take to appear. The field loads its editor as a lazy
 * chunk, and React reveals content that suspended no sooner than 300 ms after the skeleton it
 * replaces; with the chunk's first load on top, that is about a second while the whole suite runs,
 * which the default wait of one second does not always cover.
 */
const EDITOR_LOAD_MS = 5000;

/** The editable area of a rich text field, once its editor has loaded. */
async function editable(name: string, within_: HTMLElement = document.body): Promise<HTMLElement> {
  return within(within_).findByRole("textbox", { name }, { timeout: EDITOR_LOAD_MS });
}

/** The editor behind an editable area. */
function editorOf(element: HTMLElement): Editor {
  const editor = (element as HTMLElement & { editor?: Editor }).editor;
  if (editor === undefined) throw new Error("no editor on the element");
  return editor;
}

/**
 * Puts the cursor at the end of an editable area and waits for its focus: Tiptap moves the DOM
 * focus in the next animation frame, and a key pressed before it does not reach the editor.
 */
async function focusEnd(area: HTMLElement): Promise<void> {
  editorOf(area).commands.focus("end");
  await frame();
  expect(document.activeElement).toBe(area);
}

/**
 * Types `text` at the selection the way the editor receives typed characters: through its text
 * input handlers (where input rules run), else as an insertion.
 */
function typeInto(editor: Editor, text: string): void {
  for (const character of text) {
    const { from, to } = editor.state.selection;
    const insert = () => editor.state.tr.insertText(character, from, to);
    const handled = editor.view.someProp("handleTextInput", (handler) =>
      handler(editor.view, from, to, character, insert),
    );
    if (handled !== true) editor.view.dispatch(insert());
  }
}

/** Selects the first occurrence of `text` in the editor's document. */
function select(editor: Editor, text: string): void {
  let from = -1;
  editor.state.doc.descendants((node, pos) => {
    if (from >= 0 || !node.isText) return from < 0;
    const at = node.text?.indexOf(text) ?? -1;
    if (at >= 0) from = pos + at;
    return false;
  });
  if (from < 0) throw new Error(`no ${text}`);
  editor.commands.setTextSelection({ from, to: from + text.length });
  editor.view.focus();
}

test("AC-AFORM-35 the editor's nodes and marks are the profile's, and the toolbar shows its controls in order", async () => {
  const profile = bodyProfile();
  const { markOrder, schemes } = richTextCatalog(uxSchema);
  const editor = new Editor({
    element: document.createElement("div"),
    extensions: buildExtensions(profile, markOrder, schemes),
  });
  expect(Object.keys(editor.schema.nodes).sort()).toEqual(profileNodes(profile).sort());
  expect(Object.keys(editor.schema.marks).sort()).toEqual([...profile.marks].sort());
  editor.destroy();

  const form = formOn("leaf.helloOxleaf@demo-en");
  renderForm(form);
  await editable("Body");
  const toolbar = screen.getByRole("toolbar", { name: "Formatting for Body" });
  expect(
    within(toolbar)
      .getAllByRole("button")
      .map((button) => button.getAttribute("aria-label")),
  ).toEqual([
    "Bold",
    "Italic",
    "Heading 2",
    "Heading 3",
    "Bulleted list",
    "Numbered list",
    "Quote",
    "Link",
    "Line break",
  ]);
  form.destroy();
});

test("AC-AFORM-36 a profile without headings and links offers neither, and typed or pasted content has neither", async () => {
  const schema = structuredClone(uxSchema);
  const body = fieldOf(contentTypeOf(schema, "article"), "body");
  if (body === null) throw new Error("no article.body");
  const options = body.options as Record<string, unknown>;
  options["nodes"] = (options["nodes"] as string[]).filter((node) => node !== "heading");
  options["marks"] = (options["marks"] as string[]).filter((mark) => mark !== "link");
  options["heading_levels"] = [];
  options["link_types"] = [];
  const form = formOn("leaf.helloOxleaf@demo-en", { schema });
  renderForm(form, { schema });
  const area = await editable("Body");
  const toolbar = screen.getByRole("toolbar", { name: "Formatting for Body" });
  for (const name of ["Heading 2", "Heading 3", "Link"]) {
    expect(within(toolbar).queryByRole("button", { name })).toBeNull();
  }

  const editor = editorOf(area);
  editor.commands.focus("end");
  editor.commands.enter();
  typeInto(editor, "## Title");
  const html =
    '<h2>Big</h2><p>ok <a href="https://example.com">link</a> <script>alert(1)</script></p>';
  const clipboard = new DataTransfer();
  clipboard.setData("text/html", html);
  clipboard.setData("text/plain", "Big ok link");
  area.dispatchEvent(
    new ClipboardEvent("paste", { clipboardData: clipboard, bubbles: true, cancelable: true }),
  );
  await frame();
  await frame();

  const value = JSON.stringify(form.getValue("fields.body"));
  expect(value).not.toContain('"type":"heading"');
  expect(value).not.toContain('"type":"link"');
  const text = editor.getText();
  expect(text).toContain("## Title");
  expect(text).toContain("Big");
  expect(text).toContain("ok link");
  expect(text).not.toContain("alert(1)");
  expect(area.querySelector("script")).toBeNull();
  form.destroy();
});

test("AC-AFORM-37 Mod+B makes the selection bold, in the profile's mark order, and again makes the form clean", async () => {
  const form = formOn("leaf.helloOxleaf@demo-en");
  renderForm(form);
  const area = await editable("Body");
  const editor = editorOf(area);
  select(editor, "Welcome");
  await userEvent.keyboard(`{${MOD}>}b{/${MOD}}`);
  await frame();

  expect(screen.getByRole("button", { name: "Bold" }).getAttribute("aria-pressed")).toBe("true");
  const doc = normalizeDoc(form.getValue("fields.body")) as {
    content: { content: { text: string; marks?: unknown[] }[] }[];
  };
  const paragraph = doc.content[0]?.content ?? [];
  expect(paragraph[0]).toEqual({ type: "text", text: "Welcome", marks: [{ type: "bold" }] });
  expect(paragraph[1]).toEqual({ type: "text", text: " to Oxleaf." });
  expect(form.getState().dirty).toBe(true);

  await userEvent.keyboard(`{${MOD}>}b{/${MOD}}`);
  await frame();
  expect(form.getState().dirty).toBe(false);
  form.destroy();
});

test("AC-AFORM-38 normalizeDoc gives each rich text vector its canonical document", () => {
  expect(vectors.richtext.length).toBeGreaterThanOrEqual(5);
  for (const vector of vectors.richtext) {
    expect(normalizeDoc(vector.input), vector.id).toEqual(vector.canonical);
  }
});

test("AC-AFORM-40 an untouched editor writes nothing, and typing and deleting a character leaves the form clean", async () => {
  for (const vector of vectors.richtext) {
    const form = formOn("leaf.helloOxleaf@demo-en", {
      patch: (fields) => {
        fields["body"] = structuredClone(vector.canonical);
      },
    });
    const loaded = form.getValue("fields.body");
    renderForm(form);
    const area = await editable("Body");
    await new Promise((resolve) => setTimeout(resolve, UNTOUCHED_MS));
    expect(form.getValue("fields.body"), vector.id).toBe(loaded);
    expect(form.getState().dirty, vector.id).toBe(false);

    await focusEnd(area);
    await userEvent.keyboard("x");
    await frame();
    expect(form.getState().dirty, vector.id).toBe(true);
    await userEvent.keyboard("{Backspace}");
    await frame();
    expect(normalizeDoc(form.getValue("fields.body")), vector.id).toEqual(vector.canonical);
    expect(form.getState().dirty, vector.id).toBe(false);
    form.destroy();
    cleanup();
  }
});

test("AC-AFORM-41 an emptied editor writes the empty value, and an emptied required text is a publish problem", async () => {
  const article = formOn("leaf.helloOxleaf@demo-en");
  renderForm(article);
  const area = await editable("Body");
  await focusEnd(area);
  await userEvent.keyboard(`{${MOD}>}a{/${MOD}}{Backspace}`);
  await frame();
  const defaultBody = fieldOf(contentTypeOf(uxSchema, "article"), "body")?.default;
  expect(form_value(article)).toEqual(defaultBody);
  article.destroy();
  cleanup();

  const about = formOn("leaf.about@demo-en");
  renderForm(about);
  const group = screen.getByRole("group", {
    name: "Text: We are a small team building a fast CMS.",
  });
  const text = await editable("Body", group);
  await focusEnd(text);
  await userEvent.keyboard(`{${MOD}>}a{/${MOD}}{Backspace}`);
  await frame();
  const problems = validate(uxSchema, "page", about.values, about.refs).filter(
    (problem) =>
      problem.path.length === 3 &&
      "uid" in (problem.path[1] ?? {}) &&
      (problem.path[1] as { uid: string }).uid === id("uid.aboutText"),
  );
  expect(problems).toHaveLength(1);
  expect(problems[0]?.key).toBe("validation.required");
  expect(problems[0]?.tier).toBe("publish");
  expect(problems[0]?.path[2]).toEqual({ field: "body" });
  about.destroy();
});

function form_value(form: LeafForm): unknown {
  return form.getValue("fields.body");
}

test("AC-AFORM-42 an internal link from the link editor is a leaf reference on the selection", async () => {
  const contact = id("leaf.contact");
  const data = createDataStub({
    ref_summaries: () =>
      Promise.resolve({
        leaves: { [contact]: { leaf: contact, title: "Contact", path: "/contact" } },
        assets: {},
      }),
  });
  const form = formOn("leaf.helloOxleaf@demo-en", { data });
  const linkEditor: LinkEditorOverride = () =>
    Promise.resolve({ action: "apply", link: { type: "page", leaf: contact } });
  renderForm(form, { data, linkEditor });
  const area = await editable("Body");
  select(editorOf(area), "Welcome");
  await userEvent.click(screen.getByRole("button", { name: "Link" }));
  await frame();
  await frame();

  const doc = form.getValue("fields.body") as {
    content: {
      content: { text: string; marks?: { type: string; attrs?: Record<string, unknown> }[] }[];
    }[];
  };
  const welcome = doc.content[0]?.content.find((node) => node.text === "Welcome");
  const link = welcome?.marks?.find((mark) => mark.type === "link");
  expect(link).toBeDefined();
  const values = Object.values(link?.attrs ?? {});
  expect(values).toContain(contact);
  expect(
    values.some(
      (entry) => typeof entry === "string" && (entry.startsWith("http") || entry.startsWith("/")),
    ),
  ).toBe(false);
  expect(extractReferences(form.values.fields, uxSchema, "article").leaves).toContain(contact);
  await waitFor(() => {
    expect(
      data.calls.some(
        (call) =>
          call.name === "ref_summaries" &&
          ((call.input as { leaves?: string[] }).leaves ?? []).includes(contact),
      ),
    ).toBe(true);
  });
  form.destroy();
});

test("the field and rich text popover pick an asset, retain its reference and support new tabs", async () => {
  const asset = id("asset.priceList");
  const row = {
    id: asset,
    filename: "price-list.pdf",
    folder: "",
    kind: "document",
    media_type: "application/pdf",
    width: null,
    height: null,
    url: "/files/price-list.pdf",
    thumbnail_url: null,
    meta: { "demo-en": { alt: "", title: "Prices" } },
  };
  const data = createDataStub({
    asset_list: () => Promise.resolve({ items: [row], total: 1 }),
  });
  const form = formOn("leaf.helloOxleaf@demo-en", { data });
  renderForm(form, { data });
  const pick = async (control: HTMLElement) => {
    const editor = within(control);
    await userEvent.click(editor.getByRole("radio", { name: "Asset" }));
    await userEvent.click(editor.getByRole("button", { name: "Choose asset" }));
    const picker = await screen.findByRole("dialog", { name: "Choose asset" });
    await userEvent.click(await within(picker).findByRole("option", { name: row.filename }));
    await userEvent.click(within(picker).getByRole("button", { name: "Choose" }));
    await editor.findByText(row.filename);
    await userEvent.click(editor.getByRole("checkbox", { name: "Open in a new tab" }));
  };
  const area = await editable("Body");
  const field = screen.getByRole("group", { name: "Call to action link" });
  await pick(field);
  const target = { type: "asset", asset, new_tab: true };
  expect(form.getValue("fields.cta")).toEqual({ ...target, text: null });
  expect(extractReferences(form.values.fields, uxSchema, "article").assets).toContain(asset);
  await userEvent.click(within(field).getByRole("button", { name: "Remove" }));
  expect(form.getValue("fields.cta")).toBeNull();
  select(editorOf(area), "Welcome");
  await userEvent.click(screen.getByRole("button", { name: "Link" }));
  const popover = await screen.findByRole("dialog", { name: "Link" });
  await pick(popover);
  await userEvent.click(within(popover).getByRole("button", { name: "Apply" }));
  await waitFor(() => {
    expect(extractReferences(form.values.fields, uxSchema, "article").assets).toContain(asset);
  });
  expect(form.getValue("fields.body")).toMatchObject({
    content: [
      {
        content: [
          { text: "Welcome", marks: [{ type: "link", attrs: target }] },
          { text: " to Oxleaf." },
        ],
      },
    ],
  });
  form.destroy();
});

test("a page keeps its query and new tab when switching link types", async () => {
  const leaf = id("leaf.about");
  const form = formOn("leaf.helloOxleaf@demo-en", {
    patch: (fields) => {
      fields["cta"] = { type: "page", leaf, text: "More" };
    },
  });
  renderForm(form);
  const field = within(screen.getByRole("group", { name: "Call to action link" }));
  const suffix = field.getByRole("textbox", { name: "Page anchor or query (optional)" });
  await userEvent.type(suffix, " ?view=all#intro ");
  await userEvent.click(field.getByRole("checkbox", { name: "Open in a new tab" }));
  await userEvent.click(field.getByRole("radio", { name: "URL" }));
  await userEvent.type(field.getByRole("textbox", { name: "URL" }), " #top ");
  expect(form.getValue("fields.cta")).toEqual({
    type: "url",
    url: "#top",
    text: "More",
    new_tab: false,
  });
  await userEvent.click(field.getByRole("radio", { name: "Page" }));
  expect(form.getValue("fields.cta")).toEqual({
    type: "page",
    leaf,
    suffix: "?view=all#intro",
    text: "More",
    new_tab: true,
  });
  form.destroy();
});

test("AC-AFORM-43 content the profile no longer allows makes the field read only and keeps its value", async () => {
  const callout = {
    type: "callout",
    content: [{ type: "paragraph", content: [{ type: "text", text: "Note" }] }],
  };
  const form = formOn("leaf.helloOxleaf@demo-en", {
    patch: (fields) => {
      (fields["body"] as { content: unknown[] }).content.push(callout);
    },
  });
  const loaded = JSON.stringify(form.getValue("fields.body"));
  renderForm(form);
  await userEvent.type(screen.getByRole("textbox", { name: "Title" }), "!");

  expect(screen.queryByRole("textbox", { name: "Body" })).toBeNull();
  expect(screen.getByText(t("richtext.unsupported"))).toBeTruthy();
  expect(screen.getByText("Note")).toBeTruthy();
  expect(JSON.stringify(form.toSaveInput().fields["body"])).toBe(loaded);
  form.destroy();
});

/** A schema whose `article.body` also allows underline, strike, code, code blocks and rules. */
function schemaWithOptIns(): SchemaDescription {
  const schema = structuredClone(uxSchema);
  const body = fieldOf(contentTypeOf(schema, "article"), "body");
  if (body === null) throw new Error("no article.body");
  const options = body.options as Record<string, unknown>;
  options["marks"] = [...(options["marks"] as string[]), "underline", "strike", "code"];
  options["nodes"] = [...(options["nodes"] as string[]), "codeBlock", "horizontalRule"];
  return schema;
}

test("opt-in marks and nodes the profile allows load into the editor, and typing keeps them", async () => {
  const schema = schemaWithOptIns();
  const profile = bodyProfile(schema);
  const { markOrder, schemes } = richTextCatalog(schema);
  const bare = new Editor({
    element: document.createElement("div"),
    extensions: buildExtensions(profile, markOrder, schemes),
  });
  expect(Object.keys(bare.schema.nodes).sort()).toEqual(profileNodes(profile).sort());
  expect(Object.keys(bare.schema.marks).sort()).toEqual([...profile.marks].sort());
  bare.destroy();

  const optIns = [
    {
      type: "paragraph",
      content: [
        { type: "text", text: "Under", marks: [{ type: "underline" }] },
        { type: "text", text: " struck", marks: [{ type: "strike" }] },
        { type: "text", text: " code", marks: [{ type: "code" }] },
      ],
    },
    {
      type: "codeBlock",
      attrs: { language: "rust" },
      content: [{ type: "text", text: "fn main() {}" }],
    },
    { type: "horizontalRule" },
    { type: "paragraph", content: [{ type: "text", text: "End" }] },
  ];
  const form = formOn("leaf.helloOxleaf@demo-en", {
    schema,
    patch: (fields) => {
      (fields["body"] as { content: unknown[] }).content.push(...optIns);
    },
  });
  renderForm(form, { schema });
  const area = await editable("Body");
  expect(area.querySelector("u")?.textContent).toBe("Under");
  expect(area.querySelector("s")?.textContent).toBe(" struck");
  expect(area.querySelector("pre")?.textContent).toBe("fn main() {}");
  expect(area.querySelector("hr")).not.toBeNull();

  const editor = editorOf(area);
  editor.commands.focus("end");
  typeInto(editor, "!");
  await frame();
  await frame();

  const saved = normalizeDoc(form.toSaveInput().fields["body"]) as { content: unknown[] };
  expect(saved.content.slice(-optIns.length)).toEqual(
    (normalizeDoc({ type: "doc", content: optIns }) as { content: unknown[] }).content.map(
      (block, index) =>
        index === optIns.length - 1
          ? { type: "paragraph", content: [{ type: "text", text: "End!" }] }
          : block,
    ),
  );
  form.destroy();
});

test("a document the editor cannot hold makes the field read only and keeps its value", async () => {
  // Every type is in the profile, but a paragraph cannot hold a blockquote.
  const misplaced = {
    type: "paragraph",
    content: [
      {
        type: "blockquote",
        content: [{ type: "paragraph", content: [{ type: "text", text: "Nested" }] }],
      },
    ],
  };
  const form = formOn("leaf.helloOxleaf@demo-en", {
    patch: (fields) => {
      (fields["body"] as { content: unknown[] }).content.push(misplaced);
    },
  });
  const loaded = JSON.stringify(form.getValue("fields.body"));
  renderForm(form);

  expect(await screen.findByText(t("richtext.unsupported"))).toBeTruthy();
  expect(screen.queryByRole("textbox", { name: "Body" })).toBeNull();
  expect(screen.getByText(/Nested/)).toBeTruthy();
  await userEvent.type(screen.getByRole("textbox", { name: "Title" }), "!");
  expect(JSON.stringify(form.toSaveInput().fields["body"])).toBe(loaded);
  form.destroy();
});

test("a value replaced from outside that the editor cannot hold makes the field read only", async () => {
  const form = formOn("leaf.helloOxleaf@demo-en");
  renderForm(form);
  await editable("Body");
  const misplaced = {
    type: "doc",
    content: [{ type: "paragraph", content: [{ type: "paragraph" }] }],
  };
  form.setValue("fields.body", misplaced);

  expect(await screen.findByText(t("richtext.unsupported"))).toBeTruthy();
  expect(screen.queryByRole("textbox", { name: "Body" })).toBeNull();
  await frame();
  await frame();
  expect(form.getValue("fields.body")).toBe(misplaced);
  form.destroy();
});

test("AC-AFORM-44 a burst of transactions in one frame is one write", async () => {
  const form = formOn("leaf.helloOxleaf@demo-en");
  renderForm(form);
  const area = await editable("Body");
  const editor = editorOf(area);
  editor.commands.focus("end");
  await frame();
  const spy = vi.spyOn(form.api, "setFieldValue");
  const typed = "abcdefghijklmnopqrst";
  for (const character of typed) editor.view.dispatch(editor.state.tr.insertText(character));
  await frame();
  await frame();

  expect(spy).toHaveBeenCalledTimes(1);
  const written = spy.mock.calls[0]?.[1];
  const text = (written as { content: { content?: { text?: string }[] }[] }).content
    .flatMap((block) => block.content ?? [])
    .map((node) => node.text ?? "")
    .join("");
  expect(text.endsWith(typed)).toBe(true);
  spy.mockRestore();
  form.destroy();
});

test("AC-AFORM-45 a value replaced from outside becomes the editor's content without a write", async () => {
  const form = formOn("leaf.helloOxleaf@demo-en");
  renderForm(form);
  const area = await editable("Body");
  const spy = vi.spyOn(form.api, "setFieldValue");
  const agent = {
    type: "doc",
    content: [{ type: "paragraph", content: [{ type: "text", text: "Agent edit" }] }],
  };
  form.setValue("fields.body", agent);
  const dirty = form.getState().dirty;
  await waitFor(() => {
    expect(area.textContent).toBe("Agent edit");
  });
  await frame();
  await frame();

  expect(spy.mock.calls.filter(([name]) => name === "fields.body")).toHaveLength(1);
  expect(form.getValue("fields.body")).toBe(agent);
  expect(form.getState().dirty).toBe(dirty);
  spy.mockRestore();
  form.destroy();
});

/** The `image` nodes of a rich text document, in document order. */
function imageNodes(doc: unknown): unknown[] {
  const found: unknown[] = [];
  const visit = (node: unknown) => {
    if (typeof node !== "object" || node === null) return;
    if ((node as { type?: unknown }).type === "image") found.push(node);
    const children = (node as { content?: unknown }).content;
    if (Array.isArray(children)) for (const child of children) visit(child);
  };
  visit(doc);
  return found;
}

test("AC-AFORM-49 Image inserts the picked asset as an image node that shows its thumbnail, and a cancelled picker inserts nothing", async () => {
  const schema = structuredClone(uxSchema);
  const body = fieldOf(contentTypeOf(schema, "article"), "body");
  if (body === null) throw new Error("no article.body");
  const options = body.options as Record<string, unknown>;
  options["nodes"] = [...(options["nodes"] as string[]), "image"];
  const asset = id("asset.teamAda");
  const thumbnail = "data:image/gif;base64,R0lGODlhAQABAAAAACw=";
  const row = {
    id: asset,
    filename: "team-ada.jpg",
    folder: "",
    kind: "image",
    media_type: "image/jpeg",
    width: 1,
    height: 1,
    url: thumbnail,
    thumbnail_url: thumbnail,
    meta: { "demo-en": { alt: "Ada at work", title: "" } },
  };
  const doc = uxDocument("leaf.helloOxleaf@demo-en");
  const data = createDataStub({
    asset_list: () => Promise.resolve({ items: [row], total: 1 }),
    leaf_update: () => Promise.resolve({ version: doc.version + 1 }),
  });
  const form = formOn("leaf.helloOxleaf@demo-en", { schema, data });
  renderForm(form, { schema, data });
  const area = await editable("Body");
  await focusEnd(area);
  const toolbar = screen.getByRole("toolbar", { name: "Formatting for Body" });
  const pickerName = t("relation.choose", { label: t("richtext.image") });

  await userEvent.click(within(toolbar).getByRole("button", { name: "Image" }));
  const cancelled = await screen.findByRole("dialog", { name: pickerName });
  await within(cancelled).findByRole("option", { name: "team-ada.jpg" });
  await userEvent.click(within(cancelled).getByRole("button", { name: "Cancel" }));
  await waitFor(() => {
    expect(screen.queryByRole("dialog", { name: pickerName })).toBeNull();
  });
  await frame();
  await frame();
  expect(area.querySelector("figure[data-oxleaf-image]")).toBeNull();
  expect(imageNodes(form.getValue("fields.body"))).toEqual([]);
  expect(form.dirty).toBe(false);

  await userEvent.click(within(toolbar).getByRole("button", { name: "Image" }));
  const picker = await screen.findByRole("dialog", { name: pickerName });
  await userEvent.click(await within(picker).findByRole("option", { name: "team-ada.jpg" }));
  await userEvent.click(within(picker).getByRole("button", { name: "Choose" }));
  await waitFor(() => {
    expect(area.querySelector(`figure[data-oxleaf-image="${asset}"] img`)).not.toBeNull();
  });
  const img = area.querySelector(`figure[data-oxleaf-image="${asset}"] img`);
  expect(img?.getAttribute("src")).toBe(thumbnail);
  expect(img?.getAttribute("alt")).toBe("Ada at work");
  await frame();
  expect(await form.saveNow()).toBe(true);
  const updates = data.calls.filter((call) => call.name === "leaf_update");
  expect(updates).toHaveLength(1);
  const input = updates[0]?.input as { fields: { body: unknown } } | undefined;
  if (input === undefined) throw new Error("no leaf_update");
  const saved = input.fields.body;
  expect(imageNodes(saved)).toEqual([{ type: "image", attrs: { asset } }]);
  form.destroy();
  cleanup();

  // The stored node loads again: the editor shows the thumbnail and writes nothing.
  const reloaded = createLeafForm({
    schema,
    contentType: doc.content_type,
    values: { slug: doc.slug ?? "", fields: { ...doc.fields, body: saved } },
    baseVersion: doc.version + 1,
    site: doc.site,
    leaf: doc.leaf,
    refs: { assets: { [asset]: assetSummaryOf(row as never, doc.site) } },
  });
  renderForm(reloaded, { schema });
  const again = await editable("Body");
  expect(again.querySelector(`figure[data-oxleaf-image="${asset}"] img`)?.getAttribute("src")).toBe(
    thumbnail,
  );
  await new Promise((resolve) => setTimeout(resolve, UNTOUCHED_MS));
  expect(reloaded.getValue("fields.body")).toBe(saved);
  expect(reloaded.dirty).toBe(false);
  reloaded.destroy();
});

test("an image of an asset the reference store does not know shows its thumbnail once the lookup answers", async () => {
  const schema = structuredClone(uxSchema);
  const body = fieldOf(contentTypeOf(schema, "article"), "body");
  if (body === null) throw new Error("no article.body");
  const options = body.options as Record<string, unknown>;
  options["nodes"] = [...(options["nodes"] as string[]), "image"];
  const asset = id("asset.teamAda");
  const thumbnail = "data:image/gif;base64,R0lGODlhAQABAAAAACw=";
  const row = {
    id: asset,
    filename: "team-ada.jpg",
    folder: "",
    kind: "image",
    media_type: "image/jpeg",
    width: 1,
    height: 1,
    url: thumbnail,
    thumbnail_url: thumbnail,
    meta: { "demo-en": { alt: "Ada at work", title: "" } },
  };
  const doc = uxDocument("leaf.helloOxleaf@demo-en");
  // The lookup of the asset answers only when the test says so; any other lookup at once.
  const pending: ((answer: unknown) => void)[] = [];
  const data = createDataStub({
    ref_summaries: (input) =>
      ((input as { assets?: string[] }).assets ?? []).includes(asset)
        ? new Promise((resolve) => {
            pending.push(resolve);
          })
        : Promise.resolve({ leaves: {}, assets: {} }),
  });
  const form = formOn("leaf.helloOxleaf@demo-en", { schema, data });
  renderForm(form, { schema, data });
  await editable("Body");

  // A newer version replaces the value: its body holds an image of an asset the store lacks.
  const replaced = structuredClone(doc.fields["body"]) as { content: unknown[] };
  replaced.content.push({ type: "image", attrs: { asset } });
  form.loadDocument(
    { slug: doc.slug ?? "", fields: { ...doc.fields, body: replaced } },
    doc.version + 1,
  );
  const figure = `figure[data-oxleaf-image="${asset}"]`;
  await waitFor(() => {
    expect(document.querySelector(figure)).not.toBeNull();
  });
  await waitFor(() => {
    expect(pending).toHaveLength(1);
  });
  expect(document.querySelector(`${figure} img`)).toBeNull();

  pending[0]?.({ leaves: {}, assets: { [asset]: assetSummaryOf(row as never, doc.site) } });
  await waitFor(() => {
    expect(document.querySelector(`${figure} img`)?.getAttribute("src")).toBe(thumbnail);
  });
  expect(document.querySelector(`${figure} img`)?.getAttribute("alt")).toBe("Ada at work");
  expect(form.getValue("fields.body")).toBe(replaced);
  expect(form.dirty).toBe(false);
  form.destroy();
});

test("an image pasted from another leaf's editor looks up its asset and shows its thumbnail", async () => {
  const schema = structuredClone(uxSchema);
  const body = fieldOf(contentTypeOf(schema, "article"), "body");
  if (body === null) throw new Error("no article.body");
  const options = body.options as Record<string, unknown>;
  options["nodes"] = [...(options["nodes"] as string[]), "image"];
  const asset = id("asset.teamAda");
  const thumbnail = "data:image/gif;base64,R0lGODlhAQABAAAAACw=";
  const row = {
    id: asset,
    filename: "team-ada.jpg",
    folder: "",
    kind: "image",
    media_type: "image/jpeg",
    width: 1,
    height: 1,
    url: thumbnail,
    thumbnail_url: thumbnail,
    meta: { "demo-en": { alt: "Ada at work", title: "" } },
  };
  const doc = uxDocument("leaf.helloOxleaf@demo-en");
  const data = createDataStub({
    ref_summaries: (input) =>
      Promise.resolve({
        leaves: {},
        assets: ((input as { assets?: string[] }).assets ?? []).includes(asset)
          ? { [asset]: assetSummaryOf(row as never, doc.site) }
          : {},
      }),
  });
  const form = formOn("leaf.helloOxleaf@demo-en", { schema, data });
  renderForm(form, { schema, data });
  const area = await editable("Body");
  expect(form.refs.assets.has(asset)).toBe(false);

  // What the editor of another leaf puts on the clipboard for an image node.
  await focusEnd(area);
  const clipboard = new DataTransfer();
  clipboard.setData("text/html", `<figure data-oxleaf-image="${asset}"></figure>`);
  area.dispatchEvent(
    new ClipboardEvent("paste", { clipboardData: clipboard, bubbles: true, cancelable: true }),
  );

  const figure = `figure[data-oxleaf-image="${asset}"]`;
  await waitFor(() => {
    expect(document.querySelector(`${figure} img`)?.getAttribute("src")).toBe(thumbnail);
  });
  expect(document.querySelector(`${figure} img`)?.getAttribute("alt")).toBe("Ada at work");
  expect(
    data.calls.filter(
      (call) =>
        call.name === "ref_summaries" &&
        ((call.input as { assets?: string[] }).assets ?? []).includes(asset),
    ),
  ).toHaveLength(1);
  form.destroy();
});

/** A rich text document of one paragraph. */
function paragraphDoc(text: string) {
  return { type: "doc", content: [{ type: "paragraph", content: [{ type: "text", text }] }] };
}

test("a typed character still waiting for its frame is not written into another block when a newer version removes the block", async () => {
  const first = "5b0e8c1a-7d2f-4e3a-9b6c-1f2e3d4c5b01";
  const second = "5b0e8c1a-7d2f-4e3a-9b6c-1f2e3d4c5b02";
  const form = formOn("leaf.about@demo-en", {
    patch: (fields) => {
      fields["blocks"] = [
        { _type: "text", _uid: first, body: paragraphDoc("First") },
        { _type: "text", _uid: second, body: paragraphDoc("Second") },
      ];
    },
  });
  renderForm(form);
  const area = await editable("Body", screen.getByRole("group", { name: "Text: First" }));
  await focusEnd(area);
  const doc = uxDocument("leaf.about@demo-en");
  const kept = { _type: "text", _uid: second, body: paragraphDoc("Second") };

  // The character is in the editor; the form gets it in the next frame. Before that frame a newer
  // version arrives in which the first block is gone and the second sits at its index.
  typeInto(editorOf(area), "!");
  form.loadDocument(
    { slug: doc.slug ?? "", fields: { ...form.values.fields, blocks: [kept] } },
    doc.version + 1,
  );
  await frame();
  await frame();

  expect(form.getValue("fields.blocks")).toEqual([kept]);
  expect(form.getValue("fields.blocks[0].body")).toBe(kept.body);
  form.destroy();
});

test("each allowed feature has a control, including every configured heading and opt-in mark", async () => {
  const schema = schemaWithOptIns();
  const body = fieldOf(contentTypeOf(schema, "article"), "body");
  if (body === null) throw new Error("no article.body");
  (body.options as Record<string, unknown>)["heading_levels"] = [1, 4, 5, 6];
  const form = formOn("leaf.helloOxleaf@demo-en", { schema });
  renderForm(form, { schema });
  const area = await editable("Body");
  const editor = editorOf(area);
  const toolbar = within(screen.getByRole("toolbar", { name: "Formatting for Body" }));
  for (const [name, tag] of [
    ["Underline", "u"],
    ["Strikethrough", "s"],
    ["Inline code", "code"],
    ["Heading 1", "h1"],
    ["Heading 4", "h4"],
    ["Heading 5", "h5"],
    ["Heading 6", "h6"],
  ] as const) {
    select(editor, "Welcome");
    const button = toolbar.getByRole("button", { name });
    await userEvent.click(button);
    expect(area.querySelector(tag)?.textContent).toContain("Welcome");
    expect(button.getAttribute("aria-pressed")).toBe("true");
    await userEvent.click(button);
  }
  expect(toolbar.queryByRole("button", { name: "Heading 2" })).toBeNull();
  editor.commands.focus("end");
  await userEvent.click(toolbar.getByRole("button", { name: "Line break" }));
  expect(
    editor
      .getJSON()
      .content.some((node) => node.content?.some((part) => part.type === "hardBreak")),
  ).toBe(true);
  await userEvent.click(toolbar.getByRole("button", { name: "Horizontal rule" }));
  expect(area.querySelector("hr")).not.toBeNull();
  form.destroy();
});

test("code language follows one selected block, updates the form and can be cleared", async () => {
  const schema = schemaWithOptIns();
  const form = formOn("leaf.helloOxleaf@demo-en", {
    schema,
    patch: (fields) => {
      fields["body"] = {
        type: "doc",
        content: [
          { type: "paragraph", content: [{ type: "text", text: "First" }] },
          {
            type: "codeBlock",
            attrs: { language: "rust" },
            content: [{ type: "text", text: "Second" }],
          },
        ],
      };
    },
  });
  renderForm(form, { schema });
  const area = await editable("Body");
  const editor = editorOf(area);
  expect(screen.queryByRole("textbox", { name: "Code language" })).toBeNull();
  select(editor, "First");
  const toolbar = screen.getByRole("toolbar", { name: "Formatting for Body" });
  await userEvent.click(within(toolbar).getByRole("button", { name: "Code block" }));
  const language = await screen.findByRole<HTMLInputElement>("textbox", { name: "Code language" });
  expect(language.value).toBe("");
  await userEvent.type(language, "TypeScript{Enter}");
  await frame();
  expect(language.value).toBe("typescript");
  select(editor, "Second");
  await waitFor(() => {
    expect(language.value).toBe("rust");
  });
  await userEvent.clear(language);
  await frame();
  expect(form.toSaveInput().fields["body"]).toMatchObject({
    content: [
      { type: "codeBlock", attrs: { language: "typescript" }, content: [{ text: "First" }] },
      { type: "codeBlock", attrs: { language: null }, content: [{ text: "Second" }] },
    ],
  });
  form.destroy();
});

test("AC-AFORM-54 Video inserts a video that the button edits again, and a cancelled dialog inserts nothing", async () => {
  const url = "https://www.youtube.com/watch?v=dQw4w9WgXcQ";
  const found = {
    provider: "youtube",
    id: "dQw4w9WgXcQ",
    url,
    start: null,
    hash: null,
    title: "Launch",
    caption: null,
    aspect_ratio: "16/9",
    duration: 212,
    poster: null,
    status: "ok",
    fetched_at: "2026-12-02T09:00:00Z",
  };
  const data = createDataStub({ embed_resolve: () => Promise.resolve(found) });
  const schema = videoSchema;
  const form = formOn("leaf.helloOxleaf@demo-en", { schema, data });
  renderForm(form, { schema, data });
  const area = await editable("Body");
  await focusEnd(area);
  const button = within(screen.getByRole("toolbar", { name: "Formatting for Body" })).getByRole(
    "button",
    { name: "Video" },
  );
  const open = async () => {
    await userEvent.click(button);
    return within(await screen.findByRole("dialog", { name: "Video" }));
  };
  const videos = () => {
    const doc = form.getValue("fields.body") as { content: { type: string; attrs?: unknown }[] };
    return doc.content.filter((node) => node.type === "embed").map((node) => node.attrs);
  };

  await userEvent.click((await open()).getByRole("button", { name: "Cancel" }));
  await frame();
  expect(form.dirty).toBe(false);

  const inserting = await open();
  await userEvent.click(inserting.getByRole("button", { name: t("embed.insert") }));
  expect(inserting.getByText(t("validation.embedProvider"))).toBeTruthy();
  await userEvent.click(inserting.getByRole("textbox", { name: "Video link" }));
  await userEvent.paste(url);
  await waitFor(() => {
    expect(inserting.getByRole("textbox", { name: "Title" })).toHaveProperty("value", "Launch");
  });
  await userEvent.click(inserting.getByRole("button", { name: t("embed.insert") }));
  await waitFor(() => {
    expect(videos()).toEqual([found]);
  });
  const figure = area.querySelector("figure");
  expect(figure?.textContent).toBe("LaunchYouTube");
  expect(area.querySelector("iframe")).toBeNull();

  const editor = editorOf(area);
  editor.state.doc.descendants((node, pos) => {
    if (node.type.name === "embed") editor.commands.setNodeSelection(pos);
  });
  await frame();
  expect(button.getAttribute("aria-pressed")).toBe("true");
  const editing = await open();
  await userEvent.type(editing.getByRole("textbox", { name: "Caption (optional)" }), "On stage");
  await userEvent.click(editing.getByRole("button", { name: "Apply" }));
  await waitFor(() => {
    expect(videos()).toEqual([{ ...found, caption: "On stage" }]);
  });
  form.destroy();
});
