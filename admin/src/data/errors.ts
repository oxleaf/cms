// The admin's one error type and the one table that decides how an error is shown. This is the only
// module that reads the members of an error body next to `kind`.

/** The wire forms of the error kinds. */
export type ErrorKindWire =
  | "invalid_input"
  | "unauthenticated"
  | "permission_denied"
  | "not_found"
  | "stale_version"
  | "in_use"
  | "conflict"
  | "trashed"
  | "validation_failed"
  | "not_allowed_here"
  | "rate_limited"
  | "unavailable"
  | "internal";

export const ERROR_KINDS: readonly ErrorKindWire[] = [
  "invalid_input",
  "unauthenticated",
  "permission_denied",
  "not_found",
  "stale_version",
  "in_use",
  "conflict",
  "trashed",
  "validation_failed",
  "not_allowed_here",
  "rate_limited",
  "unavailable",
  "internal",
];

/** A failed call: the kind of the error body, or `network` when no HTTP response arrived. */
export class AdminError extends Error {
  readonly kind: ErrorKindWire | "network";
  /** The HTTP status; 0 for `network`. */
  readonly status: number;
  /** The members of the error body next to `kind`. */
  readonly payload: Readonly<Record<string, unknown>>;

  constructor(
    kind: ErrorKindWire | "network",
    status: number,
    message: string,
    payload: Readonly<Record<string, unknown>> = {},
  ) {
    super(message);
    this.name = "AdminError";
    this.kind = kind;
    this.status = status;
    this.payload = payload;
  }
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function isKind(value: unknown): value is ErrorKindWire {
  return typeof value === "string" && (ERROR_KINDS as readonly string[]).includes(value);
}

/**
 * The outcome of one response: its `data`, or the `AdminError` of its `error`. A body that is not
 * JSON, or JSON without `data` or `error`, is the kind `internal` with the response's status.
 */
export function parseResponse(status: number, text: string): unknown {
  let body: unknown;
  try {
    body = JSON.parse(text);
  } catch {
    throw new AdminError("internal", status, "The response is not JSON.");
  }
  if (isRecord(body) && isRecord(body["error"])) {
    const { kind, message, ...payload } = body["error"];
    throw new AdminError(
      isKind(kind) ? kind : "internal",
      status,
      typeof message === "string" ? message : "The request failed.",
      payload,
    );
  }
  if (isRecord(body) && "data" in body) return body["data"];
  throw new AdminError("internal", status, "The response has neither data nor error.");
}

/** What a stale save is told: the current version, who changed it and when. */
export function staleInfo(
  error: AdminError,
): { currentVersion: number; actor: unknown; at: string | null } | null {
  if (error.kind !== "stale_version") return null;
  const version = error.payload["current_version"];
  const at = error.payload["at"];
  return {
    currentVersion: typeof version === "number" ? version : 0,
    actor: error.payload["actor"] ?? null,
    at: typeof at === "string" ? at : null,
  };
}

/** The problems of a `validation_failed` error. */
export function problems(error: AdminError): readonly unknown[] {
  const list = error.payload["problems"];
  return Array.isArray(list) ? list : [];
}

/** One problem of a `validation_failed` error: its field path, message key and arguments. */
export interface FieldProblem {
  path: string;
  key: string;
  args: Readonly<Record<string, string | number>>;
}

/** The problems of a `validation_failed` error with their path, key and arguments. */
export function fieldProblems(error: AdminError): FieldProblem[] {
  const out: FieldProblem[] = [];
  for (const entry of problems(error)) {
    if (typeof entry !== "object" || entry === null) continue;
    const { path, key, args } = entry as Record<string, unknown>;
    if (typeof path !== "string" || typeof key !== "string") continue;
    const values: Record<string, string | number> = {};
    if (typeof args === "object" && args !== null) {
      for (const [name, value] of Object.entries(args)) {
        if (typeof value === "string" || typeof value === "number") values[name] = value;
      }
    }
    out.push({ path, key, args: values });
  }
  return out;
}

/** The usages of an `in_use` error. */
export function usages(error: AdminError): readonly unknown[] {
  const list = error.payload["usages"];
  return Array.isArray(list) ? list : [];
}

/** Who moved the item to the trash, and when: the error's `trashed_by` and `trashed_at`. */
export function trashInfo(error: AdminError): { actor: unknown; at: string | null } | null {
  if (error.kind !== "trashed") return null;
  const at = error.payload["trashed_at"] ?? error.payload["at"];
  return {
    actor: error.payload["trashed_by"] ?? error.payload["actor"] ?? null,
    at: typeof at === "string" ? at : null,
  };
}

/** The retry delay of a `rate_limited` error, in seconds. */
export function retryAfterSeconds(error: AdminError): number | null {
  const seconds = error.payload["retry_after_seconds"];
  return typeof seconds === "number" ? seconds : null;
}

/** The reason code of a `conflict` error. */
export function conflictReason(error: AdminError): string | null {
  const reason = error.payload["reason"];
  return typeof reason === "string" ? reason : null;
}

/** One URL path that a sibling already uses: an entry of a `slug_taken` conflict's `clashes`. */
export interface SlugClash {
  site: string;
  path: string;
}

/**
 * The clashes of a `conflict` error with reason `slug_taken` (multisite.md 4.3, check 10); `null`
 * for any other error.
 */
export function slugClashes(error: unknown): SlugClash[] | null {
  if (!(error instanceof AdminError) || error.kind !== "conflict") return null;
  if (conflictReason(error) !== "slug_taken") return null;
  const details = error.payload["details"];
  const list = isRecord(details) ? details["clashes"] : undefined;
  if (!Array.isArray(list)) return [];
  return list.flatMap((entry: unknown) =>
    isRecord(entry) && typeof entry["site"] === "string" && typeof entry["path"] === "string"
      ? [{ site: entry["site"], path: entry["path"] }]
      : [],
  );
}

/** A move refused for a reason the move dialog explains (UX 5.4): what it names. */
export type MoveRefusal =
  | { reason: "parent_not_enabled"; sites: string[] }
  | { reason: "parent_trashed"; label: string | null }
  | { reason: "path_reserved" | "path_too_long"; paths: SlugClash[] };

/**
 * The refusal of `move_preview` or `leaf_move` that the move dialog explains (multisite.md 4.3,
 * checks 2, 9, 11 and 12); `null` for any other error.
 */
export function moveRefusal(error: unknown): MoveRefusal | null {
  if (!(error instanceof AdminError) || error.kind !== "conflict") return null;
  const reason = conflictReason(error);
  const details = isRecord(error.payload["details"]) ? error.payload["details"] : {};
  switch (reason) {
    case "parent_not_enabled": {
      const sites = Array.isArray(details["sites"]) ? details["sites"] : [];
      return {
        reason,
        sites: sites.filter((site: unknown): site is string => typeof site === "string"),
      };
    }
    case "parent_trashed":
      return { reason, label: typeof details["label"] === "string" ? details["label"] : null };
    case "path_reserved":
    case "path_too_long": {
      const list = Array.isArray(details["paths"]) ? details["paths"] : [];
      return {
        reason,
        paths: list.flatMap((entry: unknown) =>
          isRecord(entry) && typeof entry["site"] === "string" && typeof entry["path"] === "string"
            ? [{ site: entry["site"], path: entry["path"] }]
            : [],
        ),
      };
    }
    default:
      return null;
  }
}

/** What a failed screen load shows. */
export type ScreenErrorView = "sign_in" | "denied" | "not_found" | "not_allowed" | "load";

/** The view a failed screen load renders, by the kind of its error. */
export function screenErrorView(kind: ErrorKindWire | "network"): ScreenErrorView {
  switch (kind) {
    case "unauthenticated":
      return "sign_in";
    case "permission_denied":
      return "denied";
    case "not_found":
    case "trashed":
      return "not_found";
    case "not_allowed_here":
      return "not_allowed";
    default:
      return "load";
  }
}

/** What a failed action or on-demand read does. */
export type ActionErrorEffect =
  | "reauth"
  | "denied"
  | "failed_reload"
  | "trashed"
  | "conflict_flow"
  | "in_use"
  | "conflict"
  | "problems"
  | "rate_limited"
  | "failed_brief"
  | "failed";

/** The effect of a failed action or on-demand read, by the kind of its error. */
export function actionErrorEffect(kind: ErrorKindWire | "network"): ActionErrorEffect {
  switch (kind) {
    case "unauthenticated":
      return "reauth";
    case "permission_denied":
      return "denied";
    case "not_found":
      return "failed_reload";
    case "trashed":
      return "trashed";
    case "stale_version":
      return "conflict_flow";
    case "in_use":
      return "in_use";
    case "conflict":
      return "conflict";
    case "validation_failed":
      return "problems";
    case "rate_limited":
      return "rate_limited";
    case "not_allowed_here":
      return "failed_brief";
    default:
      return "failed";
  }
}
