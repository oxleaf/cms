import { IDBFactory } from "fake-indexeddb";
import { beforeAll, expect, test } from "vitest";
import { AdminError } from "../data/errors";
import { BACKUP_DATABASE, BACKUP_STORE, openBackups, type BackupRecord } from "../form/backup";
import type { LeafFormValues } from "../form/types";
import { setMessages, t } from "../i18n";
import english from "../i18n/locales/en.json";
import { createDataStub } from "../../tests/stubs/data";
import { createToastStub, id, leafForm, uxDocument, uxValues } from "../../tests/ux";
import { classify, conflictHandlers, createLeafConflict } from "./conflict";

beforeAll(() => {
  setMessages("en", english);
});

const EDDIE = { kind: "user", user: "u-eddie", name: "Eddie Editor" };
const AT = "2026-12-01T12:00:00Z";

/** The Services document with the Text block's body replaced. */
function withText(values: LeafFormValues, text: string): LeafFormValues {
  const blocks = (values.fields["blocks"] as Record<string, unknown>[]).map((block) =>
    block["_type"] === "text"
      ? {
          ...block,
          body: {
            type: "doc",
            content: [{ type: "paragraph", content: [{ type: "text", text }] }],
          },
        }
      : block,
  );
  return { ...values, fields: { ...values.fields, blocks } };
}

/** AC-ASTATE-12's documents: base, mine (an edited Text block, optionally a title) and theirs. */
function cases(mineTitle?: string) {
  const base = uxValues("leaf.services@demo-en");
  let mine = withText(base, "Paula's text.");
  if (mineTitle !== undefined) mine = { ...mine, fields: { ...mine.fields, title: mineTitle } };
  const theirs = { ...base, fields: { ...base.fields, title: "Services 2" } };
  return { base, mine, theirs };
}

test("AC-ASTATE-12 classify tells apart what each side changed", () => {
  const first = cases();
  expect(classify(first.base, first.mine, first.theirs)).toEqual({
    both: [],
    onlyTheirs: ["title"],
    onlyMine: ["blocks"],
  });
  const second = cases("Paula title");
  expect(classify(second.base, second.mine, second.theirs)).toEqual({
    both: ["title"],
    onlyTheirs: [],
    onlyMine: ["blocks"],
  });
});

/** A leaf form on Services with the edits of a case, and the conflict dialog open. */
async function openConflict(mineTitle: string | undefined, extra: { backup?: IDBFactory } = {}) {
  const version = uxDocument("leaf.services@demo-en").version;
  const { mine, theirs } = cases(mineTitle);
  const data = createDataStub({
    leaf_get: () =>
      Promise.resolve({
        ...uxDocument("leaf.services@demo-en"),
        fields: theirs.fields,
        version: version + 1,
      }),
    leaf_update: () => Promise.resolve({ version: version + 2 }),
  });
  const toasts = createToastStub();
  const conflict = createLeafConflict({ data, toasts });
  const store = extra.backup === undefined ? null : await openBackups(extra.backup);
  const form = leafForm("leaf.services@demo-en", {
    data,
    toasts,
    user: id("user.ada"),
    backup: store,
    ...conflictHandlers(conflict),
  });
  conflict.attach(form);
  await form.ready();
  form.setValue("fields", mine.fields);
  await conflict.newerVersion({ actor: EDDIE, at: AT });
  expect(conflict.getState().banner).not.toBeNull();
  await conflict.openDialog();
  expect(conflict.getState().dialog?.phase).toBe("ready");
  return { form, conflict, data, toasts, version, mine, theirs, store };
}

test("AC-ASTATE-13 Merge changes takes theirs with my changed fields and keeps the form dirty", async () => {
  const { form, conflict, data, version, mine, theirs } = await openConflict(undefined);

  conflict.merge();

  expect(form.values.fields["title"]).toBe("Services 2");
  expect(form.values.fields["blocks"]).toEqual(mine.fields["blocks"]);
  expect(form.base).toEqual(theirs);
  expect(form.baseVersion).toBe(version + 1);
  expect(form.dirty).toBe(true);
  expect(conflict.getState().banner).toBeNull();
  expect(conflict.getState().dialog).toBeNull();
  expect(data.calls.filter((call) => call.kind === "dispatch")).toEqual([]);
  form.destroy();
});

