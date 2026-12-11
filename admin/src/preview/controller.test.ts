import { afterEach, beforeAll, beforeEach, expect, test, vi } from "vitest";
import { AdminError } from "../data/errors";
import type { LeafForm } from "../form/model";
import { setMessages, t } from "../i18n";
import english from "../i18n/locales/en.json";
import { createLeafConflict, conflictHandlers, type LeafConflict } from "../state/conflict";
import { createDataStub, type Answer } from "../../tests/stubs/data";
import { createToastStub, formTexts, id, leafForm, uxDocument } from "../../tests/ux";
import {
  createPreviewController,
  type MessageSource,
  type PreviewController,
  type PreviewFrame,
  type PreviewMessageEvent,
} from "./controller";

const SITE_ORIGIN = "http://site.test";
/** How long the stubbed `refs_resolve` takes to answer the request made when the pane opens. */
const FIRST_REFS_MS = 300;
/** How long it takes to answer for a reference added later. */
const LATER_REFS_MS = 400;
/** How long each read of a stubbed `refs_resolve` for many references takes. */
const CHUNK_REFS_MS = 50;
/** How long a slow stubbed `leaf_update` takes. */
const SLOW_SAVE_MS = 2000;
const UUID_V4 = /^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/;
const ABOUT = id("leaf.about");
const ABOUT_VERSION = uxDocument("leaf.about@demo-en").version;
/** The index of the Call to action block in the blocks of About us (`demo-en`). */
const CTA_INDEX = (
  uxDocument("leaf.about@demo-en").fields["blocks"] as Record<string, unknown>[]
).findIndex((block) => block["_type"] === "cta");

beforeAll(() => {
  setMessages("en", english);
});

beforeEach(() => {
  vi.useFakeTimers();
});

afterEach(() => {
  vi.useRealTimers();
});

/** An iframe stub: a fake window with a recording post, the `src` values set and `load`. */
function frameStub() {
  const posted: { message: Record<string, unknown>; origin: string }[] = [];
  const srcs: string[] = [];
  const onLoad = new Set<() => void>();
  const page = {
    postMessage: (message: unknown, origin: string) => {
      posted.push({ message: message as Record<string, unknown>, origin });
    },
  };
  let src = "";
  const frame: PreviewFrame = {
    get src() {
      return src;
    },
    set src(value: string) {
      src = value;
      srcs.push(value);
    },
    referrerPolicy: "",
    contentWindow: page,
    addEventListener: (_type, listener) => {
      onLoad.add(listener);
    },
    removeEventListener: (_type, listener) => {
      onLoad.delete(listener);
    },
  };
  return {
    frame,
    page,
    posted,
    srcs,
    fireLoad() {
      for (const listener of Array.from(onLoad)) listener();
    },
  };
}

/** The admin window's `message` events, sent by the test. */
function messageSource() {
  const listeners = new Set<(event: PreviewMessageEvent) => void>();
  const source: MessageSource = {
    addEventListener: (_type, listener) => {
      listeners.add(listener);
    },
    removeEventListener: (_type, listener) => {
      listeners.delete(listener);
    },
  };
  return {
    source,
    send(event: PreviewMessageEvent) {
      for (const listener of Array.from(listeners)) listener(event);
    },
  };
}

interface Setup {
  controller: PreviewController;
  form: LeafForm;
  data: ReturnType<typeof createDataStub>;
  frame: ReturnType<typeof frameStub>;
  messages: ReturnType<typeof messageSource>;
  toasts: ReturnType<typeof createToastStub>;
  conflict: LeafConflict;
  /** A valid ready message from the frame. */
  ready(): void;
  /** The update messages posted to the frame, oldest first. */
  updates(): Record<string, unknown>[];
}

