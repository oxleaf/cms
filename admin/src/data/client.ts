// The data client: feature code talks to the server only through it.

import type { Reauth } from "../state/reauth";
import type { Contract } from "./contract.gen";
import { AdminError, parseResponse } from "./errors";
import type { Transport } from "./transport";

export type ActionName = Extract<keyof Contract["actions"], string>;
export type ReadName = Extract<keyof Contract["reads"], string>;
export type ScreenName = Extract<keyof Contract["screens"], string>;
export type SessionOp =
  | "sign_in"
  | "sign_out"
  | "session_reauth"
  | "password_forgot"
  | "password_reset_check"
  | "password_reset"
  | "invitation_check"
  | "invitation_accept"
  | "ui_state_set";

type Credentials = { email: string; password: string };
type TokenPassword = { token: string; password: string };
type UiStatePatch = {
  last_site?: string;
  sidebar_collapsed?: boolean;
  recent_leaf?: { leaf: string; site: string };
};

/** The body of each session operation. */
export interface SessionInputs {
  sign_in: Credentials;
  sign_out: Record<string, never>;
  session_reauth: Credentials;
  password_forgot: { email: string };
  password_reset_check: { token: string };
  password_reset: TokenPassword;
  invitation_check: { token: string };
  invitation_accept: TokenPassword;
  ui_state_set: UiStatePatch;
}

/** The `data` of each session operation. */
export interface SessionOutputs {
  sign_in: { ctx: unknown };
  sign_out: Record<string, never>;
  session_reauth: { ctx: unknown };
  password_forgot: Record<string, never>;
  password_reset_check: { token_state: "pending" | "invalid" };
  password_reset: Record<string, never>;
  invitation_check: { token_state: "pending" | "expired" | "invalid"; email?: string };
  invitation_accept: { ctx: unknown };
  ui_state_set: Record<string, never>;
}

export type SessionInput<O extends SessionOp> = SessionInputs[O];
export type SessionOutput<O extends SessionOp> = SessionOutputs[O];

/** The path of each session operation under `/admin/api/session/`. */
export const SESSION_PATHS: Readonly<Record<SessionOp, string>> = {
  sign_in: "sign-in",
  sign_out: "sign-out",
  session_reauth: "reauth",
  password_forgot: "password-forgot",
  password_reset_check: "password-reset-check",
  password_reset: "password-reset",
  invitation_check: "invitation-check",
  invitation_accept: "invitation-accept",
  ui_state_set: "ui-state",
};

export interface CallOptions {
  signal?: AbortSignal;
  onUnauthenticated?: "dialog" | "redirect" | "ignore";
}

type ActionInput<A extends ActionName> = Contract["actions"][A] extends { input: infer I }
  ? I
  : never;
type ActionOutput<A extends ActionName> = Contract["actions"][A] extends { output: infer O }
  ? O
  : never;
type ReadInput<R extends ReadName> = Contract["reads"][R] extends { input: infer I } ? I : never;
type ReadOutput<R extends ReadName> = Contract["reads"][R] extends { output: infer O } ? O : never;

export interface AdminData {
  dispatch<A extends ActionName>(
    action: A,
    input: ActionInput<A>,
    opts?: CallOptions,
  ): Promise<ActionOutput<A>>;
  read<R extends ReadName>(
    name: R,
    input: ReadInput<R>,
    opts?: CallOptions,
  ): Promise<ReadOutput<R>>;
  session<O extends SessionOp>(op: O, input: SessionInput<O>): Promise<SessionOutput<O>>;
  /** Untyped forms for the wire names of extensions. Only `src/resource/` calls them. */
  dispatchByName(
    wireName: string,
    input: Readonly<Record<string, unknown>>,
    opts?: CallOptions,
  ): Promise<unknown>;
  readByName(
    name: string,
    input: Readonly<Record<string, unknown>>,
    opts?: CallOptions,
  ): Promise<unknown>;
}

export interface DataClientOptions {
  transport: Transport;
  /** Sees the admin version of every response. */
  onVersion?: (version: string | null) => void;
  /** Runs after every successful action, before its promise resolves. */
  afterDispatch?: (action: string) => Promise<void> | void;
  /** Runs for an `unauthenticated` error, with the call's choice of what happens next. */
  onUnauthenticated?: (mode: "dialog" | "redirect" | "ignore") => void;
  /**
   * The re-sign-in flow: an action or read that answers `unauthenticated` in the mode `dialog`
   * waits for it and is retried once, so its promise stays pending meanwhile.
   */
  reauth?: Reauth;
}

const successListeners = new Set<() => void>();

/**
 * Runs `listener` after every call of a data client that succeeded; returns the function that
 * removes it. Presence polling resumes on it after an expired session.
 */
export function subscribeCallSuccess(listener: () => void): () => void {
  successListeners.add(listener);
  return () => {
    successListeners.delete(listener);
  };
}

/** The data client over a transport. */
export function createDataClient(options: DataClientOptions): AdminData {
  const attempt = async (
    path: string,
    body: unknown,
    opts: CallOptions | undefined,
  ): Promise<unknown> => {
    let response;
    try {
      response = await options.transport(path, body ?? {}, opts?.signal);
    } catch (cause) {
      throw new AdminError("network", 0, cause instanceof Error ? cause.message : String(cause));
    }
    options.onVersion?.(response.adminVersion);
    const data = parseResponse(response.status, response.text);
    for (const listener of successListeners) listener();
    return data;
  };

  const call = async (
    path: string,
    body: unknown,
    opts: CallOptions | undefined,
    mode: "dialog" | "redirect" | "ignore",
  ): Promise<unknown> => {
    try {
      return await attempt(path, body, opts);
    } catch (error) {
      if (error instanceof AdminError && error.kind === "unauthenticated") {
        const chosen = opts?.onUnauthenticated ?? mode;
        if (chosen === "dialog" && options.reauth !== undefined) {
          return options.reauth.enqueue(() => attempt(path, body, opts));
        }
        options.onUnauthenticated?.(chosen);
      }
      throw error;
    }
  };

  const dispatchByName = async (
    wireName: string,
    input: unknown,
    opts?: CallOptions,
  ): Promise<unknown> => {
    const data = await call(
      `/admin/api/actions/${encodeURIComponent(wireName)}`,
      input,
      opts,
      "dialog",
    );
    await options.afterDispatch?.(wireName);
    return data;
  };
  const readByName = (name: string, input: unknown, opts?: CallOptions): Promise<unknown> =>
    call(`/admin/api/reads/${encodeURIComponent(name)}`, input, opts, "dialog");

  return {
    dispatch: (action, input, opts) =>
      dispatchByName(action, input, opts) as Promise<ActionOutput<typeof action>>,
    read: (name, input, opts) => readByName(name, input, opts) as Promise<ReadOutput<typeof name>>,
    session: (op, input) =>
      call(`/admin/api/session/${SESSION_PATHS[op]}`, input, undefined, "ignore") as Promise<
        SessionOutput<typeof op>
      >,
    dispatchByName,
    readByName,
  };
}
