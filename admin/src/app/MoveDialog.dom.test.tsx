import { cleanup, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useState } from "react";
import { afterEach, beforeAll, expect, test, vi } from "vitest";
import { AdminError } from "../data/errors";
import { createSessionStore, type SessionStore } from "../data/session";
import { setMessages } from "../i18n";
import english from "../i18n/locales/en.json";
import { createDataStub, type Answer } from "../../tests/stubs/data";
import { FormProviders } from "../../tests/stubs/providers";
import { createRouterStub } from "../../tests/stubs/router";
import { id } from "../../tests/ux";
import { MoveDialog, type TreeLeaf } from "./MoveDialog";

beforeAll(() => {
  setMessages("en", english);
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

const HOME: TreeLeaf = {
  leaf: id("leaf.home"),
  title: "Home",
  content_type: "page",
  path: "/",
  parent: null,
};
const ABOUT: TreeLeaf = {
  leaf: id("leaf.about"),
  title: "About us",
  content_type: "page",
  path: "/about",
  parent: HOME.leaf,
};
const TEAM: TreeLeaf = {
  leaf: id("leaf.team"),
  title: "Team",
  content_type: "page",
  path: "/about/team",
  parent: ABOUT.leaf,
};

/** The move dialog of "Team", opened by a drop onto "Home" (the impact step); closing unmounts it. */
function renderDialog(answers: Record<string, Answer>, session?: SessionStore) {
  const data = createDataStub(answers);
  const router = createRouterStub();
  const onMoved = vi.fn();
  function Host() {
    const [open, setOpen] = useState(true);
    return open ? (
      <MoveDialog
        open
        onClose={() => {
          setOpen(false);
        }}
        leaf={TEAM}
        site="demo-en"
        panel="pages"
        candidates={[HOME, ABOUT, TEAM]}
        start={{ parent: HOME, position: "last" }}
        onMoved={onMoved}
      />
    ) : null;
  }
  render(
    <FormProviders
      data={data}
      router={router.router}
      {...(session === undefined ? {} : { session })}
    >
      <Host />
    </FormProviders>,
  );
  return { data, router, onMoved };
}

/** The session context before a refusal, and the one `session_get` answers after it. */
const BEFORE = { user: { name: "Ada Admin" }, access: { capabilities: [], sites: [] } };
const AFTER = { user: { name: "Ada Admin" }, access: { capabilities: ["assets.view"], sites: [] } };

const previews = (data: ReturnType<typeof createDataStub>) =>
  data.calls.filter((call) => call.name === "move_preview").length;
const moves = (data: ReturnType<typeof createDataStub>) =>
  data.calls.filter((call) => call.name === "leaf_move").length;

test("a move the preview refuses as slug_taken shows the clashing URL and never offers Move", async () => {
  const { data } = renderDialog({
    move_preview: () =>
      Promise.reject(
        new AdminError("conflict", 409, "Taken.", {
          reason: "slug_taken",
          details: {
            clashes: [{ site: "demo-en", slug: "team", path: "/team", taken_by: "leaf-other" }],
          },
        }),
      ),
  });
  const dialog = await screen.findByRole("dialog", { name: "Move Team" });

  const alert = await within(dialog).findByRole("alert");
  expect(alert.textContent).toContain("Another item at this level already uses this URL.");
  expect(alert.textContent).toContain("English: /team");
  expect(within(dialog).getByRole("button", { name: "Move" })).toHaveProperty("disabled", true);
  expect(moves(data)).toBe(0);
});

test("a failed move preview read shows the load error with Try again, and Move waits for the impact", async () => {
  let reads = 0;
  const { data } = renderDialog({
    move_preview: () => {
      reads += 1;
      return reads === 1
        ? Promise.reject(new AdminError("network", 0, "offline"))
        : Promise.resolve({
            changes: [{ site: "demo-en", leaf: TEAM.leaf, from: "/about/team", to: "/team" }],
            redirects: 1,
          });
    },
  });
  const dialog = await screen.findByRole("dialog", { name: "Move Team" });

  const alert = await within(dialog).findByRole("alert");
  expect(alert.textContent).toContain("Something went wrong. Try again.");
  expect(within(dialog).getByRole("button", { name: "Move" })).toHaveProperty("disabled", true);

  await userEvent.setup().click(within(alert).getByRole("button", { name: "Try again" }));

  expect(await within(dialog).findByText("English: /about/team → /team")).toBeTruthy();
  expect(within(dialog).queryByRole("alert")).toBeNull();
  expect(within(dialog).getByRole("button", { name: "Move" })).toHaveProperty("disabled", false);
  expect(previews(data)).toBe(2);
  expect(moves(data)).toBe(0);
});

test("after a move with redirects the toast action View redirects opens the automatic redirects of the site", async () => {
  const { data, router, onMoved } = renderDialog({
    move_preview: () =>
      Promise.resolve({
        changes: [{ site: "demo-en", leaf: TEAM.leaf, from: "/about/team", to: "/team" }],
        redirects: 1,
      }),
    leaf_move: () =>
      Promise.resolve({ leaf: TEAM.leaf, parent: HOME.leaf, redirects_created: 1, changes: [] }),
  });
  const dialog = await screen.findByRole("dialog", { name: "Move Team" });
  await within(dialog).findByText("English: /about/team → /team");
  const user = userEvent.setup();

  await user.click(within(dialog).getByRole("button", { name: "Move" }));

  const toast = (await screen.findByText("Team moved. 1 redirect created.")).closest<HTMLElement>(
    "[role=status]",
  );
  if (toast === null) throw new Error("the toast has no status element");
  expect(onMoved).toHaveBeenCalledWith(TEAM.leaf, HOME.leaf);
  expect(moves(data)).toBe(1);
  await user.click(within(toast).getByRole("button", { name: "View redirects" }));
  expect(router.navigations.at(-1)?.to).toBe("/admin/sites/demo-en/redirects?origin=automatic");
});

test("a move the preview refuses as parent_trashed shows the refusal without Try again, and Move stays disabled", async () => {
  const { data } = renderDialog({
    move_preview: () =>
      Promise.reject(
        new AdminError("conflict", 409, "The parent is in the trash.", {
          reason: "parent_trashed",
          details: { parent: HOME.leaf, label: "Home" },
        }),
      ),
  });
  const dialog = await screen.findByRole("dialog", { name: "Move Team" });

  const alert = await within(dialog).findByRole("alert");
  expect(alert.textContent).toBe("Home is in the trash. Choose another parent.");
  expect(within(alert).queryByRole("button", { name: "Try again" })).toBeNull();
  expect(within(dialog).getByRole("button", { name: "Move" })).toHaveProperty("disabled", true);
  expect(previews(data)).toBe(1);
  expect(moves(data)).toBe(0);
});

test("a move preview refused for permission says so without Try again and reads the session again into the session store", async () => {
  const session = createSessionStore(BEFORE);
  const { data } = renderDialog(
    {
      move_preview: () => Promise.reject(new AdminError("permission_denied", 403, "Denied.")),
      session_get: () => Promise.resolve(AFTER),
    },
    session,
  );
  const dialog = await screen.findByRole("dialog", { name: "Move Team" });

  const alert = await within(dialog).findByRole("alert");
  expect(alert.textContent).toContain("You don't have permission to do this.");
  expect(within(alert).queryByRole("button", { name: "Try again" })).toBeNull();
  expect(within(dialog).getByRole("button", { name: "Move" })).toHaveProperty("disabled", true);
  await vi.waitFor(() => {
    expect(data.calls.filter((call) => call.name === "session_get")).toHaveLength(1);
  });
  // The controls that offered the dialog follow the access the answer holds.
  await vi.waitFor(() => {
    expect(session.get()).toBe(AFTER);
  });
  expect(moves(data)).toBe(0);
});

/** The alert of the dialog when `move_preview` refuses with a conflict of `reason`. */
async function refusedWith(reason: string, details: Record<string, unknown>): Promise<HTMLElement> {
  renderDialog({
    move_preview: () =>
      Promise.reject(new AdminError("conflict", 409, "Refused.", { reason, details })),
  });
  const dialog = await screen.findByRole("dialog", { name: "Move Team" });
  const alert = await within(dialog).findByRole("alert");
  expect(within(alert).queryByRole("button", { name: "Try again" })).toBeNull();
  expect(within(dialog).getByRole("button", { name: "Move" })).toHaveProperty("disabled", true);
  return alert;
}

test("a parent missing on a site of the group says where and what to do", async () => {
  const alert = await refusedWith("parent_not_enabled", { sites: ["demo-nl"] });

  expect(alert.textContent).toBe(
    "Home isn't on Nederlands. Enable it there first, or choose another parent.",
  );
});

test("a reserved URL names the path per site", async () => {
  const alert = await refusedWith("path_reserved", {
    paths: [{ leaf: TEAM.leaf, site: "demo-en", path: "/admin" }],
  });

  expect(alert.querySelector("p")?.textContent).toBe(
    "This URL is reserved. Choose another parent or another slug.",
  );
  expect(within(alert).getByRole("listitem").textContent).toBe("English: /admin");
});

test("a URL that is too long names the path per site", async () => {
  const long = `/${"a".repeat(1030)}`;
  const alert = await refusedWith("path_too_long", {
    paths: [
      { leaf: TEAM.leaf, site: "demo-en", path: long },
      { leaf: TEAM.leaf, site: "demo-nl", path: long },
    ],
  });

  expect(alert.querySelector("p")?.textContent).toBe(
    "This URL is too long. Choose another parent or a shorter slug.",
  );
  expect(
    within(alert)
      .getAllByRole("listitem")
      .map((item) => item.textContent),
  ).toEqual([`English: ${long}`, `Nederlands: ${long}`]);
});
