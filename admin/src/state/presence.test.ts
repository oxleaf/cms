import { afterEach, beforeAll, expect, test, vi } from "vitest";
import { createDataClient } from "../data/client";
import type { Transport, TransportResponse } from "../data/transport";
import { setMessages } from "../i18n";
import english from "../i18n/locales/en.json";
import { createDataStub } from "../../tests/stubs/data";
import { createToastStub, id, leafForm, uxDocument } from "../../tests/ux";
import { actorName, conflictHandlers, createLeafConflict } from "./conflict";
import { createLeafPresence, startPresence } from "./presence";
import { createReauth } from "./reauth";

beforeAll(() => {
  setMessages("en", english);
});

afterEach(() => {
  vi.useRealTimers();
});

const EDDIE = { kind: "user", user: "u-eddie", name: "Eddie Editor" };
/** How long the stubbed server takes to answer a poll, and a save. */
const SLOW_POLL_MS = 2500;
const POLL_MS = 500;
const SAVE_MS = 100;

function presenceAnswer(
  version: number,
  present: { user: string; name: string; site: string }[] = [],
) {
  return {
    version,
    status: "changed",
    updated_at: "2026-12-01T12:00:00Z",
    updated_by: EDDIE,
    present,
    trashed: null,
  };
}

test("AC-ASTATE-07 polls one at a time, an interval after the previous settled, and aborts on unmount", async () => {
  vi.useFakeTimers();
  const t0 = Date.now();
  const starts: number[] = [];
  const signals: AbortSignal[] = [];
  let inFlight = 0;
  let most = 0;
  const data = createDataStub({
    presence_poll: (_input, opts) => {
      starts.push(Date.now() - t0);
      if (opts?.signal !== undefined) signals.push(opts.signal);
      inFlight += 1;
      most = Math.max(most, inFlight);
      return new Promise((resolve) =>
        setTimeout(() => {
          inFlight -= 1;
          resolve(presenceAnswer(4));
        }, SLOW_POLL_MS),
      );
    },
  });

  const presence = startPresence({
    data,
    leaf: id("leaf.services"),
    site: "demo-en",
    intervalMs: 1000,
    epoch: () => 0,
    saving: () => false,
  });
  await vi.advanceTimersByTimeAsync(8000);
  presence.stop();

  expect(starts).toEqual([0, 3500, 7000]);
  expect(most).toBe(1);
  expect(signals).toHaveLength(3);
  expect(signals[2]?.aborted).toBe(true);
  expect(signals[0]?.aborted).toBe(false);
});

test("AC-ASTATE-08 a failed poll keeps the list, and an expired session pauses polling until another call succeeds", async () => {
  vi.useFakeTimers();
  const polls: number[] = [];
  const responses: TransportResponse[] = [
    {
      status: 200,
      adminVersion: null,
      text: JSON.stringify({
        data: presenceAnswer(4, [{ user: "u-eddie", name: "Eddie Editor", site: "demo-en" }]),
      }),
    },
    {
      status: 500,
      adminVersion: null,
      text: JSON.stringify({ error: { kind: "internal", message: "x" } }),
    },
    {
      status: 401,
      adminVersion: null,
      text: JSON.stringify({ error: { kind: "unauthenticated", message: "x" } }),
    },
    { status: 200, adminVersion: null, text: JSON.stringify({ data: presenceAnswer(4) }) },
  ];
  const t0 = Date.now();
  const transport: Transport = (path) => {
    if (path.endsWith("/presence_poll")) {
      polls.push(Date.now() - t0);
      return Promise.resolve(responses.shift() ?? (responses[0] as TransportResponse));
    }
    return Promise.resolve({ status: 200, adminVersion: null, text: '{"data":{"version":5}}' });
  };
  const location = { assign: vi.fn() };
  const reauth = createReauth({ signIn: () => Promise.reject(new Error("unused")), location });
  const onUnauthenticated = vi.fn();
  const data = createDataClient({ transport, reauth, onUnauthenticated });
  const lists: string[][] = [];

  const presence = startPresence({
    data,
    leaf: id("leaf.services"),
    site: "demo-en",
    intervalMs: 1000,
    epoch: () => 0,
    saving: () => false,
  });
  presence.subscribe(() => {
    lists.push(presence.getState().present.map((user) => user.name));
  });
  await vi.advanceTimersByTimeAsync(0);
  expect(presence.getState().present.map((user) => user.name)).toContain("Eddie Editor");
  await vi.advanceTimersByTimeAsync(1000);
  expect(polls).toHaveLength(2);
  expect(presence.getState().present.map((user) => user.name)).toContain("Eddie Editor");
  await vi.advanceTimersByTimeAsync(1000);
  expect(polls).toHaveLength(3);
  await vi.advanceTimersByTimeAsync(5000);
  expect(polls).toHaveLength(3);
  expect(reauth.getState().opened).toBe(0);
  expect(location.assign).not.toHaveBeenCalled();
  expect(onUnauthenticated).toHaveBeenCalledWith("ignore");

  await data.dispatch("leaf_update", {
    leaf: id("leaf.services"),
    site: "demo-en",
    base_version: 4,
    fields: {},
  });
  expect(polls).toHaveLength(3);
  await vi.advanceTimersByTimeAsync(1000);
  expect(polls).toHaveLength(4);
  presence.stop();
  expect(lists.every((names) => names.length <= 1)).toBe(true);
});

