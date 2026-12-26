import { useEffect, useRef, type RefObject } from "react";

/** Marks what a modal layer leaves usable beside it: the backdrop that closes it. */
export const LAYER_BACKDROP = { "data-layer-backdrop": "" };

/** Makes everything in the app beside `layer` inert, and returns what undoes it. */
function inertBeside(layer: HTMLElement): () => void {
  const changed: HTMLElement[] = [];
  // The children of `body` stay: the dialogs, menus and toasts that open over the layer.
  for (
    let element: HTMLElement | null = layer;
    element !== null && element.parentElement !== document.body;
    element = element.parentElement
  ) {
    for (const sibling of element.parentElement?.children ?? []) {
      if (sibling === element || !(sibling instanceof HTMLElement)) continue;
      if (sibling.inert || sibling.hasAttribute("data-layer-backdrop")) continue;
      sibling.inert = true;
      changed.push(sibling);
    }
  }
  return () => {
    for (const element of changed) element.inert = false;
  };
}

function shown(element: Element): boolean {
  return element.getClientRects().length > 0;
}

/**
 * Lets a part of a screen lie over the rest as a modal layer while `active`, without mounting it
 * anew: the rest of the app is inert, Escape closes it, and focus moves to `initialFocus` and back
 * to where it came from. A part that takes its own place in the screen again keeps its focus.
 *
 * A dialog of `ui/` is the choice for anything that is only ever a dialog. The screen's shortcuts
 * go on working over a layer, since what it shows is part of the screen.
 */
export function useModalLayer(
  layer: RefObject<HTMLElement | null>,
  active: boolean,
  {
    onClose,
    initialFocus,
    fallbackFocus,
  }: {
    onClose: () => void;
    initialFocus: RefObject<HTMLElement | null>;
    /** Gets the focus back when what opened the layer was a menu's item or is gone. */
    fallbackFocus?: () => HTMLElement | null;
  },
): void {
  const latest = useRef({ onClose, fallbackFocus });
  useEffect(() => {
    latest.current = { onClose, fallbackFocus };
  });
  useEffect(() => {
    const element = layer.current;
    if (!active || element === null) return undefined;
    const app = document.getElementById("main")?.parentElement ?? document.body;
    const focused = document.activeElement;
    const opener = focused instanceof HTMLElement && app.contains(focused) ? focused : null;
    const undo = inertBeside(element);
    if (!element.contains(focused)) initialFocus.current?.focus();
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key !== "Escape") return;
      // A dialog or a menu over the layer has the focus, and closes first.
      const target = event.target;
      if (target instanceof Node && (target === document.body || element.contains(target))) {
        latest.current.onClose();
      }
    };
    document.addEventListener("keydown", onKeyDown);
    return () => {
      document.removeEventListener("keydown", onKeyDown);
      undo();
      const current = document.activeElement;
      if (current !== null && current !== document.body) {
        if (!element.contains(current) || (element.isConnected && shown(current))) return;
      }
      const back = opener?.isConnected === true && shown(opener) ? opener : null;
      (back ?? latest.current.fallbackFocus?.() ?? null)?.focus();
    };
  }, [active, layer, initialFocus]);
}