/** "The preview controller" for `leaf.about` on `demo-en`, with the answers the test gives. */
function setup(
  answers: Record<string, Answer> = {},
  shared?: { data: ReturnType<typeof createDataStub> },
): Setup {
  const data =
    shared?.data ??
    createDataStub({
      preview_url: () =>
        Promise.resolve({
          url: `${SITE_ORIGIN}/about?token=tok1`,
          mode: "client-merge",
          expires_at: "2026-12-01T13:00:00Z",
          target: "leaf",
        }),
      refs_resolve: () => Promise.resolve({ leaves: {}, assets: {} }),
      ...answers,
    });
  const toasts = createToastStub();
  const conflict = createLeafConflict({ data });
  const form = leafForm("leaf.about@demo-en", {
    data,
    toasts,
    texts: formTexts(t),
    ...conflictHandlers(conflict),
  });
  conflict.attach(form);
  const frame = frameStub();
  const messages = messageSource();
  const controller = createPreviewController({
    data,
    form,
    conflict,
    mayEdit: true,
    messages: messages.source,
  });
  controller.attach(frame.frame);
  return {
    controller,
    form,
    data,
    frame,
    messages,
    toasts,
    conflict,
    ready() {
      messages.send({
        data: {
          source: "oxleaf",
          version: 1,
          type: "preview:ready",
          leafId: ABOUT,
          site: "demo-en",
        },
        origin: SITE_ORIGIN,
        source: frame.page,
      });
    },
    updates: () => frame.posted.map((entry) => entry.message),
  };
}

function reads(data: ReturnType<typeof createDataStub>, name: string) {
  return data.calls.filter((call) => call.kind === "read" && call.name === name);
}

function dispatches(data: ReturnType<typeof createDataStub>, name?: string) {
  return data.calls.filter(
    (call) => call.kind === "dispatch" && (name === undefined || call.name === name),
  );
}

function setTitle(form: LeafForm, title: string) {
  form.setValue("fields.title", title);
}

/** A resolved leaf as leaf props carry it. */
function leafRef(name: string, title: string) {
  return { id: id(name), content_type: "page", title, href: `/${title.toLowerCase()}`, fields: {} };
}

/** A resolved asset as leaf props carry it. */
function assetRef(name: string) {
  return { id: id(name), kind: "image", filename: `${name}.jpg`, url: `/${name}.jpg` };
}

test("AC-APREV-03 opening the pane reads preview_url once and loads its URL without a referrer", async () => {
  const { controller, data, frame } = setup();

  controller.open();
  await vi.advanceTimersByTimeAsync(0);

  expect(reads(data, "preview_url").map((call) => call.input)).toEqual([
    { leaf: ABOUT, site: "demo-en" },
  ]);
  expect(frame.frame.src).toBe("http://site.test/about?token=tok1");
  expect(frame.frame.referrerPolicy).toBe("no-referrer");
  expect(controller.getState().phase).toBe("loading");
});

test("AC-APREV-04 only a ready message of the frame, its origin, leaf and site makes it ready", async () => {
  const { controller, frame, messages } = setup();
  controller.open();
  await vi.advanceTimersByTimeAsync(0);
  const valid = {
    source: "oxleaf",
    version: 1,
    type: "preview:ready",
    leafId: ABOUT,
    site: "demo-en",
  };
  const wrong: PreviewMessageEvent[] = [
    { data: valid, origin: "http://evil.test", source: frame.page },
    { data: valid, origin: SITE_ORIGIN, source: { postMessage: () => {} } },
    { data: { ...valid, leafId: id("leaf.contact") }, origin: SITE_ORIGIN, source: frame.page },
    { data: { ...valid, version: 2 }, origin: SITE_ORIGIN, source: frame.page },
    { data: "ready", origin: SITE_ORIGIN, source: frame.page },
  ];

  for (const event of wrong) {
    messages.send(event);
    await vi.advanceTimersByTimeAsync(0);
    expect(controller.getState().phase).toBe("loading");
    expect(frame.posted).toEqual([]);
  }
  messages.send({ data: valid, origin: SITE_ORIGIN, source: frame.page });
  await vi.advanceTimersByTimeAsync(0);

  expect(controller.getState().phase).toBe("ready");
});

