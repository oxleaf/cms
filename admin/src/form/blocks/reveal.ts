// Expanding collapsed blocks and list items when the form reveals a problem: a failed save or
// publish expands every item that holds a visible problem, and a summary link expands the items on
// its path (UX 5.9). Blocks fields and lists of structs share this rule.

import { useEffect, useLayoutEffect, useRef } from "react";
import { isVisible, type FormState, type LeafForm } from "../model";
import { childPath, startsWith } from "../paths";
import type { FieldPath } from "../types";

/**
 * Which form events a field has handled, by field key: a failed attempt and a revealed path. A
 * field mounted after the event, inside an item that just expanded, still handles it.
 */
const handled = new WeakMap<LeafForm, Map<string, { focus: number; reveal: number }>>();

function handledOf(form: LeafForm, key: string): { focus: number; reveal: number } {
  let byField = handled.get(form);
  if (byField === undefined) {
    byField = new Map();
    handled.set(form, byField);
  }
  let entry = byField.get(key);
  if (entry === undefined) {
    entry = { focus: 0, reveal: 0 };
    byField.set(key, entry);
  }
  return entry;
}

function hasVisibleProblem(state: FormState, path: FieldPath): boolean {
  return state.problems.some(
    (problem) => startsWith(problem.path, path) && isVisible(state, problem),
  );
}

/**
 * The `_uid`s of the items of the blocks field or list at `path` that the form events this field
 * has not handled yet ask to expand, and marks those events handled. `key` names the field in its
 * form view: its id prefix and its path.
 */
export function takeExpand(
  form: LeafForm,
  key: string,
  path: FieldPath,
  uids: readonly string[],
): string[] {
  const state = form.getState();
  const done = handledOf(form, key);
  const expand: string[] = [];
  if (state.summaryFocus > done.focus) {
    done.focus = state.summaryFocus;
    for (const uid of uids) {
      if (hasVisibleProblem(state, childPath(path, { uid }))) expand.push(uid);
    }
  }
  if (state.revealSeq > done.reveal) {
    done.reveal = state.revealSeq;
    const revealed = state.revealed;
    if (revealed !== null) {
      for (const uid of uids) {
        if (startsWith(revealed, childPath(path, { uid })) && !expand.includes(uid))
          expand.push(uid);
      }
    }
  }
  return expand;
}

/**
 * Calls `expand` with the items each later form event asks to expand (see {@link takeExpand}).
 * The field handles the events that came before it mounted itself, through `takeExpand` in its
 * initial state.
 */
export function useExpandOnReveal(
  form: LeafForm,
  key: string,
  path: FieldPath,
  uids: () => readonly string[],
  expand: (uids: string[]) => void,
): void {
  const latest = useRef({ path, uids, expand });
  useLayoutEffect(() => {
    latest.current = { path, uids, expand };
  });
  useEffect(
    () =>
      form.subscribe(() => {
        const current = latest.current;
        const list = takeExpand(form, key, current.path, current.uids());
        if (list.length > 0) current.expand(list);
      }),
    [form, key],
  );
}
