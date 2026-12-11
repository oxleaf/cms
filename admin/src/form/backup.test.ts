import { IDBFactory } from "fake-indexeddb";
import { afterEach, beforeAll, expect, test, vi } from "vitest";
import { AdminError } from "../data/errors";
import { setMessages } from "../i18n";
import english from "../i18n/locales/en.json";
import { createDataStub } from "../../tests/stubs/data";
import { createForm, id, leafForm, uxDocument, uxValues } from "../../tests/ux";
import {
  BACKUP_DATABASE,
  BACKUP_STORE,
  expireBackups,
  openBackups,
  type BackupKey,
  type BackupRecord,
  type BackupStore,
} from "./backup";

const TIMERS: Parameters<typeof vi.useFakeTimers>[0] = {
  toFake: ["setTimeout", "clearTimeout", "setInterval", "clearInterval", "Date"],
};

beforeAll(() => {
  setMessages("en", english);
});

afterEach(() => {
  vi.useRealTimers();
});

/** Every record of the store, read with the raw IndexedDB API. */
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

/** A store that counts its writes. */
function counting(store: BackupStore): BackupStore & { writes: number } {
  const counted = {
    writes: 0,
    write: (entry: BackupRecord, keep?: BackupKey | null) => {
      counted.writes += 1;
      return store.write(entry, keep);
    },
    find: store.find.bind(store),
    remove: store.remove.bind(store),
    delete: store.delete.bind(store),
    expire: store.expire.bind(store),
  };
  return counted;
}

/** Waits until IndexedDB has done its work: it schedules with real immediates. */
async function settle(): Promise<void> {
  for (let round = 0; round < 5; round += 1) await new Promise((resolve) => setImmediate(resolve));
}

function record(
  user: string,
  leaf: string,
  version: number,
  title: string,
  savedAt: string,
): BackupRecord {
  const name =
    leaf === "leaf.about"
      ? "leaf.about@demo-en"
      : leaf === "leaf.services"
        ? "leaf.services@demo-en"
        : "leaf.helloOxleaf@demo-en";
  const base = uxValues(name);
  const values = structuredClone(base);
  values.fields["title"] = title;
  return {
    key: [id(`user.${user}`), id(leaf), "demo-en", version],
    base_version: version,
    base,
    values,
    saved_at: savedAt,
    admin_version: "",
  };
}

test("AC-AFORM-28 a dirty form is written every 2000 ms when it changed, and removed when clean", async () => {
  const factory = new IDBFactory();
  const store = await openBackups(factory);
  if (store === null) throw new Error("no store");
  const backup = counting(store);
  vi.useFakeTimers(TIMERS);
  const version = uxDocument("leaf.helloOxleaf@demo-en").version;
  const form = leafForm("leaf.helloOxleaf@demo-en", { user: id("user.ada"), backup });
  await form.ready();

  form.setValue("fields.title", "Backup test");
  await vi.advanceTimersByTimeAsync(2500);
  await settle();
  const written = await records(factory);
  expect(written).toHaveLength(1);
  expect(written[0]?.key).toEqual([id("user.ada"), id("leaf.helloOxleaf"), "demo-en", version]);
  expect(written[0]?.base_version).toBe(version);
  expect(written[0]?.values.fields["title"]).toBe("Backup test");
  expect(written[0]?.base.fields["title"]).toBe("Hello Oxleaf");

  const writes = backup.writes;
  await vi.advanceTimersByTimeAsync(4000);
  await settle();
  expect(backup.writes).toBe(writes);

  form.setValue("fields.title", "Hello Oxleaf");
  await vi.advanceTimersByTimeAsync(2500);
  await settle();
  expect(await records(factory)).toEqual([]);
  form.destroy();
});

