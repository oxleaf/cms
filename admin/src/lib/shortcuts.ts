// The keyboard shortcuts a screen registers on the window (UX 6.6): which key event is a
// shortcut, and when a screen's or a dialog's shortcut stays out of the way.

/** The parts of a key event a shortcut is told by. */
export type ShortcutEvent = Pick<
  KeyboardEvent,
  "key" | "code" | "metaKey" | "ctrlKey" | "altKey" | "shiftKey" | "getModifierState"
>;

/** Whether the platform's Mod key is Cmd (macOS and iOS); it is Ctrl everywhere else. */
function modIsMeta(): boolean {
  return /Mac|iPhone|iPad|iPod/.test(navigator.platform);
}

/**
 * Whether `event` is Mod+`key`, or Mod+Alt+`key` with `alt`, where `key` is a lowercase letter.
 * Only the platform's Mod key counts (Ctrl+Option on macOS is VoiceOver's), Shift is not held, and
 * an event with AltGr down is never a shortcut, so AltGr characters keep working. With Alt the
 * physical key also counts, since Option changes the character on macOS.
 */
export function isShortcut(event: ShortcutEvent, key: string, alt = false): boolean {
  if (event.getModifierState("AltGraph") || event.shiftKey || event.altKey !== alt) return false;
  const meta = modIsMeta();
  if (event.metaKey !== meta || event.ctrlKey === meta) return false;
  return event.key.toLowerCase() === key || (alt && event.code === `Key${key.toUpperCase()}`);
}

/**
 * Whether a modal dialog is open; the screen's shortcuts then leave its form alone. The dialogs of
 * `src/ui/` mark their popup with `data-modal`, and Base UI sets `data-open` while it is open.
 */
export function modalOpen(): boolean {
  return document.querySelector("[data-modal][data-open]") !== null;
}

/**
 * Whether a key event that reached a dialog's popup (`currentTarget`) was pressed in that popup and
 * not in a dialog or popover its content opened: those are portaled elsewhere in the DOM, but React
 * key events bubble through portals, so they reach the popup too (UX 6.6: only the topmost dialog's
 * shortcuts act).
 */
export function ownKey(event: { target: EventTarget | null; currentTarget: Element }): boolean {
  const target = event.target instanceof Element ? event.target : null;
  return (
    target !== null &&
    target.closest("[data-modal]") === event.currentTarget.closest("[data-modal]")
  );
}
