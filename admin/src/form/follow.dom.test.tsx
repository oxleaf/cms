import { cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeAll, beforeEach, expect, test } from "vitest";
import { setMessages } from "../i18n";
import english from "../i18n/locales/en.json";
import { AdminError } from "../data/errors";
import { createDataStub, type Answer } from "../../tests/stubs/data";
import { FormProviders } from "../../tests/stubs/providers";
import { createToastStub, id, uxDocument, uxSchema } from "../../tests/ux";
import { createFollowContext, followMark, itemMark, type FollowState } from "./follow";
import { LeafFormView } from "./LeafFormView";
import { createLeafForm, type LeafForm } from "./model";
import { parseFieldPath } from "./paths";

beforeAll(() => {
  setMessages("en", english);
});

beforeEach(() => {
  localStorage.clear();
});

afterEach(() => {
  cleanup();
});

/** `follows` of AC-AFORM-50: the Hero's image differs, the Quote's author is not translated. */
function follows(): FollowState {
  return {
    site: "demo-en",
    differs: [`blocks.${id("uid.aboutHero")}.image`],
    untranslated: [`blocks.${id("uid.aboutQuote")}.author`],
  };
}

/** About us (`demo-nl`) with the Hero's image replaced by `asset.teamAda`. */
function aboutWithTeamImage() {
  const doc = uxDocument("leaf.about@demo-nl");
  const blocks = doc.fields["blocks"] as Record<string, unknown>[];
  const hero = blocks.find((block) => block["_uid"] === id("uid.aboutHero"));
  if (hero === undefined) throw new Error("no Hero block");
  hero["image"] = id("asset.teamAda");
  return doc;
}

/** The form of AC-AFORM-50, rendered with a follow context over `data`; `toasts` records toasts. */
function renderFollowForm(answers: Record<string, Answer> = {}) {
  const doc = aboutWithTeamImage();
  const data = createDataStub(answers);
  const toasts = createToastStub();
  const form: LeafForm = createLeafForm({
    schema: uxSchema,
    contentType: doc.content_type,
    values: { slug: doc.slug ?? "", fields: doc.fields },
    baseVersion: doc.version,
    site: doc.site,
    leaf: doc.leaf,
    data,
  });
  const follow = createFollowContext({
    state: follows(),
    siteName: "English",
    leaf: doc.leaf,
    data,
    failed: () => {
      toasts.error(english["error.actionFailed"]);
    },
  });
  const view = render(
    <FormProviders data={data} schema={uxSchema}>
      <LeafFormView
        form={form}
        title="Over ons"
        readOnly={false}
        editShared
        groupName="Oxleaf Demo"
        leaf={doc.leaf}
        follow={follow}
      />
    </FormProviders>,
  );
  return { form, data, toasts, view };
}

/** The elements that show a field's follow marker. */
function fieldMarkers(container: HTMLElement): Element[] {
  return [...container.querySelectorAll("[id$='-follow']")];
}

/** The Hero block's group. */
function heroGroup(): HTMLElement {
  return screen.getByRole("group", { name: /^Hero:/ });
}

/** The fieldset of the Hero block's "Image". */
function imageField(): HTMLElement {
  return within(heroGroup()).getByRole("group", { name: "Image" });
}

test("AC-AFORM-50 a field shows its marker until the user changes its value", async () => {
  const { form, view } = renderFollowForm();

  const author = screen.getByRole("textbox", { name: "Author" });
  const described = (author.getAttribute("aria-describedby") ?? "").split(" ");
  const texts = described.map((part) => document.getElementById(part)?.textContent ?? "");
  expect(texts).toContain("Not translated");
  expect(within(imageField()).getByText("Differs from English")).toBeDefined();
  expect(within(imageField()).getByRole("button", { name: "Use English version" })).toBeDefined();
  const markers = fieldMarkers(view.container).map((marker) => marker.textContent);
  expect([...markers].sort()).toEqual(["Differs from English", "Not translated"]);

  await userEvent.type(author, "!");

  const after = (author.getAttribute("aria-describedby") ?? "").split(" ");
  expect(after.map((part) => document.getElementById(part)?.textContent ?? "")).not.toContain(
    "Not translated",
  );
  expect(fieldMarkers(view.container).map((marker) => marker.textContent)).toEqual([
    "Differs from English",
  ]);
  form.destroy();
});

test("AC-AFORM-51 Use English version reads the followed site and puts its value in the form", async () => {
  const source = uxDocument("leaf.about@demo-en");
  const imagePath = `blocks.${id("uid.aboutHero")}.image`;
  {
    const { form, data, toasts } = renderFollowForm({
      leaf_get: () => Promise.resolve(source),
    });

    await userEvent.click(
      within(imageField()).getByRole("button", { name: "Use English version" }),
    );

    await waitFor(() => {
      expect(form.dirty).toBe(true);
    });
    expect(data.calls).toEqual([
      { kind: "read", name: "leaf_get", input: { leaf: id("leaf.about"), site: "demo-en" } },
    ]);
    const blocks = form.values.fields["blocks"] as Record<string, unknown>[];
    expect(blocks.find((block) => block["_uid"] === id("uid.aboutHero"))?.["image"]).toBe(
      id("asset.heroMountains"),
    );
    expect(within(imageField()).queryByText("Differs from English")).toBeNull();
    expect(followMark(follows(), parseFieldPath(imagePath), form.values, form.base)).toBeNull();
    expect(toasts.requested).toEqual([]);
    form.destroy();
    cleanup();
  }
  {
    const { form, data, toasts } = renderFollowForm({
      leaf_get: () => Promise.reject(new AdminError("network", 0, "Failed to fetch")),
    });

    await userEvent.click(
      within(imageField()).getByRole("button", { name: "Use English version" }),
    );

    await waitFor(() => {
      expect(toasts.requested).toEqual([{ kind: "error", text: english["error.actionFailed"] }]);
    });
    expect(data.calls.filter((call) => call.kind === "dispatch")).toEqual([]);
    const blocks = form.values.fields["blocks"] as Record<string, unknown>[];
    expect(blocks.find((block) => block["_uid"] === id("uid.aboutHero"))?.["image"]).toBe(
      id("asset.teamAda"),
    );
    expect(form.dirty).toBe(false);
    form.destroy();
  }
});

test("AC-AFORM-52 a collapsed block shows the marker of a field inside it in its header", () => {
  localStorage.setItem(
    `oxleaf.collapse.${id("leaf.about")}.demo-nl.blocks`,
    JSON.stringify({ [id("uid.aboutHero")]: true, [id("uid.aboutQuote")]: true }),
  );
  const { form } = renderFollowForm();

  const quote = screen.getByRole("group", { name: /^Quote:/ });
  const hero = heroGroup();
  expect(within(quote).getByText("Not translated")).toBeDefined();
  expect(within(hero).getByText("Differs from English")).toBeDefined();
  expect(within(quote).queryByRole("textbox", { name: "Author" })).toBeNull();
  expect(within(hero).queryByRole("group", { name: "Image" })).toBeNull();
  for (const group of screen.getAllByRole("group", { name: /^(Text|Columns|Call to action):/ })) {
    expect(within(group).queryByText("Not translated")).toBeNull();
    expect(within(group).queryByText(/^Differs from/)).toBeNull();
  }
  expect(
    itemMark(
      follows(),
      [{ field: "blocks" }, { uid: id("uid.aboutQuote") }],
      form.values,
      form.base,
    ),
  ).toBe("untranslated");
  form.destroy();
});
