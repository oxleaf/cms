import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { createDataStub } from "../../tests/stubs/data";
import { createDataClient, type Dispatched } from "../data/client";
import type { UploadSettings } from "../data/upload";
import { UPLOAD_RELOAD_INTERVAL_MS, UPLOAD_STALL_TIMEOUT_MS } from "../lib/timing";
import { createUploadQueue, type UploadQueue } from "./uploads";

/** The asset settings of the UX fixture, as far as the browser checks them. */
const SETTINGS: UploadSettings = {
  max_upload_bytes: 50 * 1024 * 1024,
  file_types: [{ extensions: ["png"], kind: "image" }],
};

/**
 * An `XMLHttpRequest` stand-in that records every PUT. A PUT finishes a moment later, fails when
 * its URL is in `failing`, and waits for `release()` while `holding` is set or its URL is in
 * `holdingUrls`. `progress()` reports upload progress; `abort()` ends it with an `abort` event.
 */
class FakeRequest {
  static open = 0;
  static most = 0;
  static sent: {
    url: string;
    method: string;
    headers: Record<string, string>;
    withCredentials: boolean;
  }[] = [];
  static failing = new Set<string>();
  static holding = false;
  static holdingUrls = new Set<string>();
  static held: (() => void)[] = [];
  static requests: FakeRequest[] = [];
  static reset() {
    FakeRequest.open = 0;
    FakeRequest.most = 0;
    FakeRequest.sent = [];
    FakeRequest.failing = new Set();
    FakeRequest.holding = false;
    FakeRequest.holdingUrls = new Set();
    FakeRequest.held = [];
    FakeRequest.requests = [];
  }
  /** Finishes every held PUT. */
  static release() {
    const held = FakeRequest.held;
    FakeRequest.held = [];
    for (const finish of held) finish();
  }
  method = "";
  url = "";
  headers: Record<string, string> = {};
  withCredentials = true;
  status = 0;
  responseText = "";
  aborted = false;
  #ended = false;
  #listeners = new Map<string, () => void>();
  #uploadListeners = new Map<string, (event: ProgressEvent) => void>();
  upload = {
    addEventListener: (name: string, listener: (event: ProgressEvent) => void) => {
      this.#uploadListeners.set(name, listener);
    },
  };
  open(method: string, url: string) {
    this.method = method;
    this.url = url;
  }
  setRequestHeader(name: string, value: string) {
    this.headers[name] = value;
  }
  addEventListener(name: string, listener: () => void) {
    this.#listeners.set(name, listener);
  }
  /** Reports that `loaded` of `total` bytes were sent. */
  progress(loaded: number, total: number) {
    this.#uploadListeners.get("progress")?.({
      lengthComputable: true,
      loaded,
      total,
    } as ProgressEvent);
  }
  abort() {
    if (this.#ended) return;
    this.#ended = true;
    this.aborted = true;
    FakeRequest.open -= 1;
    this.#listeners.get("abort")?.();
  }
  send() {
    FakeRequest.open += 1;
    FakeRequest.most = Math.max(FakeRequest.most, FakeRequest.open);
    FakeRequest.requests.push(this);
    FakeRequest.sent.push({
      url: this.url,
      method: this.method,
      headers: { ...this.headers },
      withCredentials: this.withCredentials,
    });
    const finish = () => {
      if (this.#ended) return;
      this.#ended = true;
      FakeRequest.open -= 1;
      if (FakeRequest.failing.has(this.url)) {
        this.#listeners.get("error")?.();
      } else {
        this.status = 204;
        this.#listeners.get("load")?.();
      }
    };
    if (FakeRequest.holding || FakeRequest.holdingUrls.has(this.url)) FakeRequest.held.push(finish);
    else setTimeout(finish, 0);
  }
}

/** The signed URL `upload_url` answers for the upload `u{n}`. */
const urlOf = (upload: string) =>
  `http://localhost:8000/__oxleaf/assets/upload/${upload}?expires=1796130000&signature=ab12`;

/** `upload_url` and `asset_create` answers: a distinct upload per read, an asset per create. */
function uploadAnswers(order: string[] = []) {
  let next = 0;
  return {
    upload_url: (input: unknown) => {
      next += 1;
      const upload = `u${String(next)}`;
      order.push(`url ${(input as { filename: string }).filename}`);
      return Promise.resolve({
        upload,
        url: urlOf(upload),
        method: "PUT",
        media_type: "image/png",
      });
    },
    asset_create: (input: unknown) => {
      const upload = (input as { upload: string }).upload;
      order.push(`create ${upload}`);
      return Promise.resolve({ asset: { id: `asset-${upload}`, filename: `${upload}.png` } });
    },
  };
}

const png = (name: string) =>
  new File([new Uint8Array([137, 80, 78, 71])], name, { type: "image/png" });

/** Resolves once no row of the queue is waiting, uploading or processing. */
async function settled(queue: UploadQueue) {
  await vi.waitFor(() => {
    expect(queue.getState().every((row) => row.state === "done" || row.state === "failed")).toBe(
      true,
    );
  });
}

beforeEach(() => {
  FakeRequest.reset();
  vi.stubGlobal("XMLHttpRequest", FakeRequest);
});

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

test("AC-ADATA-44 uploads go to their signed URLs, three at a time, and only finished files are created", async () => {
  const order: string[] = [];
  const answers = uploadAnswers(order);
  const data = createDataStub({
    upload_url: answers.upload_url,
    asset_create: (input) => {
      const upload = (input as { upload: string }).upload;
      // Each create comes after its own PUT completed.
      expect(FakeRequest.sent.some((request) => request.url === urlOf(upload))).toBe(true);
      return answers.asset_create(input);
    },
  });
  FakeRequest.failing.add(urlOf("u2"));
  const queue = createUploadQueue({ data, settings: SETTINGS });

  queue.add(
    [1, 2, 3, 4, 5].map((n) => png(`f${String(n)}.png`)),
    "images",
  );
  await settled(queue);

  expect(FakeRequest.most).toBeLessThanOrEqual(3);
  expect(FakeRequest.sent).toHaveLength(5);
  for (const request of FakeRequest.sent) {
    expect(request.method).toBe("PUT");
    expect(request.headers["Content-Type"]).toBe("image/png");
    expect(request.withCredentials).toBe(false);
    expect(request.url).not.toContain("/admin/api/");
  }
  expect(new Set(FakeRequest.sent.map((request) => request.url)).size).toBe(5);
  const reads = data.calls.filter((call) => call.name === "upload_url");
  expect(reads.map((call) => (call.input as { folder: string }).folder)).toEqual(
    Array(5).fill("images"),
  );
  const created = data.calls.filter((call) => call.name === "asset_create");
  expect(created.map((call) => (call.input as { upload: string }).upload).sort()).toEqual([
    "u1",
    "u3",
    "u4",
    "u5",
  ]);
  expect(
    data.calls.every((call) => call.name === "upload_url" || call.name === "asset_create"),
  ).toBe(true);
  const rows = queue.getState();
  expect(rows[1]?.state).toBe("failed");
  expect(rows.filter((row) => row.state === "done")).toHaveLength(4);
});

test("Try again starts a failed file once from upload_url, however often it is activated", async () => {
  const data = createDataStub(uploadAnswers());
  FakeRequest.failing.add(urlOf("u1"));
  const queue = createUploadQueue({ data, settings: SETTINGS });
  queue.add([png("a.png")], "");
  await settled(queue);
  const failed = queue.getState()[0];
  expect(failed?.state).toBe("failed");
  FakeRequest.failing.clear();

  queue.retry(failed?.id ?? 0);
  queue.retry(failed?.id ?? 0);
  await settled(queue);

  expect(data.calls.filter((call) => call.name === "upload_url")).toHaveLength(2);
  expect(FakeRequest.sent.map((request) => request.url)).toEqual([urlOf("u1"), urlOf("u2")]);
  expect(data.calls.filter((call) => call.name === "asset_create")).toHaveLength(1);
  expect(queue.getState().map((row) => row.state)).toEqual(["done"]);
});

test("Clear finished removes the done and failed rows and keeps the file still uploading", async () => {
  const data = createDataStub(uploadAnswers());
  const queue = createUploadQueue({ data, settings: SETTINGS });
  queue.add([png("a.png"), new File(["MZ"], "malware.exe")], "");
  await settled(queue);
  FakeRequest.holding = true;
  queue.add([png("b.png")], "");
  await vi.waitFor(() => {
    expect(FakeRequest.held).toHaveLength(1);
  });

  queue.clearFinished();

  expect(queue.getState().map((row) => [row.file.name, row.state])).toEqual([
    ["b.png", "uploading"],
  ]);
  FakeRequest.release();
  await settled(queue);
  expect(queue.getState().map((row) => [row.file.name, row.state])).toEqual([["b.png", "done"]]);
});

test("Close during transfers removes every row, the started files finish unseen and the waiting one never starts", async () => {
  const uploaded: string[] = [];
  const data = createDataStub(uploadAnswers());
  const queue = createUploadQueue({
    data,
    settings: SETTINGS,
    onUploaded: (asset) => {
      uploaded.push(asset.id);
    },
  });
  FakeRequest.holding = true;
  queue.add(["a.png", "b.png", "c.png", "d.png"].map(png), "");
  await vi.waitFor(() => {
    expect(FakeRequest.held).toHaveLength(3);
  });

  queue.close();
  expect(queue.getState()).toEqual([]);
  FakeRequest.release();
  await vi.waitFor(() => {
    expect(uploaded).toHaveLength(3);
  });

  expect(queue.getState()).toEqual([]);
  expect(data.calls.filter((call) => call.name === "upload_url")).toHaveLength(3);
  // The limiter is free again: a new file starts at once.
  FakeRequest.holding = false;
  queue.add([png("e.png")], "");
  await settled(queue);
  expect(queue.getState().map((row) => [row.file.name, row.state])).toEqual([["e.png", "done"]]);
});

test("a drained upload queue reloads the screen once, and an action dispatched meanwhile reloads at once", async () => {
  const answers = uploadAnswers();
  const reloads: string[][] = [];
  const data = createDataClient({
    transport: async (path, body) => {
      const name = path.split("/").pop() ?? "";
      const respond =
        name === "upload_url"
          ? answers.upload_url
          : name === "asset_create"
            ? answers.asset_create
            : () => Promise.resolve({ version: 2 });
      return {
        status: 200,
        adminVersion: null,
        text: JSON.stringify({ data: await respond(body) }),
      };
    },
    afterDispatch: (dispatched: readonly Dispatched[]) => {
      reloads.push(dispatched.map((done) => done.action));
    },
  });
  const queue = createUploadQueue({ data, settings: SETTINGS });
  FakeRequest.holding = true;
  queue.add(["a.png", "b.png", "c.png", "d.png"].map(png), "images");
  await vi.waitFor(() => {
    expect(FakeRequest.held).toHaveLength(3);
  });

  await data.dispatch("asset_move", { asset: "office", folder: "archive" });
  expect(reloads).toEqual([["asset_move"]]);
  FakeRequest.holding = false;
  FakeRequest.release();
  await settled(queue);

  await vi.waitFor(() => {
    expect(reloads).toEqual([
      ["asset_move"],
      ["asset_create", "asset_create", "asset_create", "asset_create"],
    ]);
  });
});

/** A data client over `answers` whose after-dispatch steps are recorded in `reloads`. */
function reloadingClient(reloads: string[][]) {
  const answers = uploadAnswers();
  return createDataClient({
    transport: async (path, body) => {
      const name = path.split("/").pop() ?? "";
      const respond =
        name === "upload_url"
          ? answers.upload_url
          : name === "asset_create"
            ? answers.asset_create
            : () => Promise.resolve({ version: 2 });
      return {
        status: 200,
        adminVersion: null,
        text: JSON.stringify({ data: await respond(body) }),
      };
    },
    afterDispatch: (dispatched: readonly Dispatched[]) => {
      reloads.push(dispatched.map((done) => done.action));
    },
  });
}

test("while one PUT of the upload queue is held, the files already done reload the screen within the reload interval", async () => {
  vi.useFakeTimers();
  const reloads: string[][] = [];
  const queue = createUploadQueue({ data: reloadingClient(reloads), settings: SETTINGS });
  FakeRequest.holdingUrls.add(urlOf("u4"));
  queue.add(["a.png", "b.png", "c.png", "d.png"].map(png), "images");
  await vi.waitFor(() => {
    expect(queue.getState().filter((row) => row.state === "done")).toHaveLength(3);
    expect(FakeRequest.held).toHaveLength(1);
  });

  await vi.advanceTimersByTimeAsync(UPLOAD_RELOAD_INTERVAL_MS);

  expect(reloads).toEqual([["asset_create", "asset_create", "asset_create"]]);
  expect(queue.getState().map((row) => row.state)).toEqual(["done", "done", "done", "uploading"]);
  // The held file reloads by itself once it is done and the queue drained.
  FakeRequest.release();
  await vi.waitFor(() => {
    expect(reloads).toEqual([["asset_create", "asset_create", "asset_create"], ["asset_create"]]);
  });
});

test("a PUT without progress for the stall timeout is aborted and its file fails, while one that keeps progressing runs on", async () => {
  vi.useFakeTimers();
  const data = createDataStub(uploadAnswers());
  const queue = createUploadQueue({ data, settings: SETTINGS });
  FakeRequest.holding = true;
  queue.add([png("stalled.png"), png("slow.png")], "");
  await vi.waitFor(() => {
    expect(FakeRequest.requests).toHaveLength(2);
  });
  const [stalled, slow] = FakeRequest.requests;

  // The slow file reports progress more often than the stall timeout, for longer than it.
  for (let step = 1; step <= 4; step += 1) {
    await vi.advanceTimersByTimeAsync(UPLOAD_STALL_TIMEOUT_MS / 2);
    slow?.progress(step, 10);
  }

  expect(stalled?.aborted).toBe(true);
  expect(slow?.aborted).toBe(false);
  expect(queue.getState().map((row) => [row.file.name, row.state])).toEqual([
    ["stalled.png", "failed"],
    ["slow.png", "uploading"],
  ]);
  FakeRequest.release();
  await settled(queue);
  expect(queue.getState().map((row) => row.state)).toEqual(["failed", "done"]);
  expect(data.calls.filter((call) => call.name === "asset_create")).toHaveLength(1);
});
