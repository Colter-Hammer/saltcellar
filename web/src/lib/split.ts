// The split sheet's lines (docs/spec/m3-categorization-review.md#review): read from a transaction,
// what's left to split, and read into what the API takes. The server checks the sum again
// (`domain::transactions::lines_add_up`). Nothing here talks to the server.
import type { SplitLineEntry, Transaction, TransactionRow } from '@/api/transactions'
import { type Formatting, parseMoney } from '@/lib/format'
import { amountText } from '@/lib/manual'

/** A split line as the split sheet edits it: the amount as typed, in the transaction's direction. */
export interface SplitLineFields {
  category: string
  amount: string
  memo: string
}

/** What the split sheet reads of a transaction. */
export type Splittable = TransactionRow & Pick<Transaction, 'splits'>

type Money = Pick<Formatting, 'currency' | 'locale'>

/** `minor` in the direction of `total`, as amounts are typed: negative when it goes the other way. */
export function inDirection(minor: number, total: number): number {
  return minor * (Math.sign(total) || 1) || 0
}

/** `minor` typed in the direction of `total`: a minus only when it goes the other way *(agent)*. */
function typed(minor: number, total: number, formatting: Money): string {
  return `${inDirection(minor, total) < 0 ? '-' : ''}${amountText(minor, formatting)}`
}

/** An empty line. */
export function blankLine(): SplitLineFields {
  return { category: '', amount: '', memo: '' }
}

/**
 * The lines the sheet starts with: `transaction`'s own, or two for one that isn't split, the first
 * in the category it has *(agent)*.
 */
export function splitFieldsOf(transaction: Splittable, formatting: Money): SplitLineFields[] {
  if (!transaction.split) {
    return [{ ...blankLine(), category: String(transaction.category_id ?? '') }, blankLine()]
  }
  return transaction.splits.map((line) => ({
    category: String(line.category_id),
    amount: typed(line.amount_minor, transaction.amount_minor, formatting),
    memo: line.memo ?? '',
  }))
}

/** A split row's lines as the API takes them, to split it again after a delete (Undo). */
export function splitEntriesOf(transaction: Transaction): SplitLineEntry[] {
  return transaction.splits.map(({ category_id, amount_minor, memo }) => ({
    category_id,
    amount_minor,
    memo: memo ?? null,
  }))
}

/** A line's amount in signed minor units, or `null` while it can't be read. */
function lineMinor(fields: SplitLineFields, total: number, formatting: Money): number | null {
  const amount = parseMoney(fields.amount, formatting)
  return amount === null ? null : inDirection(amount, total)
}

/** What's left of `total` to split over the lines that can be read, in minor units. */
export function splitRemaining(
  lines: readonly SplitLineFields[],
  total: number,
  formatting: Money,
): number {
  return lines.reduce((left, line) => left - (lineMinor(line, total, formatting) ?? 0), total)
}

/** **Rest**: the amount, as typed, that makes `line` take what the other `lines` leave of `total`. */
export function restAmount(
  line: SplitLineFields,
  lines: readonly SplitLineFields[],
  total: number,
  formatting: Money,
): string {
  const others = lines.filter((other) => other !== line)
  return typed(splitRemaining(others, total, formatting), total, formatting)
}

/**
 * The lines as the API takes them, or the problem in words: every line needs a category and an
 * amount, and together they make the total.
 */
export function readSplit(
  lines: readonly SplitLineFields[],
  total: number,
  formatting: Money,
): SplitLineEntry[] | string {
  const read: SplitLineEntry[] = []
  for (const line of lines) {
    const amount = lineMinor(line, total, formatting)
    if (line.category === '') return 'Choose a category for every line.'
    if (amount === null) return 'Type an amount for every line.'
    if (amount === 0) return 'Give every line an amount other than zero.'
    const memo = line.memo.trim()
    read.push({
      category_id: Number(line.category),
      amount_minor: amount,
      ...(memo !== '' && { memo }),
    })
  }
  if (read.length === 0) return 'Add a line.'
  if (splitRemaining(lines, total, formatting) !== 0) return 'The lines must add up to the amount.'
  return read
}
