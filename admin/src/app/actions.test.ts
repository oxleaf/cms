import { beforeAll, expect, test, vi } from "vitest";
import { createDataStub } from "../../tests/stubs/data";
import { AdminError } from "../data/errors";
import { createSessionStore } from "../data/session";
import { setMessages } from "../i18n";
import english from "../i18n/locales/en.json";
import { runAction } from "./actions";

beforeAll(() => {
  setMessages("en", english);
});

function toasts() {
  return { success: vi.fn(), error: vi.fn(), persistent: vi.fn() };
}

/** The session context before the refusal, and the one `session_get` answers after it. */
const BEFORE = { user: { name: "Ada Admin" }, access: { capabilities: [], sites: [] } };
const AFTER = { user: { name: "Ada Admin" }, access: { capabilities: ["assets.view"], sites: [] } };

/** What the list panel does when a row's "Publish" is activated. */
async function publishRow(failure: AdminError) {
  const data = createDataStub({
    leaf_publish: () => Promise.reject(failure),
    session_get: () => Promise.resolve(AFTER),
  });
  const session = createSessionStore(BEFORE);
  const shown = toasts();
  const result = await runAction({
    data,
    session,
    toasts: shown,
    perform: () => data.dispatch("leaf_publish", { leaf: "x", site: "demo-en" } as never),
    successText: () => "Published",
  });
  return { data, session, shown, result };
}

test("AC-ADATA-42 a failed action on the list panel shows the toast of its error kind", async () => {
  const denied = await publishRow(new AdminError("permission_denied", 403, "denied"));
  expect(denied.shown.error).toHaveBeenCalledWith("You don't have permission to do this.");
  expect(denied.data.calls.filter((call) => call.name === "session_get")).toHaveLength(1);
  // The answer is the session context every control reads from now on.
  expect(denied.session.get()).toBe(AFTER);

  const limited = await publishRow(
    new AdminError("rate_limited", 429, "slow", { retry_after_seconds: 30 }),
  );
  expect(limited.shown.error).toHaveBeenCalledWith("Too many requests. Try again in 30 seconds.");

  const failed = await publishRow(new AdminError("internal", 500, "boom"));
  expect(failed.shown.persistent).toHaveBeenCalledWith(
    "Something went wrong. Try again.",
    expect.any(Function),
  );

  for (const run of [denied, limited, failed]) {
    expect(run.shown.success).not.toHaveBeenCalled();
    expect(run.result).toBeUndefined();
  }
});