test("AC-AFORM-29 a backup of an older version is offered and restores its base version", async () => {
  const factory = new IDBFactory();
  const store = await openBackups(factory);
  if (store === null) throw new Error("no store");
  const version = uxDocument("leaf.helloOxleaf@demo-en").version;
  await store.write(
    record("ada", "leaf.helloOxleaf", version - 1, "Backup test", "2026-12-01T11:00:00Z"),
  );
  await store.write(
    record("eddie", "leaf.helloOxleaf", version, "Eddie's edit", "2026-12-01T11:30:00Z"),
  );

  const form = leafForm("leaf.helloOxleaf@demo-en", { user: id("user.ada"), backup: store });
  await form.ready();
  expect(form.getState().offer?.saved_at).toBe("2026-12-01T11:00:00Z");
  expect(form.dirty).toBe(false);

  form.restoreBackup();
  expect(form.values.fields["title"]).toBe("Backup test");
  expect(form.baseVersion).toBe(version - 1);
  expect(form.dirty).toBe(true);
  await settle();
  const left = await records(factory);
  expect(left.some((entry) => entry.key[0] === id("user.eddie"))).toBe(true);
  form.destroy();
});

test("an edit while a backup is offered keeps the offer and the stored record", async () => {
  const factory = new IDBFactory();
  const store = await openBackups(factory);
  if (store === null) throw new Error("no store");
  const version = uxDocument("leaf.helloOxleaf@demo-en").version;
  const offered = record(
    "ada",
    "leaf.helloOxleaf",
    version - 1,
    "Backup test",
    "2026-12-01T11:00:00Z",
  );
  await store.write(offered);
  vi.useFakeTimers(TIMERS);
  const form = leafForm("leaf.helloOxleaf@demo-en", { user: id("user.ada"), backup: store });
  await form.ready();
  expect(form.getState().offer?.saved_at).toBe("2026-12-01T11:00:00Z");

  form.setValue("fields.title", "Typed by accident");
  await vi.advanceTimersByTimeAsync(2500);
  await settle();
  expect(form.getState().offer?.saved_at).toBe("2026-12-01T11:00:00Z");
  const stored = await records(factory);
  expect(stored).toContainEqual(offered);
  expect(stored).toHaveLength(2);

  // Typing the title back makes the form clean: its own record goes, the offered one stays.
  form.setValue("fields.title", "Hello Oxleaf");
  await vi.advanceTimersByTimeAsync(2500);
  await settle();
  expect(form.getState().offer?.saved_at).toBe("2026-12-01T11:00:00Z");
  expect(await records(factory)).toEqual([offered]);

  // "Restore" makes the offered record the form's own backup.
  form.restoreBackup();
  expect(form.values.fields["title"]).toBe("Backup test");
  await settle();
  const restored = await records(factory);
  expect(restored).toHaveLength(1);
  expect(restored[0]?.values).toEqual(offered.values);
  expect(restored[0]?.base_version).toBe(version - 1);
  form.destroy();
});

/** A backup of `ada` for Hello Oxleaf at the loaded version, so it holds the form's own key. */
async function offeredAtLoadedVersion() {
  const factory = new IDBFactory();
  const store = await openBackups(factory);
  if (store === null) throw new Error("no store");
  const version = uxDocument("leaf.helloOxleaf@demo-en").version;
  const offered = record("ada", "leaf.helloOxleaf", version, "Backup test", "2026-12-01T11:00:00Z");
  await store.write(offered);
  return { factory, store, version, offered };
}

test("edits made while a backup is offered are backed up apart from the offered record", async () => {
  const { factory, store, version, offered } = await offeredAtLoadedVersion();
  vi.useFakeTimers(TIMERS);
  const form = leafForm("leaf.helloOxleaf@demo-en", { user: id("user.ada"), backup: store });
  await form.ready();
  expect(form.getState().offer?.saved_at).toBe(offered.saved_at);

  form.setValue("fields.title", "Typed meanwhile");
  await vi.advanceTimersByTimeAsync(2500);
  await settle();
  const stored = await records(factory);
  expect(stored).toHaveLength(2);
  expect(stored).toContainEqual(offered);
  const own = stored.find((entry) => entry.saved_at !== offered.saved_at);
  expect(own?.values.fields["title"]).toBe("Typed meanwhile");
  expect(own?.base_version).toBe(version);
  expect(form.getState().offer?.saved_at).toBe(offered.saved_at);

  // A later edit replaces the form's own record, never the offered one.
  form.setValue("fields.title", "Typed meanwhile, twice");
  await vi.advanceTimersByTimeAsync(2500);
  await settle();
  const later = await records(factory);
  expect(later).toHaveLength(2);
  expect(later).toContainEqual(offered);

  // "Discard" on the banner removes the offered record only: the form's own backup stays.
  form.discardBackup();
  await settle();
  const left = await records(factory);
  expect(left).toHaveLength(1);
  expect(left[0]?.values.fields["title"]).toBe("Typed meanwhile, twice");
  expect(form.getState().offer).toBeNull();
  form.destroy();
});

