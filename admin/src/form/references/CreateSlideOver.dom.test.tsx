import { cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeAll, expect, test, vi } from "vitest";
import { contentTypeOf } from "../../data/schema";
import { setMessages } from "../../i18n";
import english from "../../i18n/locales/en.json";
import { createDataStub } from "../../../tests/stubs/data";
import { FormProviders } from "../../../tests/stubs/providers";
import { id, uxSchema } from "../../../tests/ux";
import { CreateSlideOver } from "./CreateSlideOver";

beforeAll(() => {
  setMessages("en", english);
});

afterEach(() => {
  cleanup();
});

test("Create and select activated again while the new leaf's summary loads creates the leaf once", async () => {
  const created = "33333333-3333-4333-8333-333333333333";
  let answerSummary: ((value: unknown) => void) | null = null;
  const data = createDataStub({
    leaf_create: () => Promise.resolve({ leaf: created, version: 1 }),
    ref_summaries: () =>
      new Promise((resolve) => {
        answerSummary = resolve;
      }),
  });
  const type = contentTypeOf(uxSchema, "category");
  if (type === null) throw new Error("category");
  const onCreated = vi.fn();
  render(
    <FormProviders data={data}>
      <CreateSlideOver
        open
        type={type}
        site="demo-en"
        parent={id("leaf.categories")}
        onCreated={onCreated}
        onCancel={() => {}}
      />
    </FormProviders>,
  );
  const user = userEvent.setup();
  const slideOver = await screen.findByRole("dialog", { name: "Add category" });
  await user.type(within(slideOver).getByRole("textbox", { name: "Title" }), "Seasonal");
  const button = within(slideOver).getByRole("button", { name: "Create and select" });

  await user.click(button);
  await waitFor(() => {
    expect(data.calls.map((call) => call.name)).toEqual(["leaf_create", "ref_summaries"]);
  });
  // The leaf exists and its summary is still loading: the button stays busy, and neither Mod+Enter
  // nor Mod+S creates it again.
  expect(button.getAttribute("aria-busy")).toBe("true");
  await user.click(within(slideOver).getByRole("textbox", { name: "Title" }));
  await user.keyboard("{Control>}{Enter}{/Control}");
  await user.keyboard("{Meta>}{Enter}{/Meta}");
  await user.keyboard("{Control>}s{/Control}");
  await user.keyboard("{Meta>}s{/Meta}");
  (answerSummary as ((value: unknown) => void) | null)?.({
    leaves: {
      [created]: {
        title: "Seasonal",
        content_type: "category",
        path: "/categories/seasonal",
        status: "draft",
      },
    },
    assets: {},
  });
  await waitFor(() => {
    expect(onCreated).toHaveBeenCalledTimes(1);
  });
  expect(data.calls.filter((call) => call.name === "leaf_create")).toHaveLength(1);
  expect(onCreated.mock.calls[0]?.[0]).toMatchObject({ leaf: created, title: "Seasonal" });
});