test("AC-ASTATE-14 Overwrite with mine saves my form on top of their version", async () => {
  const { form, conflict, data, version } = await openConflict("Paula title");

  await conflict.overwrite();

  const updates = data.calls.filter((call) => call.kind === "dispatch");
  expect(updates).toHaveLength(1);
  expect(updates[0]?.name).toBe("leaf_update");
  const input = updates[0]?.input as { base_version: number; fields: Record<string, unknown> };
  expect(input.base_version).toBe(version + 1);
  expect(input.fields["title"]).toBe("Paula title");
  expect(form.baseVersion).toBe(version + 2);
  expect(form.save.phase).toBe("saved");
  form.destroy();
});

/** Every record of the backup store, read with the raw IndexedDB API. */
function records(factory: IDBFactory): Promise<BackupRecord[]> {
  return new Promise((resolve, reject) => {
    const open = factory.open(BACKUP_DATABASE, 1);
    open.addEventListener("error", () => {
      reject(open.error ?? new Error("open failed"));
    });
    open.addEventListener("success", () => {
      const request = open.result
        .transaction(BACKUP_STORE, "readonly")
        .objectStore(BACKUP_STORE)
        .getAll();
      request.addEventListener("success", () => {
        resolve(request.result as BackupRecord[]);
        open.result.close();
      });
    });
  });
}

test("AC-ASTATE-15 Discard mine loads their version and deletes the local backup", async () => {
  const factory = new IDBFactory();
  const { form, conflict, data, version, theirs, store, mine } = await openConflict(undefined, {
    backup: factory,
  });
  const key: [string, string, string, number] = [
    id("user.ada"),
    id("leaf.services"),
    "demo-en",
    version,
  ];
  await store?.write({
    key,
    base_version: version,
    base: uxValues("leaf.services@demo-en"),
    values: mine,
    saved_at: AT,
    admin_version: "",
  });
  expect(await records(factory)).toHaveLength(1);

  conflict.discard();

  expect(form.values).toEqual(theirs);
  expect(form.base).toEqual(theirs);
  expect(form.baseVersion).toBe(version + 1);
  expect(form.save.phase).toBe("idle");
  expect(conflict.getState().banner).toBeNull();
  await expect.poll(() => records(factory)).toEqual([]);
  expect(data.calls.filter((call) => call.kind === "dispatch")).toEqual([]);
  form.destroy();
});

test("AC-ASTATE-20 a stale publish of a clean form takes the newer version and publishes nothing", async () => {
  const version = uxDocument("leaf.services@demo-en").version;
  const data = createDataStub({
    leaf_publish: () =>
      Promise.reject(
        new AdminError("stale_version", 409, "stale", {
          current_version: version + 1,
          actor: EDDIE,
          at: AT,
        }),
      ),
    leaf_get: () =>
      Promise.resolve({
        ...uxDocument("leaf.services@demo-en"),
        fields: { ...uxDocument("leaf.services@demo-en").fields, title: "Services 2" },
        version: version + 1,
      }),
  });
  const toasts = createToastStub();
  const conflict = createLeafConflict({ data, toasts });
  const form = leafForm("leaf.services@demo-en", { data, toasts, ...conflictHandlers(conflict) });
  conflict.attach(form);

  await form.publish();
  await expect.poll(() => form.baseVersion).toBe(version + 1);

  expect(conflict.getState().dialog).toBeNull();
  expect(form.values.fields["title"]).toBe("Services 2");
  expect(toasts.requested).toContainEqual({
    kind: "success",
    text: t("conflict.updated", { actor: "Eddie Editor" }),
  });
  expect(data.calls.filter((call) => call.name === "leaf_publish")).toHaveLength(1);
  form.destroy();
});

