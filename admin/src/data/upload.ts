// Uploads: for each file the read `upload_url`, one PUT of the file to the signed URL it returns
// (without credentials), then `CreateAsset`. The bytes never pass through `/admin/api/`. At most
// three files transfer at once.

import type { AdminData } from "./client";

export type UploadState = "waiting" | "uploading" | "processing" | "done" | "failed";

export interface UploadItem {
  file: File;
  state: UploadState;
  /** 0 to 100 while the file transfers. */
  progress: number;
}

/** What `upload_url` returns: where and how to send the file's bytes. */
interface UploadTarget {
  upload: string;
  url: string;
  method: string;
  media_type: string;
}

/** At most this many PUTs are open at once. */
export const MAX_PARALLEL_UPLOADS = 3;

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
      else reject(new Error(`The upload failed with status ${String(request.status)}.`));
    });
    request.addEventListener("error", () => {
      reject(new Error("The upload failed."));
    });
    request.send(file);
  });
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
  let next = 0;

  const one = async (item: UploadItem) => {
    try {
      item.state = "uploading";
      changed();
      const target: UploadTarget = await data.read("upload_url", {
        filename: item.file.name,
        size: item.file.size,
        folder: folder ?? "",
      });
      await put(target, item.file, (percent) => {
        item.progress = percent;
        changed();
      });
      item.state = "processing";
      changed();
      await data.dispatch("asset_create", { upload: target.upload });
      item.state = "done";
      item.progress = 100;
    } catch {
      item.state = "failed";
    }
    changed();
  };

  const worker = async () => {
    while (next < items.length) {
      const item = items[next];
      next += 1;
      if (item !== undefined) await one(item);
    }
  };
  await Promise.all(
    Array.from({ length: Math.min(MAX_PARALLEL_UPLOADS, items.length) }, () => worker()),
  );
  return items;
}