test.each([
  {
    name: "an explicit save",
    finish: async (form: ReturnType<typeof leafForm>) => {
      expect(await form.saveNow()).toBe(true);
    },
  },
  {
    name: "an autosave run",
    finish: async (form: ReturnType<typeof leafForm>) => {
      expect(await form.autosave()).toBe("saved");
    },
  },
  {
    name: "Discard changes",
    finish: (form: ReturnType<typeof leafForm>) => {
      form.discardChanges();
      return Promise.resolve();
    },
  },
  {
    name: "Discard mine",
    finish: (form: ReturnType<typeof leafForm>) => {
      const theirs = uxValues("leaf.helloOxleaf@demo-en");
      theirs.fields["summary"] = "Their summary";
      form.discardMine(theirs, (form.baseVersion ?? 0) + 1);
      return Promise.resolve();
    },
  },
])("$name while a backup is offered removes the form's own record only", async ({ finish }) => {
  const { factory, store, version, offered } = await offeredAtLoadedVersion();
  vi.useFakeTimers(TIMERS);
  const data = createDataStub({ leaf_update: () => Promise.resolve({ version: version + 1 }) });
  const form = leafForm("leaf.helloOxleaf@demo-en", { user: id("user.ada"), backup: store, data });
  await form.ready();
  form.setValue("fields.title", "Saved meanwhile");
  await vi.advanceTimersByTimeAsync(2500);
  await settle();
  expect(await records(factory)).toHaveLength(2);

  await finish(form);
  await vi.advanceTimersByTimeAsync(2500);
  await settle();
  expect(form.getState().offer?.saved_at).toBe(offered.saved_at);
  expect(await records(factory)).toEqual([offered]);
  form.destroy();
});

test("a backup found after the user started typing is still offered", async () => {
  const factory = new IDBFactory();
  const store = await openBackups(factory);
  if (store === null) throw new Error("no store");
  const version = uxDocument("leaf.helloOxleaf@demo-en").version;
  const offered = record("ada", "leaf.helloOxleaf", version, "Backup test", "2026-12-01T11:00:00Z");
  await store.write(offered);
  vi.useFakeTimers(TIMERS);
  // The lookup answers only after the first keystroke.
  let answer: (() => void) | null = null;
  const slow: BackupStore = {
    ...store,
    find: (user, leaf, site) =>
      new Promise((resolve, reject) => {
        answer = () => {
          store.find(user, leaf, site).then(resolve, reject);
        };
      }),
  };
  const form = leafForm("leaf.helloOxleaf@demo-en", { user: id("user.ada"), backup: slow });
  await vi.waitFor(() => {
    expect(answer).not.toBeNull();
  });
  form.setValue("fields.title", "Typed before the lookup");
  (answer as unknown as () => void)();
  await form.ready();
  expect(form.getState().offer?.saved_at).toBe("2026-12-01T11:00:00Z");
  await vi.advanceTimersByTimeAsync(2500);
  await settle();
  const stored = await records(factory);
  expect(stored).toHaveLength(2);
  expect(stored).toContainEqual(offered);
  expect(stored.map((entry) => entry.values.fields["title"])).toContain("Typed before the lookup");
  form.destroy();
});

