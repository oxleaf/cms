import { afterEach, beforeAll, expect, test, vi } from "vitest";
import { createDataClient } from "../data/client";
import type { Transport, TransportResponse } from "../data/transport";
import { setMessages } from "../i18n";
import english from "../i18n/locales/en.json";
import { PRESENCE_HIDDEN_GRACE_MS, PRESENCE_IDLE_MS } from "../lib/timing";
import { createDataStub } from "../../tests/stubs/data";
import { createToastStub, id, leafForm, uxDocument } from "../../tests/ux";
import { actorName, conflictHandlers, createLeafConflict } from "./conflict";
import { createLeafPresence, startPresence, type PresenceOptions } from "./presence";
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

/** A document whose visibility the test switches; `visibilitychange` fires on each switch. */
function switchableDocument(initial: DocumentVisibilityState) {
  const events = new EventTarget();
  const page = {
    visibilityState: initial,
    addEventListener: events.addEventListener.bind(events),
    removeEventListener: events.removeEventListener.bind(events),
  };
  return {
    visibility: page as NonNullable<PresenceOptions["visibility"]>,
    set(next: DocumentVisibilityState) {
      page.visibilityState = next;
      events.dispatchEvent(new Event("visibilitychange"));
    },
  };
}

/** A poller with `poll_interval_ms` 1000 whose read stub settles at once; `starts` are the times
 * (since its start) at which a poll started. */
function pausablePoller(visibility: PresenceOptions["visibility"], activity: EventTarget) {
  const t0 = Date.now();
  const starts: number[] = [];
  const data = createDataStub({
    presence_poll: () => {
      starts.push(Date.now() - t0);
      return Promise.resolve(presenceAnswer(4));
    },
  });
  const presence = startPresence({
    data,
    leaf: id("leaf.services"),
    site: "demo-en",
    intervalMs: 1000,
    epoch: () => 0,
    saving: () => false,
    ...(visibility === undefined ? {} : { visibility }),
    activity,
  });
  return { presence, starts, now: () => Date.now() - t0 };
}

/** Every 1000 ms from `first` up to `last`, both included. */
function everySecond(first: number, last: number): number[] {
  const times: number[] = [];
  for (let at = first; at <= last; at += 1000) times.push(at);
  return times;
}

test("AC-ASTATE-30 hidden for PRESENCE_HIDDEN_GRACE_MS the poller pauses and polls at once when the document is visible again", async () => {
  vi.useFakeTimers();
  const page = switchableDocument("visible");
  const { presence, starts, now } = pausablePoller(page.visibility, new EventTarget());

  await vi.advanceTimersByTimeAsync(2500);
  expect(starts).toEqual([0, 1000, 2000]);
  const hiddenAt = now();
  page.set("hidden");
  await vi.advanceTimersByTimeAsync(PRESENCE_HIDDEN_GRACE_MS + 5000);
  const whileHidden = starts.filter((at) => at > hiddenAt);
  const visibleAt = now();
  page.set("visible");
  await vi.advanceTimersByTimeAsync(1500);
  presence.stop();

  // Every 1000 ms while hidden for less than the grace, then none until visible.
  const lastBeforePause = hiddenAt + PRESENCE_HIDDEN_GRACE_MS - 500;
  expect(whileHidden).toEqual(everySecond(3000, lastBeforePause));
  expect(starts.filter((at) => at >= visibleAt)).toEqual([visibleAt, visibleAt + 1000]);
});

test("AC-ASTATE-31 without activity for PRESENCE_IDLE_MS the poller pauses and polls at once on the next activity", async () => {
  vi.useFakeTimers();
  const activity = new EventTarget();
  const { presence, starts, now } = pausablePoller(
    switchableDocument("visible").visibility,
    activity,
  );

  await vi.advanceTimersByTimeAsync(5000);
  await vi.advanceTimersByTimeAsync(300);
  const movedAt = now();
  activity.dispatchEvent(new Event("pointermove"));
  await vi.advanceTimersByTimeAsync(0);
  const afterMove = starts.length;
  await vi.advanceTimersByTimeAsync(PRESENCE_IDLE_MS + 5000);
  const whileIdle = starts.filter((at) => at > movedAt);
  const keyAt = now();
  activity.dispatchEvent(new Event("keydown"));
  await vi.advanceTimersByTimeAsync(1500);
  presence.stop();

  // The `pointermove` outside a pause started no poll of its own.
  expect(afterMove).toBe(6);
  expect(starts.slice(0, afterMove)).toEqual(everySecond(0, movedAt - 300));
  // Every 1000 ms until PRESENCE_IDLE_MS had passed since the `pointermove`, then none.
  expect(whileIdle).toEqual(everySecond(6000, movedAt + PRESENCE_IDLE_MS - 300));
  expect(starts.filter((at) => at >= keyAt)).toEqual([keyAt, keyAt + 1000]);
});

test("AC-ASTATE-32 a poller mounted in a hidden document sends its first poll when the document becomes visible", async () => {
  vi.useFakeTimers();
  const page = switchableDocument("hidden");
  const { presence, starts, now } = pausablePoller(page.visibility, new EventTarget());

  await vi.advanceTimersByTimeAsync(5000);
  expect(starts).toEqual([]);
  const visibleAt = now();
  page.set("visible");
  await vi.advanceTimersByTimeAsync(1500);
  presence.stop();

  expect(starts).toEqual([visibleAt, visibleAt + 1000]);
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
