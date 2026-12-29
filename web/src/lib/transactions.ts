// Transactions (docs/spec/m1-ledger-import.md#transactions): how a row names its payee and
// category, the phone list's days, and the words for status and source. Nothing here talks to the
// server.
import type { Transaction, TransactionRow } from '@/api/transactions'

/** The payee, or what the bank sent when it has none *(agent)*. */
export function payeeLabel(row: TransactionRow): string {
  return row.payee ?? row.raw_description
}

/**
 * The category's name; "Split · 3 categories" for a split row; "Transfer to Savings" or "Transfer
 * from Savings" for a transfer leg, by which way the money went; else "Uncategorized" *(agent)*.
 */
export function categoryLabel(row: TransactionRow): string {
  if (row.split) {
    return `Split · ${String(row.split_categories)} ${row.split_categories === 1 ? 'category' : 'categories'}`
  }
  if (row.transfer_account !== null) {
    return `Transfer ${row.amount_minor < 0 ? 'to' : 'from'} ${row.transfer_account}`
  }
  return row.category ?? 'Uncategorized'
}

/** Whether the row has nothing to name: no category, no split lines and no transfer. */
export function isUncategorized(row: TransactionRow): boolean {
  return row.category === null && !row.split && row.transfer_account === null
}

export interface TransactionDay {
  /** `YYYY-MM-DD`. */
  date: string
  rows: TransactionRow[]
}

/** The rows as the phone lists them: one group a day, in the rows' order (newest first). */
export function groupByDate(rows: readonly TransactionRow[]): TransactionDay[] {
  const days: TransactionDay[] = []
  for (const row of rows) {
    const last = days.at(-1)
    if (last?.date === row.date) last.rows.push(row)
    else days.push({ date: row.date, rows: [row] })
  }
  return days
}

/** The status's name, like "Pending". */
export function statusLabel(status: TransactionRow['status']): string {
  return status === 'pending' ? 'Pending' : 'Posted'
}

const SOURCES: Record<Transaction['source'], string> = {
  provider: 'Bank',
  import: 'Import',
  manual: 'Manual',
}

/** Where it came from, like "Import". */
export function sourceLabel(source: Transaction['source']): string {
  return SOURCES[source]
}

/**
 * The list's search and filters, named as the API's query names them. The address carries them
 * the same way, `/transactions?account=3&from=2026-01-01`, so a link reproduces the view *(agent)*.
 * `category` is an id or `uncategorized`; `undecided`, `needs_a_look`, `auto_categorized` and
 * `imported_uncategorized` are `true` when set.
 * `group` is a category group's id and `except` the ids of its categories left out, separated by
 * commas; `counted` (`true`) keeps only what counts in budgets. A spent amount on the Budget
 * screen links with these *(agent)*.
 * `payee` is an id. `likely_slips` (`true`) isn't sent: it marks the rows History re-check flags
 * *(agent)*.
 * `dropped` (`true`) shows Recently dropped by bank in place of the list *(agent)*.
 */
const FILTER_KEYS = [
  'q',
  'account',
  'payee',
  'category',
  'group',
  'except',
  'counted',
  'from',
  'to',
  'tag',
  'undecided',
  'needs_a_look',
  'auto_categorized',
  'imported_uncategorized',
  'likely_slips',
  'dropped',
] as const
export type FilterKey = (typeof FILTER_KEYS)[number]
export type TransactionFilter = Partial<Record<FilterKey, string>>

/** The search and filters in an address's query: the non-empty ones, the first of any repeated. */
export function readFilter(query: Readonly<Record<string, unknown>>): TransactionFilter {
  const filter: TransactionFilter = {}
  for (const key of FILTER_KEYS) {
    const given: unknown = query[key]
    const value: unknown = Array.isArray(given) ? given[0] : given
    if (typeof value === 'string' && value.trim() !== '') filter[key] = value
  }
  return filter
}

/** `filter` with `key` set to `value`, or without it when `value` is blank. */
export function withFilter(
  filter: TransactionFilter,
  key: FilterKey,
  value: string | undefined,
): TransactionFilter {
  const blank = value === undefined || value.trim() === ''
  return Object.fromEntries([
    ...Object.entries(filter).filter(([name]) => name !== key),
    ...(blank ? [] : [[key, value]]),
  ]) as TransactionFilter
}

/** Whether the search or any filter is set. */
export function isFiltered(filter: TransactionFilter): boolean {
  return FILTER_KEYS.some((key) => filter[key] !== undefined)
}

/**
 * For a list narrowed to what counts in budgets, as a spent amount on the Budget screen opens:
 * why its rows' amounts needn't add up to the figure at a glance, and which categories the group
 * leaves out. `null` for any other list *(agent)*.
 */
export function countedNote(
  filter: TransactionFilter,
  groups: readonly { id: number; name: string; categories: { id: number; name: string }[] }[],
): string | null {
  if (filter.counted !== 'true') return null
  const categories = groups.flatMap((group) => group.categories)
  const named = (id: string) => categories.find((c) => String(c.id) === id)?.name
  const note = [
    'Only what counts in budgets. Excluded rows, transfers and tracking accounts are left out.',
    'Money in, such as a refund, counts against spending.',
  ]
  // With neither picked, all of a split row's lines count; uncategorized rows aren't split.
  const picked = filter.group ?? filter.category
  if (picked !== undefined && filter.category !== 'uncategorized') {
    const within =
      filter.group === undefined
        ? named(picked)
        : groups.find((g) => String(g.id) === filter.group)?.name
    note.push(
      `A split transaction shows its whole amount, but only its lines in ${within ?? 'that category or group'} count.`,
    )
  }
  const left = (filter.except ?? '').split(',').flatMap((id) => named(id) ?? [])
  if (left.length > 0) {
    note.push(`Left out, as budgeted over several months: ${left.join(', ')}.`)
  }
  return note.join(' ')
}

/**
 * The date filter's chip, like "Jan 1, 2026 – Jan 31, 2026", "From Jan 1, 2026" or "Until Jan
 * 31, 2026"; `null` with neither end set.
 */
export function dateRangeLabel(
  filter: TransactionFilter,
  format: (date: string) => string,
): string | null {
  const { from, to } = filter
  if (from !== undefined && to !== undefined) return `${format(from)} – ${format(to)}`
  if (from !== undefined) return `From ${format(from)}`
  if (to !== undefined) return `Until ${format(to)}`
  return null
}