test("AC-AFORM-30 boot expires old backups; an equal backup is dropped, a changed one is offered", async () => {
  const factory = new IDBFactory();
  const store = await openBackups(factory);
  if (store === null) throw new Error("no store");
  const now = new Date();
  const hello = uxDocument("leaf.helloOxleaf@demo-en");
  const equalRecord = record(
    "ada",
    "leaf.helloOxleaf",
    hello.version,
    "Hello Oxleaf",
    now.toISOString(),
  );
  await store.write(equalRecord);
  await store.write(
    record(
      "ada",
      "leaf.about",
      uxDocument("leaf.about@demo-en").version,
      "About us, changed",
      now.toISOString(),
    ),
  );
  const eightDays = new Date(now.getTime() - 8 * 24 * 60 * 60 * 1000).toISOString();
  await store.write(
    record("ada", "leaf.services", uxDocument("leaf.services@demo-en").version, "Old", eightDays),
  );

  await expireBackups(now, store);
  expect((await records(factory)).some((entry) => entry.key[1] === id("leaf.services"))).toBe(
    false,
  );

  const helloForm = leafForm("leaf.helloOxleaf@demo-en", { user: id("user.ada"), backup: store });
  await helloForm.ready();
  expect(helloForm.getState().offer).toBeNull();
  expect((await records(factory)).some((entry) => entry.key[1] === id("leaf.helloOxleaf"))).toBe(
    false,
  );

  const aboutForm = leafForm("leaf.about@demo-en", { user: id("user.ada"), backup: store });
  await aboutForm.ready();
  expect(aboutForm.getState().offer).not.toBeNull();
  aboutForm.discardBackup();
  await settle();
  expect(await records(factory)).toEqual([]);
  expect(aboutForm.values.fields["title"]).toBe("About us");
  helloForm.destroy();
  aboutForm.destroy();
});

/** AC-AFORM-31: the Services form with a backup of its changed title, then `finish`; the records left. */
async function runServices(
  finish: (form: ReturnType<typeof leafForm>) => Promise<void>,
  data = createDataStub({ leaf_update: () => Promise.resolve({ version: 99 }) }),
) {
  const factory = new IDBFactory();
  const store = await openBackups(factory);
  if (store === null) throw new Error("no store");
  vi.useFakeTimers(TIMERS);
  const form = leafForm("leaf.services@demo-en", {
    user: id("user.ada"),
    backup: store,
    data,
    reauthenticate: () => Promise.resolve("signOut"),
  });
  await form.ready();
  form.setValue("fields.title", "Changed title");
  await vi.advanceTimersByTimeAsync(2100);
  await settle();
  expect(await records(factory)).toHaveLength(1);
  await finish(form);
  await settle();
  const left = await records(factory);
  form.destroy();
  vi.useRealTimers();
  return left;
}

test("AC-AFORM-31 a clean save and Discard changes delete the backup; Sign out instead keeps it", async () => {
  expect(
    await runServices(async (form) => {
      await form.saveNow();
    }),
  ).toEqual([]);
  expect(
    await runServices(async (form) => {
      form.discardChanges();
      // The screen stays mounted until the next screen has loaded: the timer writes nothing.
      await vi.advanceTimersByTimeAsync(2500);
    }),
  ).toEqual([]);
  const unauthenticated = createDataStub({
    leaf_update: () => Promise.reject(new AdminError("unauthenticated", 401, "expired")),
  });
  expect(
    await runServices(async (form) => {
      await form.saveNow();
    }, unauthenticated),
  ).toHaveLength(1);
});

test("AC-AFORM-32 a create form keeps no backup, and a failing IndexedDB disables it silently", async () => {
  const factory = new IDBFactory();
  vi.useFakeTimers(TIMERS);
  const create = createForm("article", id("leaf.news"), "demo-en", {
    user: id("user.ada"),
    backup: openBackups(factory),
  });
  create.setValue("fields.title", "Not kept");
  const broken = {
    open: () => {
      throw new Error("IndexedDB is blocked");
    },
  } as unknown as IDBFactory;
  const data = createDataStub({ leaf_update: () => Promise.resolve({ version: 42 }) });
  const services = leafForm("leaf.services@demo-en", {
    user: id("user.ada"),
    backup: openBackups(broken),
    data,
  });
  await services.ready();
  services.setValue("fields.title", "Changed");
  await vi.advanceTimersByTimeAsync(5000);
  await settle();
  expect(await records(factory)).toEqual([]);

  await services.saveNow();
  expect(data.calls.filter((call) => call.name === "leaf_update")).toHaveLength(1);
  expect(services.save.phase).toBe("saved");
  create.destroy();
  services.destroy();
});