/** The pane opens and a valid ready message arrives; the first update is sent. */
async function readyWithFirstUpdate(): Promise<Setup> {
  const setupResult = setup();
  setupResult.controller.open();
  await vi.advanceTimersByTimeAsync(0);
  setupResult.ready();
  await vi.advanceTimersByTimeAsync(0);
  return setupResult;
}

test("AC-APREV-05 the ready message is answered with one update holding the whole form", async () => {
  const { form, frame } = await readyWithFirstUpdate();

  expect(frame.posted).toHaveLength(1);
  const [first] = frame.posted;
  expect(first?.origin).toBe(SITE_ORIGIN);
  const message = first?.message ?? {};
  expect(message).toEqual({
    source: "oxleaf",
    version: 1,
    type: "preview:update",
    leafId: ABOUT,
    site: "demo-en",
    seq: 1,
    props: { fields: form.values.fields, refs: expect.anything() as unknown },
  });
  const props = message["props"] as { fields: unknown; refs: Record<string, unknown> };
  expect(props.fields).toEqual(form.values.fields);
  expect(Object.keys(props.refs).sort()).toEqual(["assets", "leaves"]);
});

/** Five title changes within 100 ms. */
async function fiveQuickChanges(setupResult: Setup): Promise<void> {
  for (const [index, title] of ["A", "Ab", "Abo", "Abou", "About us 5"].entries()) {
    if (index > 0) await vi.advanceTimersByTimeAsync(25);
    setTitle(setupResult.form, title);
  }
}

test("AC-APREV-06 changes are sent once, 150 ms after the last one, with the whole form", async () => {
  const setupResult = await readyWithFirstUpdate();
  const { form, frame } = setupResult;

  await fiveQuickChanges(setupResult);
  await vi.advanceTimersByTimeAsync(149);
  expect(frame.posted).toHaveLength(1);
  await vi.advanceTimersByTimeAsync(1);

  expect(frame.posted).toHaveLength(2);
  const message = frame.posted[1]?.message ?? {};
  expect(message["seq"]).toBe(2);
  const fields = (message["props"] as { fields: Record<string, unknown> }).fields;
  expect(fields["title"]).toBe("About us 5");
  expect(fields).toEqual(form.values.fields);
  expect(Object.keys(fields).sort()).toEqual(["blocks", "seo", "title"]);
});

test("AC-APREV-07 Refresh preview reads a new URL and starts the sequence again", async () => {
  let token = "tok1";
  const setupResult = setup({
    preview_url: () =>
      Promise.resolve({ url: `${SITE_ORIGIN}/about?token=${token}`, mode: "client-merge" }),
  });
  const { controller, data, form, frame } = setupResult;
  controller.open();
  await vi.advanceTimersByTimeAsync(0);
  setupResult.ready();
  await vi.advanceTimersByTimeAsync(0);
  await fiveQuickChanges(setupResult);
  await vi.advanceTimersByTimeAsync(150);
  expect(frame.posted.map((entry) => entry.message["seq"])).toEqual([1, 2]);

  token = "tok2";
  controller.load();
  await vi.advanceTimersByTimeAsync(0);
  setupResult.ready();
  await vi.advanceTimersByTimeAsync(0);
  setTitle(form, "About us again");
  await vi.advanceTimersByTimeAsync(150);

  expect(reads(data, "preview_url")).toHaveLength(2);
  expect(frame.frame.src.endsWith("token=tok2")).toBe(true);
  expect(frame.posted.slice(2).map((entry) => entry.message["seq"])).toEqual([1, 2]);
});

