import { render, screen } from "@testing-library/react";
import { beforeAll, expect, test } from "vitest";
import { contentTypeOf } from "../../data/schema";
import { setMessages } from "../../i18n";
import english from "../../i18n/locales/en.json";
import { uxDocument, uxSchema } from "../../../tests/ux";
import { FormContext } from "../Field";
import { createLeafForm } from "../model";
import { AddBlockPopover } from "./AddBlockPopover";

beforeAll(() => {
  setMessages("en", english);
});

test("an Add block option is named by its label and described by the description it shows", async () => {
  const doc = uxDocument("leaf.about@demo-en");
  const form = createLeafForm({
    schema: uxSchema,
    contentType: doc.content_type,
    values: { slug: doc.slug ?? "", fields: doc.fields },
    baseVersion: doc.version,
    site: doc.site,
    leaf: doc.leaf,
    data: null,
  });
  const field = contentTypeOf(uxSchema, doc.content_type)?.fields.find(
    (candidate) => candidate.type === "blocks",
  );
  if (field === undefined) throw new Error("no blocks field on About us");
  render(
    <FormContext.Provider
      value={{ form, readOnly: false, editShared: true, groupName: "Oxleaf Demo", leaf: doc.leaf }}
    >
      <AddBlockPopover
        open
        anchor={document.body}
        field={field}
        onChoose={() => {}}
        onClose={() => {}}
      />
    </FormContext.Provider>,
  );

  const description = "A large heading with a subheading and an image.";
  const option = await screen.findByRole("option", { name: "Hero", description });
  const describing = document.getElementById(option.getAttribute("aria-describedby") ?? "");
  // The description is the text the option shows, once, not a visually hidden copy of words that
  // CSS paints.
  expect(describing?.textContent).toBe(description);
  expect(describing?.classList.contains("sr-only")).toBe(false);
  expect(option.textContent).toBe(`Hero${description}`);
  form.destroy();
});
