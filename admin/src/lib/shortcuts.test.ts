import { afterEach, expect, test, vi } from "vitest";
import { isShortcut, keyShortcuts, shortcutText, type ShortcutEvent } from "./shortcuts";

afterEach(() => {
  vi.unstubAllGlobals();
});

/** A key event with the given modifiers; `altGraph` is what `getModifierState` reports. */
function key(
  init: Partial<Omit<ShortcutEvent, "getModifierState">> & { altGraph?: boolean },
): ShortcutEvent {
  const { altGraph = false, ...rest } = init;
  return {
    key: "",
    code: "",
    metaKey: false,
    ctrlKey: false,
    altKey: false,
    shiftKey: false,
    getModifierState: (name: string) => name === "AltGraph" && altGraph,
    ...rest,
  };
}

test("on macOS only Cmd is Mod: Ctrl+S and Ctrl+Option+P are no shortcuts", () => {
  vi.stubGlobal("navigator", { platform: "MacIntel" });

  expect(isShortcut(key({ key: "s", code: "KeyS", metaKey: true }), "s")).toBe(true);
  expect(isShortcut(key({ key: "s", code: "KeyS", ctrlKey: true }), "s")).toBe(false);
  // Option changes the character: Cmd+Option+P reports "π" on the P key.
  expect(isShortcut(key({ key: "π", code: "KeyP", metaKey: true, altKey: true }), "p", true)).toBe(
    true,
  );
  expect(isShortcut(key({ key: "π", code: "KeyP", ctrlKey: true, altKey: true }), "p", true)).toBe(
    false,
  );
  expect(
    isShortcut(
      key({ key: "π", code: "KeyP", metaKey: true, ctrlKey: true, altKey: true }),
      "p",
      true,
    ),
  ).toBe(false);
});

test("elsewhere only Ctrl is Mod, and AltGr, Shift or a missing or extra Alt is no shortcut", () => {
  vi.stubGlobal("navigator", { platform: "Win32" });

  expect(isShortcut(key({ key: "s", code: "KeyS", ctrlKey: true }), "s")).toBe(true);
  expect(isShortcut(key({ key: "S", code: "KeyS", ctrlKey: true }), "s")).toBe(true);
  expect(isShortcut(key({ key: "s", code: "KeyS", metaKey: true }), "s")).toBe(false);
  expect(isShortcut(key({ key: "S", code: "KeyS", ctrlKey: true, shiftKey: true }), "s")).toBe(
    false,
  );
  expect(isShortcut(key({ key: "s", code: "KeyS", ctrlKey: true, altKey: true }), "s")).toBe(false);
  expect(isShortcut(key({ key: "p", code: "KeyP", ctrlKey: true, altKey: true }), "p", true)).toBe(
    true,
  );
  expect(isShortcut(key({ key: "p", code: "KeyP", ctrlKey: true }), "p", true)).toBe(false);
  // Windows reports AltGr as Ctrl+Alt with the AltGraph modifier.
  expect(
    isShortcut(
      key({ key: "p", code: "KeyP", ctrlKey: true, altKey: true, altGraph: true }),
      "p",
      true,
    ),
  ).toBe(false);
  expect(isShortcut(key({ key: "s", code: "KeyS", ctrlKey: true, altGraph: true }), "s")).toBe(
    false,
  );
});

const NAMES = { ctrl: "Ctrl", alt: "Alt", enter: "Enter" };

test("a shortcut is written in the platform's form", () => {
  vi.stubGlobal("navigator", { platform: "Linux x86_64" });
  expect(shortcutText(["mod", "k"], NAMES)).toBe("Ctrl K");
  expect(shortcutText(["mod", "alt", "p"], NAMES)).toBe("Ctrl Alt P");
  expect(shortcutText(["mod", "enter"], NAMES)).toBe("Ctrl Enter");
  expect(keyShortcuts("k")).toBe("Control+K");

  vi.stubGlobal("navigator", { platform: "MacIntel" });
  expect(shortcutText(["mod", "k"], NAMES)).toBe("⌘K");
  expect(shortcutText(["mod", "alt", "p"], NAMES)).toBe("⌥⌘P");
  expect(shortcutText(["mod", "enter"], NAMES)).toBe("⌘↵");
  expect(keyShortcuts("k")).toBe("Meta+K");
});
