// The admin path of the screen before the current one, for controls that go back to where the
// user came from ("Cancel" on the create screen).

let current: string | null = null;
let previous: string | null = null;

/** Records that the screen at `path` is now shown. */
export function recordScreen(path: string): void {
  if (path === current) return;
  previous = current;
  current = path;
}

/** The admin path of the previous screen in this document, or `null`. */
export function previousScreen(): string | null {
  return previous;
}
