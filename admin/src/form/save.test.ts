import { afterEach, beforeAll, expect, test, vi } from "vitest";
import { AdminError } from "../data/errors";
import { setMessages, t } from "../i18n";
import english from "../i18n/locales/en.json";
import { createDataStub } from "../../tests/stubs/data";
import {
  createForm,
  createToastStub,
  formTexts,
  id,
  leafForm,
  uxDocument,
  uxSchema,
  vectors,
} from "../../tests/ux";
import {
  SLUG_PATH,
  createLeafForm,
  isVisible,
  summaryProblems,
  type LeafForm,
  type SaveState,
} from "./model";
import { formatFieldPath } from "./paths";
import { slugify } from "./slug";

/** How long the stubbed server takes to answer a save. */
const SERVER_MS = 100;

beforeAll(() => {
  setMessages("en", english);
});

afterEach(() => {
  vi.useRealTimers();
});

test("AC-AFORM-20 an explicit save with a save-blocking problem sends nothing and reveals it", async () => {
  const data = createDataStub();
  const form = leafForm("leaf.helloOxleaf@demo-en", { data });
  form.setValue("fields.seo.meta_title", "a".repeat(61));
  await form.saveNow();
  expect(data.calls).toEqual([]);
  expect(form.reveal).toBe("save");
  expect(summaryProblems(form.getState())).toHaveLength(1);
  expect(form.save.phase).toBe("dirty");
  form.destroy();
});

test("AC-AFORM-21 Save on a clean form asks for the No changes toast and sends nothing", async () => {
  const data = createDataStub();
  const toasts = createToastStub();
  const form = leafForm("leaf.services@demo-en", { data, toasts, texts: formTexts(t) });
  await form.saveNow();
  expect(data.calls).toEqual([]);
  expect(toasts.requested).toEqual([{ kind: "success", text: t("toast.noChanges") }]);
  form.destroy();
});

test("AC-AFORM-22 a save sends the snapshot once; input typed meanwhile stays and keeps the form dirty", async () => {
  vi.useFakeTimers();
  const version = uxDocument("leaf.services@demo-en").version;
  const data = createDataStub({
    leaf_update: () =>
      new Promise((resolve) =>
        setTimeout(() => {
          resolve({ version: version + 1 });
        }, SERVER_MS),
      ),
  });
  const form = leafForm("leaf.services@demo-en", { data });
  const phases: SaveState["phase"][] = [];
  form.subscribe(() => {
    if (phases.at(-1) !== form.save.phase) phases.push(form.save.phase);
  });
  const slug = form.values.slug;
  form.setValue("fields.title", "A");
  const first = form.saveNow();
  await vi.advanceTimersByTimeAsync(50);
  form.setValue("fields.title", "AB");
  await vi.advanceTimersByTimeAsync(10);
  const second = form.saveNow();
  await vi.advanceTimersByTimeAsync(140);
  await Promise.all([first, second]);

  const updates = data.calls.filter((call) => call.name === "leaf_update");
  expect(updates).toHaveLength(1);
  const input = updates[0]?.input as Record<string, unknown> & { fields: Record<string, unknown> };
  expect(input["leaf"]).toBe(id("leaf.services"));
  expect(input["site"]).toBe("demo-en");
  expect(input["base_version"]).toBe(version);
  expect(input["slug"]).toBe(slug);
  expect(input.fields["title"]).toBe("A");
  expect(Object.keys(input.fields).sort()).toEqual(
    Object.keys(uxDocument("leaf.services@demo-en").fields).sort(),
  );
  expect(form.baseVersion).toBe(version + 1);
  expect(form.base.fields["title"]).toBe("A");
  expect(form.values.fields["title"]).toBe("AB");
  expect(form.dirty).toBe(true);
  expect(phases).toEqual(["dirty", "saving", "saved", "dirty"]);
  form.destroy();
});

test("AC-AFORM-23 a failed save keeps the values and offers Try again", async () => {
  let call = 0;
  const data = createDataStub({
    leaf_update: () => {
      call += 1;
      return call === 1
        ? Promise.reject(new AdminError("network", 0, "offline"))
        : Promise.resolve({ version: 9 });
    },
  });
  const toasts = createToastStub();
  const form = leafForm("leaf.services@demo-en", { data, toasts, texts: formTexts(t) });
  form.setValue("fields.title", "Changed");
  const values = form.values;
  await form.saveNow();
  expect(form.save.phase).toBe("failed");
  expect(form.values).toBe(values);
  const persistent = toasts.requested.filter((toast) => toast.kind === "persistent");
  expect(persistent).toHaveLength(1);
  expect(persistent[0]?.text).toBe(t("toast.saveFailed"));

  persistent[0]?.retry?.();
  await vi.waitFor(() => {
    expect(form.save.phase).toBe("saved");
  });
  const inputs = data.calls
    .filter((entry) => entry.name === "leaf_update")
    .map((entry) => entry.input);
  expect(inputs).toHaveLength(2);
  expect(inputs[1]).toEqual(inputs[0]);
  form.destroy();
});