test("AC-ASTATE-11 a poll answer from before a save is dropped", async () => {
  vi.useFakeTimers();
  const version = uxDocument("leaf.services@demo-en").version;
  const data = createDataStub({
    presence_poll: () =>
      new Promise((resolve) =>
        setTimeout(() => {
          resolve(presenceAnswer(version));
        }, POLL_MS),
      ),
    leaf_update: () =>
      new Promise((resolve) =>
        setTimeout(() => {
          resolve({ version: version + 1 });
        }, SAVE_MS),
      ),
  });
  const toasts = createToastStub();
  const conflict = createLeafConflict({ data, toasts });
  const form = leafForm("leaf.services@demo-en", {
    data,
    toasts,
    texts: { saved: () => "Changes saved" },
    ...conflictHandlers(conflict),
  });
  conflict.attach(form);
  const presence = createLeafPresence({ form, conflict, data, intervalMs: 1000 });

  presence.start();
  await vi.advanceTimersByTimeAsync(50);
  form.setValue("fields.title", "Services, changed");
  const saved = form.saveNow();
  await vi.advanceTimersByTimeAsync(950);
  await saved;
  presence.stop();

  expect(form.baseVersion).toBe(version + 1);
  expect(conflict.getState().banner).toBeNull();
  expect(toasts.requested).toEqual([{ kind: "success", text: "Changes saved" }]);
  expect(data.calls.filter((call) => call.name === "leaf_get")).toEqual([]);
  form.destroy();
});

test("AC-ASTATE-10 a newer version on a dirty form shows the banner and loads nothing", async () => {
  const version = uxDocument("leaf.services@demo-en").version;
  const data = createDataStub({
    presence_poll: () => Promise.resolve(presenceAnswer(version + 1)),
    leaf_get: () =>
      Promise.resolve({ ...uxDocument("leaf.services@demo-en"), version: version + 1 }),
  });
  const conflict = createLeafConflict({ data });
  const form = leafForm("leaf.services@demo-en", { data, ...conflictHandlers(conflict) });
  conflict.attach(form);
  const text = (form.values.fields["blocks"] as Record<string, unknown>[]).findIndex(
    (block) => block["_type"] === "text",
  );
  form.setValue(`fields.blocks[${String(text)}].body`, {
    type: "doc",
    content: [{ type: "paragraph", content: [{ type: "text", text: "Paula's text." }] }],
  });
  const before = form.values;
  const presence = createLeafPresence({ form, conflict, data, intervalMs: 1000 });

  presence.start();
  await vi.waitFor(() => {
    expect(conflict.getState().banner).not.toBeNull();
  });
  presence.stop();

  expect(form.values).toBe(before);
  expect(form.baseVersion).toBe(version);
  expect(data.calls.filter((call) => call.name === "leaf_get")).toEqual([]);
  expect(actorName(conflict.getState().banner?.actor)).toBe("Eddie Editor");
  form.destroy();
});
