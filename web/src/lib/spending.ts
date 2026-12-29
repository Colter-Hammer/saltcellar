// The Spending report's rows (docs/spec/m4-budgets-reports.md#reports): ranked, each with its
// share. The amounts are the server's. Nothing here talks to the server.
import type { SpendingReport } from '@/api/reports'

export interface SpendingRow {
  /** `null` for Uncategorized. */
  id: number | null
  name: string
  minor: number
  /** Of the rows' spending, 0 to 1; `null` where there's none to give. */
  share: number | null
}

/**
 * `rows` with the most spent first, ties as given. A share is of what the rows that spent
 * something add up to, so a row with more in than out has none and leaves the others whole
 * *(agent)*.
 */
function ranked(rows: Omit<SpendingRow, 'share'>[]): SpendingRow[] {
  const spent = rows.reduce((sum, row) => sum + Math.max(0, row.minor), 0)
  return rows
    .map((row) => ({ ...row, share: row.minor < 0 || spent === 0 ? null : row.minor / spent }))
    .sort((a, b) => b.minor - a.minor)
}

/** The report's groups and Uncategorized, ranked. */
export function groupRows(report: SpendingReport): SpendingRow[] {
  const rows: Omit<SpendingRow, 'share'>[] = report.groups.map((group) => ({
    id: group.group_id,
    name: group.name,
    minor: group.spent_minor,
  }))
  if (report.uncategorized_minor != null) {
    rows.push({ id: null, name: 'Uncategorized', minor: report.uncategorized_minor })
  }
  return ranked(rows)
}

/** A group's categories, ranked, their shares of the group's spending *(agent)*. */
export function categoryRows(group: SpendingReport['groups'][number]): SpendingRow[] {
  return ranked(
    group.categories.map((category) => ({
      id: category.category_id,
      name: category.name,
      minor: category.spent_minor,
    })),
  )
}

/** The rows with money spent, in their order, for the donut's slices. */
export function positiveRows(rows: readonly SpendingRow[]): SpendingRow[] {
  return rows.filter((row) => row.minor > 0)
}

/** A share as a whole percentage; `<1%` for a small one that isn't nothing *(agent)*. */
export function formatShare(share: number, locale: string): string {
  const percent = new Intl.NumberFormat(locale, { style: 'percent', maximumFractionDigits: 0 })
  if (share > 0 && share < 0.005) return `<${percent.format(0.01)}`
  return percent.format(share)
}

/** The group an address drills into; `undefined` when it names none. */
export function readGroup(value: unknown): number | undefined {
  return typeof value === 'string' && /^[1-9]\d*$/.test(value) ? Number(value) : undefined
}
