// The local backup of unsaved leaf edits, in IndexedDB: one record per user, leaf and site, so
// a reload, a crash or a closed tab does not lose them. The only module that touches IndexedDB.

import { BACKUP_MAX_AGE_DAYS } from "../lib/timing";
import type { LeafFormValues } from "./types";

export const BACKUP_DATABASE = "oxleaf-admin";
export const BACKUP_STORE = "backups";

/** Records older than this are deleted when the admin boots. */
const BACKUP_LIFETIME_MS = BACKUP_MAX_AGE_DAYS * 24 * 60 * 60 * 1000;

export interface BackupRecord {
  /** User, leaf, site and the version the edits were loaded from. */
  key: [userId: string, leafId: string, site: string, baseVersion: number];
  /** The version the edits were based on (the last key part). */
  base_version: number;
  /** The document the edits were based on. */
  base: LeafFormValues;
  /** The unsaved state. */
  values: LeafFormValues;
  /** RFC 3339 UTC, browser clock. */
  saved_at: string;
  /** The admin version, for diagnostics only. */
  admin_version: string;
}

export interface BackupStore {
  /** Replaces the record of its key and deletes every other record of the same user, leaf and site. */
  write(record: BackupRecord): Promise<void>;
  /** The record of a user, leaf and site, whatever version its key names. */
  find(user: string, leaf: string, site: string): Promise<BackupRecord | null>;
  /** Deletes the records of a user, leaf and site. */
  remove(user: string, leaf: string, site: string): Promise<void>;
  /** Deletes the records saved more than seven days before `now`. */
  expire(now: Date): Promise<void>;
}

function done(request: IDBRequest): Promise<void> {
  return new Promise((resolve, reject) => {
    request.addEventListener("success", () => {
      resolve();
    });
    request.addEventListener("error", () => {
      reject(request.error ?? new Error("IndexedDB request failed"));
    });
  });
}

function finished(transaction: IDBTransaction): Promise<void> {
  return new Promise((resolve, reject) => {
    transaction.addEventListener("complete", () => {
      resolve();
    });
    transaction.addEventListener("error", () => {
      reject(transaction.error ?? new Error("IndexedDB transaction failed"));
    });
    transaction.addEventListener("abort", () => {
      reject(transaction.error ?? new Error("IndexedDB transaction aborted"));
    });
  });
}

/** Every record of the store whose key starts with user, leaf and site. */
function recordsOf(
  store: IDBObjectStore,
  user: string,
  leaf: string,
  site: string,
): Promise<BackupRecord[]> {
  const range = IDBKeyRange.bound([user, leaf, site, -Infinity], [user, leaf, site, Infinity]);
  const request = store.getAll(range);
  return new Promise((resolve, reject) => {
    request.addEventListener("success", () => {
      resolve(request.result as BackupRecord[]);
    });
    request.addEventListener("error", () => {
      reject(request.error ?? new Error("IndexedDB request failed"));
    });
  });
}

/**
 * Opens the backup database; `null` when IndexedDB is not available or fails, which disables the
 * backup without any message.
 */
export async function openBackups(factory?: IDBFactory): Promise<BackupStore | null> {
  const idb = factory ?? (typeof indexedDB === "undefined" ? undefined : indexedDB);
  if (idb === undefined) return null;
  let database: IDBDatabase;
  try {
    database = await new Promise<IDBDatabase>((resolve, reject) => {
      const request = idb.open(BACKUP_DATABASE, 1);
      request.addEventListener("upgradeneeded", () => {
        if (!request.result.objectStoreNames.contains(BACKUP_STORE)) {
          request.result.createObjectStore(BACKUP_STORE, { keyPath: "key" });
        }
      });
      request.addEventListener("success", () => {
        resolve(request.result);
      });
      request.addEventListener("error", () => {
        reject(request.error ?? new Error("IndexedDB open failed"));
      });
      request.addEventListener("blocked", () => {
        reject(new Error("IndexedDB open blocked"));
      });
    });
  } catch {
    return null;
  }

  return {
    async write(record) {
      const transaction = database.transaction(BACKUP_STORE, "readwrite");
      const store = transaction.objectStore(BACKUP_STORE);
      const [user, leaf, site] = record.key;
      for (const other of await recordsOf(store, user, leaf, site)) {
        if (other.key[3] !== record.key[3]) void done(store.delete(other.key));
      }
      void done(store.put(record));
      await finished(transaction);
    },
    async find(user, leaf, site) {
      const transaction = database.transaction(BACKUP_STORE, "readonly");
      const records = await recordsOf(transaction.objectStore(BACKUP_STORE), user, leaf, site);
      return [...records].sort((a, b) => b.saved_at.localeCompare(a.saved_at))[0] ?? null;
    },
    async remove(user, leaf, site) {
      const transaction = database.transaction(BACKUP_STORE, "readwrite");
      const store = transaction.objectStore(BACKUP_STORE);
      for (const record of await recordsOf(store, user, leaf, site))
        void done(store.delete(record.key));
      await finished(transaction);
    },
    async expire(now) {
      const transaction = database.transaction(BACKUP_STORE, "readwrite");
      const store = transaction.objectStore(BACKUP_STORE);
      const all = await new Promise<BackupRecord[]>((resolve, reject) => {
        const request = store.getAll();
        request.addEventListener("success", () => {
          resolve(request.result as BackupRecord[]);
        });
        request.addEventListener("error", () => {
          reject(request.error ?? new Error("IndexedDB request failed"));
        });
      });
      for (const record of all) {
        if (now.getTime() - new Date(record.saved_at).getTime() > BACKUP_LIFETIME_MS) {
          void done(store.delete(record.key));
        }
      }
      await finished(transaction);
    },
  };
}

let shared: Promise<BackupStore | null> | null = null;

/** The backup database of the page, opened once. */
export function backups(): Promise<BackupStore | null> {
  shared ??= openBackups();
  return shared;
}

/** At boot: deletes the backups older than seven days. Never fails. */
export async function expireBackups(
  now: Date = new Date(),
  store?: BackupStore | null,
): Promise<void> {
  try {
    const target = store === undefined ? await backups() : store;
    await target?.expire(now);
  } catch {
    // An unavailable store keeps nothing to expire.
  }
}
