// The Budget screen (docs/spec/m4-budgets-reports.md#budget-screen): the month in its address, the
// words a bar says and where a spent amount goes. The figures, and the status and color they're
// judged by, are the server's. Months are `YYYY-MM`. Nothing here talks to the server.
import type { BudgetProgress, GroupActual } from '@/api/budgets'
import { addMonths, type MonthWindow } from '@/lib/budgets'
import { type Formatting, formatMoney } from '@/lib/format'
import type { TransactionFilter } from '@/lib/transactions'

/** The month an address names; `undefined` when it names none. */
export function readMonth(value: unknown): string | undefined {
  return typeof value === 'string' && /^[1-9]\d{3}-(0[1-9]|1[0-2])$/.test(value) ? value : undefined
}

/** What the month picker lists: three years back to one ahead, and the month shown *(agent)*. */
export function monthChoices(current: string, shown: string): string[] {
  const months = Array.from({ length: 49 }, (_, i) => addMonths(current, i - 36))
  return months.includes(shown) ? months : [...months, shown].sort()
}

/** The groups the screen lists: those with a budget of their own or in them. */
export function budgetedGroups(groups: GroupActual[]): GroupActual[] {
  return groups.filter((group) => group.budget != null || group.categories.length > 0)
}

/**
 * The group's categories its monthly spending leaves out: those budgeted over several months,
 * judged in their own windows.
 */
export function leftOut(group: GroupActual): number[] {
  return group.categories.filter((c) => c.budget.period_months > 1).map((c) => c.category_id)
}

/** The last day of `month`, `YYYY-MM-DD`. */
function lastDay(month: string): string {
  const day = new Date(Date.UTC(Number(month.slice(0, 4)), Number(month.slice(5, 7)), 0))
  return `${month}-${String(day.getUTCDate())}`
}

/** What a spent amount is of. */
export type Spending = { category: number | 'uncategorized' } | { group: number; except: number[] }

/** Transactions narrowed to the rows that add up to what `spending` shows for `window`. */
export function spentLink(spending: Spending, window: MonthWindow) {
  const of: TransactionFilter =
    'category' in spending
      ? { category: String(spending.category) }
      : {
          group: String(spending.group),
          ...(spending.except.length > 0 && { except: spending.except.join(',') }),
        }
  const query: TransactionFilter = {
    ...of,
    from: `${window.first}-01`,
    to: lastDay(window.last),
    counted: 'true',
  }
  return { path: '/transactions', query }
}

/** A bar's status, as words with an icon each, so color never says it alone. */
export interface BarStatus {
  kind: 'over' | 'near_limit' | 'ahead' | 'on_track'
  words: string
}

export function barStatus(
  progress: BudgetProgress,
  formatting: Pick<Formatting, 'currency' | 'locale'>,
): BarStatus[] {
  const { spent_minor: spent, target_minor: target, status, color } = progress
  if (status === 'over') {
    return [{ kind: 'over', words: `${formatMoney(spent - target, formatting)} over` }]
  }
  const said: BarStatus[] = []
  if (color === 'near_limit') said.push({ kind: 'near_limit', words: 'Near limit' })
  if (status === 'ahead_of_pace') said.push({ kind: 'ahead', words: 'Ahead of pace' })
  return said.length > 0 ? said : [{ kind: 'on_track', words: 'On track' }]
}

/** How full the bar is, 0 to 1. Any spending fills a zero target's. */
export function filled({ spent_minor: spent, target_minor: target }: BudgetProgress): number {
  if (target <= 0) return spent > target ? 1 : 0
  return Math.min(1, Math.max(0, spent / target))
}

/** The sorted-by-risk view's sections, worst first. */
const SECTIONS = [
  { status: 'over', label: 'Over' },
  { status: 'ahead_of_pace', label: 'Ahead of pace' },
  { status: 'on_track', label: 'On track' },
] as const

/**
 * How far into its section a budget is: the amount over, else the points its spent share is ahead
 * of the time passed, which is below zero when behind *(agent)*.
 */
function risk({
  status,
  spent_minor: spent,
  target_minor: target,
  elapsed_share: passed,
}: BudgetProgress): number {
  if (status === 'over') return spent - target
  return (target > 0 ? spent / target : 0) - passed
}

/**
 * `rows` by status, the furthest over or ahead first and ties as given; empty sections are left
 * out.
 */
export function byRisk<Row extends { progress: BudgetProgress }>(rows: Row[]) {
  return SECTIONS.map((section) => ({
    ...section,
    rows: rows
      .filter((row) => row.progress.status === section.status)
      .sort((a, b) => risk(b.progress) - risk(a.progress)),
  })).filter((section) => section.rows.length > 0)
}
