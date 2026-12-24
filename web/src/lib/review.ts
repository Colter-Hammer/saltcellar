// Review's queue (docs/spec/m3-categorization-review.md#review): what comes next once some
// transactions were skipped. Nothing here talks to the server.

/** The waiting ones in the order they come up: the unskipped as given, then `skipped` in turn. */
export function reviewQueue<T extends { transaction: { id: number } }>(
  waiting: readonly T[],
  skipped: readonly number[],
): { fresh: T[]; later: T[] } {
  return {
    fresh: waiting.filter(({ transaction }) => !skipped.includes(transaction.id)),
    later: skipped.flatMap((id) => waiting.filter(({ transaction }) => transaction.id === id)),
  }
}

/** `skipped` with `id` at the back, whether or not it was skipped before. */
export function skipToBack(skipped: readonly number[], id: number): number[] {
  return [...skipped.filter((other) => other !== id), id]
}
