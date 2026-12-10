import { cleanup, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeAll, beforeEach, expect, test } from "vitest";
import { contentTypeOf, type SchemaDescription } from "../data/schema";
import { setMessages, t } from "../i18n";
import english from "../i18n/locales/en.json";
import { createDataStub } from "../../tests/stubs/data";
import { FormProviders } from "../../tests/stubs/providers";
import { uxDocument, uxSchema } from "../../tests/ux";
import { RenderProbeContext } from "./Field";
import { LeafFormView } from "./LeafFormView";
import { createLeafForm, type LeafForm } from "./model";

beforeAll(() => {
  setMessages("en", english);
});

beforeEach(() => {
  localStorage.clear();
});

afterEach(() => {
  cleanup();
});

function helloForm(
  schema: SchemaDescription,
  data: ReturnType<typeof createDataStub> | null = null,
): LeafForm {
  const doc = uxDocument("leaf.helloOxleaf@demo-en");
  return createLeafForm({
    schema,
    contentType: doc.content_type,
    values: { slug: doc.slug ?? "", fields: doc.fields },
    baseVersion: doc.version,
    site: doc.site,
    leaf: doc.leaf,
    data,
  });
}

function renderForm(
  form: LeafForm,
  schema: SchemaDescription,
  probe?: (name: string, component: string) => void,
) {
  return render(
    <FormProviders schema={schema}>
      <RenderProbeContext.Provider value={probe ?? null}>
        <LeafFormView
          form={form}
          title="Form"
          readOnly={false}
          editShared
          groupName="Oxleaf Demo"
          leaf={form.leaf}
        />
      </RenderProbeContext.Provider>
    </FormProviders>,
  );
}

test("AC-AFORM-46 a field type outside the registry renders UnsupportedField and keeps its value", async () => {
  const schema = structuredClone(uxSchema);
  const summary = contentTypeOf(schema, "article")?.fields.find(
    (field) => field.handle === "summary",
  );
  if (summary === undefined) throw new Error("no article.summary");
  (summary as { type: string }).type = "color";
  const form = helloForm(schema);
  const loaded = form.getValue("fields.summary");
  const renders = new Map<string, string>();
  const view = renderForm(form, schema, (name, component) => {
    renders.set(name, component);
  });
  await userEvent.type(screen.getByRole("textbox", { name: "Title" }), "!");

  const field = view.container.querySelector('[data-field="summary"]');
  expect(field?.textContent).toContain(t("field.unsupported"));
  expect(field?.querySelector("input, textarea, select, button, [contenteditable]")).toBeNull();
  for (const description of contentTypeOf(schema, "article")?.fields ?? []) {
    if (description.handle === "summary" || description.tab !== null) continue;
    expect(renders.get(`fields.${description.handle}`), description.handle).toBeDefined();
    expect(renders.get(`fields.${description.handle}`)).not.toBe("UnsupportedField");
  }
  expect(form.toSaveInput().fields["summary"]).toBe(loaded);
  form.destroy();
});

test("AC-AFORM-47 an emptied required field does not block saving and shows nothing before a blur", async () => {
  const doc = uxDocument("leaf.helloOxleaf@demo-en");
  const data = createDataStub({
    leaf_update: () => Promise.resolve({ version: doc.version + 1 }),
  });
  const form = helloForm(uxSchema, data);
  renderForm(form, uxSchema);
  const title = screen.getByRole("textbox", { name: "Title" });
  await userEvent.clear(title);
  expect(await form.saveNow()).toBe(true);

  const updates = data.calls.filter((call) => call.name === "leaf_update");
  expect(updates).toHaveLength(1);
  const input = updates[0]?.input as { fields: { title: string } } | undefined;
  expect(input?.fields.title).toBe("");
  expect(screen.queryByText(/problems? to fix/)).toBeNull();
  expect(screen.getByRole("textbox", { name: "Title" }).getAttribute("aria-invalid")).toBeNull();
  form.destroy();
});
