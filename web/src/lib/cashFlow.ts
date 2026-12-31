// The Cash flow report's pure helpers (docs/spec/m4-budgets-reports.md#reports). Nothing here
// talks to the server.
import type { CashFlowMonth } from '@/api/reports'
import type { Formatting } from '@/lib/format'

/** The minus sign amounts show, U+2212, never a hyphen. */
const MINUS = '\u2212'

/** Up to this many months, every axis label shows and only the first and January carry a year. */
export const MONTH_LABEL_LIMIT = 6

/** A minor-unit amount as a compact currency label, like `$1.2K` or `−¥123K`. */
export function formatCompactMoney(
  minor: number,
  formatting: Pick<Formatting, 'currency' | 'locale'>,
): string {
  const places =
    new Intl.NumberFormat(formatting.locale, {
      style: 'currency',
      currency: formatting.currency,
    }).resolvedOptions().maximumFractionDigits ?? 0
  const format = new Intl.NumberFormat(formatting.locale, {
    style: 'currency',
    currency: formatting.currency,
    notation: 'compact',
  })
  return format
    .formatToParts(minor / 10 ** places)
    .map((part) => (part.type === 'minusSign' ? MINUS : part.value))
    .join('')
}

/**
 * Short month names for a chart axis, with the year on a second line. Up to
 * `MONTH_LABEL_LIMIT` months it is on the first month and each January; beyond that, every label
 * carries its year so thinning never drops the only year.
 */
export function axisMonthLabels(months: readonly string[], locale: string): string[] {
  const everyYear = months.length > MONTH_LABEL_LIMIT
  return months.map((month, index) => {
    const instant = new Date(Date.UTC(Number(month.slice(0, 4)), Number(month.slice(5, 7)) - 1, 1))
    const name = new Intl.DateTimeFormat(locale, { month: 'short', timeZone: 'UTC' }).format(
      instant,
    )
    if (!everyYear && index !== 0 && !month.endsWith('-01')) return name
    const year = new Intl.DateTimeFormat(locale, { year: 'numeric', timeZone: 'UTC' }).format(
      instant,
    )
    return `${name}\n${year}`
  })
}

/** Whether a month has anything to list beneath it. */
export function hasParts(month: CashFlowMonth): boolean {
  return (
    month.income_categories.length > 0 ||
    month.spending_groups.length > 0 ||
    (month.uncategorized_minor != null && month.uncategorized_minor !== 0)
  )
}

/** Whether every figure is zero and no month has parts. */
export function isEmptyReport(months: readonly CashFlowMonth[]): boolean {
  return months.every(
    (month) =>
      month.income_minor === 0 &&
      month.spending_minor === 0 &&
      month.saved_minor === 0 &&
      month.left_over_minor === 0 &&
      !hasParts(month),
  )
}
