import { afterEach, expect, test, vi } from "vitest";
import { createDataClient } from "./client";
import { AdminError } from "./errors";
import { fetchTransport } from "./transport";

afterEach(() => {
  vi.unstubAllGlobals();
});

function answer(status: number, body: string): Response {
  return new Response(body, { status, headers: { "Content-Type": "application/json" } });
}

test("AC-ADATA-32 the data client maps every answer to data or an AdminError", async () => {
  const fetch = vi.fn<typeof globalThis.fetch>();
  vi.stubGlobal("fetch", fetch);
  const client = createDataClient({ transport: fetchTransport });
  const input = { leaf: "x", site: "demo-en", base_version: 1 } as never;

  fetch.mockResolvedValueOnce(
    answer(409, JSON.stringify({ error: { kind: "stale_version", current_version: 8 } })),
  );
  const stale = await client.dispatch("leaf_update", input).catch((error: unknown) => error);
  expect(stale).toBeInstanceOf(AdminError);
  expect(stale).toMatchObject({
    kind: "stale_version",
    status: 409,
    payload: { current_version: 8 },
  });

  fetch.mockResolvedValueOnce(new Response("oops", { status: 500 }));
  const oops = await client.dispatch("leaf_update", input).catch((error: unknown) => error);
  expect(oops).toMatchObject({ kind: "internal", status: 500 });

  fetch.mockResolvedValueOnce(answer(200, JSON.stringify({ data: { version: 9 } })));
  await expect(client.dispatch("leaf_update", input)).resolves.toEqual({ version: 9 });

  fetch.mockRejectedValueOnce(new TypeError("Failed to fetch"));
  const offline = await client.dispatch("leaf_update", input).catch((error: unknown) => error);
  expect(offline).toMatchObject({ kind: "network", status: 0 });

  expect(fetch).toHaveBeenCalledTimes(4);
  for (const [url, init] of fetch.mock.calls) {
    expect(url).toBe("/admin/api/actions/leaf_update");
    expect(init?.method).toBe("POST");
    const headers = new Headers(init?.headers);
    expect(headers.get("Content-Type")).toBe("application/json");
    expect(headers.has("X-CSRF-TOKEN")).toBe(false);
  }
});
