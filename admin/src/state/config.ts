// Values of the boot payload that state modules need after boot.

let pollIntervalMs = 15_000;

/** The presence poll interval of the boot payload. */
export function setPollInterval(ms: number): void {
  if (Number.isFinite(ms) && ms > 0) pollIntervalMs = ms;
}

/** The presence poll interval, in milliseconds. */
export function pollInterval(): number {
  return pollIntervalMs;
}