test("a dialog closed while their version is still being read stays closed", async () => {
  const version = uxDocument("leaf.services@demo-en").version;
  const { mine, theirs } = cases();
  const reads: { resolve: (doc: unknown) => void; reject: (error: unknown) => void }[] = [];
  const data = createDataStub({
    leaf_get: () =>
      new Promise((resolve, reject) => {
        reads.push({ resolve, reject });
      }),
  });
  const conflict = createLeafConflict({ data });
  const form = leafForm("leaf.services@demo-en", { data, ...conflictHandlers(conflict) });
  conflict.attach(form);
  await form.ready();
  form.setValue("fields", mine.fields);
  const answer = {
    ...uxDocument("leaf.services@demo-en"),
    fields: theirs.fields,
    version: version + 1,
  };

  // Escape during the read, then the read answers.
  const first = conflict.openDialog({ actor: EDDIE, at: AT });
  expect(conflict.getState().dialog?.phase).toBe("loading");
  conflict.cancel();
  reads[0]?.resolve(answer);
  await first;
  expect(conflict.getState().dialog).toBeNull();

  // Escape during the read, then the read fails.
  const second = conflict.openDialog({ actor: EDDIE, at: AT });
  conflict.cancel();
  reads[1]?.reject(new AdminError("internal", 500, "failed"));
  await second;
  expect(conflict.getState().dialog).toBeNull();

  // Opened again during the first read: the later request's answer is the one shown.
  const third = conflict.openDialog({ actor: EDDIE, at: AT });
  const fourth = conflict.openDialog({ actor: EDDIE, at: AT });
  reads[3]?.resolve(answer);
  await fourth;
  expect(conflict.getState().dialog?.phase).toBe("ready");
  reads[2]?.reject(new AdminError("internal", 500, "failed"));
  await third;
  expect(conflict.getState().dialog?.phase).toBe("ready");
  expect(form.values.fields).toEqual(mine.fields);
  form.destroy();
});

test("a publish of a clean form that finds the leaf in the trash opens the trashed dialog, not the save-failed toast", async () => {
  const paula = { kind: "user", user: "u-paula", name: "Paula Publisher" };
  const data = createDataStub({
    leaf_publish: () =>
      Promise.reject(
        new AdminError("trashed", 410, "trashed", { trashed_by: paula, trashed_at: AT }),
      ),
  });
  const toasts = createToastStub();
  const conflict = createLeafConflict({ data, toasts });
  const form = leafForm("leaf.services@demo-en", { data, toasts, ...conflictHandlers(conflict) });
  conflict.attach(form);

  expect(await form.publish()).toBe(false);

  expect(conflict.getState().trashed).toEqual({ actor: paula, at: AT });
  expect(toasts.requested.filter((toast) => toast.kind !== "success")).toEqual([]);
  form.destroy();
});

test("a read of their version that finds the leaf gone opens the trashed dialog without an actor", async () => {
  const data = createDataStub({
    leaf_get: () => Promise.reject(new AdminError("not_found", 404, "There is no leaf.")),
  });
  const first = createLeafConflict({ data });
  const clean = leafForm("leaf.services@demo-en", { data, ...conflictHandlers(first) });
  first.attach(clean);

  await first.newerVersion({ actor: EDDIE, at: AT });

  expect(first.getState().trashed).toEqual({ actor: null, at: null });
  clean.destroy();

  const second = createLeafConflict({ data });
  const dirty = leafForm("leaf.services@demo-en", { data, ...conflictHandlers(second) });
  second.attach(dirty);
  dirty.setValue("fields.title", "Paula title");

  await second.openDialog({ actor: EDDIE, at: AT });

  expect(second.getState().trashed).toEqual({ actor: null, at: null });
  expect(second.getState().dialog).toBeNull();
  dirty.destroy();
});
