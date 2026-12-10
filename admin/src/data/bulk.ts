// Bulk controls: one action per item, one after the other in row order. A failed item does not stop
// the rest.

export interface BulkResult<T> {
  succeeded: T[];
  failed: { item: T; error: unknown }[];
}

/** Runs `perform` for each item in order, never two at once, and counts the outcomes. */
export async function runBulk<T>(
  items: readonly T[],
  perform: (item: T) => Promise<unknown>,
): Promise<BulkResult<T>> {
  const result: BulkResult<T> = { succeeded: [], failed: [] };
  for (const item of items) {
    try {
      await perform(item);
      result.succeeded.push(item);
    } catch (error) {
      result.failed.push({ item, error });
    }
  }
  return result;
}
