// A data client stub that records its calls and answers with what the test gives it.

import type { AdminData, CallOptions, Dispatched } from "../../src/data/client";

export interface RecordedCall {
  kind: "dispatch" | "read" | "session";
  name: string;
  input: unknown;
  opts?: CallOptions;
}

export type Answer = (input: unknown, opts?: CallOptions) => Promise<unknown>;

/** A stub whose answers are set per name; an unset name resolves with `{}`. */
export function createDataStub(answers: Record<string, Answer> = {}): AdminData & {
  calls: RecordedCall[];
  /**
   * The after-dispatch step of the real client, for a test that sets it: it runs after each
   * successful action, and an action dispatched with a `batch` holds it until the batch ends, which
   * runs it once for all of them.
   */
  afterDispatch?: (dispatched: readonly Dispatched[]) => Promise<void> | void;
} {
  const calls: RecordedCall[] = [];
  const answer = (kind: RecordedCall["kind"], name: string, input: unknown, opts?: CallOptions) => {
    const call: RecordedCall = { kind, name, input };
    if (opts !== undefined) call.opts = opts;
    calls.push(call);
    const respond = answers[name];
    return respond === undefined ? Promise.resolve({}) : respond(input, opts);
  };
  const held = async (dispatched: readonly Dispatched[]): Promise<void> => {
    await stub.afterDispatch?.(dispatched);
  };
  const dispatch = async (name: string, input: unknown, opts?: CallOptions) => {
    const result = await answer("dispatch", name, input, opts);
    if (opts?.batch === undefined) await held([{ action: name, input }]);
    else opts.batch.hold(held, { action: name, input });
    return result;
  };
  const stub: {
    calls: RecordedCall[];
    afterDispatch?: (dispatched: readonly Dispatched[]) => Promise<void> | void;
    [key: string]: unknown;
  } = {
    calls,
    dispatch,
    read: (name: string, input: unknown, opts?: CallOptions) => answer("read", name, input, opts),
    session: (name: string, input: unknown) => answer("session", name, input),
    dispatchByName: dispatch,
    readByName: (name: string, input: unknown, opts?: CallOptions) =>
      answer("read", name, input, opts),
  };
  return stub as unknown as AdminData & {
    calls: RecordedCall[];
    afterDispatch?: (dispatched: readonly Dispatched[]) => Promise<void> | void;
  };
}
