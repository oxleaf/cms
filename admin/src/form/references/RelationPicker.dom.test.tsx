import { cleanup, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeAll, expect, test } from "vitest";
import { AdminError } from "../../data/errors";
import { setMessages } from "../../i18n";
import english from "../../i18n/locales/en.json";
import { createDataStub, type Answer } from "../../../tests/stubs/data";
import { FormProviders } from "../../../tests/stubs/providers";
import { RelationPicker } from "./RelationPicker";

beforeAll(() => {
  setMessages("en", english);
});

afterEach(() => {
  cleanup();
});

const OFFLINE = () => Promise.reject(new AdminError("network", 0, "offline"));

function hit(title: string) {
  return { leaf: title, title, content_type: "category", path: null, status: "published" };
}

/** The picker of a category field, with `leaf_search` answered by `search`. */
function renderPicker(search: Answer) {
  render(
    <FormProviders data={createDataStub({ leaf_search: search })}>
      <RelationPicker
        open
        onClose={() => {}}
        title="Choose category"
        site="demo-en"
        contentTypes={["category"]}
        multiple={false}
        selected={[]}
        self={null}
        capacity={null}
        onPick={() => {}}
      />
    </FormProviders>,
  );
  return userEvent.setup();
}

test("a failed first read shows the error and Try again, never an empty list", async () => {
  let fail = true;
  const user = renderPicker(() =>
    fail ? OFFLINE() : Promise.resolve({ items: [hit("Product")], total: 1, page: 1 }),
  );
  const retry = await screen.findByRole("button", { name: "Try again" });
  expect(screen.getByRole("alert").textContent).toContain("Something went wrong. Try again.");
  expect(screen.queryByText("Nothing found.")).toBeNull();

  fail = false;
  await user.click(retry);
  await screen.findByRole("option", { name: "Product" });
  expect(screen.queryByRole("alert")).toBeNull();
  expect(document.activeElement).toBe(screen.getByRole("searchbox", { name: "Search" }));
});

test("a failed search drops the rows of the search before it", async () => {
  const user = renderPicker((input) =>
    (input as { q: string }).q === ""
      ? Promise.resolve({ items: [hit("Product")], total: 1, page: 1 })
      : OFFLINE(),
  );
  await screen.findByRole("option", { name: "Product" });

  await user.type(screen.getByRole("searchbox", { name: "Search" }), "eng");
  await screen.findByRole("alert");
  expect(screen.queryByRole("option")).toBeNull();
  expect(screen.queryByText("Nothing found.")).toBeNull();
});

test("a failed Show more keeps the rows and reads the same page again", async () => {
  const pages: number[] = [];
  let fail = true;
  const user = renderPicker((input) => {
    const { page } = input as { page: number };
    pages.push(page);
    if (page === 1) return Promise.resolve({ items: [hit("Product")], total: 2, page });
    return fail ? OFFLINE() : Promise.resolve({ items: [hit("Research")], total: 2, page });
  });
  await user.click(await screen.findByRole("button", { name: "Show more" }));
  const retry = await screen.findByRole("button", { name: "Try again" });
  expect(screen.getAllByRole("option")).toHaveLength(1);

  fail = false;
  await user.click(retry);
  await screen.findByRole("option", { name: "Research" });
  expect(screen.getAllByRole("option")).toHaveLength(2);
  expect(pages).toEqual([1, 2, 2]);
});
