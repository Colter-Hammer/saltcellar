// The accuracy page's numbers in words, and where its chart's points go
// (docs/spec/m3-categorization-review.md#accuracy). Nothing here talks to the server.
import type { AccuracyMonth } from '@/api/accuracy'

/** `part` of `whole` as a percentage, to a tenth. */
export function formatShare(part: number, whole: number, locale: string): string {
  return new Intl.NumberFormat(locale, { style: 'percent', maximumFractionDigits: 1 }).format(
    whole === 0 ? 0 : part / whole,
  )
}

/** `YYYY-MM` like "Oct 2026". */
export function formatMonth(month: string, locale: string): string {
  return new Intl.DateTimeFormat(locale, {
    month: 'short',
    year: 'numeric',
    timeZone: 'UTC',
  }).format(new Date(`${month}-01T00:00:00Z`))
}

export interface AccuracyPoint {
  month: AccuracyMonth
  /** How many weren't changed. */
  right: number
  /** Across the plot, 0 to 100, by calendar month. */
  x: number
  /** Down from the top of the plot, 0 to 100. */
  y: number
}

/** The point nearest to `x`, 0 to 100 across the plot. */
export function nearestPoint(
  points: readonly AccuracyPoint[],
  x: number,
): AccuracyPoint | undefined {
  return [...points].sort((a, b) => Math.abs(a.x - x) - Math.abs(b.x - x))[0]
}

/** The points of `months` (oldest first), on a scale from `floor` to 100 percent. */
export function accuracyChart(months: readonly AccuracyMonth[]): {
  floor: number
  points: AccuracyPoint[]
} {
  const percent = ({ applied, changed }: AccuracyMonth) => ((applied - changed) / applied) * 100
  // Months are close to 100: from zero, a bad one would look like the rest.
  const lowest = Math.min(100, ...months.map(percent))
  const floor = Math.min(90, Math.floor(lowest / 10) * 10)
  const index = ({ month }: AccuracyMonth) =>
    Number(month.slice(0, 4)) * 12 + Number(month.slice(5))
  const indexes = months.map(index)
  const first = Math.min(...indexes)
  const span = Math.max(...indexes) - first
  return {
    floor,
    points: months.map((month) => ({
      month,
      right: month.applied - month.changed,
      x: span === 0 ? 50 : ((index(month) - first) / span) * 100,
      y: ((100 - percent(month)) / (100 - floor)) * 100,
    })),
  }
}
