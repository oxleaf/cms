// The keyboard shortcuts a screen registers on the window (UX 6.6): which key event is a
// shortcut, and when a screen's or a dialog's shortcut stays out of the way.

/** The parts of a key event a shortcut is told by. */
export type ShortcutEvent = Pick<
  KeyboardEvent,
  "key" | "code" | "metaKey" | "ctrlKey" | "altKey" | "shiftKey" | "getModifierState"
>;

/** Whether the platform's Mod key is Cmd (macOS and iOS); it is Ctrl everywhere else. */
export function modIsMeta(): boolean {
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

/** The names of the keys that the platform writes out ("Ctrl", "Alt", "Enter"), translated. */
export interface KeyNames {
  ctrl: string;
  alt: string;
  enter: string;
}

const MAC_KEYS: Readonly<Record<string, string>> = { mod: "⌘", alt: "⌥", enter: "↵" };

/**
 * A shortcut in the platform's form: "⌘K" and "⌥⌘P" on macOS, "Ctrl K" and "Ctrl Alt P"
 * elsewhere. `parts` lists the modifiers ("mod", "alt") and the last key, a letter or "enter".
 */
export function shortcutText(parts: readonly string[], names: KeyNames): string {
  if (modIsMeta()) {
    // macOS writes Option before Command, without spaces.
    const ordered = [...parts].sort((a, b) => (a === "alt" ? -1 : b === "alt" ? 1 : 0));
    return ordered.map((part) => MAC_KEYS[part] ?? part.toUpperCase()).join("");
  }
  const named: Record<string, string> = { mod: names.ctrl, alt: names.alt, enter: names.enter };
  return parts.map((part) => named[part] ?? part.toUpperCase()).join(" ");
}

/** The value of `aria-keyshortcuts` for Mod and a letter: "Meta+K" on macOS, else "Control+K". */
export function keyShortcuts(letter: string): string {
  return `${modIsMeta() ? "Meta" : "Control"}+${letter.toUpperCase()}`;
}

const TEXT_INPUTS = new Set([
  "text",
  "search",
  "email",
  "url",
  "tel",
  "password",
  "number",
  "date",
  "datetime-local",
  "time",
  "month",
  "week",
]);

/** Whether a key event's target takes typed text: a text input, a textarea, a select or an editor. */
export function isEditable(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false;
  if (target.isContentEditable) return true;
  if (target instanceof HTMLTextAreaElement || target instanceof HTMLSelectElement) return true;
  if (target instanceof HTMLInputElement) return TEXT_INPUTS.has(target.type);
  return target.getAttribute("role") === "textbox" || target.getAttribute("role") === "combobox";
}