test("AC-APREV-08 client merge never saves, and sends at most one update per change", async () => {
  const setupResult = await readyWithFirstUpdate();
  const { data, form, frame } = setupResult;
  const before = frame.posted.length;

  // 20 changes over 5000 ms, some closer together than the debounce.
  const gaps = [100, 400, 50, 300, 200, 150, 500, 10, 290, 250];
  for (let change = 0; change < 20; change += 1) {
    setTitle(form, `About us ${String(change)}`);
    await vi.advanceTimersByTimeAsync(gaps[change % gaps.length] ?? 250);
  }
  await vi.advanceTimersByTimeAsync(1000);

  expect(dispatches(data)).toEqual([]);
  const sent = frame.posted.length - before;
  expect(sent).toBeGreaterThanOrEqual(1);
  expect(sent).toBeLessThanOrEqual(20);
});

/** The resolved forms of the references of About us (`demo-en`). */
const ABOUT_REFS = {
  leaves: { [id("leaf.contact")]: leafRef("leaf.contact", "Contact") },
  assets: {
    [id("asset.heroMountains")]: assetRef("asset.heroMountains"),
    [id("asset.teamAda")]: assetRef("asset.teamAda"),
  },
};

/** The first resolution answers after 300 ms, the ready message arrives at 100 ms. */
async function slowFirstResolution(
  refsResolve: Answer = () =>
    new Promise((resolve) => {
      setTimeout(() => {
        resolve(ABOUT_REFS);
      }, FIRST_REFS_MS);
    }),
): Promise<Setup & { resolver: { answer: Answer } }> {
  const resolver = { answer: refsResolve };
  const setupResult = setup({
    refs_resolve: (input, opts) => resolver.answer(input, opts),
  });
  setupResult.controller.open();
  await vi.advanceTimersByTimeAsync(100);
  setupResult.ready();
  await vi.advanceTimersByTimeAsync(199);
  return { ...setupResult, resolver };
}

test("AC-APREV-10 the first update waits for the references the pane asked for when it opened", async () => {
  const { data, frame } = await slowFirstResolution();
  expect(frame.posted).toEqual([]);
  await vi.advanceTimersByTimeAsync(1);
  expect(frame.posted).toHaveLength(1);
  await vi.advanceTimersByTimeAsync(100);

  const calls = reads(data, "refs_resolve");
  expect(calls).toHaveLength(1);
  const input = calls[0]?.input as { site: string; leaves: string[]; assets: string[] };
  expect(input.site).toBe("demo-en");
  expect(new Set(input.leaves)).toEqual(new Set([id("leaf.contact")]));
  expect(new Set(input.assets)).toEqual(new Set([id("asset.heroMountains"), id("asset.teamAda")]));
  expect(frame.posted).toHaveLength(1);
  const message = frame.posted[0]?.message ?? {};
  expect(message["seq"]).toBe(1);
  expect((message["props"] as { refs: unknown }).refs).toEqual(ABOUT_REFS);
});

test("AC-APREV-11 a new reference is resolved once, sent when known, and an unknown one never again", async () => {
  const setupResult = await slowFirstResolution();
  await vi.advanceTimersByTimeAsync(101);
  const { data, form, frame } = setupResult;
  expect(frame.posted).toHaveLength(1);
  const services = id("leaf.services");
  const unknown = "00000000-0000-4000-8000-000000000123";
  setupResult.resolver.answer = () =>
    new Promise((resolve) => {
      setTimeout(() => {
        resolve({ leaves: { [services]: leafRef("leaf.services", "Services") }, assets: {} });
      }, LATER_REFS_MS);
    });
  const link = `fields.blocks[${String(CTA_INDEX)}].link`;
  const setLink = (leaf: string) => {
    form.setValue(link, { type: "page", leaf, text: null });
  };

  setLink(services);
  await vi.advanceTimersByTimeAsync(150);
  expect(frame.posted).toHaveLength(2);
  const second = frame.posted[1]?.message["props"] as { refs: { leaves: Record<string, unknown> } };
  expect(Object.keys(second.refs.leaves)).not.toContain(services);
  expect(
    reads(data, "refs_resolve")
      .slice(1)
      .map((call) => call.input),
  ).toEqual([{ site: "demo-en", leaves: [services], assets: [] }]);
  await vi.advanceTimersByTimeAsync(250);
  expect(frame.posted).toHaveLength(3);
  const third = frame.posted[2]?.message["props"] as { refs: { leaves: Record<string, unknown> } };
  expect(third.refs.leaves[services]).toEqual(leafRef("leaf.services", "Services"));

  setLink(unknown);
  await vi.advanceTimersByTimeAsync(500);
  setLink(services);
  await vi.advanceTimersByTimeAsync(500);

  const asked = reads(data, "refs_resolve").slice(1);
  expect(asked.map((call) => call.input)).toEqual([
    { site: "demo-en", leaves: [services], assets: [] },
    { site: "demo-en", leaves: [unknown], assets: [] },
  ]);
});

