import { cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeAll, beforeEach, expect, test } from "vitest";
import { contentTypeOf, groupOf, type SchemaDescription } from "../data/schema";
import { AdminError } from "../data/errors";
import { setMessages, t } from "../i18n";
import english from "../i18n/locales/en.json";
import { createDataStub } from "../../tests/stubs/data";
import { FormProviders } from "../../tests/stubs/providers";
import { id, leafForm, uxDocument, uxSchema } from "../../tests/ux";
import { RenderProbeContext } from "./Field";
import { LeafFormView } from "./LeafFormView";
import { createLeafForm, type LeafForm } from "./model";
import { formatFieldPath } from "./paths";

/** The component the registry holds for each field type. */
const COMPONENTS: Readonly<Record<string, string>> = {
  text: "TextField",
  "rich-text": "RichTextField",
  number: "NumberField",
  boolean: "BooleanField",
  "date-time": "DateTimeField",
  email: "EmailField",
  select: "SelectField",
  "multi-select": "MultiSelectField",
  relation: "RelationField",
  asset: "AssetField",
  link: "LinkField",
  blocks: "BlocksField",
  struct: "StructField",
  list: "ListField",
};

beforeAll(() => {
  setMessages("en", english);
});

beforeEach(() => {
  localStorage.clear();
});

afterEach(() => {
  cleanup();
});

/** Renders a form with a probe that records `[name, component]` for every field component render. */
function renderForm(form: LeafForm, tab?: string) {
  const renders: [string, string][] = [];
  const probe = (name: string, component: string) => {
    renders.push([name, component]);
  };
  const view = render(
    <FormProviders>
      <RenderProbeContext.Provider value={probe}>
        <LeafFormView
          form={form}
          {...(tab === undefined ? {} : { tab })}
          title="Form"
          readOnly={false}
          editShared
          groupName="Oxleaf Demo"
          leaf={form.leaf}
        />
      </RenderProbeContext.Provider>
    </FormProviders>,
  );
  return { renders, view };
}

test("AC-AFORM-03 every field of an article is rendered by the registry component of its type", () => {
  const form = leafForm("leaf.helloOxleaf@demo-en");
  const fields = contentTypeOf(uxSchema, "article")?.fields ?? [];
  const seen = new Map<string, string>();
  for (const tab of ["content", "seo"]) {
    const { renders } = renderForm(form, tab);
    for (const [name, component] of renders) seen.set(name, component);
    cleanup();
  }
  expect(fields.length).toBeGreaterThan(10);
  for (const field of fields) {
    expect(seen.get(`fields.${field.handle}`), field.handle).toBe(COMPONENTS[field.type]);
  }
  expect([...seen.values()]).not.toContain("UnsupportedField");
  form.destroy();
});

test("AC-AFORM-05 typing in Title renders only the Title field again", async () => {
  const form = leafForm("leaf.helloOxleaf@demo-en");
  const { renders } = renderForm(form);
  const input = screen.getByRole("textbox", { name: "Title" });
  const before = renders.length;
  const titleBefore = renders.filter(([name]) => name === "fields.title").length;

  await userEvent.type(input, "abcde");

  expect(form.values.fields["title"]).toBe("Hello Oxleafabcde");
  const after = renders.slice(before);
  const titleRenders = renders.filter(([name]) => name === "fields.title").length - titleBefore;
  expect(titleRenders).toBeLessThanOrEqual(6);
  expect(titleRenders).toBeGreaterThan(0);
  expect(after.filter(([name]) => name !== "fields.title")).toEqual([]);
  expect(after.every(([, component]) => component === "TextField")).toBe(true);
  form.destroy();
});

