// The autosave runner of the autosave-and-reload preview: while it is active, a change of the form
// waits for a quiet second, then saves the draft as part of one autosave run and loads the preview
// frame again. Every other situation saves only on an explicit save.

import type { LeafForm, SaveState } from "../form/model";
import { PREVIEW_AUTOSAVE_DEBOUNCE_MS } from "../lib/timing";
import type { LeafConflict } from "../state/conflict";

export interface AutosaveRunnerOptions {
  form: LeafForm;
  /** The form's conflict flow: while it knows a newer version, nothing is autosaved. */
  conflict?: LeafConflict | null;
  /** Loads the preview frame again. */
  reload: () => void;
}

export interface AutosaveRunner {
  /**
   * Whether the runner runs: the pane is open in autosave-and-reload mode, the leaf exists and the
   * user may edit it.
   */
  setActive(active: boolean): void;
  destroy(): void;
}

export function createAutosaveRunner(options: AutosaveRunnerOptions): AutosaveRunner {
  const { form } = options;
  let active = false;
  // Read after an await through this function: `stop()` can run meanwhile, which the narrowing of
  // TypeScript does not see.
  const isActive = (): boolean => active;
  let timer: ReturnType<typeof setTimeout> | null = null;
  // The timer fired during a save: it starts again once that save settled.
  let waitingForSave = false;
  let lastValues = form.values;
  let lastSave: SaveState = form.save;

  const stop = () => {
    if (timer !== null) clearTimeout(timer);
    timer = null;
  };

  const newerKnown = (): boolean => {
    const conflict = options.conflict?.getState();
    return conflict !== undefined && (conflict.banner !== null || conflict.dialog !== null);
  };

  const tick = async () => {
    if (!active) return;
    if (form.save.phase === "saving") {
      waitingForSave = true;
      return;
    }
    if (newerKnown()) return;
    const result = await form.autosave();
    if (result === "saved" && isActive()) options.reload();
  };

  const start = () => {
    stop();
    timer = setTimeout(() => {
      timer = null;
      void tick();
    }, PREVIEW_AUTOSAVE_DEBOUNCE_MS);
  };

  const unsubscribeForm = form.subscribe(() => {
    const values = form.values;
    const save = form.save;
    const previous = lastSave;
    lastSave = save;
    if (values !== lastValues) {
      lastValues = values;
      if (active) start();
    }
    if (previous.phase === "saving" && save.phase !== "saving") {
      // An explicit save the user made loads the frame again, so it shows what was saved.
      if (!previous.automatic && save.phase === "saved" && active) options.reload();
      if (waitingForSave) {
        waitingForSave = false;
        if (active && form.dirty) start();
      }
    }
  });

  // A newer version by someone else ends the run: the run's revision is no longer the newest.
  const unsubscribeConflict =
    options.conflict?.subscribe(() => {
      if (newerKnown()) form.endAutosaveRun();
    }) ?? (() => {});

  return {
    setActive(next) {
      if (next === active) return;
      active = next;
      if (!active) {
        stop();
        waitingForSave = false;
        return;
      }
      if (form.dirty) start();
    },
    destroy() {
      active = false;
      stop();
      unsubscribeForm();
      unsubscribeConflict();
    },
  };
}