test("AC-APREV-12 without a ready message for 10 s the preview is unavailable until Try again", async () => {
  const setupResult = setup();
  const { controller, data } = setupResult;
  controller.open();
  await vi.advanceTimersByTimeAsync(9999);
  expect(controller.getState().phase).toBe("loading");
  await vi.advanceTimersByTimeAsync(1);
  expect(controller.getState().phase).toBe("unavailable");

  controller.load();
  await vi.advanceTimersByTimeAsync(0);
  expect(reads(data, "preview_url")).toHaveLength(2);
  expect(controller.getState().phase).toBe("loading");
  await vi.advanceTimersByTimeAsync(9000);
  setupResult.ready();
  expect(controller.getState().phase).toBe("ready");
  await vi.advanceTimersByTimeAsync(5000);

  expect(controller.getState().phase).toBe("ready");
});

test("AC-APREV-13 only a rendered message with a sequence number already sent counts", async () => {
  const setupResult = await readyWithFirstUpdate();
  const { controller, form, frame, messages } = setupResult;
  setTitle(form, "Two");
  await vi.advanceTimersByTimeAsync(150);
  setTitle(form, "Three");
  await vi.advanceTimersByTimeAsync(150);
  expect(frame.posted.map((entry) => entry.message["seq"])).toEqual([1, 2, 3]);

  const seen: number[] = [];
  for (const seq of [2, 7, "3", 3]) {
    messages.send({
      data: { source: "oxleaf", version: 1, type: "preview:rendered", seq },
      origin: SITE_ORIGIN,
      source: frame.page,
    });
    seen.push(controller.getState().renderedSeq);
  }

  expect(seen).toEqual([2, 2, 2, 3]);
});

/** The answers of an autosave-and-reload fixture. */
function autosaveAnswers(leafUpdate: Answer): Record<string, Answer> {
  return {
    preview_url: () =>
      Promise.resolve({ url: `${SITE_ORIGIN}/about?token=tok1`, mode: "autosave-reload" }),
    leaf_update: leafUpdate,
  };
}

/** An autosave-and-reload preview that is ready, and a title change that starts an autosave. */
async function firstAutosave(shared?: { data: ReturnType<typeof createDataStub> }) {
  let version = ABOUT_VERSION;
  const setupResult = setup(
    autosaveAnswers(() => {
      version += 1;
      return Promise.resolve({ version });
    }),
    shared,
  );
  const { controller, form, frame } = setupResult;
  controller.open();
  await vi.advanceTimersByTimeAsync(0);
  frame.fireLoad();
  setTitle(form, "About us 1");
  return setupResult;
}