test("AC-AFORM-11 a field of more than ten blocks starts collapsed; a collapse is remembered per block", async () => {
  const longPage = leafForm("leaf.longPage@demo-en");
  const long = renderForm(longPage);
  // The blocks' own collapse buttons, not the field's "Collapse all" and "Expand all".
  const longBlocks = within(long.view.container).getAllByRole("button", {
    name: /^(Expand|Collapse) (?!all$)/,
  });
  expect(longBlocks).toHaveLength(60);
  for (const button of longBlocks) expect(button.getAttribute("aria-expanded")).toBe("false");
  expect(screen.queryByRole("group", { name: "Body" })).toBeNull();
  cleanup();

  const about = leafForm("leaf.about@demo-en");
  renderForm(about);
  for (const label of ["Hero", "Columns", "Quote", "Call to action"]) {
    expect(
      screen.getByRole("button", { name: `Collapse ${label}` }).getAttribute("aria-expanded"),
    ).toBe("true");
  }
  expect(screen.getAllByRole("button", { name: "Collapse Text" }).length).toBeGreaterThan(0);
  expect(screen.queryAllByRole("button", { name: /^Expand (?!all$)/ })).toEqual([]);
  expect(screen.getByRole("textbox", { name: "Heading" })).toBeTruthy();
  await userEvent.click(screen.getByRole("button", { name: "Collapse Hero" }));

  const key = `oxleaf.collapse.${id("leaf.about")}.demo-en.${formatFieldPath([{ field: "blocks" }])}`;
  expect(JSON.parse(localStorage.getItem(key) ?? "null")).toEqual({ [id("uid.aboutHero")]: true });
  expect(screen.queryByRole("textbox", { name: "Heading" })).toBeNull();
  longPage.destroy();
  about.destroy();
});

test("AC-AFORM-17 a problem shows once its field lost focus", async () => {
  const form = leafForm("leaf.helloOxleaf@demo-en");
  const { view } = renderForm(form);
  const summary = screen.getByRole("textbox", { name: "Summary" });
  await userEvent.click(summary);
  await userEvent.clear(summary);
  await userEvent.paste("a".repeat(301));
  expect(view.container.querySelector('[aria-invalid="true"]')).toBeNull();

  await userEvent.tab();
  expect(screen.getByRole("textbox", { name: "Summary" }).getAttribute("aria-invalid")).toBe(
    "true",
  );
  form.destroy();
});

test("AC-AFORM-18 server problems attach to their fields, are listed, and fall when the value changes", async () => {
  const data = createDataStub({
    leaf_update: () =>
      Promise.reject(
        new AdminError("validation_failed", 422, "invalid", {
          problems: [
            { path: "title", key: "validation.maxLength", args: { max: 120 }, tier: "save" },
            {
              path: "blocks.00000000-0000-4000-8000-000000000000.heading",
              key: "validation.maxLength",
              args: { max: 80 },
              tier: "save",
            },
            { path: "summary", key: "validation.future", args: {}, tier: "save" },
          ],
        }),
      ),
  });
  const form = leafForm("leaf.helloOxleaf@demo-en", { data });
  renderForm(form);
  const title = screen.getByRole("textbox", { name: "Title" });
  await userEvent.type(title, "!");
  await form.saveNow();

  expect(form.save.phase).toBe("failed");
  const region = await screen.findByRole("region", { name: t("validation.summary", { n: 3 }) });
  const items = within(region).getAllByRole("listitem");
  expect(items).toHaveLength(3);
  const first = within(items[0] as HTMLElement).getByRole("link");
  expect(first.textContent).toBe("Title: Use 120 characters or fewer.");
  expect(first.getAttribute("href")).toBe(`#${title.id}`);
  expect(within(items[1] as HTMLElement).queryByRole("link")).toBeNull();
  const summaryField = screen.getByRole("textbox", { name: "Summary" });
  const describedBy = (summaryField.getAttribute("aria-describedby") ?? "").split(" ");
  const errorTexts = describedBy.map((part) => document.getElementById(part)?.textContent ?? "");
  expect(errorTexts.some((text) => text.includes(t("validation.invalid")))).toBe(true);

  await userEvent.type(title, "?");
  const updated = await screen.findByRole("region", { name: t("validation.summary", { n: 2 }) });
  expect(within(updated).getAllByRole("listitem")).toHaveLength(2);
  expect(title.getAttribute("aria-invalid")).toBeNull();
  expect(screen.queryByText("Use 120 characters or fewer.")).toBeNull();
  form.destroy();
});

