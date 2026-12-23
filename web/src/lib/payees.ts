import type { ReviewMode } from '@/api/payees'

export const MODE_LABELS: Record<ReviewMode, string> = {
  auto: 'Auto',
  always: 'Always review',
  never: 'Never review',
}

/** The payees whose name holds `search`, ignoring case and spaces at its ends; all if it's empty. */
export function searchPayees<T extends { name: string }>(
  payees: readonly T[],
  search: string,
): T[] {
  const wanted = search.trim().toLocaleLowerCase()
  return payees.filter((payee) => payee.name.toLocaleLowerCase().includes(wanted))
}

/** The first of `lookAlikes` (the closest first) that's still among `payees`. */
export function closestLookAlike<T extends { id: number }>(
  lookAlikes: readonly number[],
  payees: readonly T[],
): T | undefined {
  for (const id of lookAlikes) {
    const found = payees.find((payee) => payee.id === id)
    if (found) return found
  }
  return undefined
}