test("AC-APREV-14 autosave saves once a second after the last change, then loads the frame again", async () => {
  const setupResult = await firstAutosave();
  const { controller, data, form, frame, toasts } = setupResult;
  expect(controller.getState().phase).toBe("ready");
  expect(frame.posted).toEqual([]);

  await vi.advanceTimersByTimeAsync(999);
  expect(dispatches(data)).toEqual([]);
  await vi.advanceTimersByTimeAsync(1);

  const saves = dispatches(data, "leaf_update");
  expect(saves).toHaveLength(1);
  const input = saves[0]?.input as Record<string, unknown>;
  expect(input["base_version"]).toBe(ABOUT_VERSION);
  expect(input["fields"]).toEqual(form.values.fields);
  expect(input["autosave_run"]).toMatch(UUID_V4);
  expect(reads(data, "preview_url")).toHaveLength(2);
  expect(frame.srcs).toHaveLength(2);
  expect(form.save.phase).toBe("saved");
  expect(toasts.requested).toEqual([]);
  expect(frame.posted).toEqual([]);
});

test("AC-APREV-15 the autosaves of one run share its identifier; a save or a remount starts another", async () => {
  const setupResult = await firstAutosave();
  const { controller, data, form } = setupResult;
  await vi.advanceTimersByTimeAsync(1000);
  const runOf = (index: number) =>
    (dispatches(data, "leaf_update")[index]?.input as Record<string, unknown> | undefined)?.[
      "autosave_run"
    ];
  const first = runOf(0);

  setTitle(form, "About us 2");
  await vi.advanceTimersByTimeAsync(1000);
  setTitle(form, "About us 3");
  await form.saveNow();
  setTitle(form, "About us 4");
  await vi.advanceTimersByTimeAsync(1000);
  controller.destroy();
  form.destroy();
  const again = await firstAutosave({ data });
  await vi.advanceTimersByTimeAsync(1000);

  expect(dispatches(data, "leaf_update")).toHaveLength(5);
  expect(first).toMatch(UUID_V4);
  expect(runOf(1)).toBe(first);
  expect(runOf(2)).toBeUndefined();
  expect(runOf(3)).toMatch(UUID_V4);
  expect(runOf(3)).not.toBe(first);
  expect(runOf(4)).toMatch(UUID_V4);
  expect([first, runOf(3)]).not.toContain(runOf(4));
  again.controller.destroy();
});

test("AC-APREV-16 with the pane closed nothing is saved and no preview URL is read", async () => {
  const { data, form } = setup(autosaveAnswers(() => Promise.resolve({ version: 2 })));

  setTitle(form, "About us closed");
  await vi.advanceTimersByTimeAsync(3000);

  expect(dispatches(data)).toEqual([]);
  expect(reads(data, "preview_url")).toEqual([]);
});

test("AC-APREV-18 a failed autosave keeps the frame and asks for the save failed toast", async () => {
  let failures = 1;
  let version = ABOUT_VERSION;
  const setupResult = setup(
    autosaveAnswers(() => {
      if (failures > 0) {
        failures -= 1;
        return Promise.reject(new AdminError("internal", 500, "Internal error."));
      }
      version += 1;
      return Promise.resolve({ version });
    }),
  );
  const { controller, form, frame, toasts } = setupResult;
  controller.open();
  await vi.advanceTimersByTimeAsync(0);
  frame.fireLoad();

  setTitle(form, "About us 1");
  await vi.advanceTimersByTimeAsync(1000);
  expect(form.save.phase).toBe("failed");
  expect(toasts.requested.map(({ kind, text }) => ({ kind, text }))).toEqual([
    { kind: "persistent", text: t("toast.saveFailed") },
  ]);
  expect(frame.srcs).toHaveLength(1);

  setTitle(form, "About us 2");
  await vi.advanceTimersByTimeAsync(1000);
  expect(form.save.phase).toBe("saved");
  expect(frame.srcs).toHaveLength(2);
});

