// A one-time message carried across a full document load in `sessionStorage`: the sign-in screen
// shows it once and clears it.

export type Flash = "signedOut" | "passwordChanged";

const KEY = "oxleaf.flash";

export function setFlash(
  flash: Flash,
  storage: Pick<Storage, "setItem"> = window.sessionStorage,
): void {
  try {
    storage.setItem(KEY, flash);
  } catch {
    // Storage can be unavailable; the message is lost, nothing else.
  }
}

/** What this document took from the storage, until the screen that shows it has mounted. */
let taken: Flash | null | undefined;

/** The stored flash, removed from the storage as the document first reads it. */
export function takeFlash(
  storage: Pick<Storage, "getItem" | "removeItem"> = window.sessionStorage,
): Flash | null {
  if (taken !== undefined) return taken;
  try {
    const value = storage.getItem(KEY);
    storage.removeItem(KEY);
    taken = value === "signedOut" || value === "passwordChanged" ? value : null;
  } catch {
    taken = null;
  }
  return taken;
}

/** Forgets the flash once its screen has shown it, so a later visit of that screen shows none. */
export function forgetFlash(): void {
  taken = null;
}