/** A server that refuses an empty slug, as `leaf_update` does for a leaf other than home. */
function refusingEmptySlug() {
  return createDataStub({
    leaf_update: (input) =>
      (input as { slug?: string }).slug === ""
        ? Promise.reject(
            new AdminError("validation_failed", 422, "invalid", {
              problems: [{ path: "@slug", key: "validation.slug.required", args: {} }],
            }),
          )
        : Promise.resolve({ version: 9 }),
  });
}

test("a cleared slug of an existing page is refused on the slug field by every way to save", async () => {
  const ways: ((form: LeafForm) => Promise<unknown>)[] = [
    (form) => form.saveNow(),
    (form) => form.publish(),
    (form) => form.autosave(),
    (form) => form.overwriteWith(form.base, (form.baseVersion ?? 0) + 1),
  ];
  for (const save of ways) {
    const data = refusingEmptySlug();
    const toasts = createToastStub();
    const form = leafForm("leaf.services@demo-en", { data, toasts, texts: formTexts(t) });
    const slug = form.values.slug;
    form.setSlug("");
    expect([false, "failed"]).toContain(await save(form));
    expect(data.calls.map((call) => call.name)).toEqual(["leaf_update"]);
    expect(toasts.requested).toEqual([]);
    expect(form.save.phase).toBe("failed");
    expect(form.dirty).toBe(true);
    expect(form.base.slug).toBe(slug);
    const shown = form.problems.filter((problem) => isVisible(form.getState(), problem));
    expect(shown.map((problem) => [formatFieldPath(problem.path), problem.key])).toEqual([
      [formatFieldPath(SLUG_PATH), "validation.slug.required"],
    ]);

    form.setSlug("what-we-do");
    expect(form.problems).toEqual([]);
    expect(await form.saveNow()).toBe(true);
    expect(form.dirty).toBe(false);
    form.destroy();
  }
});

test("the home page, an item without a URL and a new page save as before", async () => {
  // An item without a URL has a slug, but no field to clear it in.
  for (const [name, slug] of [
    ["leaf.home@demo-en", undefined],
    ["leaf.mainMenu@demo-en", "main-menu"],
  ] as const) {
    const data = createDataStub({ leaf_update: () => Promise.resolve({ version: 9 }) });
    const form = leafForm(name, { data });
    form.setValue("fields.title", "Changed");
    expect(await form.saveNow()).toBe(true);
    expect((data.calls[0]?.input as { slug?: string } | undefined)?.slug).toBe(slug);
    form.destroy();
  }

  const data = createDataStub({ leaf_create: () => Promise.resolve({ leaf: "new", version: 1 }) });
  const form = createForm("article", id("leaf.news"), "demo-en", { data });
  form.setValue("fields.title", "Design news");
  form.setSlug("");
  expect(await form.saveNow()).toBe(true);
  expect(data.calls[0]?.input).not.toHaveProperty("slug");
  form.destroy();
});

test("AC-AFORM-24 Save and publish saves first; Publish on a clean form only publishes; problems block both", async () => {
  const version = uxDocument("leaf.services@demo-en").version;
  const answers = {
    leaf_update: () => Promise.resolve({ version: version + 1 }),
    leaf_publish: () => Promise.resolve({}),
  };
  const a = createDataStub(answers);
  const changed = leafForm("leaf.services@demo-en", { data: a });
  changed.setValue("fields.title", "Changed");
  await changed.publish();
  expect(a.calls.map((call) => call.name)).toEqual(["leaf_update", "leaf_publish"]);
  expect((a.calls[1]?.input as { base_version?: number } | undefined)?.base_version).toBe(
    version + 1,
  );

  const b = createDataStub(answers);
  const clean = leafForm("leaf.services@demo-en", { data: b });
  await clean.publish();
  expect(b.calls.map((call) => call.name)).toEqual(["leaf_publish"]);
  expect((b.calls[0]?.input as { base_version?: number } | undefined)?.base_version).toBe(version);

  const c = createDataStub(answers);
  const blocked = leafForm("leaf.releaseNotes@demo-en", { data: c });
  blocked.setValue("fields.title", "Release notes 0.1.1");
  await blocked.publish();
  expect(c.calls).toEqual([]);
  expect(blocked.reveal).toBe("publish");
  const entries = summaryProblems(blocked.getState());
  expect(entries.map((problem) => formatFieldPath(problem.path))).toEqual(["category"]);
  for (const form of [changed, clean, blocked]) form.destroy();
});

test("AC-AFORM-25 saving a create form creates the leaf and opens it in place of the create URL", async () => {
  const created = "11111111-1111-4111-8111-111111111111";
  const data = createDataStub({
    leaf_create: () => Promise.resolve({ leaf: created, version: 1 }),
  });
  const navigate = vi.fn();
  const form = createForm("article", id("leaf.news"), "demo-en", { data, navigate });
  form.setValue("fields.title", "Design news");
  await form.saveNow();

  const creates = data.calls.filter((call) => call.name === "leaf_create");
  expect(creates).toHaveLength(1);
  const input = creates[0]?.input as Record<string, unknown> & { fields: Record<string, unknown> };
  expect(input["site"]).toBe("demo-en");
  expect(input["parent"]).toBe(id("leaf.news"));
  expect(input["content_type"]).toBe("article");
  expect(input["slug"]).toBe("design-news");
  expect(input.fields["title"]).toBe("Design news");
  expect(navigate).toHaveBeenCalledWith(`/admin/sites/demo-en/leaves/${created}`, {
    replace: true,
  });
  form.destroy();
});