test("AC-APREV-19 a stale autosave shows the banner, no dialog, and stops autosaving", async () => {
  const setupResult = setup(
    autosaveAnswers(() =>
      Promise.reject(
        new AdminError("stale_version", 409, "The draft changed.", {
          current_version: ABOUT_VERSION + 1,
          actor: { kind: "user", user: id("user.paula"), name: "Paula Publisher" },
          at: "2026-12-01T12:00:00Z",
        }),
      ),
    ),
  );
  const { conflict, controller, data, form, frame } = setupResult;
  controller.open();
  await vi.advanceTimersByTimeAsync(0);
  frame.fireLoad();

  setTitle(form, "About us 1");
  await vi.advanceTimersByTimeAsync(1000);
  setTitle(form, "About us 2");
  await vi.advanceTimersByTimeAsync(3000);

  expect(conflict.getState().banner).not.toBeNull();
  expect(conflict.getState().dialog).toBeNull();
  expect(dispatches(data, "leaf_update")).toHaveLength(1);
  expect(frame.srcs).toHaveLength(1);
});

test("AC-APREV-20 an explicit save in the debounce window is the only save, and reloads the frame once", async () => {
  const setupResult = setup(autosaveAnswers(() => Promise.resolve({ version: ABOUT_VERSION + 1 })));
  const { controller, data, form, frame, toasts } = setupResult;
  controller.open();
  await vi.advanceTimersByTimeAsync(0);
  frame.fireLoad();
  expect(form.dirty).toBe(false);

  setTitle(form, "About us saved");
  await vi.advanceTimersByTimeAsync(300);
  await form.saveNow();
  await vi.advanceTimersByTimeAsync(3000);

  const saves = dispatches(data, "leaf_update");
  expect(saves).toHaveLength(1);
  expect(saves[0]?.input).not.toHaveProperty("autosave_run");
  expect(toasts.requested).toEqual([{ kind: "success", text: t("toast.saved") }]);
  expect(frame.srcs).toHaveLength(2);
});

test("AC-APREV-21 an autosave waits for the save in flight and builds on its version", async () => {
  let version = ABOUT_VERSION;
  let inFlight = 0;
  let mostInFlight = 0;
  const started: { at: number; base: unknown }[] = [];
  const setupResult = setup(
    autosaveAnswers((input) => {
      inFlight += 1;
      mostInFlight = Math.max(mostInFlight, inFlight);
      started.push({ at: Date.now(), base: (input as Record<string, unknown>)["base_version"] });
      return new Promise((resolve) => {
        setTimeout(() => {
          inFlight -= 1;
          version += 1;
          resolve({ version });
        }, SLOW_SAVE_MS);
      });
    }),
  );
  const { controller, form, frame } = setupResult;
  controller.open();
  await vi.advanceTimersByTimeAsync(0);
  frame.fireLoad();
  const zero = Date.now();

  setTitle(form, "About us 1");
  await vi.advanceTimersByTimeAsync(1500);
  setTitle(form, "About us 2");
  await vi.advanceTimersByTimeAsync(3500);

  expect(started.map((entry) => entry.at - zero)).toEqual([1000, 4000]);
  expect(started[0]?.base).toBe(ABOUT_VERSION);
  expect(started[1]?.base).toBe(ABOUT_VERSION + 1);
  expect(mostInFlight).toBe(1);
});

test("AC-APREV-24 without an answer to the first resolution the first update leaves after 1000 ms", async () => {
  const setupResult = setup({ refs_resolve: () => new Promise(() => {}) });
  const { controller, form, frame } = setupResult;
  controller.open();
  await vi.advanceTimersByTimeAsync(100);
  setupResult.ready();
  await vi.advanceTimersByTimeAsync(999);
  expect(frame.posted).toEqual([]);
  await vi.advanceTimersByTimeAsync(1);
  await vi.advanceTimersByTimeAsync(100);

  expect(frame.posted).toHaveLength(1);
  const message = frame.posted[0]?.message ?? {};
  expect(message["seq"]).toBe(1);
  const props = message["props"] as { fields: unknown; refs: unknown };
  expect(props.fields).toEqual(form.values.fields);
  expect(props.refs).toEqual({ leaves: {}, assets: {} });
});

