// Uploads: for each file the read `upload_url`, one PUT of the file to the signed URL it returns
// (without credentials), then `CreateAsset`. The bytes never pass through `/admin/api/`. At most
// three files transfer at once.

import type { AdminData } from "./client";
import type { ActionAssetCreateOutput } from "./contract.gen";
import { AdminError, fieldProblems } from "./errors";

export type UploadState = "waiting" | "uploading" | "processing" | "done" | "failed";

export interface UploadItem {
  file: File;
  state: UploadState;
  /** 0 to 100 while the file transfers. */
  progress: number;
}

/** An asset as `CreateAsset` returns it. */
export type UploadedAsset = ActionAssetCreateOutput.Root["asset"];

/** What `upload_url` returns: where and how to send the file's bytes. */
interface UploadTarget {
  upload: string;
  url: string;
  method: string;
  media_type: string;
}

/** The asset settings of `schema_describe` that the browser checks a file against. */
export interface UploadSettings {
  max_upload_bytes: number;
  file_types: readonly { extensions: readonly string[]; kind: string }[];
}

/** At most this many PUTs are open at once. */
export const MAX_PARALLEL_UPLOADS = 3;

/** Why a file failed: a message key with its arguments, as a problem of the server carries it. */
export interface UploadProblem {
  key: string;
  args: Readonly<Record<string, string | number>>;
}

/** The extension of a file name: the text after its last ".", lowercased; "" without one. */
function extensionOf(name: string): string {
  const dot = name.lastIndexOf(".");
  return dot < 0 ? "" : name.slice(dot + 1).toLowerCase();
}

/**
 * The browser's check of a file before anything is sent: the type by its extension against the
 * allowed file types (and, for a field, the kinds it accepts), then the size. Returns the problem
 * of the first failure, or `null`; `asset.upload.tooLarge` carries `max_bytes` as the server's does.
 */
export function checkFile(
  file: File,
  settings: UploadSettings | null,
  accept: readonly string[] | null = null,
): UploadProblem | null {
  if (settings === null) return null;
  const extension = extensionOf(file.name);
  const type = settings.file_types.find((candidate) => candidate.extensions.includes(extension));
  if (extension === "" || type === undefined) {
    return { key: "asset.upload.typeNotAllowed", args: {} };
  }
  if (accept !== null && accept.length > 0 && !accept.includes(type.kind)) {
    return { key: "validation.assetType", args: {} };
  }
  if (file.size === 0) return { key: "asset.upload.empty", args: {} };
  if (file.size > settings.max_upload_bytes) {
    return { key: "asset.upload.tooLarge", args: { max_bytes: settings.max_upload_bytes } };
  }
  return null;
}

/** The PUT failed, with the problem it answered with, if any. */
class PutFailed extends Error {
  constructor(readonly problem: UploadProblem | null) {
    super("The upload failed.");
  }
}

/** The first problem of an error body the upload endpoint answered with. */
function problemOfBody(text: string): UploadProblem | null {
  try {
    const body = JSON.parse(text) as { error?: { kind?: string; problems?: unknown } };
    const error = body.error;
    if (error?.kind !== "validation_failed") return null;
    return fieldProblems(new AdminError("validation_failed", 422, "", error))[0] ?? null;
  } catch {
    return null;
  }
}

/** Sends one file with an `XMLHttpRequest`, which reports progress. */
function put(
  target: UploadTarget,
  file: File,
  onProgress: (percent: number) => void,
): Promise<void> {
  return new Promise((resolve, reject) => {
    const request = new XMLHttpRequest();
    request.open(target.method, target.url);
    request.withCredentials = false;
    request.setRequestHeader("Content-Type", target.media_type);
    request.upload.addEventListener("progress", (event) => {
      if (event.lengthComputable) onProgress(Math.round((event.loaded / event.total) * 100));
    });
    request.addEventListener("load", () => {
      if (request.status >= 200 && request.status < 300) resolve();
      else reject(new PutFailed(problemOfBody(request.responseText)));
    });
    request.addEventListener("error", () => {
      reject(new PutFailed(null));
    });
    request.send(file);
  });
}

/** The problem of a failed step: the first problem of a `validation_failed` answer, else none. */
function problemOf(error: unknown): UploadProblem | null {
  if (error instanceof PutFailed) return error.problem;
  if (error instanceof AdminError && error.kind === "validation_failed") {
    return fieldProblems(error)[0] ?? null;
  }
  return null;
}

/** The outcome of one file. */
export type UploadOutcome =
  | { ok: true; asset: UploadedAsset; renamedFrom: string | null }
  | { ok: false; problem: UploadProblem | null };

/**
 * Uploads one file into `folder`: `upload_url`, the PUT, then `CreateAsset`. `onStep` sees each
 * state and the transfer's progress. A failed step dispatches nothing further.
 */
export async function uploadOne(
  data: AdminData,
  file: File,
  folder: string,
  onStep: (state: UploadState, progress: number) => void = () => {},
): Promise<UploadOutcome> {
  try {
    onStep("uploading", 0);
    const target: UploadTarget = await data.read("upload_url", {
      filename: file.name,
      size: file.size,
      folder,
    });
    await put(target, file, (percent) => {
      onStep("uploading", percent);
    });
    onStep("processing", 100);
    const created = await data.dispatch("asset_create", { upload: target.upload });
    return {
      ok: true,
      asset: created.asset,
      renamedFrom: typeof created.renamed_from === "string" ? created.renamed_from : null,
    };
  } catch (error) {
    return { ok: false, problem: problemOf(error) };
  }
}

/**
 * Runs `work` for every entry of `items`, at most `MAX_PARALLEL_UPLOADS` at a time, in order.
 */
export async function inParallel<T>(
  items: readonly T[],
  work: (item: T) => Promise<void>,
): Promise<void> {
  let next = 0;
  const worker = async () => {
    while (next < items.length) {
      const item = items[next];
      next += 1;
      if (item !== undefined) await work(item);
    }
  };
  await Promise.all(
    Array.from({ length: Math.min(MAX_PARALLEL_UPLOADS, items.length) }, () => worker()),
  );
}

/**
 * Uploads `files` into `folder`. `onChange` sees every state change; the promise resolves with
 * the items once every file is done or failed.
 */
export async function uploadFiles(
  data: AdminData,
  files: readonly File[],
  folder: string | null,
  onChange: (items: readonly UploadItem[]) => void = () => {},
): Promise<UploadItem[]> {
  const items: UploadItem[] = files.map((file) => ({ file, state: "waiting", progress: 0 }));
  const changed = () => {
    onChange(items.map((item) => ({ ...item })));
  };
  await inParallel(items, async (item) => {
    const outcome = await uploadOne(data, item.file, folder ?? "", (state, progress) => {
      item.state = state;
      item.progress = progress;
      changed();
    });
    item.state = outcome.ok ? "done" : "failed";
    if (outcome.ok) item.progress = 100;
    changed();
  });
  return items;
}
