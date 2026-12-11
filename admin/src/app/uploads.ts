// A queue of uploads: each file is checked in the browser, then uploaded with at most three
// transfers at once. Failed files can be tried again; finished rows can be cleared. The screen
// reloads for the finished files together: at most once per `UPLOAD_RELOAD_INTERVAL_MS` while
// files keep finishing, and once the queue drained, not after every file.

import { useEffect, useState, useSyncExternalStore } from "react";
import { DispatchBatch, type AdminData } from "../data/client";
import {
  checkFile,
  MAX_PARALLEL_UPLOADS,
  uploadOne,
  type UploadedAsset,
  type UploadProblem,
  type UploadSettings,
  type UploadState,
} from "../data/upload";
import { UPLOAD_RELOAD_INTERVAL_MS } from "../lib/timing";

/** One file of the queue. */
export interface UploadRow {
  id: number;
  file: File;
  folder: string;
  state: UploadState;
  /** 0 to 100 while the file transfers, 100 once it arrived. */
  progress: number;
  /** Why the file failed, when the browser or the server said. */
  problem: UploadProblem | null;
  /** The name the asset got when its name was taken in the folder. */
  renamedTo: string | null;
  asset: UploadedAsset | null;
}

export interface UploadQueueOptions {
  data: AdminData;
  settings: UploadSettings | null;
  /** The asset kinds a field accepts; `null` for every allowed type. */
  accept?: readonly string[] | null;
  /** Runs for every file that became an asset. */
  onUploaded?: (asset: UploadedAsset) => void;
}

export interface UploadQueue {
  /** Replaces the settings, the accepted kinds and the callback (they may change between renders). */
  configure(options: Omit<UploadQueueOptions, "data">): void;
  getState: () => readonly UploadRow[];
  subscribe: (listener: () => void) => () => void;
  /** Adds files that go into `folder` ("" for the root). */
  add(files: readonly File[], folder: string): void;
  /** "Try again": starts a failed file again from `upload_url`; any other row stays as it is. */
  retry(id: number): void;
  /** "Clear finished": removes the rows that are done or failed. */
  clearFinished(): void;
  /** "Close": removes every row; transfers already started finish unseen. */
  close(): void;
}

/** The queue of one place (the library, a picker, a field). */
export function createUploadQueue(initial: UploadQueueOptions): UploadQueue {
  let options = initial;
  let rows: UploadRow[] = [];
  let nextId = 1;
  let active = 0;
  // The reloads after `CreateAsset` of the files running now, held until the reload interval
  // passed or none runs or waits.
  let batch: DispatchBatch | null = null;
  let flushTimer: ReturnType<typeof setTimeout> | null = null;
  const listeners = new Set<() => void>();
  const emit = () => {
    for (const listener of listeners) listener();
  };
  const patch = (id: number, change: Partial<UploadRow>) => {
    if (!rows.some((row) => row.id === id)) return;
    rows = rows.map((row) => (row.id === id ? { ...row, ...change } : row));
    emit();
  };

  const run = async (row: UploadRow) => {
    active += 1;
    batch ??= new DispatchBatch();
    const outcome = await uploadOne(
      options.data,
      row.file,
      row.folder,
      (state, progress) => {
        patch(row.id, { state, progress });
      },
      { batch },
    );
    active -= 1;
    if (outcome.ok) {
      const renamedTo = outcome.renamedFrom === null ? null : outcome.asset.filename;
      patch(row.id, { state: "done", progress: 100, renamedTo, asset: outcome.asset });
      options.onUploaded?.(outcome.asset);
    } else {
      patch(row.id, { state: "failed", problem: outcome.problem });
    }
    pump();
    if (!drained() && outcome.ok) flushSoon();
  };

  /**
   * While other files still run, the reloads held so far run once the reload interval passed, so a
   * slow or stalled file never keeps the finished ones out of the screen.
   */
  const flushSoon = () => {
    flushTimer ??= setTimeout(() => {
      flushTimer = null;
      void batch?.end();
    }, UPLOAD_RELOAD_INTERVAL_MS);
  };

  /** Once no file runs or waits, the held reloads run, once for every file still held. */
  const drained = (): boolean => {
    if (active > 0 || rows.some((row) => row.state === "waiting")) return false;
    if (flushTimer !== null) clearTimeout(flushTimer);
    flushTimer = null;
    const ending = batch;
    batch = null;
    void ending?.end();
    return true;
  };

  const pump = () => {
    for (const row of rows) {
      if (active >= MAX_PARALLEL_UPLOADS) return;
      if (row.state !== "waiting") continue;
      const problem = checkFile(row.file, options.settings, options.accept ?? null);
      if (problem !== null) {
        patch(row.id, { state: "failed", problem, progress: 0 });
        continue;
      }
      patch(row.id, { state: "uploading", progress: 0 });
      void run(row);
    }
  };

  return {
    configure(next) {
      options = { ...next, data: options.data };
    },
    getState: () => rows,
    subscribe(listener) {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
    add(files, folder) {
      const added = files.map((file): UploadRow => ({
        id: nextId++,
        file,
        folder,
        state: "waiting",
        progress: 0,
        problem: null,
        renamedTo: null,
        asset: null,
      }));
      rows = [...rows, ...added];
      emit();
      pump();
    },
    retry(id) {
      // Only a failed row starts again: a second activation finds it running already.
      if (!rows.some((row) => row.id === id && row.state === "failed")) return;
      patch(id, { state: "waiting", progress: 0, problem: null });
      pump();
    },
    clearFinished() {
      rows = rows.filter((row) => row.state !== "done" && row.state !== "failed");
      emit();
    },
    close() {
      rows = [];
      emit();
    },
  };
}

/** The upload queue of a component, created once; its rows as state. */
export function useUploadQueue(options: UploadQueueOptions): {
  queue: UploadQueue;
  rows: readonly UploadRow[];
} {
  const [queue] = useState(() => createUploadQueue(options));
  useEffect(() => {
    queue.configure(options);
  });
  const rows = useSyncExternalStore(queue.subscribe, queue.getState);
  return { queue, rows };
}