/** A leaf identifier of a test reference, `n` from 1 up. */
function testLeaf(n: number): string {
  return `00000000-0000-4000-8000-${String(n).padStart(12, "0")}`;
}

test("a leaf with more than 200 references resolves them in reads of at most 200, one at a time", async () => {
  let inFlight = 0;
  let mostInFlight = 0;
  // Like the server (delivery.md 13.8): more than 200 identifiers is refused; every other read
  // resolves after a while.
  const setupResult = setup({
    refs_resolve: (input) => {
      const { leaves, assets } = input as { leaves: string[]; assets: string[] };
      if (leaves.length + assets.length > 200) {
        return Promise.reject(new AdminError("invalid_input", 422, "At most 200 identifiers."));
      }
      inFlight += 1;
      mostInFlight = Math.max(mostInFlight, inFlight);
      return new Promise((resolve) => {
        setTimeout(() => {
          inFlight -= 1;
          resolve({
            leaves: Object.fromEntries(leaves.map((leaf) => [leaf, { id: leaf, fields: {} }])),
            assets: Object.fromEntries(assets.map((asset) => [asset, { id: asset }])),
          });
        }, CHUNK_REFS_MS);
      });
    },
  });
  const { controller, data, form, frame } = setupResult;
  // About us names one leaf and two assets; 198 Call to action blocks add a leaf each: 201.
  const blocks = form.values.fields["blocks"] as unknown[];
  const extra = Array.from({ length: 198 }, (_, index) => ({
    _type: "cta",
    _uid: testLeaf(1000 + index),
    label: `Link ${String(index)}`,
    link: { type: "page", leaf: testLeaf(index + 1), text: null },
  }));
  form.setValue("fields.blocks", [...blocks, ...extra]);

  controller.open();
  await vi.advanceTimersByTimeAsync(100);
  setupResult.ready();
  await vi.advanceTimersByTimeAsync(1000);

  const calls = reads(data, "refs_resolve").map(
    (call) => call.input as { leaves: string[]; assets: string[] },
  );
  expect(calls.length).toBeGreaterThanOrEqual(2);
  for (const call of calls)
    expect(call.leaves.length + call.assets.length).toBeLessThanOrEqual(200);
  expect(mostInFlight).toBe(1);
  const asked = calls.flatMap((call) => [...call.leaves, ...call.assets]);
  expect(asked).toHaveLength(201);
  expect(new Set(asked).size).toBe(201);
  const last = frame.posted.at(-1)?.message["props"] as {
    refs: { leaves: Record<string, unknown>; assets: Record<string, unknown> };
  };
  expect(Object.keys(last.refs.leaves)).toHaveLength(199);
  expect(Object.keys(last.refs.assets)).toHaveLength(2);
});

test("after a failed refs_resolve the preview asks again on its next load, not on every change", async () => {
  const setupResult = setup({
    refs_resolve: () => Promise.reject(new AdminError("internal", 500, "Internal error.")),
  });
  const { controller, data, form, frame } = setupResult;
  controller.open();
  await vi.advanceTimersByTimeAsync(100);
  setupResult.ready();
  await vi.advanceTimersByTimeAsync(100);
  expect(reads(data, "refs_resolve")).toHaveLength(1);
  // The first update leaves without references rather than waiting for them.
  expect(frame.posted).toHaveLength(1);

  for (let change = 1; change <= 5; change += 1) {
    setTitle(form, `About us ${String(change)}`);
    await vi.advanceTimersByTimeAsync(200);
  }
  expect(frame.posted).toHaveLength(6);
  expect(reads(data, "refs_resolve")).toHaveLength(1);

  // "Refresh preview" loads the frame again and asks once more.
  controller.load();
  await vi.advanceTimersByTimeAsync(100);
  expect(reads(data, "refs_resolve")).toHaveLength(2);
  setTitle(form, "About us 6");
  await vi.advanceTimersByTimeAsync(200);
  expect(reads(data, "refs_resolve")).toHaveLength(2);
});
