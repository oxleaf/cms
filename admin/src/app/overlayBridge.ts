// The header owns the shortcuts dialog (it loads in a chunk of its own); the user menu at the
// bottom of the sidebar opens it through this bridge, which the mounted header fills.

/** Opens the shortcuts dialog; focus returns to `opener` when it closes. */
type OpenShortcuts = (opener: HTMLElement | null) => void;

let current: OpenShortcuts | null = null;

/** Called by the header while it is mounted; returns the function that unregisters it. */
export function provideShortcuts(open: OpenShortcuts): () => void {
  current = open;
  return () => {
    if (current === open) current = null;
  };
}

/** Whether a header is mounted that can open the shortcuts dialog. */
export function canOpenShortcuts(): boolean {
  return current !== null;
}

/** Opens the shortcuts dialog, when a header is mounted. */
export function openShortcuts(opener: HTMLElement | null): void {
  current?.(opener);
}
