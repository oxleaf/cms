// A data client stub that records its calls and answers with what the test gives it.

import type { AdminData, CallOptions } from "../../src/data/client";

export interface RecordedCall {
  kind: "dispatch" | "read" | "session";
  name: string;
  input: unknown;
  opts?: CallOptions;
}

export type Answer = (input: unknown, opts?: CallOptions) => Promise<unknown>;

/** A stub whose answers are set per name; an unset name resolves with `{}`. */
export function createDataStub(
  answers: Record<string, Answer> = {},
): AdminData & { calls: RecordedCall[] } {
  const calls: RecordedCall[] = [];
  const answer = (kind: RecordedCall["kind"], name: string, input: unknown, opts?: CallOptions) => {
    const call: RecordedCall = { kind, name, input };
    if (opts !== undefined) call.opts = opts;
    calls.push(call);
    const respond = answers[name];
    return respond === undefined ? Promise.resolve({}) : respond(input, opts);
  };
  const stub = {
    calls,
    dispatch: (name: string, input: unknown, opts?: CallOptions) =>
      answer("dispatch", name, input, opts),
    read: (name: string, input: unknown, opts?: CallOptions) => answer("read", name, input, opts),
    session: (name: string, input: unknown) => answer("session", name, input),
    dispatchByName: (name: string, input: unknown, opts?: CallOptions) =>
      answer("dispatch", name, input, opts),
    readByName: (name: string, input: unknown, opts?: CallOptions) =>
      answer("read", name, input, opts),
  };
  return stub as unknown as AdminData & { calls: RecordedCall[] };
}
