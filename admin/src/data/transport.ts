// The one module that calls `fetch`: a JSON POST to the admin's own origin.

/** What a POST answered, before it is read as data or error. */
export interface TransportResponse {
  status: number;
  /** The response header `X-Oxleaf-Admin-Version`, when present. */
  adminVersion: string | null;
  text: string;
}

/** Posts `body` as JSON to `path` on the admin origin. */
export type Transport = (
  path: string,
  body: unknown,
  signal?: AbortSignal,
) => Promise<TransportResponse>;

/**
 * The browser's transport: `fetch` with the session cookie and `Content-Type: application/json`.
 * It sends no CSRF token; the server checks the `Origin` header the browser adds.
 */
export const fetchTransport: Transport = async (path, body, signal) => {
  const init: RequestInit = {
    method: "POST",
    credentials: "same-origin",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(body ?? {}),
  };
  if (signal !== undefined) init.signal = signal;
  const response = await fetch(path, init);
  return {
    status: response.status,
    adminVersion: response.headers.get("X-Oxleaf-Admin-Version"),
    text: await response.text(),
  };
};