/** A create form for `article` under News whose values pass both tiers. */
function publishableArticle(options: Parameters<typeof createForm>[3]) {
  const form = createForm("article", id("leaf.news"), "demo-en", options);
  form.setValue("fields.title", "Launch");
  form.setValue("fields.published_at", "2026-12-01T09:00:00Z");
  form.setValue("fields.category", id("leaf.catProduct"));
  expect(form.problems).toEqual([]);
  return form;
}

/** A promise with its resolve function, for an answer a test releases. */
function pending<T>() {
  let resolver: ((value: T) => void) | null = null;
  const promise = new Promise<T>((resolve) => {
    resolver = resolve;
  });
  const release = (value: T) => {
    resolver?.(value);
  };
  return { promise, release };
}

test("a second Save or Save and publish while the created leaf opens creates the leaf once", async () => {
  const created = "11111111-1111-4111-8111-111111111111";
  const opening = pending<undefined>();
  const a = createDataStub({ leaf_create: () => Promise.resolve({ leaf: created, version: 1 }) });
  const navigate = vi.fn(() => opening.promise);
  const saving = publishableArticle({ data: a, navigate });
  const first = saving.saveNow();
  await vi.waitFor(() => {
    expect(navigate).toHaveBeenCalledTimes(1);
  });
  const again = [saving.saveNow(), saving.publish()];
  opening.release(undefined);
  expect(await first).toBe(true);
  expect(await Promise.all(again)).toEqual([false, false]);
  expect(a.calls.map((call) => call.name)).toEqual(["leaf_create"]);
  saving.destroy();

  // "Save and publish": the second activations come while `leaf_publish` is in flight.
  const publishing = pending<unknown>();
  const b = createDataStub({
    leaf_create: () => Promise.resolve({ leaf: created, version: 1 }),
    leaf_publish: () => publishing.promise,
  });
  const form = publishableArticle({ data: b, navigate: vi.fn() });
  const publish = form.publish();
  await vi.waitFor(() => {
    expect(b.calls.map((call) => call.name)).toEqual(["leaf_create", "leaf_publish"]);
  });
  const repeated = [form.saveNow(), form.publish()];
  publishing.release({});
  expect(await publish).toBe(true);
  expect(await Promise.all(repeated)).toEqual([false, false]);
  expect(b.calls.map((call) => call.name)).toEqual(["leaf_create", "leaf_publish"]);
  form.destroy();
});

test("a publish the server refuses after the create opens the new leaf with the refusal in its publish summary", async () => {
  const created = "22222222-2222-4222-8222-222222222222";
  const data = createDataStub({
    leaf_create: () => Promise.resolve({ leaf: created, version: 1 }),
    leaf_publish: () =>
      Promise.reject(
        new AdminError("validation_failed", 422, "invalid", {
          problems: [{ path: "category", key: "validation.missingItem", args: {} }],
        }),
      ),
  });
  const navigate = vi.fn();
  const form = publishableArticle({ data, navigate });
  expect(await form.publish()).toBe(false);
  expect(navigate).toHaveBeenCalledWith(`/admin/sites/demo-en/leaves/${created}`, {
    replace: true,
  });
  const sent = form.values;
  form.destroy();

  // The edit screen of the created leaf builds its form from the loaded document.
  const open = () =>
    createLeafForm({
      schema: uxSchema,
      contentType: "article",
      values: sent,
      baseVersion: 1,
      site: "demo-en",
      leaf: created,
    });
  const opened = open();
  expect(opened.getState().summary).toBe("publish");
  expect(opened.getState().summaryFocus).toBeGreaterThan(0);
  expect(
    summaryProblems(opened.getState()).map((problem) => [
      formatFieldPath(problem.path),
      problem.key,
      problem.tier,
    ]),
  ).toEqual([["category", "validation.missingItem", "publish"]]);
  opened.destroy();
  // The refusal is shown once: the leaf opened again later starts without it.
  const again = open();
  expect(again.getState().summary).toBeNull();
  expect(summaryProblems(again.getState())).toEqual([]);
  again.destroy();
});

test("AC-AFORM-27 the slug follows the title as the server normalizes it, until it is edited", () => {
  for (const vector of vectors.slugs)
    expect(slugify(vector.input), vector.input).toBe(vector.expected);
  const form = createForm("article", id("leaf.news"), "demo-en");
  form.setValue("fields.title", "Hello");
  expect(form.values.slug).toBe("hello");
  form.setSlug("custom");
  form.setValue("fields.title", "Hello again");
  expect(form.values.slug).toBe("custom");
  form.destroy();
});
