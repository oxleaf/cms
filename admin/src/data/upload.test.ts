import { expect, test, vi } from "vitest";
import { createDataStub } from "../../tests/stubs/data";
import { uploadFiles } from "./upload";

/** An `XMLHttpRequest` stand-in that records every PUT and finishes it a moment later. */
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
  method = "";
  url = "";
  headers: Record<string, string> = {};
  withCredentials = true;
  status = 0;
  upload = { addEventListener: () => {} };
  #listeners = new Map<string, () => void>();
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
  send() {
    FakeRequest.open += 1;
    FakeRequest.most = Math.max(FakeRequest.most, FakeRequest.open);
    FakeRequest.sent.push({
      url: this.url,
      method: this.method,
      headers: { ...this.headers },
      withCredentials: this.withCredentials,
    });
    setTimeout(() => {
      FakeRequest.open -= 1;
      if (FakeRequest.failing.has(this.url)) {
        this.#listeners.get("error")?.();
      } else {
        this.status = 204;
        this.#listeners.get("load")?.();
      }
    }, 0);
  }
}

test("AC-ADATA-44 uploads go to their signed URLs, three at a time, and only finished files are created", async () => {
  vi.stubGlobal("XMLHttpRequest", FakeRequest);
  const order: string[] = [];
  let next = 0;
  const data = createDataStub({
    upload_url: (input) => {
      next += 1;
      const upload = `u${String(next)}`;
      order.push(`url ${(input as { filename: string }).filename}`);
      return Promise.resolve({
        upload,
        url: `http://localhost:8000/__oxleaf/assets/upload/${upload}?expires=1796130000&signature=ab12`,
        method: "PUT",
        media_type: "image/png",
      });
    },
    asset_create: (input) => {
      const upload = (input as { upload: string }).upload;
      order.push(`create ${upload}`);
      expect(FakeRequest.sent.some((request) => request.url.includes(`/upload/${upload}?`))).toBe(
        true,
      );
      return Promise.resolve({});
    },
  });
  FakeRequest.failing.add(
    "http://localhost:8000/__oxleaf/assets/upload/u2?expires=1796130000&signature=ab12",
  );
  const files = [1, 2, 3, 4, 5].map(
    (n) =>
      new File([new Uint8Array([137, 80, 78, 71])], `f${String(n)}.png`, { type: "image/png" }),
  );

  const items = await uploadFiles(data, files, "images");

  expect(FakeRequest.most).toBeLessThanOrEqual(3);
  expect(FakeRequest.sent).toHaveLength(5);
  for (const request of FakeRequest.sent) {
    expect(request.method).toBe("PUT");
    expect(request.headers["Content-Type"]).toBe("image/png");
    expect(request.withCredentials).toBe(false);
    expect(request.url).not.toContain("/admin/api/");
  }
  expect(new Set(FakeRequest.sent.map((request) => request.url)).size).toBe(5);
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
  expect(items[1]?.state).toBe("failed");
  expect(items.filter((item) => item.state === "done")).toHaveLength(4);
  vi.unstubAllGlobals();
});
