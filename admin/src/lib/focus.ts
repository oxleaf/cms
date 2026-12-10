// Moving focus to an element that a render is about to add.

/** Frames in a row the element must keep focus before the helper lets go. */
const SETTLED = 5;

/**
 * Focuses the element with `id` as soon as it is in the document, trying once per animation frame
 * for up to `frames` frames (a lazily loaded control can take a moment). A menu or popover that
 * closes at the same time may take focus back on its way out, so the element is focused again
 * until it has kept focus for a few frames. Returns a function that stops trying.
 */
export function focusWhenPresent(id: string, frames = 120): () => void {
  let handle = 0;
  let left = frames;
  let kept = 0;
  const attempt = () => {
    const element = document.getElementById(id);
    if (element !== null) {
      const active = document.activeElement;
      if (active === element || (active !== null && element.contains(active))) {
        kept += 1;
      } else {
        element.focus();
        kept = 0;
      }
      if (kept >= SETTLED) return;
    }
    left -= 1;
    if (left > 0) handle = requestAnimationFrame(attempt);
  };
  attempt();
  return () => {
    cancelAnimationFrame(handle);
  };
}
