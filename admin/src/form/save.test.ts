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
  vectors,
} from "../../tests/ux";
import { summaryProblems, type SaveState } from "./model";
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
      new Promise((resolve) => setTimeout(() => resolve({ version: version + 1 }), SERVER_MS)),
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