/** The Main menu with eleven items, the last with a label over its maximum of 40 characters. */
function longMenu(): { form: LeafForm; schema: SchemaDescription; long: string } {
  const schema = structuredClone(uxSchema);
  const items = contentTypeOf(schema, "menu")?.fields.find((field) => field.handle === "items");
  if (items === undefined || groupOf(schema, "menu-item") === null) throw new Error("no menu");
  // Without a maximum, so the only problem is the one inside the last item.
  Object.assign(items, { options: { ...items.options, max: null } });
  const doc = uxDocument("leaf.mainMenu@demo-en");
  const long = `Too long ${"x".repeat(32)}`;
  const added = Array.from({ length: 7 }, (_, index) => ({
    _uid: crypto.randomUUID(),
    label: index === 6 ? long : `Item ${String(index + 5)}`,
    link: { type: "url", url: "https://oxleaf.test", new_tab: false, text: null },
  }));
  const fields = { ...doc.fields, items: [...(doc.fields["items"] as unknown[]), ...added] };
  const form = createLeafForm({
    schema,
    contentType: doc.content_type,
    values: { slug: doc.slug ?? "", fields },
    baseVersion: doc.version,
    site: doc.site,
    leaf: doc.leaf,
  });
  return { form, schema, long };
}

function renderWith(form: LeafForm, schema: SchemaDescription, tab?: string) {
  const view = (selected?: string) => (
    <FormProviders schema={schema}>
      <LeafFormView
        form={form}
        {...(selected === undefined ? {} : { tab: selected })}
        title="Form"
        readOnly={false}
        editShared
        groupName="Oxleaf Demo"
        leaf={form.leaf}
      />
    </FormProviders>
  );
  const result = render(view(tab));
  return {
    rerender: (selected?: string) => {
      result.rerender(view(selected));
    },
  };
}

test("a failed save expands a collapsed list item with a problem, and its summary link expands it again and focuses the field", async () => {
  const { form, schema, long } = longMenu();
  renderWith(form, schema);
  const item = screen.getByRole("group", { name: `Menu item: ${long}` });
  expect(
    within(item).getByRole("button", { name: "Expand Menu item" }).getAttribute("aria-expanded"),
  ).toBe("false");
  expect(within(item).queryByRole("textbox", { name: "Label" })).toBeNull();

  expect(await form.saveNow()).toBe(false);
  await waitFor(() => {
    expect(within(item).getByRole("textbox", { name: "Label" })).toBeTruthy();
  });
  expect(
    within(item).getByRole("button", { name: "Collapse Menu item" }).getAttribute("aria-expanded"),
  ).toBe("true");
  // The other collapsed items stay collapsed.
  const first = screen.getByRole("group", { name: "Menu item: Home" });
  expect(within(first).queryByRole("textbox", { name: "Label" })).toBeNull();

  await userEvent.click(within(item).getByRole("button", { name: "Collapse Menu item" }));
  expect(within(item).queryByRole("textbox", { name: "Label" })).toBeNull();
  const region = screen.getByRole("region", { name: t("validation.summary", { n: 1 }) });
  await userEvent.click(
    within(region).getByRole("link", { name: "Items › Label: Use 40 characters or fewer." }),
  );
  await waitFor(() => {
    expect(document.activeElement).toBe(within(item).getByRole("textbox", { name: "Label" }));
  });
  form.destroy();
});

test("a summary link whose field does not show in time does not take focus on a later render", async () => {
  const form = leafForm("leaf.helloOxleaf@demo-en");
  form.setValue("fields.seo.meta_title", "a".repeat(61));
  // The screen keeps the Content tab: the link's field on SEO never shows.
  const { rerender } = renderWith(form, uxSchema, "content");
  expect(await form.saveNow()).toBe(false);
  const region = await screen.findByRole("region", { name: t("validation.summary", { n: 1 }) });
  const link = within(region).getByRole("link", {
    name: "SEO › Meta title: Use 60 characters or fewer.",
  });
  await userEvent.click(link);
  // More than the 120 frames the form view tries for.
  for (let frame = 0; frame < 130; frame += 1) {
    await new Promise((resolve) => requestAnimationFrame(resolve));
  }
  link.focus();

  rerender("seo");
  await screen.findByRole("textbox", { name: "Meta title" });
  await new Promise((resolve) => requestAnimationFrame(resolve));
  expect(document.activeElement).toBe(link);
  form.destroy();
});
