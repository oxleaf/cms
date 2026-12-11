import { cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeAll, expect, test, vi } from "vitest";
import { AdminError } from "../data/errors";
import { setMessages } from "../i18n";
import english from "../i18n/locales/en.json";
import { createDataStub, type Answer } from "../../tests/stubs/data";
import { FormProviders } from "../../tests/stubs/providers";
import { createRouterStub } from "../../tests/stubs/router";
import { id, uxDocument } from "../../tests/ux";
import View from "../routes/leaf.revisions";

beforeAll(() => {
  setMessages("en", english);
});

afterEach(() => {
  cleanup();
});

const AT = "2026-12-01T12:00:00Z";
const PAULA = { kind: "user", user: "u-paula", name: "Paula Publisher" };

function revision(number: number, event: string, flags: { live?: boolean; draft?: boolean }) {
  return {
    id: `r-${String(number)}`,
    number,
    event,
    at: AT,
    actor: PAULA,
    source: "admin",
    detail: {},
    is_live: flags.live === true,
    is_draft: flags.draft === true,
    is_scheduled: false,
  };
}

/** The History of Services (`demo-en`) with revision #2 selected, as a user with `edit`. */
function renderHistory(
  answers: Record<string, Answer>,
  sides?: { from: Record<string, unknown>; to: Record<string, unknown>; refs: unknown },
) {
  const doc = uxDocument("leaf.services@demo-en");
  const props = {
    leaf: doc,
    revisions: {
      items: [
        revision(3, "updated", { draft: true }),
        revision(2, "published", { live: true }),
        revision(1, "created", {}),
      ],
    },
    from: sides?.from ?? { number: 1, fields: doc.fields },
    to: sides?.to ?? { number: 2, fields: doc.fields },
    access: { "demo-en": ["view", "edit", "publish"] },
    refs: sides?.refs ?? {},
  };
  const data = createDataStub(answers);
  const stub = createRouterStub({
    screen: "leaf.revisions",
    view: "leaf.revisions",
    params: { site: "demo-en", leafId: doc.leaf, n: "2" },
    props,
  });
  render(
    <FormProviders data={data} router={stub.router}>
      <View props={props} />
    </FormProviders>,
  );
  return { data, stub };
}

async function restore(): Promise<void> {
  await userEvent.click(await screen.findByRole("button", { name: "Restore revision #2" }));
  const dialog = await screen.findByRole("alertdialog", { name: "Restore revision #2?" });
  await userEvent.click(within(dialog).getByRole("button", { name: "Restore" }));
}

/** How long a test waits for a rejection nobody handles to be reported. */
const QUIET_MS = 50;

const NOT_RESTORED =
  "Not restored: Paula Publisher changed this item meanwhile. Check the history and restore again.";

function staleRestore(): Promise<never> {
  return Promise.reject(
    new AdminError("stale_version", 409, "stale", {
      current_version: 9,
      actor: PAULA,
      at: AT,
    }),
  );
}

test("a restore refused because someone saved meanwhile reads the screen again and says it was not restored", async () => {
  const { data, stub } = renderHistory({ revision_restore: staleRestore });

  await restore();

  await waitFor(() => {
    expect(stub.reloads).toHaveLength(1);
  });
  const notifications = screen.getByRole("region", { name: "Notifications" });
  await waitFor(() => {
    expect(notifications.textContent).toContain(NOT_RESTORED);
  });
  expect(notifications.textContent).not.toContain("Updated with changes by");
  expect(notifications.textContent).not.toContain("Something went wrong. Try again.");
  expect(screen.queryByRole("alertdialog")).toBeNull();
  expect(stub.navigations).toEqual([]);
  expect(data.calls.filter((call) => call.name === "revision_restore")).toHaveLength(1);
});

test("a refused restore says it was not restored when reading the screen again fails too", async () => {
  const unhandled: unknown[] = [];
  const onUnhandled = (event: PromiseRejectionEvent) => {
    unhandled.push(event.reason);
    event.preventDefault();
  };
  window.addEventListener("unhandledrejection", onUnhandled);
  const errors = vi.spyOn(console, "error").mockImplementation(() => {});
  try {
    const { stub } = renderHistory({ revision_restore: staleRestore });
    let reloads = 0;
    stub.router.reload = () => {
      reloads += 1;
      return Promise.reject(new TypeError("Failed to fetch"));
    };

    await restore();

    const notifications = screen.getByRole("region", { name: "Notifications" });
    await waitFor(() => {
      expect(notifications.textContent).toContain(NOT_RESTORED);
    });
    expect(reloads).toBe(1);
    await new Promise((resolve) => setTimeout(resolve, QUIET_MS));
    expect(unhandled).toEqual([]);
    expect(stub.navigations).toEqual([]);
  } finally {
    window.removeEventListener("unhandledrejection", onUnhandled);
    errors.mockRestore();
  }
});

test("a restore of a leaf in the trash, or one that is rate limited, says so as the edit screen does", async () => {
  const first = renderHistory({
    revision_restore: () => Promise.reject(new AdminError("trashed", 410, "trashed", {})),
  });
  await restore();
  await waitFor(() => {
    expect(first.stub.reloads).toHaveLength(1);
  });
  expect(screen.getByRole("region", { name: "Notifications" }).textContent).toContain(
    "Something went wrong. Try again.",
  );
  cleanup();

  renderHistory({
    revision_restore: () =>
      Promise.reject(new AdminError("rate_limited", 429, "slow down", { retry_after_seconds: 30 })),
  });
  await restore();
  await waitFor(() => {
    expect(screen.getByRole("region", { name: "Notifications" }).textContent).toContain(
      "Too many requests. Try again in 30 seconds.",
    );
  });
});

test("a changed block whose text did not change shows its old and new summary in the compare view", async () => {
  const doc = uxDocument("leaf.services@demo-en");
  const photo = { _uid: "u-photo", _type: "image", image: id("asset.office"), caption: "" };
  const from = { ...doc.fields, blocks: [photo] };
  const to = { ...doc.fields, blocks: [{ ...photo, image: id("asset.teamAda") }] };
  renderHistory(
    {},
    {
      from: { number: 1, fields: from },
      to: { number: 2, fields: to },
      refs: {
        assets: {
          [id("asset.office")]: { filename: "office.jpg" },
          [id("asset.teamAda")]: { filename: "team-ada.jpg" },
        },
      },
    },
  );

  const table = await screen.findByRole("table", { name: "Compare" });
  const row = within(table)
    .getAllByRole("row")
    .find((candidate) => candidate.textContent.includes("Changed"));
  if (row === undefined) throw new Error("no changed row");
  const cells = within(row).getAllByRole("cell");
  expect(cells.map((cell) => cell.textContent)).toEqual([
    "Changed",
    "Image: office.jpg",
    "Image: team-ada.jpg",
  ]);
});
